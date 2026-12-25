//! The parts of the area Data and the places it gives them; see [`AreaPart`].

use super::DataArea;
use super::hold_out::HoldOutPart;
use super::leftovers::LeftoversPart;
use super::media::MediaPart;
use super::preferences::PreferencesPart;
use super::remove::RemovePart;
use crate::AreaContext;
use crate::areas::part::AreaPart;
use easylabs_workbench::{CoreFailure, DatasetInfo, Progress, TaskHandle, TaskPoll};
use egui::Ui;

/// How a background task stands.
pub(super) enum End<T> {
    Running(Option<Progress>),
    Done(T),
    Failed(CoreFailure),
    Cancelled,
}

/// Looks at `task` and takes its answer if it is there.
pub(super) fn look<T>(task: &TaskHandle<T>) -> End<T> {
    match task.poll() {
        TaskPoll::Running(progress) => End::Running(progress),
        TaskPoll::Done(Ok(found)) => End::Done(found),
        TaskPoll::Done(Err(failure)) if failure.is_cancelled() => End::Cancelled,
        TaskPoll::Done(Err(failure)) => End::Failed(failure),
        TaskPoll::Cancelled | TaskPoll::Collected => End::Cancelled,
    }
}

/// What the area Data asks of a part besides what every area asks ([`AreaPart`]).
pub(super) trait DataPart: AreaPart<DataArea> {
    /// Draws the part below the datasets in the list pane, also while there are none.
    fn list_ui(&mut self, _ui: &mut Ui, _area: &mut DataArea, _ctx: &mut AreaContext<'_>) {}

    /// Draws the detail pane if something of this part is chosen, instead of the dataset of
    /// text; `false` if nothing is.
    fn detail_ui(
        &mut self,
        _ui: &mut Ui,
        _area: &mut DataArea,
        _ctx: &mut AreaContext<'_>,
    ) -> bool {
        false
    }

    /// Draws what belongs right below the parts of `dataset`, the dataset chosen.
    fn below_parts_ui(
        &mut self,
        _ui: &mut Ui,
        _dataset: &DatasetInfo,
        _area: &mut DataArea,
        _ctx: &mut AreaContext<'_>,
    ) {
    }

    /// Draws the part between the preview and the words of `dataset`, the dataset chosen.
    fn dataset_ui(
        &mut self,
        _ui: &mut Ui,
        _dataset: &DatasetInfo,
        _area: &mut DataArea,
        _ctx: &mut AreaContext<'_>,
    ) {
    }

    /// Draws what stands at the end of the details of `dataset`, the dataset chosen.
    fn end_ui(
        &mut self,
        _ui: &mut Ui,
        _dataset: &DatasetInfo,
        _area: &mut DataArea,
        _ctx: &mut AreaContext<'_>,
    ) {
    }

    /// Whether the detail pane shows something of this part instead of a dataset of text.
    fn has_details(&self) -> bool {
        false
    }

    /// The person chose a dataset of the list: what was chosen of this part no longer is.
    fn dataset_chosen(&mut self) {}
}

/// The parts of the area.
#[derive(Default)]
pub(super) struct DataParts {
    pub(super) remove: RemovePart,
    pub(super) leftovers: LeftoversPart,
    pub(super) hold_out: HoldOutPart,
    pub(super) preferences: PreferencesPart,
    pub(super) media: MediaPart,
}

impl DataParts {
    /// Every part, in the order they are asked and drawn.
    pub(super) fn all_mut(&mut self) -> [&mut dyn DataPart; 5] {
        [
            &mut self.remove,
            &mut self.leftovers,
            &mut self.hold_out,
            &mut self.preferences,
            &mut self.media,
        ]
    }

    /// Every part, to read.
    pub(super) fn all(&self) -> [&dyn DataPart; 5] {
        [
            &self.remove,
            &self.leftovers,
            &self.hold_out,
            &self.preferences,
            &self.media,
        ]
    }
}

impl DataArea {
    /// Lets `work` use the parts together with the area. The parts are out of the area
    /// meanwhile.
    pub(super) fn with_parts<R>(
        &mut self,
        work: impl FnOnce(&mut DataParts, &mut DataArea) -> R,
    ) -> R {
        let mut parts = std::mem::take(&mut self.parts);
        let answer = work(&mut parts, self);
        self.parts = parts;
        answer
    }
}
