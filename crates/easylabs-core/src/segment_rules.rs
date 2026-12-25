//! The rules every event a worker reports has to keep before the core writes it to the
//! event log of a run.
//!
//! One segment of a run is one start of a worker: it begins with a start at the step the
//! core continues from, may then say once how many numbers train, before its first step,
//! counts its steps one by one up to the steps of the recipe, writes checkpoints only of the
//! steps done (at least one) and each step at most once, and ends with one final event at the
//! steps done: a finish, with the loss of the last step, or a stop. If the recipe trains an
//! adapter, the segment that reaches the last step saves it once as a file of its own, after the
//! checkpoint of that step and before the finish. If it trains on preference pairs, a segment that
//! begins at step 0 saves the reference once before its first step, and every step may be followed
//! by its measures. No other file or measure is recorded. A failure is never an
//! event of the worker: it reports one as a failure message, which the core cleans and writes
//! to the log itself.
//! A run finishes only at the last step of the recipe and only with a checkpoint of it.

use crate::training_kind::preference::{HELD_OUT, MEASURES};
use easylabs_ir::{Event, RunFileKind, SCHEMA_VERSION};

/// What the core accepted of a segment so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SegmentRules {
    run_id: String,
    steps: u64,
    text_budget: usize,
    /// Whether the recipe trains an adapter, which a finish needs a file of.
    adapter: bool,
    /// Whether the file of the adapter was accepted.
    adapter_saved: bool,
    /// Whether the recipe trains on preference pairs: its run needs the file of the reference
    /// before the first step, and measures every step.
    pairs: bool,
    /// Whether a file of the reference is there: accepted now, or recorded before the
    /// checkpoint the segment begins at.
    reference_saved: bool,
    /// Whether the last event was a step, which measures may follow.
    just_stepped: bool,
    /// Whether the last event was the file of the reference: only then may the pairs that were
    /// held out be measured before the first step.
    just_referenced: bool,
    /// The step the segment begins at.
    pub(crate) segment_start: u64,
    /// Whether the start of the segment was accepted.
    pub(crate) started: bool,
    /// Whether nothing was accepted since the start: only then may the counts follow.
    just_started: bool,
    /// The steps done.
    pub(crate) last_step: u64,
    /// The step of the last checkpoint, of this segment or the one it continues from.
    pub(crate) last_checkpoint: Option<u64>,
    /// The last step with a known loss and the bits of that loss.
    last_loss: Option<(u64, u64)>,
}

impl SegmentRules {
    /// The rules for a segment of the run `run_id` with `steps` steps that begins at the
    /// checkpoint of step `resume` with the loss the log recorded for that step (none for a
    /// new run). Texts of the worker may have at most `text_budget` bytes.
    pub(crate) fn new(
        run_id: &str,
        steps: u64,
        resume: Option<(u64, Option<f64>)>,
        text_budget: usize,
    ) -> Self {
        let last_loss = resume.and_then(|(step, loss)| Some((step, loss?.to_bits())));
        let resume = resume.map(|(step, _)| step);
        let segment_start = resume.unwrap_or(0);
        Self {
            run_id: run_id.to_owned(),
            steps,
            text_budget,
            adapter: false,
            adapter_saved: false,
            pairs: false,
            reference_saved: resume.is_some(),
            just_stepped: false,
            just_referenced: false,
            segment_start,
            started: false,
            just_started: false,
            last_step: segment_start,
            last_checkpoint: resume,
            last_loss,
        }
    }

    /// These rules for a run of `steps` steps.
    pub(crate) fn with_steps(self, steps: u64) -> Self {
        Self { steps, ..self }
    }

    /// These rules for a run whose recipe trains an adapter, if `adapter` says so.
    pub(crate) fn with_adapter(self, adapter: bool) -> Self {
        Self { adapter, ..self }
    }

    /// These rules for a run whose recipe trains on preference pairs, if `pairs` says so.
    pub(crate) fn with_pairs(self, pairs: bool) -> Self {
        Self { pairs, ..self }
    }

    /// Why `event` may not follow the events accepted so far, if it may not.
    pub(crate) fn refuse(&self, event: &Event) -> Option<String> {
        let steps = self.steps;
        let last = self.last_step;
        if !self.started {
            return match event {
                Event::Started {
                    schema_version,
                    run_id,
                    step,
                    device,
                    ..
                } => {
                    if *schema_version != SCHEMA_VERSION {
                        Some(format!("the start states schema version {schema_version}"))
                    } else if *run_id != self.run_id {
                        Some(format!(
                            "the start names another run than \"{}\"",
                            self.run_id
                        ))
                    } else if *step != self.segment_start {
                        Some(format!(
                            "the start is at step {step}, the segment begins at step {}",
                            self.segment_start
                        ))
                    } else if device.len() > self.text_budget {
                        Some("the name of the device is too long".to_owned())
                    } else {
                        None
                    }
                }
                _ => Some("its first event is not the start".to_owned()),
            };
        }
        match event {
            Event::Started { .. } => Some("it started the run a second time".to_owned()),
            Event::Failed { .. } => Some(
                "it reported a failure as an event; a worker reports a failure with a failure \
                 message, which the core checks and writes to the log itself"
                    .to_owned(),
            ),
            Event::Parameters { .. } if !self.just_started => Some(
                "it reported how many numbers train elsewhere than right after the start"
                    .to_owned(),
            ),
            Event::Parameters { step, .. } if *step != last => Some(format!(
                "it counted the numbers at step {step}, the segment begins at step {last}"
            )),
            Event::Measures { step, values } => {
                let known = values
                    .iter()
                    .all(|measure| MEASURES.contains(&measure.name.as_str()));
                // Before the first step there is no batch yet, only the pairs held out.
                let before = self.just_referenced
                    && values
                        .iter()
                        .all(|measure| measure.name.starts_with(HELD_OUT));
                let placed = *step == last && (self.just_stepped || before);
                (!self.pairs || !placed || !known).then(|| {
                    "it reported measures the recipe does not ask for, or elsewhere than right \
                     after their step or, for the pairs held out, right after the reference"
                        .to_owned()
                })
            }
            Event::File {
                kind: RunFileKind::PreferenceReference,
                step,
                ..
            } if self.pairs => (*step != 0 || last != 0 || self.reference_saved).then(|| {
                "it reported a reference elsewhere than once before the first step of the run"
                    .to_owned()
            }),
            Event::File { kind, .. } if *kind != RunFileKind::Adapter || !self.adapter => {
                Some("it reported a file the recipe does not ask for".to_owned())
            }
            Event::File { .. } if self.adapter_saved => {
                Some("it reported the file of the adapter a second time".to_owned())
            }
            Event::File { step, .. }
                if *step != last || *step != steps || self.last_checkpoint != Some(*step) =>
            {
                Some(format!(
                    "it reported the file of the adapter at step {step}; it belongs after the \
                     checkpoint of step {steps}, the last one"
                ))
            }
            Event::Step { .. } if self.pairs && !self.reference_saved => {
                Some("it took a step before it saved the reference".to_owned())
            }
            Event::Step { step, .. } if Some(*step) != last.checked_add(1) => {
                Some(format!("step {step} does not follow step {last}"))
            }
            Event::Step { step, .. } if *step > steps => Some(format!(
                "step {step} is beyond the {steps} steps of the recipe"
            )),
            Event::Checkpoint { step: 0, .. } => {
                Some("a checkpoint at step 0 holds no step".to_owned())
            }
            Event::Checkpoint { step, .. } if *step != last => Some(format!(
                "a checkpoint at step {step} does not hold the {last} steps done"
            )),
            Event::Checkpoint { step, .. }
                if self.last_checkpoint.is_some_and(|at| at >= *step) =>
            {
                Some(format!("a checkpoint at step {step} is recorded already"))
            }
            Event::Finished { step, .. } if *step != steps || *step != last => Some(format!(
                "it finished at step {step}, after {last} of {steps} steps"
            )),
            Event::Finished { step, .. } if self.last_checkpoint != Some(*step) => {
                Some("it finished without a checkpoint of the last step".to_owned())
            }
            Event::Finished { .. } if self.adapter && !self.adapter_saved => {
                Some("it finished without the file of the adapter it trained".to_owned())
            }
            Event::Finished { step, loss } => self
                .last_loss
                .filter(|(at, bits)| at == step && *bits != loss.to_bits())
                .map(|(_, bits)| {
                    format!(
                        "it finished with a loss of {loss}, but its last step had a loss of {}",
                        f64::from_bits(bits)
                    )
                }),
            Event::Cancelled { step } if *step != last => {
                Some(format!("it stopped at step {step}, after {last} steps"))
            }
            _ => None,
        }
    }

    /// Takes `event`, which [`refuse`](Self::refuse) did not refuse, as accepted.
    pub(crate) fn accept(&mut self, event: &Event) {
        self.just_started = matches!(event, Event::Started { .. });
        self.just_stepped = matches!(event, Event::Step { .. });
        self.just_referenced = matches!(
            event,
            Event::File {
                kind: RunFileKind::PreferenceReference,
                ..
            }
        );
        match event {
            Event::Started { .. } => self.started = true,
            Event::Step { step, loss, .. } => {
                self.last_step = *step;
                self.last_loss = Some((*step, loss.to_bits()));
            }
            Event::Checkpoint { step, .. } => self.last_checkpoint = Some(*step),
            Event::File {
                kind: RunFileKind::PreferenceReference,
                ..
            } => self.reference_saved = true,
            Event::File { .. } => self.adapter_saved = true,
            Event::Parameters { .. }
            | Event::Measures { .. }
            | Event::Finished { .. }
            | Event::Failed { .. }
            | Event::Cancelled { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SegmentRules;
    use easylabs_ir::{Event, Measure, RunFileKind};

    fn start(step: u64) -> Event {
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
            loss: 1.0,
            learning_rate: 0.1,
        }
    }

    fn checkpoint(step: u64) -> Event {
        Event::Checkpoint {
            step,
            file: format!("checkpoints/part1/step{step}.safetensors"),
            sha256: "0".repeat(64),
        }
    }

    /// Rules that accepted `events` in order; panics at the first refusal.
    fn after(rules: SegmentRules, events: &[Event]) -> SegmentRules {
        let mut rules = rules;
        for event in events {
            assert_eq!(rules.refuse(event), None, "{event:?}");
            rules.accept(event);
        }
        rules
    }

    #[test]
    fn an_honest_segment_is_accepted_to_its_end() {
        let rules = SegmentRules::new("run-1", 2, None, 64);
        let rules = after(
            rules,
            &[start(0), step(1), checkpoint(1), step(2), checkpoint(2)],
        );
        assert_eq!(rules.refuse(&Event::Finished { step: 2, loss: 1.0 }), None);
        let resumed = SegmentRules::new("run-1", 3, Some((2, Some(0.5))), 64);
        let resumed = after(resumed, &[start(2), step(3), checkpoint(3)]);
        assert_eq!(
            resumed.refuse(&Event::Finished { step: 3, loss: 1.0 }),
            None
        );
        // A segment that begins at the last step finishes with the loss of its checkpoint.
        let at_end = SegmentRules::new("run-1", 2, Some((2, Some(0.5))), 64);
        let at_end = after(at_end, &[start(2)]);
        assert_eq!(at_end.refuse(&Event::Finished { step: 2, loss: 0.5 }), None);
        let refused = at_end
            .refuse(&Event::Finished { step: 2, loss: 1.0 })
            .unwrap_or_default();
        assert!(refused.contains("loss"), "{refused}");
    }

    #[test]
    fn every_event_that_breaks_the_order_of_a_segment_is_refused() {
        let fresh = SegmentRules::new("run-1", 3, None, 64);
        let mut wrong_run = start(0);
        if let Event::Started { run_id, .. } = &mut wrong_run {
            *run_id = "run-2".to_owned();
        }
        for (event, reason) in [
            (step(1), "first event"),
            (wrong_run, "another run"),
            (start(1), "begins at step 0"),
        ] {
            let refused = fresh.refuse(&event).unwrap_or_default();
            assert!(refused.contains(reason), "{event:?}: {refused}");
        }
        let running = after(fresh, &[start(0), step(1)]);
        for (event, reason) in [
            (start(0), "a second time"),
            (step(1), "does not follow"),
            (step(3), "does not follow"),
            (checkpoint(2), "does not hold"),
            (Event::Finished { step: 1, loss: 0.5 }, "after 1 of 3"),
            (Event::Cancelled { step: 0 }, "after 1 steps"),
            // A failure is never an event of the worker, also not at the steps done.
            (
                Event::Failed {
                    step: 2,
                    code: "EL-API-403".to_owned(),
                    message: String::new(),
                },
                "failure message",
            ),
            (
                Event::Failed {
                    step: 1,
                    code: "EL-API-403".to_owned(),
                    message: String::new(),
                },
                "failure message",
            ),
        ] {
            let refused = running.refuse(&event).unwrap_or_default();
            assert!(refused.contains(reason), "{event:?}: {refused}");
        }
        let saved = after(running, &[checkpoint(1)]);
        let refused = saved.refuse(&checkpoint(1)).unwrap_or_default();
        assert!(refused.contains("recorded already"), "{refused}");
    }

    #[test]
    fn the_numbers_that_train_are_counted_once_right_after_the_start() {
        let counts = |step| Event::Parameters {
            step,
            trainable: 10,
            frozen: 2,
        };
        let refused = |rules: &SegmentRules, event: &Event| {
            let reason = rules.refuse(event).unwrap_or_default();
            assert!(reason.contains("numbers"), "{event:?}: {reason}");
        };
        let fresh = SegmentRules::new("run-1", 3, None, 64);
        assert!(fresh.refuse(&counts(0)).is_some());
        let begun = after(fresh, &[start(0)]);
        refused(&begun, &counts(1));
        let counted = after(begun.clone(), &[counts(0)]);
        refused(&counted, &counts(0));
        refused(&after(begun, &[step(1)]), &counts(1));
        let counted = after(counted, &[step(1), checkpoint(1)]);
        refused(&counted, &counts(1));
        // Also a segment that continues says it, at its own step.
        let resumed = SegmentRules::new("run-1", 3, Some((2, Some(0.5))), 64);
        let resumed = after(resumed, &[start(2)]);
        refused(&resumed, &counts(0));
        after(resumed, &[counts(2), step(3), checkpoint(3)]);
    }

    fn file(step: u64, kind: RunFileKind) -> Event {
        Event::File {
            step,
            kind,
            file: "files/part1/adapter.safetensors".to_owned(),
            sha256: "0".repeat(64),
            bytes: 8,
        }
    }

    #[test]
    fn an_adapter_is_saved_once_between_the_last_checkpoint_and_the_finish() {
        let adapter = |step| file(step, RunFileKind::Adapter);
        let finish = Event::Finished { step: 2, loss: 1.0 };
        let begun = SegmentRules::new("run-1", 2, None, 64).with_adapter(true);
        let begun = after(begun, &[start(0), step(1), checkpoint(1)]);
        let refused = |rules: &SegmentRules, event: &Event, words: &str| {
            let reason = rules.refuse(event).unwrap_or_default();
            assert!(reason.contains(words), "{event:?}: {reason}");
        };
        refused(&begun, &adapter(1), "the last one");
        let begun = after(begun, &[step(2)]);
        refused(&begun, &adapter(2), "the last one");
        let ready = after(begun, &[checkpoint(2)]);
        refused(&ready, &adapter(1), "the last one");
        refused(&ready, &finish, "without the file of the adapter");
        refused(
            &ready,
            &file(2, RunFileKind::MergedWeights),
            "does not ask for",
        );
        let saved = after(ready, &[adapter(2)]);
        refused(&saved, &adapter(2), "a second time");
        assert_eq!(saved.refuse(&finish), None);
        // A segment that begins at the last step saves the adapter too.
        let at_end = SegmentRules::new("run-1", 2, Some((2, Some(1.0))), 64).with_adapter(true);
        let at_end = after(at_end, &[start(2)]);
        refused(&at_end, &finish, "without the file of the adapter");
        assert_eq!(after(at_end, &[adapter(2)]).refuse(&finish), None);
        // A run that trains the whole model has no such file.
        let plain = SegmentRules::new("run-1", 1, None, 64);
        let plain = after(plain, &[start(0), step(1), checkpoint(1)]);
        refused(&plain, &adapter(1), "does not ask for");
    }

    #[test]
    fn a_run_on_pairs_saves_its_reference_before_the_first_step_and_measures_steps() {
        let reference = |step| file(step, RunFileKind::PreferenceReference);
        let measures = |step, name: &str| Event::Measures {
            step,
            values: vec![Measure {
                name: name.to_owned(),
                value: 0.5,
            }],
        };
        let refused = |rules: &SegmentRules, event: &Event| rules.refuse(event).is_some();
        let rules = || SegmentRules::new("run-1", 2, None, 64).with_pairs(true);
        let begun = after(rules(), &[start(0)]);
        assert!(refused(&begun, &step(1)));
        assert!(refused(&begun, &reference(1)));
        assert!(refused(&begun, &file(0, RunFileKind::Adapter)));
        assert!(refused(&begun, &measures(0, "chosen_share")));
        assert!(refused(&begun, &measures(0, "held_out_chosen_share")));
        let ready = after(begun, &[reference(0)]);
        assert!(refused(&ready, &reference(0)));
        // Before the first step only the pairs held out are measured, once.
        assert!(refused(&ready, &measures(0, "chosen_share")));
        assert!(refused(&ready, &measures(1, "held_out_chosen_share")));
        let judged = after(ready, &[measures(0, "held_out_chosen_share")]);
        assert!(refused(&judged, &measures(0, "held_out_chosen_share")));
        assert!(refused(&judged, &reference(0)));
        let stepped = after(judged, &[step(1)]);
        assert!(refused(&stepped, &measures(0, "held_out_chosen_share")));
        assert!(refused(&stepped, &reference(1)));
        assert!(refused(&stepped, &measures(1, "luck")));
        assert!(refused(&stepped, &measures(2, "chosen_share")));
        let measured = after(stepped, &[measures(1, "chosen_share")]);
        assert!(refused(&measured, &measures(1, "chosen_share")));
        after(measured, &[checkpoint(1), step(2)]);
        // A segment that begins at a checkpoint has the reference of the run already.
        let resumed = SegmentRules::new("run-1", 2, Some((1, Some(1.0))), 64).with_pairs(true);
        let resumed = after(resumed, &[start(1)]);
        assert!(refused(&resumed, &reference(1)));
        assert!(refused(&resumed, &measures(1, "held_out_chosen_share")));
        after(resumed, &[step(2), measures(2, "mean_margin")]);
        // A run that does not train on pairs has neither.
        let plain = after(SegmentRules::new("run-1", 2, None, 64), &[start(0)]);
        assert!(refused(&plain, &reference(0)));
        assert!(refused(
            &after(plain, &[step(1)]),
            &measures(1, "chosen_share")
        ));
    }

    #[test]
    fn a_run_finishes_only_at_its_last_step_and_with_its_checkpoint() {
        let rules = SegmentRules::new("run-1", 2, None, 64);
        let rules = after(rules, &[start(0), step(1), checkpoint(1), step(2)]);
        let refused = rules
            .refuse(&Event::Finished { step: 2, loss: 0.5 })
            .unwrap_or_default();
        assert!(refused.contains("without a checkpoint"), "{refused}");
        let refused = rules.refuse(&step(3)).unwrap_or_default();
        assert!(refused.contains("beyond the 2 steps"), "{refused}");
    }

    #[test]
    fn a_checkpoint_holds_steps_and_a_finish_states_the_loss_of_the_last_one() {
        let begun = after(SegmentRules::new("run-1", 2, None, 64), &[start(0)]);
        let refused = begun.refuse(&checkpoint(0)).unwrap_or_default();
        assert!(refused.contains("no step"), "{refused}");
        let done = after(begun, &[step(1), checkpoint(1), step(2), checkpoint(2)]);
        let refused = done
            .refuse(&Event::Finished {
                step: 2,
                loss: 0.00001,
            })
            .unwrap_or_default();
        assert!(refused.contains("loss"), "{refused}");
        assert_eq!(done.refuse(&Event::Finished { step: 2, loss: 1.0 }), None);
    }
}
