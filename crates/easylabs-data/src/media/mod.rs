//! Media datasets: folders of pictures, sounds and videos, taken into the project and
//! checked, not yet trained on.
//!
//! A media dataset is recorded and checked: every file is copied into the project with its
//! size and SHA-256 checksum in a manifest, its kind and format told from its content,
//! and every later step notices a file that changed, went missing or was added. Training
//! on media is not possible yet, because EasyLabs decodes no picture, sound or video; the
//! manifest says so ([`MediaTraining::NotPossibleYet`]).
//!
//! The steps follow those of text datasets and share their rules: the same names in `data`,
//! the same journal for an import that was stopped, nothing replaced, nothing removed that
//! EasyLabs cannot prove it made, every bound set by the caller ([`MediaLimits`]).
//!
//! [`MediaLimits`]: crate::MediaLimits

mod count;
mod import;
mod manifest;
mod names;
mod remove;
mod skip;
mod sniff;
mod verify;

pub use count::{MediaFolderCount, count_media_folder};
pub use import::{
    DetailsCount, ExtensionMismatch, MediaImportReport, MediaImportRequest, MediaLabels,
    SkippedFile, import_media,
};
pub use manifest::{
    AnyManifest, MEDIA_SCHEMA_VERSION, ManifestKind, MediaFile, MediaManifest, MediaTraining,
    load_media_manifest,
};
pub use remove::remove_media;
pub use skip::MediaSkip;
pub use sniff::{HEAD_BYTES, MediaFormat, MediaKind, PhotoDetails};
pub use verify::{MediaCheckReport, MediaDescription, check_media, describe_media};

pub(crate) use manifest::{dataset_files, declares_media, is_stored_name, judge_any};
