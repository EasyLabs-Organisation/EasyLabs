//! Choices of EasyLabs that are a matter of taste and not of correctness, in one place.
//!
//! Every value here can be changed without touching another file: the core, the worker, the
//! command line and the window read them from here. They are not budgets of the machine
//! (those are [`Limits`](crate::Limits)) and stand in no file.

use crate::SafetyProfile;

/// What a profile allows beyond the budgets in [`Limits`](crate::Limits). Every bound
/// includes its value. The core enforces them; the window shows them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeginnerBounds {
    /// The largest rank of an adapter.
    pub max_adapter_rank: u32,
    /// The smallest `beta` of training on preference pairs.
    pub beta_min: f64,
    /// The largest `beta` of training on preference pairs.
    pub beta_max: f64,
    /// The largest number of runs of one group that differ in their seed only.
    pub max_seeds: usize,
    /// Whether training on preference pairs has to train an adapter, so that the model it
    /// starts from stays as it is.
    pub preference_needs_adapter: bool,
    /// Whether a run may start from a model of the library, which is larger than the
    /// budgets of the learning profile.
    pub library_models_allowed: bool,
}

/// The bounds of the learning profile.
const LEARNING: BeginnerBounds = BeginnerBounds {
    max_adapter_rank: 16,
    beta_min: 0.05,
    beta_max: 2.0,
    max_seeds: 5,
    preference_needs_adapter: true,
    library_models_allowed: false,
};

/// The bounds of the other profiles: none beyond what the formats and the engine allow
/// themselves, and the largest group of runs the core keeps together.
const UNBOUNDED: BeginnerBounds = BeginnerBounds {
    max_adapter_rank: u32::MAX,
    beta_min: 0.0,
    beta_max: f64::MAX,
    max_seeds: 32,
    preference_needs_adapter: false,
    library_models_allowed: true,
};

impl SafetyProfile {
    /// The bounds that keep a beginner on safe ground in this profile. A freer profile
    /// never allows less than a stricter one.
    pub fn beginner_bounds(&self) -> BeginnerBounds {
        match self {
            Self::Learning => LEARNING,
            Self::Standard | Self::Free => UNBOUNDED,
        }
    }
}

/// The most entries of a folder one import of pictures, sounds and videos looks at in the
/// learning profile: more than the files of a folder of a project may be, because a
/// beginner's folder of photos holds more than a few dozen.
const LEARNING_MEDIA_ENTRIES: usize = 2_000;

/// The same in the standard profile.
const STANDARD_MEDIA_ENTRIES: usize = 4_096;

impl SafetyProfile {
    /// The most entries of a folder one import of pictures, sounds and videos looks at in this
    /// profile, and so the most files it takes in: files, subfolders and what is skipped
    /// count together. A freer profile never allows less than a stricter one. How many bytes
    /// an import may take stays a matter of [`Limits`](crate::Limits).
    pub fn max_media_entries(&self) -> usize {
        match self {
            Self::Learning => LEARNING_MEDIA_ENTRIES,
            Self::Standard => STANDARD_MEDIA_ENTRIES,
            Self::Free => usize::MAX,
        }
    }
}

/// How the files of an installed model get into a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPlacement {
    /// As a second name of the same file where the file system allows it, which takes no
    /// further space, otherwise as a copy.
    LinkOrCopy,
    /// Always as a copy.
    Copy,
}

/// How a model of the library gets into a project.
pub const MODEL_PLACEMENT: ModelPlacement = ModelPlacement::LinkOrCopy;

/// What an export of a run with an adapter holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdapterExport {
    /// The weights of the model with the adapter added in, which other programs can read.
    pub merged_weights: bool,
    /// The adapter as a file of its own.
    pub adapter: bool,
}

/// What an export of a run with an adapter holds.
pub const ADAPTER_EXPORT: AdapterExport = AdapterExport {
    merged_weights: true,
    adapter: true,
};

/// How the texts of preference pairs become token ids for a model of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreferenceText {
    /// Whether the prompt is put into the chat template of the model.
    pub chat_template: bool,
    /// Whether the start token of the tokenizer stands in front, if the tokenizer has one.
    pub start_token: bool,
}

/// How the texts of preference pairs become token ids for a model of the library.
pub const PREFERENCE_TEXT: PreferenceText = PreferenceText {
    chat_template: false,
    start_token: true,
};

/// Whether an export from the window records the time it was made, unless the user chooses
/// otherwise. Without it, the same checkpoint gives the same bytes every time.
pub const EXPORT_RECORDS_TIME: bool = false;
