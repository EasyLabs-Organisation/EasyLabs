//! Datasets of EasyLabs: the logic behind the data area.
//!
//! A dataset of a project is a manifest `data/<name>.json` ([`DatasetManifest`]) and its
//! files, one per split. This crate
//!
//! - takes a text or JSON Lines file from anywhere into the project ([`import_dataset`]),
//! - checks a dataset against its manifest ([`check_dataset`]),
//! - describes what is in it ([`describe`], [`describe_preferences`]),
//! - splits it into a part to train on and a part to validate on ([`split_dataset`]), also
//!   while a file is taken in ([`import_in_parts`]),
//! - lists the datasets of a project and shows the first entries ([`list_datasets`],
//!   [`preview`]),
//! - removes one again ([`remove_dataset`]),
//! - and hands out its entries for training, shuffled and resumable ([`TrainingReader`]).
//!
//! It also takes a folder of pictures, sounds or videos into the project as a media dataset
//! ([`import_media`]), checks and describes it ([`check_media`], [`describe_media`]) and
//! removes it ([`remove_media`]). Such a dataset is recorded and checked, not yet trained on:
//! nothing decodes pictures, sounds or videos yet, and its manifest says so.
//!
//! Every file is read as a stream, line by line, so no file has to fit in memory. No bound
//! is built in: every step takes [`DataLimits`] from the caller. Neither manifests nor
//! files are trusted: paths stay inside the project folder under the rules of
//! [`DatasetManifest::check`], and every problem names its file and, for an entry, its
//! line. Nothing is ever replaced, and a step that fails or is cancelled through its
//! progress callback leaves nothing behind. Nothing is ever removed that EasyLabs cannot
//! prove it created: an import or a split first writes a journal of what it is about to
//! create, and only what that journal names, unchanged, is removed later (see
//! [`remove_unfinished`]). The one exception has a name of its own: a dataset whose manifest is
//! damaged goes when a person asks for that ([`remove_dataset_or_damaged`]).
//!
//! There is no tokenizer here: [`Encoder`] is the narrow interface through which a caller
//! turns the text of an [`Entry`] into ids.
//!
//! [`DatasetManifest`]: easylabs_ir::DatasetManifest
//! [`DatasetManifest::check`]: easylabs_ir::DatasetManifest::check

mod check;
mod content;
mod dataset;
mod describe;
mod description;
mod entry;
mod error;
mod hold_out;
mod import;
mod journal;
mod keys;
mod limits;
mod lines;
mod listing;
mod media;
mod preference;
mod progress;
mod publish;
mod reader;
mod remove;
mod scan;
mod scripts;
mod shuffle;
mod split;
mod summary;
mod unfinished;
mod units;

pub use check::{CheckReport, SplitCheck, check_dataset, check_each_split};
pub use content::{Content, FieldKind, FieldRule, FieldRules, OtherFields, PREFERENCE_FIELDS};
pub use dataset::{
    DATA_FOLDER, DatasetRef, file_extension, load_manifest, manifest_file, split_file,
};
pub use describe::describe;
pub use description::{
    CharacterClasses, CharacterCount, DescribeOptions, Description, FieldSummary, NotableEntry,
    NotableReason, ScriptCount,
};
pub use easylabs_ir::LeftOver;
pub use entry::{EncodeFailure, Encoder, Entry, EntryContent, TextSource};
pub use error::{DataError, EntryProblem};
pub use hold_out::{
    FEW_HELD_OUT_PAIRS, HeldOut, HeldOutReport, HeldParts, HoldOut, hold_out_part, import_in_parts,
};
pub use import::{ImportReport, ImportRequest, import_dataset};
pub use limits::{DataLimits, MediaLimits};
pub use listing::{DatasetList, DatasetListing, Preview, list_datasets, preview};
pub use media::{
    AnyManifest, DetailsCount, ExtensionMismatch, HEAD_BYTES, MEDIA_SCHEMA_VERSION, ManifestKind,
    MediaCheckReport, MediaDescription, MediaFile, MediaFolderCount, MediaFormat,
    MediaImportReport, MediaImportRequest, MediaKind, MediaLabels, MediaManifest, MediaSkip,
    MediaTraining, PhotoDetails, SkippedFile, check_media, count_media_folder, describe_media,
    import_media, load_media_manifest, remove_media,
};
pub use preference::{PreferenceDescription, PreferencePair, describe_preferences};
pub use progress::{PROGRESS_INTERVAL_BYTES, Progress, ProgressFn, Stage};
pub use reader::{ReaderState, TrainingReader};
pub use remove::{remove_dataset, remove_dataset_or_damaged};
pub use scripts::Script;
pub use split::{
    PartReport, SplitOptions, SplitReport, SplitRequest, SplitUnit, TRAIN_SPLIT, VALIDATION_SPLIT,
    split_dataset,
};
pub use summary::{Hint, HintKey, LengthBucket, LengthSummary, LineEndings};
pub use unfinished::{UnfinishedStep, remove_left_over, remove_unfinished, unfinished_step};
