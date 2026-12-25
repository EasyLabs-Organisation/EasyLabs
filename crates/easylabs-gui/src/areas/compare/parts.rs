//! The parts of the area Compare and the places it gives them; see [`AreaPart`].

use super::CompareArea;
use super::evaluate::EvaluatePart;
use super::lacking::LackingPart;
use super::seed_groups::SeedGroupsPart;
use crate::AreaContext;
use crate::areas::part::AreaPart;
use egui::Ui;

/// What the area Compare asks of a part besides what every area asks ([`AreaPart`]).
pub(super) trait ComparePart: AreaPart<CompareArea> {
    /// Draws the pane with the differences if this part has something to show there, instead
    /// of the comparison of the chosen runs; `false` if it has not. A part that draws here
    /// offers a way back to the comparison.
    fn report_ui(
        &mut self,
        _ui: &mut Ui,
        _area: &mut CompareArea,
        _ctx: &mut AreaContext<'_>,
    ) -> bool {
        false
    }
}

/// The parts of the area.
#[derive(Default)]
pub(super) struct CompareParts {
    pub(super) seed_groups: SeedGroupsPart,
    pub(super) evaluate: EvaluatePart,
    pub(super) lacking: LackingPart,
}

impl CompareParts {
    /// Every part, in the order they are asked and drawn.
    pub(super) fn all_mut(&mut self) -> [&mut dyn ComparePart; 3] {
        [&mut self.seed_groups, &mut self.evaluate, &mut self.lacking]
    }

    /// Every part, to read.
    pub(super) fn all(&self) -> [&dyn ComparePart; 3] {
        [&self.seed_groups, &self.evaluate, &self.lacking]
    }
}

impl CompareArea {
    /// Lets `work` use the parts together with the area. The parts are out of the area
    /// meanwhile.
    pub(super) fn with_parts<R>(
        &mut self,
        work: impl FnOnce(&mut CompareParts, &mut CompareArea) -> R,
    ) -> R {
        let mut parts = std::mem::take(&mut self.parts);
        let answer = work(&mut parts, self);
        self.parts = parts;
        answer
    }
}
