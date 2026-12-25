//! Datasets of pictures, sounds and videos. They can be taken in, checked and described;
//! training with them is not possible yet, so they are not among the datasets of
//! [`Core::datasets`](crate::Core::datasets), which a recipe can use.

pub use easylabs_data::{
    DetailsCount, ExtensionMismatch, MediaDescription, MediaFormat, MediaKind, MediaLabels,
    MediaSkip, SkippedFile,
};

use crate::{CoreFailure, Msg};

/// The media datasets of a project.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaDatasets {
    /// The datasets, sorted by name.
    pub datasets: Vec<MediaDatasetInfo>,
    /// The names of imports of media that were stopped before they were done; none that still
    /// runs and none of text. They are never usable;
    /// [`Core::remove_media_leftovers`](crate::Core::remove_media_leftovers) removes what
    /// is left of one.
    pub unfinished: Vec<String>,
}

/// A media dataset.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaDatasetInfo {
    /// Its name.
    pub name: String,
    /// The number of its files.
    pub files: u64,
    /// Their size together, in bytes.
    pub bytes: u64,
    /// The number of files of each kind that occurs.
    pub kinds: Vec<(MediaKind, u64)>,
    /// Why its manifest cannot be used, if it cannot; then the numbers are 0, unless the
    /// dataset is only too large ([`Self::beyond`]).
    pub problem: Option<CoreFailure>,
    /// How much the profile of the project allows, if the dataset holds more and that is its
    /// only problem: its files and bytes are known then, and it can be checked, described and
    /// removed.
    pub beyond: Option<MediaBounds>,
}

/// How much a media dataset may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaBounds {
    /// The most files.
    pub files: u64,
    /// The most bytes of all files together.
    pub bytes: u64,
}

/// How much a folder holds, counted before it is taken in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaFolder {
    /// The files in the folder and its subfolders, whatever they hold.
    pub files: u64,
    /// Everything an import looks at: files, subfolders and links.
    pub entries: u64,
    /// Whether there is more than was counted.
    pub more: bool,
    /// The most entries the profile of the project lets an import look at; none if it sets no
    /// bound.
    pub most: Option<u64>,
}

impl MediaFolder {
    /// Whether the profile lets the folder be taken in.
    pub fn fits(&self) -> bool {
        self.most
            .is_none_or(|most| !self.more && self.entries <= most)
    }
}

/// How a folder is taken in as a media dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaChoice {
    /// The name of the new dataset.
    pub name: String,
    /// Where the labels of the files come from.
    pub labels: MediaLabels,
    /// How many folders deep the source is looked through; what the profile of the project
    /// allows if none, and never more than that.
    pub depth: Option<usize>,
}

/// What taking in a folder made.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaImportInfo {
    /// The new dataset.
    pub dataset: MediaDatasetInfo,
    /// Files and folders that were not taken, with the reason; long lists are cut.
    pub skipped: Vec<SkippedFile>,
    /// How many were not taken, all of them.
    pub skipped_count: u64,
    /// Files taken in whose extension does not fit their content; long lists are cut.
    pub mismatched: Vec<ExtensionMismatch>,
    /// How many such files there are, all of them.
    pub mismatched_count: u64,
    /// How many pictures carry details about where and with which device they were made.
    pub photo_details: DetailsCount,
    /// Files without a label although labels were asked for.
    pub unlabeled: u64,
}

/// What a check of a media dataset found: every file is still what its manifest says. A
/// file that changed is a [`CoreFailure`] of the call instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaCheckInfo {
    /// The number of files checked.
    pub files: u64,
    /// Their size together, in bytes.
    pub bytes: u64,
}

/// What a task on a media dataset does now, for the note of its progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaStage {
    /// The source folder is looked through. The progress counts files and folders looked at,
    /// not bytes, against the most that are looked at.
    Collecting,
    /// Files are copied into the project.
    Copying,
    /// Files are compared with the manifest.
    Checking,
}

impl MediaStage {
    /// The note to report with the progress ([`TaskContext::report`](crate::TaskContext::report)),
    /// from the texts of `easylabs-i18n`.
    pub fn note(self) -> Msg {
        Msg::new(match self {
            Self::Collecting => "media.stage_collecting",
            Self::Copying => "media.stage_copying",
            Self::Checking => "media.stage_checking",
        })
    }
}
