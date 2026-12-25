//! The parts of the area Train and the places it gives them; see [`AreaPart`].

use super::dataset::DatasetPart;
use super::export::ExportPart;
use super::first_answer::FirstAnswerPart;
use super::kind_dpo::DpoPart;
use super::kind_lora::LoraPart;
use super::place::PlacePart;
use super::seeds::SeedsPart;
use super::start::StartPart;
use super::state::{JobOutcome, TrainState};
use crate::AreaContext;
use crate::areas::part::AreaPart;
use easylabs_ir::{Event, Recipe};
use easylabs_workbench::RunId;
use egui::Ui;
use std::collections::VecDeque;

/// What the area Train asks of a part besides what every area asks ([`AreaPart`]).
pub(super) trait TrainPart: AreaPart<TrainState> {
    /// Draws the part in the pane of the recipe, at the place of the part there.
    fn recipe_ui(&mut self, _ui: &mut Ui, _state: &mut TrainState, _ctx: &mut AreaContext<'_>) {}

    /// Draws the part between the name of the run and its progress or its result, above the
    /// buttons and the loss curve in the pane of the run: only what says how the run stands,
    /// because the curve is what a person comes here for. [`TrainState::run_on_screen`] says
    /// which run it is. Here the state is only read; what a person asks for here, the part
    /// keeps and does in [`AreaPart::update`].
    fn run_ui(&mut self, _ui: &mut Ui, _state: &TrainState, _ctx: &AreaContext<'_>) {}

    /// Draws the part below the loss curve and what the run computes with: what is special about
    /// this run, and ways on from it. The state is only read, as in [`TrainPart::run_ui`].
    fn curve_ui(&mut self, _ui: &mut Ui, _state: &TrainState, _ctx: &AreaContext<'_>) {}

    /// Draws the part between the buttons and the list in the pane of the runs.
    fn runs_ui(&mut self, _ui: &mut Ui, _state: &mut TrainState, _ctx: &mut AreaContext<'_>) {}

    /// Why no new run may be asked for now, as the key of the reason; none if the part has
    /// nothing against it.
    fn start_blocked(&self, _state: &TrainState, _ctx: &AreaContext<'_>) -> Option<&'static str> {
        None
    }

    /// The user starts `recipe`, which may start now. `true` if the part does it in its own
    /// way instead of as one run. The part then also asks for the free profile.
    fn takes_start(
        &mut self,
        _recipe: &Recipe,
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) -> bool {
        false
    }

    /// An event of `run`, in order: every one of the running run as it arrives; of a run on
    /// screen, once its log is read, those of [`KeptEvents`]: no steps, nothing measured at
    /// them, and of a very long log only the newest. The first event of a run on screen
    /// starts it anew.
    fn event(&mut self, _run: &RunId, _event: &Event) {}

    /// The job of `run` ended with `outcome`; the area shows the end already.
    /// While `state.closing` is not [`Closing::Open`](super::state::Closing::Open), the window
    /// waits to close: a part starts nothing then.
    fn job_ended(
        &mut self,
        _run: &RunId,
        _outcome: &JobOutcome,
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
    }
}

/// The most events of one run read from its log that are kept for the parts, besides the
/// first.
const MAX_KEPT_EVENTS: usize = 4096;

/// The events of a run read from its log that the parts get. The log streams by and may
/// hold millions of events, so the steps and what was measured at them are left out (the area
/// shows them itself) and of the others only the first and the newest are kept.
#[derive(Debug, Default)]
pub(super) struct KeptEvents {
    first: Option<Event>,
    newest: VecDeque<Event>,
}

impl KeptEvents {
    /// Takes the next event of the log in.
    pub(super) fn take(&mut self, event: &Event) {
        if matches!(event, Event::Step { .. } | Event::Measures { .. }) {
            return;
        }
        if self.first.is_none() {
            self.first = Some(event.clone());
            return;
        }
        if self.newest.len() == MAX_KEPT_EVENTS {
            self.newest.pop_front();
        }
        self.newest.push_back(event.clone());
    }

    /// The events kept, in the order of the log.
    pub(super) fn iter(&self) -> impl Iterator<Item = &Event> {
        self.first.iter().chain(&self.newest)
    }
}

/// The parts of the area.
#[derive(Default)]
pub(super) struct TrainParts {
    pub(super) start: StartPart,
    pub(super) data: DatasetPart,
    pub(super) lora: LoraPart,
    pub(super) dpo: DpoPart,
    pub(super) seeds: SeedsPart,
    pub(super) export: ExportPart,
    pub(super) place: PlacePart,
    pub(super) first_answer: FirstAnswerPart,
}

impl TrainParts {
    /// Every part, in the order they are asked and drawn.
    pub(super) fn all_mut(&mut self) -> [&mut dyn TrainPart; 8] {
        [
            &mut self.start,
            &mut self.data,
            &mut self.lora,
            &mut self.dpo,
            &mut self.seeds,
            &mut self.export,
            &mut self.place,
            &mut self.first_answer,
        ]
    }

    /// Draws every part under the name of the run on screen.
    pub(super) fn run_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        for part in self.all_mut() {
            part.run_ui(ui, state, ctx);
        }
    }

    /// Draws every part below the curve of the run on screen.
    pub(super) fn curve_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        for part in self.all_mut() {
            part.curve_ui(ui, state, ctx);
        }
    }

    /// Every part, to read.
    pub(super) fn all(&self) -> [&dyn TrainPart; 8] {
        [
            &self.start,
            &self.data,
            &self.lora,
            &self.dpo,
            &self.seeds,
            &self.export,
            &self.place,
            &self.first_answer,
        ]
    }
}

impl TrainState {
    /// Lets `work` use the parts together with the state. The parts are out of the state
    /// meanwhile.
    pub(super) fn with_parts<R>(
        &mut self,
        work: impl FnOnce(&mut TrainParts, &mut TrainState) -> R,
    ) -> R {
        let mut parts = std::mem::take(&mut self.parts);
        let answer = work(&mut parts, self);
        self.parts = parts;
        answer
    }

    /// The run the pane of the run shows: the running one, or the one chosen.
    pub(super) fn run_on_screen(&self) -> Option<&RunId> {
        match (&self.job, &self.shown) {
            (Some(job), _) => Some(&job.run),
            (None, Some(shown)) => Some(&shown.run),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Event {
        Event::Started {
            schema_version: 1,
            run_id: "run".to_owned(),
            step: 0,
            device: "cpu".to_owned(),
            inputs_sha256: None,
        }
    }

    fn measures(step: u64) -> Event {
        Event::Measures {
            step,
            values: Vec::new(),
        }
    }

    fn checkpoint(step: u64) -> Event {
        Event::Checkpoint {
            step,
            file: String::new(),
            sha256: String::new(),
        }
    }

    #[test]
    fn a_long_log_leaves_the_parts_its_start_and_its_newest_events() {
        let most = u64::try_from(MAX_KEPT_EVENTS).unwrap();
        let mut kept = KeptEvents::default();
        kept.take(&start());
        for step in 1..=most + 10 {
            kept.take(&Event::Step {
                step,
                loss: 1.0,
                learning_rate: 0.1,
            });
            kept.take(&checkpoint(step));
        }

        let events: Vec<&Event> = kept.iter().collect();
        assert_eq!(events.len(), MAX_KEPT_EVENTS + 1);
        assert_eq!(events[0], &start(), "a part begins anew with the start");
        assert_eq!(events[1], &checkpoint(11), "the oldest ones went");
        assert_eq!(events.last(), Some(&&checkpoint(most + 10)));
    }

    /// A run on pairs measures something at every step: that must not push out the few
    /// events the parts need.
    #[test]
    fn what_was_measured_at_the_steps_pushes_nothing_out() {
        let most = u64::try_from(MAX_KEPT_EVENTS).unwrap();
        let mut kept = KeptEvents::default();
        kept.take(&start());
        kept.take(&checkpoint(1));
        for step in 2..=most + 10 {
            kept.take(&measures(step));
        }
        let events: Vec<&Event> = kept.iter().collect();
        assert_eq!(events, [&start(), &checkpoint(1)]);
    }
}
