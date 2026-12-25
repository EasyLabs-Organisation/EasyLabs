//! Reading a run out of its event log: the summary and the loss curve.

use crate::{
    CheckpointInfo, CompareError, CompareLimits, CurveOptions, CurvePoint, Failure, LossCurve,
    RunState, RunSummary, Segment, SegmentEnd,
};
use easylabs_ir::{Event, EventError, EventLog, RunManifest, RunStatus, SCHEMA_VERSION};

/// What an event log says about a run: its [`RunSummary`] and its loss curve.
#[derive(Debug, Clone, PartialEq)]
pub struct RunHistory {
    /// The summary.
    pub summary: RunSummary,
    curve: LossCurve,
}

/// The summary of a run, from its event log and its manifest.
///
/// `planned_steps` is the number of steps of the recipe, if the caller has it. A log that
/// states a step beyond it is refused. See [`RunHistory::from_log`] for everything that is
/// checked.
pub fn summarize(
    log: &EventLog,
    manifest: &RunManifest,
    planned_steps: Option<u64>,
    limits: &CompareLimits,
) -> Result<RunSummary, CompareError> {
    Ok(RunHistory::from_log(log, manifest, planned_steps, limits)?.summary)
}

impl RunHistory {
    /// Reads a run out of its event log and its manifest.
    ///
    /// The log is untrusted. It is refused if it is empty ([`CompareError::EmptyLog`]),
    /// holds more events than the limit allows, belongs to another run than the manifest,
    /// holds a loss or learning rate that is not finite, lets the step counter run backwards
    /// or repeat inside one stretch, resumes at a step the run never reached, or states a
    /// step beyond `planned_steps`. Each has its own error and code.
    ///
    /// A log may hold several start events: the run was resumed. A resume at step `s`
    /// throws away the points of the curve above `s`, because those steps are done again.
    /// An end event whose step has no point of its own (a worker that logs fewer steps than
    /// it takes) adds one point with the loss it carries. An end event whose step has a point
    /// must carry the same loss, since both are the loss of that step; if it does not, the
    /// log contradicts itself and is refused ([`CompareError::ConflictingEndLoss`]).
    pub fn from_log(
        log: &EventLog,
        manifest: &RunManifest,
        planned_steps: Option<u64>,
        limits: &CompareLimits,
    ) -> Result<Self, CompareError> {
        if log.events.is_empty() {
            return Err(CompareError::EmptyLog);
        }
        if log.events.len() > limits.max_events {
            return Err(CompareError::TooManyEvents {
                found: log.events.len(),
                maximum: limits.max_events,
            });
        }
        let mut walk = Walk::default();
        for (index, event) in log.events.iter().enumerate() {
            walk.take(event, index + 1, manifest, planned_steps)?;
        }
        walk.finish(log, manifest, planned_steps)
    }

    /// The loss curve: one point per step, as it stands after the last resume.
    pub fn curve(&self) -> &LossCurve {
        &self.curve
    }

    /// The points of the curve for display: smoothed as `options` say, then thinned to the
    /// point budget, if there is one.
    pub fn curve_points(&self, options: &CurveOptions) -> Result<Vec<CurvePoint>, CompareError> {
        self.curve.display_points(options)
    }
}

/// The state of the walk over the events.
#[derive(Default)]
struct Walk {
    points: Vec<CurvePoint>,
    rates: Vec<Option<f64>>,
    segments: Vec<Segment>,
    checkpoints: Vec<CheckpointInfo>,
    failure: Option<Failure>,
    discarded: u64,
    redone: u64,
}

impl Walk {
    fn take(
        &mut self,
        event: &Event,
        number: usize,
        manifest: &RunManifest,
        planned: Option<u64>,
    ) -> Result<(), CompareError> {
        if let Some(planned) = planned.filter(|planned| event.step() > *planned) {
            return Err(CompareError::BeyondPlan {
                event: number,
                found: event.step(),
                planned,
            });
        }
        if let Event::Started {
            run_id,
            step,
            device,
            ..
        } = event
        {
            return self.start(run_id, *step, device, number, manifest);
        }
        let Some(segment) = self.segments.last_mut() else {
            return Err(CompareError::Event(EventError::OutOfOrder {
                line: number,
                detail: "a log has to begin with a start",
            }));
        };
        let step = event.step();
        let reached = segment.last_step;
        let backwards = match event {
            Event::Step { .. } => step <= reached,
            _ => step < reached,
        };
        if backwards {
            return Err(CompareError::StepsNotIncreasing {
                event: number,
                previous: reached,
                found: step,
            });
        }
        segment.last_step = step;
        match event {
            Event::Step {
                loss,
                learning_rate,
                ..
            } => {
                let loss = finite_number(*loss, number, "loss")?;
                let rate = finite_number(*learning_rate, number, "learning_rate")?;
                self.points.push(CurvePoint { step, value: loss });
                self.rates.push(Some(rate));
            }
            Event::Checkpoint { file, sha256, .. } => self.checkpoints.push(CheckpointInfo {
                step,
                file: file.clone(),
                sha256: sha256.clone(),
            }),
            Event::Finished { loss, .. } => {
                let loss = finite_number(*loss, number, "loss")?;
                segment.end = SegmentEnd::Finished;
                match self.points.last() {
                    Some(point) if point.step == step && point.value != loss => {
                        return Err(CompareError::ConflictingEndLoss {
                            event: number,
                            step,
                            step_loss: point.value,
                            end_loss: loss,
                        });
                    }
                    Some(point) if point.step == step => {}
                    _ => {
                        self.points.push(CurvePoint { step, value: loss });
                        self.rates.push(None);
                    }
                }
            }
            Event::Failed { code, message, .. } => {
                segment.end = SegmentEnd::Failed;
                self.failure = Some(Failure {
                    step,
                    code: code.clone(),
                    message: message.clone(),
                });
            }
            Event::Cancelled { .. } => segment.end = SegmentEnd::Cancelled,
            Event::Started { .. }
            | Event::Parameters { .. }
            | Event::Measures { .. }
            | Event::File { .. } => {}
        }
        Ok(())
    }

    fn start(
        &mut self,
        run_id: &str,
        step: u64,
        device: &str,
        number: usize,
        manifest: &RunManifest,
    ) -> Result<(), CompareError> {
        if run_id != manifest.run_id {
            return Err(CompareError::RunIdMismatch {
                expected: manifest.run_id.clone(),
                found: run_id.to_owned(),
            });
        }
        if let Some(before) = self.segments.last_mut() {
            if step > before.last_step {
                return Err(CompareError::ResumeAhead {
                    event: number,
                    found: step,
                    reached: before.last_step,
                });
            }
            if before.end == SegmentEnd::Open {
                before.end = SegmentEnd::Interrupted;
            }
            self.redone += before.last_step - step;
        }
        while self.points.last().is_some_and(|point| point.step > step) {
            self.points.pop();
            self.rates.pop();
            self.discarded += 1;
        }
        self.failure = None;
        self.segments.push(Segment {
            started_at_step: step,
            device: device.to_owned(),
            last_step: step,
            end: SegmentEnd::Open,
        });
        Ok(())
    }

    fn finish(
        self,
        log: &EventLog,
        manifest: &RunManifest,
        planned_steps: Option<u64>,
    ) -> Result<RunHistory, CompareError> {
        let curve = LossCurve::new(self.points)?;
        let state = match log.status() {
            RunStatus::Finished => RunState::Finished,
            RunStatus::Failed => RunState::Failed,
            RunStatus::Cancelled => RunState::Cancelled,
            RunStatus::Incomplete => RunState::Incomplete,
        };
        let steps_done = self.segments.last().map_or(0, |segment| segment.last_step);
        let summary = RunSummary {
            schema_version: SCHEMA_VERSION,
            run_id: manifest.run_id.clone(),
            device: manifest.device.clone(),
            engine: manifest.engine.clone(),
            state,
            torn_tail: log.torn_tail,
            failure: self.failure.filter(|_| state == RunState::Failed),
            planned_steps,
            steps_done,
            first_loss: curve.points().first().copied(),
            last_loss: curve.points().last().copied(),
            best_loss: curve.minimum(),
            last_learning_rate: self.rates.iter().rev().find_map(|rate| *rate),
            loss_points: curve.points().len() as u64,
            checkpoints: self.checkpoints,
            resumes: self.segments.len().saturating_sub(1) as u64,
            segments: self.segments,
            redone_steps: self.redone,
            discarded_points: self.discarded,
        };
        Ok(RunHistory { summary, curve })
    }
}

fn finite_number(value: f64, event: usize, field: &'static str) -> Result<f64, CompareError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CompareError::NonFinite { event, field })
    }
}
