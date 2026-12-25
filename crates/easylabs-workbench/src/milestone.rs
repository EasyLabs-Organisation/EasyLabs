//! What a person did in the window since it opened, for the tasks of the lessons.

/// Something a person got done in the window. The part of the window that did it says so
/// with [`AppState::reach`](crate::AppState::reach), once it is really done: a run finished,
/// a folder written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Milestone {
    /// A run that started from another run finished.
    StartedFromARun,
    /// A run with an adapter finished.
    TrainedWithAdapter,
    /// A run on preference pairs finished.
    TrainedWithPreferences,
    /// The model of a run was exported.
    ExportedARun,
    /// Every run of a group of seeds finished.
    RanASeedGroup,
    /// A run was evaluated.
    EvaluatedARun,
    /// A folder of media was taken in.
    ImportedMedia,
}

impl Milestone {
    /// Every milestone.
    pub const ALL: [Self; 7] = [
        Self::StartedFromARun,
        Self::TrainedWithAdapter,
        Self::TrainedWithPreferences,
        Self::ExportedARun,
        Self::RanASeedGroup,
        Self::EvaluatedARun,
        Self::ImportedMedia,
    ];

    /// The name a lesson knows it by.
    pub const fn name(self) -> &'static str {
        match self {
            Self::StartedFromARun => "started_from_a_run",
            Self::TrainedWithAdapter => "trained_with_adapter",
            Self::TrainedWithPreferences => "trained_with_preferences",
            Self::ExportedARun => "exported_a_run",
            Self::RanASeedGroup => "ran_a_seed_group",
            Self::EvaluatedARun => "evaluated_a_run",
            Self::ImportedMedia => "imported_media",
        }
    }
}
