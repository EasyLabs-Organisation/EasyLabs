//! The rules of the event log of one run, checked line by line while the log is read.
//!
//! The core writes a log by these rules, so a log that breaks one was not written by the
//! core as it is: it is damaged, and nothing in it counts as a result. The rules:
//!
//! * every start names the run; the first start is at step 0, every later one at the last
//!   checkpoint recorded before it (or at step 0 if there is none);
//! * how many numbers train is said at most once per segment, right after its start and with
//!   its step;
//! * within a segment (from one start to the next) the steps follow each other one by one
//!   and never pass the steps the recipe plans;
//! * a checkpoint holds the steps done, at least one and more than the checkpoint before
//!   it, and lies in the folder of its segment: `checkpoints/part<k>/step<n>.safetensors`,
//!   where `k` counts the starts of the log up to it, so that no two segments share a
//!   folder;
//! * the file of a trained adapter stands at most once per segment, after the checkpoint of the
//!   last step the recipe plans, as `files/part<k>/adapter.safetensors` with the same `k`. The
//!   reference of a run on preference pairs stands once in a segment that begins at step 0,
//!   before its first step, as `files/part<k>/preference-reference.safetensors`. No other file
//!   is recorded. Whether the recipe asks for them, and so whether a run needs them, is known
//!   to the reader of the run (module `runs`);
//! * measures stand only right after the step they belong to, or, at step 0 and once, right
//!   after the reference of a run on preference pairs;
//! * a final event states the steps done, a finish also the loss of the last step; after a
//!   stop or a failure only a new start may follow, and the losses of steps after the
//!   checkpoint it continues from no longer count;
//! * a run finishes only at the steps its recipe plans and with a checkpoint of them, and
//!   nothing follows the end of a finished run, not even the rest of a line.

use crate::{
    log_scan::CheckpointRecord,
    run_folder::{CHECKPOINTS_FOLDER, file_place},
    text::clean_text,
};
use easylabs_ir::{Event, EventError, RunFileKind, RunFileRecord, RunStatus};

/// The state of a scan of one log.
#[derive(Debug)]
pub(crate) struct LogRules<'a> {
    run_id: &'a str,
    planned: Option<u64>,
    pub(crate) lines: u64,
    pub(crate) valid_bytes: u64,
    pub(crate) segments: u64,
    /// The steps done in the current segment; none before the first start.
    current: Option<u64>,
    after_final: bool,
    /// Whether the run finished: nothing may follow, not even a new start.
    finished: bool,
    pub(crate) last_event: Option<Event>,
    pub(crate) last_loss: Option<(u64, f64)>,
    pub(crate) last_checkpoint: Option<CheckpointRecord>,
    /// The file of the trained adapter the current segment recorded.
    pub(crate) adapter: Option<RunFileRecord>,
    /// The file of the reference of a run on preference pairs, which every segment from the
    /// one that recorded it on is measured against.
    pub(crate) reference: Option<RunFileRecord>,
    pub(crate) last_failure: Option<(String, String)>,
}

impl<'a> LogRules<'a> {
    /// The rules for the log of the run `run_id` whose recipe plans `planned` steps; with
    /// none, steps are not compared with the plan.
    pub(crate) fn new(run_id: &'a str, planned: Option<u64>) -> Self {
        Self {
            run_id,
            planned,
            lines: 0,
            valid_bytes: 0,
            segments: 0,
            current: None,
            after_final: false,
            finished: false,
            last_event: None,
            last_loss: None,
            last_checkpoint: None,
            adapter: None,
            reference: None,
            last_failure: None,
        }
    }

    /// The number of the next line, counted from 1.
    pub(crate) fn next_line(&self) -> usize {
        usize::try_from(self.lines)
            .unwrap_or(usize::MAX)
            .saturating_add(1)
    }

    /// Checks `event`, the complete line of `bytes` bytes that comes next, and records it.
    pub(crate) fn take(&mut self, event: &Event, bytes: usize) -> Result<(), EventError> {
        let number = self.next_line();
        self.check(event, number)?;
        self.record(event);
        self.lines += 1;
        self.valid_bytes = self
            .valid_bytes
            .saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX))
            .saturating_add(1);
        Ok(())
    }

    /// Checks `event` on line `number`.
    fn check(&self, event: &Event, number: usize) -> Result<(), EventError> {
        let out_of_order = |detail: &'static str| EventError::OutOfOrder {
            line: number,
            detail,
        };
        let invalid = |field: &'static str, reason: String| EventError::Invalid {
            line: number,
            field,
            reason,
        };
        let Some(current) = self.current else {
            return match event {
                Event::Started { .. } => self.check_start(event, number),
                _ => Err(out_of_order("a log has to begin with a start")),
            };
        };
        if self.finished {
            return Err(out_of_order(
                "nothing may follow the end of a finished run, not even a new start",
            ));
        }
        if self.after_final && !matches!(event, Event::Started { .. }) {
            return Err(out_of_order(
                "after a final event only a new start may follow",
            ));
        }
        let last_saved = self.last_checkpoint.as_ref().map(|record| record.step);
        match event {
            Event::Started { .. } => self.check_start(event, number),
            Event::Parameters { step, .. }
                if *step != current || !matches!(self.last_event, Some(Event::Started { .. })) =>
            {
                Err(out_of_order(
                    "how many numbers train stands only right after a start, with its step",
                ))
            }
            Event::Measures { step, .. }
                if *step != current
                    || !matches!(
                        self.last_event,
                        Some(
                            Event::Step { .. }
                                | Event::File {
                                    kind: RunFileKind::PreferenceReference,
                                    ..
                                }
                        )
                    ) =>
            {
                Err(out_of_order(
                    "measures stand only right after the step they belong to or, before the \
                     first step, right after the reference of the preference pairs",
                ))
            }
            Event::File {
                kind: RunFileKind::MergedWeights,
                ..
            } => Err(out_of_order(
                "this build records no other file of a run than its trained adapter and the \
                 reference of its preference pairs",
            )),
            Event::File {
                step,
                kind: kind @ RunFileKind::PreferenceReference,
                file,
                ..
            } => {
                if *step != 0 || current != 0 || self.reference.is_some() {
                    return Err(out_of_order(
                        "a segment records the reference of its preference pairs once, before \
                         the first step of the run",
                    ));
                }
                self.check_place(*kind, file, number)
            }
            Event::File { .. } if self.adapter.is_some() => Err(out_of_order(
                "a segment records the file of its trained adapter once",
            )),
            Event::File { step, .. }
                if *step != current
                    || last_saved != Some(*step)
                    || self.planned.is_some_and(|planned| *step != planned) =>
            {
                Err(out_of_order(
                    "the file of a trained adapter follows the checkpoint of the last step",
                ))
            }
            Event::File { kind, file, .. } => self.check_place(*kind, file, number),
            Event::Step { step, .. } if Some(*step) != current.checked_add(1) => Err(out_of_order(
                "the steps of a segment have to follow each other one by one",
            )),
            Event::Step { step, .. } if self.planned.is_some_and(|planned| *step > planned) => {
                Err(invalid(
                    "step",
                    format!(
                        "step {step} is beyond the {} steps the recipe of the run plans",
                        self.planned.unwrap_or_default()
                    ),
                ))
            }
            Event::Checkpoint { step: 0, .. } => {
                Err(out_of_order("a checkpoint has to hold at least one step"))
            }
            Event::Checkpoint { step, .. } if *step != current => Err(out_of_order(
                "a checkpoint has to hold the steps done so far",
            )),
            Event::Checkpoint { step, .. } if last_saved.is_some_and(|saved| saved >= *step) => {
                Err(out_of_order(
                    "a checkpoint has to hold more steps than the checkpoint before it",
                ))
            }
            Event::Checkpoint { step, file, .. } => self.check_folder(*step, file, number),
            Event::Finished { step, .. } if *step != current => Err(out_of_order(
                "a final event has to state the steps done so far",
            )),
            Event::Finished { step, .. } if last_saved != Some(*step) => Err(out_of_order(
                "a run finishes only with a checkpoint of its last step",
            )),
            Event::Finished { step, .. }
                if self.planned.is_some_and(|planned| *step != planned) =>
            {
                Err(invalid(
                    "step",
                    format!(
                        "the run finishes after {step} steps, but its recipe plans {} steps",
                        self.planned.unwrap_or_default()
                    ),
                ))
            }
            Event::Finished { step, loss }
                if self.last_loss.is_some_and(|(at, known)| {
                    at == *step && known.to_bits() != loss.to_bits()
                }) =>
            {
                Err(invalid(
                    "loss",
                    format!("the run finishes with a loss of {loss}, its last step had another"),
                ))
            }
            Event::Failed { step, .. } | Event::Cancelled { step } if *step != current => Err(
                out_of_order("a final event has to state the steps done so far"),
            ),
            _ => Ok(()),
        }
    }

    /// Checks that `file` is where the current segment keeps its file of `kind`.
    fn check_place(&self, kind: RunFileKind, file: &str, line: usize) -> Result<(), EventError> {
        let expected = file_place(self.segments, kind);
        if file == expected {
            return Ok(());
        }
        Err(EventError::Invalid {
            line,
            field: "file",
            reason: format!(
                "it names \"{}\", the file belongs at \"{expected}\"",
                clean_text(file, false, 256)
            ),
        })
    }

    fn check_start(&self, event: &Event, number: usize) -> Result<(), EventError> {
        let Event::Started { run_id, step, .. } = event else {
            return Ok(());
        };
        if run_id != self.run_id {
            return Err(EventError::Invalid {
                line: number,
                field: "run_id",
                reason: format!(
                    "it names the run \"{}\", the log belongs to \"{}\"",
                    clean_text(run_id, false, 64),
                    self.run_id
                ),
            });
        }
        let expected = self
            .last_checkpoint
            .as_ref()
            .map_or(0, |record| record.step);
        if *step != expected {
            return Err(EventError::OutOfOrder {
                line: number,
                detail: "a start continues from the last checkpoint recorded before it, or \
                         from step 0 without one",
            });
        }
        Ok(())
    }

    /// Checks that the checkpoint `file` of `step` lies in the folder of the current segment.
    fn check_folder(&self, step: u64, file: &str, number: usize) -> Result<(), EventError> {
        if checkpoint_folder(file, step) == Some(self.segments) {
            return Ok(());
        }
        Err(EventError::Invalid {
            line: number,
            field: "file",
            reason: format!(
                "a checkpoint of step {step} in segment {} is named \
                 {CHECKPOINTS_FOLDER}/part{}/step{step}.safetensors: the folder counts the \
                 starts of the log",
                self.segments, self.segments
            ),
        })
    }

    fn record(&mut self, event: &Event) {
        self.after_final = event.is_final();
        self.finished = matches!(event, Event::Finished { .. });
        self.current = Some(event.step());
        match event {
            Event::Started { step, .. } => {
                self.segments += 1;
                self.adapter = None;
                if *step == 0 {
                    // The run begins once more, and with it its reference.
                    self.reference = None;
                }
                // Steps after the checkpoint a segment continues from were thrown away.
                self.last_loss = self
                    .last_checkpoint
                    .as_ref()
                    .and_then(|record| Some((record.step, record.loss?)));
            }
            Event::Step { step, loss, .. } => self.last_loss = Some((*step, *loss)),
            Event::Checkpoint { step, file, sha256 } => {
                self.last_checkpoint = Some(CheckpointRecord {
                    step: *step,
                    file: file.clone(),
                    sha256: sha256.clone(),
                    loss: self
                        .last_loss
                        .filter(|(at, _)| at == step)
                        .map(|(_, loss)| loss),
                });
            }
            Event::Failed { code, message, .. } => {
                self.last_failure = Some((code.clone(), message.clone()));
            }
            Event::File {
                kind,
                file,
                sha256,
                bytes,
                ..
            } => {
                let record = Some(RunFileRecord {
                    kind: *kind,
                    file: file.clone(),
                    sha256: sha256.clone(),
                    bytes: *bytes,
                });
                match kind {
                    RunFileKind::PreferenceReference => self.reference = record,
                    RunFileKind::Adapter | RunFileKind::MergedWeights => self.adapter = record,
                }
            }
            Event::Parameters { .. }
            | Event::Measures { .. }
            | Event::Finished { .. }
            | Event::Cancelled { .. } => {}
        }
        self.last_event = Some(event.clone());
    }

    /// The state the log ends in. `torn_tail` says whether the rest of a line follows the
    /// last complete one; after the end of a finished run that breaks the rules.
    pub(crate) fn status(&self, torn_tail: bool) -> Result<RunStatus, EventError> {
        Ok(match &self.last_event {
            Some(Event::Finished { .. }) if torn_tail => {
                return Err(EventError::OutOfOrder {
                    line: self.next_line(),
                    detail: "nothing may follow the end of a finished run",
                });
            }
            _ if torn_tail => RunStatus::Incomplete,
            Some(Event::Finished { .. }) => RunStatus::Finished,
            Some(Event::Failed { .. }) => RunStatus::Failed,
            Some(Event::Cancelled { .. }) => RunStatus::Cancelled,
            _ => RunStatus::Incomplete,
        })
    }
}

/// The number `k` of the folder of a checkpoint `checkpoints/part<k>/step<step>.safetensors`,
/// if `file` is named so; `k` is written without leading zeros.
pub(crate) fn checkpoint_folder(file: &str, step: u64) -> Option<u64> {
    let rest = file
        .strip_prefix(CHECKPOINTS_FOLDER)?
        .strip_prefix("/part")?;
    let (number, name) = rest.split_once('/')?;
    let digits = !number.is_empty()
        && !number.starts_with('0')
        && number.bytes().all(|byte| byte.is_ascii_digit());
    if !digits || name != format!("step{step}.safetensors") {
        return None;
    }
    number.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{LogRules, checkpoint_folder};
    use easylabs_ir::{Event, EventError, Measure, RunFileKind, RunStatus};

    fn started(step: u64) -> Event {
        Event::Started {
            schema_version: 1,
            run_id: "run-1".to_owned(),
            step,
            device: "cpu".to_owned(),
            inputs_sha256: None,
        }
    }

    fn step(step: u64) -> Event {
        Event::Step {
            step,
            loss: 1.0 / step as f64,
            learning_rate: 0.1,
        }
    }

    fn checkpoint(part: u64, step: u64) -> Event {
        Event::Checkpoint {
            step,
            file: format!("checkpoints/part{part}/step{step}.safetensors"),
            sha256: "0".repeat(64),
        }
    }

    /// Rules that took `events` in order; panics at the first refusal.
    fn took(planned: u64, events: &[Event]) -> LogRules<'static> {
        let mut rules = LogRules::new("run-1", Some(planned));
        for event in events {
            rules.take(event, 10).unwrap_or_else(|error| {
                panic!("{event:?} was refused: {error}");
            });
        }
        rules
    }

    /// The events of a run of two steps that finished.
    fn finished_run() -> Vec<Event> {
        vec![
            started(0),
            step(1),
            step(2),
            checkpoint(1, 2),
            Event::Finished { step: 2, loss: 0.5 },
        ]
    }

    #[test]
    fn nothing_follows_the_end_of_a_finished_run() {
        let rules = took(2, &finished_run());
        assert_eq!(rules.status(false).unwrap(), RunStatus::Finished);
        for next in [
            started(2),
            started(0),
            step(3),
            Event::Finished { step: 2, loss: 0.1 },
            Event::Cancelled { step: 2 },
        ] {
            let mut rules = took(2, &finished_run());
            let refused = rules.take(&next, 10);
            assert!(
                matches!(refused, Err(EventError::OutOfOrder { line: 6, .. })),
                "{next:?}: {refused:?}"
            );
        }
        // After a stop that is not a finish, a new start may follow.
        let mut stopped = finished_run();
        stopped.pop();
        stopped.push(Event::Cancelled { step: 2 });
        let mut rules = took(2, &stopped);
        assert!(rules.take(&started(2), 10).is_ok());
    }

    #[test]
    fn a_checkpoint_holds_steps_and_a_finish_states_the_loss_of_the_last_one() {
        let mut rules = took(2, &[started(0)]);
        let refused = rules.take(&checkpoint(1, 0), 10);
        assert!(refused.is_err(), "{refused:?}");
        let mut events = finished_run();
        events.pop();
        let mut rules = took(2, &events);
        let refused = rules.take(
            &Event::Finished {
                step: 2,
                loss: 0.00001,
            },
            10,
        );
        assert!(refused.is_err(), "{refused:?}");
    }

    #[test]
    fn a_resumed_run_forgets_the_loss_of_the_steps_it_threw_away() {
        // Step 3 is lost with a crash; the run continues from the checkpoint of step 2.
        let crashed = [
            started(0),
            step(1),
            step(2),
            checkpoint(1, 2),
            step(3),
            started(2),
        ];
        let rules = took(4, &crashed);
        assert_eq!(rules.last_loss, Some((2, 0.5)));
        let mut cancelled = crashed.to_vec();
        cancelled.push(Event::Cancelled { step: 2 });
        assert_eq!(took(4, &cancelled).last_loss, Some((2, 0.5)));
        // A run continued at its last step finishes with the loss of its checkpoint.
        let mut events = finished_run();
        events.pop();
        events.push(started(2));
        let mut rules = took(2, &events);
        assert!(
            rules
                .take(&Event::Finished { step: 2, loss: 0.1 }, 10)
                .is_err()
        );
        let mut rules = took(2, &events);
        assert!(
            rules
                .take(&Event::Finished { step: 2, loss: 0.5 }, 10)
                .is_ok()
        );
    }

    #[test]
    fn the_numbers_that_train_stand_once_right_after_a_start() {
        let counts = |step| Event::Parameters {
            step,
            trainable: 10,
            frozen: 2,
        };
        let whole = [
            started(0),
            counts(0),
            step(1),
            checkpoint(1, 1),
            Event::Cancelled { step: 1 },
            started(1),
            counts(1),
            step(2),
            checkpoint(2, 2),
            Event::Finished { step: 2, loss: 0.5 },
        ];
        let rules = took(2, &whole);
        assert_eq!(rules.status(false).unwrap(), RunStatus::Finished);
        for (before, step) in [(0, 0), (1, 1), (2, 0), (3, 1), (5, 1), (6, 0), (10, 2)] {
            let mut rules = took(2, &whole[..before]);
            let refused = rules.take(&counts(step), 10);
            assert!(
                matches!(refused, Err(EventError::OutOfOrder { .. })),
                "after {before} events at step {step}: {refused:?}"
            );
        }
    }

    #[test]
    fn the_file_of_an_adapter_stands_once_after_the_last_checkpoint() {
        let adapter = |part: u64, step: u64| Event::File {
            step,
            kind: RunFileKind::Adapter,
            file: format!("files/part{part}/adapter.safetensors"),
            sha256: "0".repeat(64),
            bytes: 8,
        };
        let mut whole = finished_run();
        whole.insert(4, adapter(1, 2));
        let rules = took(2, &whole);
        assert_eq!(rules.status(false).unwrap(), RunStatus::Finished);
        assert_eq!(
            rules.adapter.unwrap().file,
            "files/part1/adapter.safetensors"
        );
        // Too early, at another step, in the folder of another segment, and twice.
        for (before, event) in [
            (2, adapter(1, 1)),
            (3, adapter(1, 2)),
            (4, adapter(1, 1)),
            (4, adapter(2, 2)),
            (5, adapter(1, 2)),
        ] {
            let mut rules = took(2, &whole[..before]);
            let refused = rules.take(&event, 10);
            assert!(refused.is_err(), "after {before} events: {event:?}");
        }
        // The plan has more steps: this is no trained adapter yet.
        assert!(took(3, &whole[..4]).take(&adapter(1, 2), 10).is_err());
        let mut merged = adapter(1, 2);
        if let Event::File { kind, .. } = &mut merged {
            *kind = RunFileKind::MergedWeights;
        }
        assert!(took(2, &whole[..4]).take(&merged, 10).is_err());
        // A segment that begins at the last step records its own.
        let mut again = whole[..5].to_vec();
        again.push(started(2));
        assert_eq!(took(2, &again).adapter, None);
        again.push(adapter(2, 2));
        assert!(took(2, &again).adapter.is_some());
    }

    #[test]
    fn the_reference_of_pairs_stands_before_the_first_step_and_measures_after_theirs() {
        let reference = |part: u64, step: u64| Event::File {
            step,
            kind: RunFileKind::PreferenceReference,
            file: format!("files/part{part}/preference-reference.safetensors"),
            sha256: "0".repeat(64),
            bytes: 8,
        };
        let measures = |step: u64| Event::Measures {
            step,
            values: vec![Measure {
                name: "chosen_share".to_owned(),
                value: 0.5,
            }],
        };
        let mut whole = finished_run();
        whole.insert(1, reference(1, 0));
        // Without a measure before the first step the log is whole as well.
        assert!(took(2, &whole).reference.is_some());
        whole.insert(2, measures(0));
        whole.insert(4, measures(1));
        let rules = took(2, &whole);
        assert_eq!(rules.status(false).unwrap(), RunStatus::Finished);
        assert!(rules.reference.is_some());
        for (before, event) in [
            (1, reference(2, 0)),
            (1, measures(0)),
            (2, reference(1, 0)),
            (2, measures(1)),
            (3, measures(0)),
            (4, reference(1, 1)),
            (4, measures(0)),
            (4, measures(2)),
            (5, measures(1)),
        ] {
            let refused = took(2, &whole[..before]).take(&event, 10);
            assert!(refused.is_err(), "after {before} events: {event:?}");
        }
        // A run that begins once more records it once more.
        let again = [started(0), reference(1, 0), started(0)];
        assert_eq!(took(2, &again).reference, None);
        took(2, &again).take(&reference(2, 0), 10).unwrap();
    }

    #[test]
    fn a_checkpoint_lies_in_the_folder_that_counts_its_segment() {
        let continued = [
            started(0),
            step(1),
            checkpoint(1, 1),
            Event::Cancelled { step: 1 },
            started(1),
            step(2),
        ];
        assert!(took(3, &continued).take(&checkpoint(2, 2), 10).is_ok());
        for wrong in [1, 3] {
            let mut rules = took(3, &continued);
            let refused = rules.take(&checkpoint(wrong, 2), 10);
            assert!(refused.is_err(), "part{wrong}: {refused:?}");
        }
        let mut rules = took(3, &[started(0), step(1)]);
        assert!(rules.take(&checkpoint(2, 1), 10).is_err());
    }

    #[test]
    fn only_the_names_the_core_gives_checkpoints_are_accepted() {
        assert_eq!(
            checkpoint_folder("checkpoints/part1/step10.safetensors", 10),
            Some(1)
        );
        assert_eq!(
            checkpoint_folder("checkpoints/part12/step3.safetensors", 3),
            Some(12)
        );
        for wrong in [
            "checkpoints/part1/step11.safetensors",
            "checkpoints/part01/step10.safetensors",
            "checkpoints/part/step10.safetensors",
            "checkpoints/partx/step10.safetensors",
            "checkpoints/part1/sub/step10.safetensors",
            "other/part1/step10.safetensors",
            "recipe.json",
        ] {
            assert_eq!(checkpoint_folder(wrong, 10), None, "{wrong}");
        }
    }
}
