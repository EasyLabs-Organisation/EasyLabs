//! The course of a run as its events tell it, checked event by event: the same check for
//! the local copy (when it is opened) and for each line the machine sends.
//!
//! A byte position that fits says only that no byte is lost. The course says that the
//! events belong to the run that was asked for and follow each other as a run can write
//! them: every start names the run, a start in the middle resumes from a checkpoint
//! written before (or starts again from step 0), steps only go forward, and after a final
//! event only a new start may follow. A run that failed or was stopped before it began has
//! that end as its only event.

use crate::{RemoteError, limits::REMEMBERED_CHECKPOINTS};
use easylabs_ir::Event;
use std::collections::VecDeque;

/// A checkpoint the events named.
#[derive(Debug, Clone)]
struct Written {
    step: u64,
}

/// The run so far.
#[derive(Debug, Clone)]
pub(crate) struct Course {
    run_id: String,
    last: Option<Event>,
    /// The latest checkpoints, at most [`REMEMBERED_CHECKPOINTS`]: a machine that sends
    /// checkpoint events without end cannot fill the memory; a resume from an older one
    /// counts as a contradiction.
    checkpoints: VecDeque<Written>,
}

impl Course {
    /// A run named `run_id` of which no event is known yet.
    pub(crate) fn new(run_id: &str) -> Self {
        Self {
            run_id: run_id.to_owned(),
            last: None,
            checkpoints: VecDeque::new(),
        }
    }

    /// The last event accepted.
    pub(crate) fn last(&self) -> Option<&Event> {
        self.last.as_ref()
    }

    /// The checkpoint a start resumes from: `None` for a start from step 0 and for every
    /// other event.
    fn resumed_from(&self, event: &Event) -> Option<&Written> {
        match event {
            Event::Started { step, .. } if *step > 0 => self
                .checkpoints
                .iter()
                .rev()
                .find(|written| written.step == *step),
            _ => None,
        }
    }

    /// Whether `event` may come next; the error says why not and names the last secured
    /// state.
    pub(crate) fn check(&self, event: &Event) -> Result<(), RemoteError> {
        let step = self.last.as_ref().map(Event::step);
        let after_final = self.last.as_ref().is_some_and(Event::is_final);
        let refused = match event {
            Event::Started { run_id, .. } if *run_id != self.run_id => {
                Some("a start of another run came than the one that was asked for")
            }
            // A log may begin with a run resumed from a checkpoint of an earlier log.
            Event::Started { .. } if self.last.is_none() => None,
            Event::Started { step: 0, .. } => None,
            Event::Started { .. } if self.resumed_from(event).is_none() => {
                Some("the run starts again at a step of which no checkpoint was written before")
            }
            Event::Started { .. } => None,
            Event::Failed { .. } | Event::Cancelled { .. } if self.last.is_none() => None,
            _ if self.last.is_none() => Some("the events do not begin with a start"),
            _ if after_final => Some("after the end of the run only a new start may come"),
            Event::Step { step: next, .. } if step.is_some_and(|step| *next <= step) => {
                Some("a step came that is not after the step before, without a new start")
            }
            other if step.is_some_and(|step| other.step() < step) => {
                Some("an event of an earlier step came, without a new start")
            }
            _ => None,
        };
        match refused {
            Some(reason) => Err(self.contradiction(reason)),
            None => Ok(()),
        }
    }

    /// Takes `event` as the next one; [`Course::check`] was asked before.
    pub(crate) fn accept(&mut self, event: Event) {
        if let Event::Checkpoint { step, .. } = &event {
            if self.checkpoints.len() >= REMEMBERED_CHECKPOINTS {
                self.checkpoints.pop_front();
            }
            self.checkpoints.push_back(Written { step: *step });
        }
        self.last = Some(event);
    }

    /// The error for events that do not fit the run, with the last secured state.
    pub(crate) fn contradiction(&self, reason: &'static str) -> RemoteError {
        RemoteError::EventsContradict {
            reason,
            last_step: self.last.as_ref().map(Event::step),
            last_checkpoint_step: self.checkpoints.back().map(|written| written.step),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Course;
    use easylabs_ir::Event;

    fn started(run_id: &str, step: u64) -> Event {
        Event::Started {
            schema_version: easylabs_ir::SCHEMA_VERSION,
            run_id: run_id.to_owned(),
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
            file: format!("checkpoints/step-{step}.bin"),
            sha256: "0".repeat(64),
        }
    }

    fn walk(events: &[Event]) -> Result<Course, (usize, crate::RemoteError)> {
        let mut course = Course::new("run-1");
        for (index, event) in events.iter().enumerate() {
            course.check(event).map_err(|error| (index, error))?;
            course.accept(event.clone());
        }
        Ok(course)
    }

    #[test]
    fn a_run_resumed_from_a_checkpoint_fits() {
        walk(&[started("run-1", 4), step(5)]).expect("a log of a resumed run");
        let course = walk(&[
            started("run-1", 0),
            step(1),
            step(2),
            checkpoint(2),
            step(3),
            started("run-1", 2),
            step(3),
            Event::Finished { step: 3, loss: 1.0 },
            started("run-1", 0),
            step(1),
        ])
        .expect("fits");
        assert_eq!(course.last().map(Event::step), Some(1));
    }

    #[test]
    fn a_run_that_never_began_has_its_end_as_its_only_event() {
        let failed = Event::Failed {
            step: 0,
            code: "EL-WORKER-004".to_owned(),
            message: "the data cannot be used".to_owned(),
        };
        for end in [failed, Event::Cancelled { step: 4 }] {
            walk(std::slice::from_ref(&end)).expect("an end before the start");
            let (index, _) = walk(&[end, step(5)]).expect_err("nothing comes after it");
            assert_eq!(index, 1);
        }
        assert!(walk(&[Event::Finished { step: 1, loss: 1.0 }]).is_err());
    }

    #[test]
    fn what_does_not_fit_names_the_last_secured_state() {
        for (events, at) in [
            (vec![step(1)], 0),
            (vec![started("run-2", 0)], 0),
            (vec![started("run-1", 0), step(1), started("run-2", 0)], 2),
            (vec![started("run-1", 0), step(1), step(2), step(1)], 3),
            (vec![started("run-1", 0), step(2), checkpoint(1)], 2),
            (vec![started("run-1", 0), step(1), started("run-1", 2)], 2),
            (
                vec![
                    started("run-1", 0),
                    step(1),
                    checkpoint(1),
                    step(2),
                    Event::Cancelled { step: 2 },
                    step(3),
                ],
                5,
            ),
        ] {
            let (index, error) = walk(&events).expect_err("does not fit");
            assert_eq!(index, at, "{events:?}");
            assert_eq!(error.code(), "EL-REMOTE-058");
            if let crate::RemoteError::EventsContradict { last_step, .. } = &error {
                assert_eq!(*last_step, at.checked_sub(1).map(|i| events[i].step()));
            }
        }
    }

    #[test]
    fn endless_checkpoint_events_keep_only_the_latest_in_memory() {
        let mut events = vec![started("run-1", 0)];
        events.extend((1..=5_000).map(checkpoint));
        let course = walk(&events).expect("fits");
        assert_eq!(course.checkpoints.len(), super::REMEMBERED_CHECKPOINTS);
        assert_eq!(
            course.checkpoints.back().map(|written| written.step),
            Some(5_000)
        );
        assert!(course.check(&started("run-1", 5_000)).is_ok());
        assert!(
            course.check(&started("run-1", 1)).is_err(),
            "too old to be remembered"
        );
    }
}
