//! The bounds every step on a dataset keeps to. None is built in; the caller sets them.

use crate::{
    DataError,
    describe::{CHARACTER_PAGE, CHARACTER_PAGES},
    keys::Key,
    reader::Start,
    units::{Action, Occurrence},
};
use easylabs_ir::Limits;
use serde::{Deserialize, Serialize};

/// The bounds of the steps on datasets.
///
/// Files are read as a stream, one line at a time, so a step needs memory for one line and
/// for what it keeps per entry. What it keeps per entry is bounded by
/// [`DataLimits::READER_BYTES_PER_ENTRY`], [`DataLimits::SCAN_BYTES_PER_ENTRY`] and
/// [`DataLimits::SPLIT_BYTES_PER_ENTRY`]; `max_entries` therefore bounds the memory of a step
/// ([`DataLimits::max_entry_memory_bytes`]), `max_line_bytes` the memory of one line.
///
/// Everything else a step holds that grows with what it reads has its own bound:
///
/// - one line: `max_line_bytes`, and for JSON Lines the tree of its JSON value, a small
///   multiple of the line; the key of an entry is made from that tree without a copy of
///   the tree, holding only one text of it at a time with its white space made single
///   spaces, which is never longer than the line;
/// - the counts of the characters of a description: [`DataLimits::CHARACTER_COUNT_BYTES`];
/// - the items a description lists: `max_listed`, and at most half of what its file may
///   hold;
/// - the entries a preview shows: `max_listed` entries of at most `max_line_bytes` each,
///   with their JSON trees; a preview is not stored, so `max_listed` and `max_line_bytes`
///   are its whole bound;
/// - the datasets of a list and the files of a folder that is removed:
///   `project.files.max_entries`;
/// - the journal of an import or a split that is read back: at most
///   [`DataLimits::max_journal_records`] records, read one line at a time, each line no
///   longer than a record that names two paths made of names of at most
///   `project.graph.max_identifier_bytes`;
/// - a media dataset ([`MediaLimits`]): the files found in the source folder and listed in
///   the manifest, `media.max_files`; the entries of the source folder that are looked at,
///   among them the folders still to be looked into and the names seen for the check of
///   upper and lower case, `media.max_source_entries`; the manifest file,
///   [`MediaLimits::max_manifest_bytes`]; the labels of a description, at most
///   `media.max_files` and listed at most `max_listed`; the skipped files and the files whose
///   extension does not fit their content in a report, `max_listed` each, the rest counted;
///   the files of the folder of a dataset that is removed,
///   [`DataLimits::max_folder_entries`].
///
/// Folders that are only searched, such as `data` for a name in other case, are listed
/// entry by entry and hold nothing but the entry at hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataLimits {
    /// The bounds of the project: names, paths and the number of splits of a manifest.
    pub project: Limits,
    /// The largest dataset file in bytes, at least 1.
    pub max_file_bytes: u64,
    /// The longest line in bytes, without its line break, at least 1.
    pub max_line_bytes: u64,
    /// The largest number of lines of one dataset file, at least 1.
    pub max_entries: u64,
    /// How many items a description lists at most: notable entries, frequent characters,
    /// fields; and how many entries a preview shows at most. At least 1.
    pub max_listed: usize,
    /// The bounds of media datasets: folders of pictures, sounds and videos.
    pub media: MediaLimits,
}

impl DataLimits {
    /// The most bytes the training reader holds per entry, at its peak.
    ///
    /// It keeps the start, line number and checksum of every entry (24 bytes) and the shuffled
    /// order (8 bytes, 16 while the order of the next epoch replaces it). The starts are
    /// collected while the file is read, in a list that grows by doubling, which holds the old
    /// and the new buffer while it grows: up to 72 bytes per entry. With [`Content::Preferences`]
    /// the check of the pairs holds a table of 24-byte entries at the same time (see
    /// [`DataLimits::SCAN_BYTES_PER_ENTRY`]).
    ///
    /// [`Content::Preferences`]: crate::Content::Preferences
    pub const READER_BYTES_PER_ENTRY: u64 = growing(size_of::<Start>()) + table(PAIR);

    /// The most bytes an import, a check, a description or a description of preference
    /// pairs holds per entry, at its peak.
    ///
    /// The heaviest is the description of preference pairs: a 16-byte key per pair for its
    /// duplicates and one per different prompt, and the check of the pairs a 16-byte key
    /// and a line number per pair. Each is a hash table that holds the old and the new table
    /// while it grows.
    pub const SCAN_BYTES_PER_ENTRY: u64 = 2 * table(KEY) + table(PAIR);

    /// The most bytes a split holds per entry of the source, at its peak.
    ///
    /// While the source is read: every unit as it occurs (its group, its identity and its
    /// entries), the key and group of every different line or group key in a hash table
    /// and two lists, and the check of preference pairs. While the parts are planned, these
    /// stay (the lists at most twice as long as they are full, the table full), and per group
    /// the smallest key and per unit its group are added. Then, one after the other and never
    /// together, for blocks and paragraphs the count of joined blocks (a set of the different
    /// units and a count per group), the search for the largest group (its entries per group),
    /// and the ranking (the rank of every group, the groups of the validation part, the
    /// identities already written and the decision per unit, here counted together although
    /// the ranks are gone before the identities are written). The largest of the three
    /// counts. At most every entry is a unit and a group of its own.
    pub const SPLIT_BYTES_PER_ENTRY: u64 = {
        let one_of = max(max(SPLIT_JOINED, SPLIT_SIZES), SPLIT_RANKED);
        max(SPLIT_READING, SPLIT_KEPT + SPLIT_GROUPS + one_of)
    };

    /// The most bytes a description holds to count its characters, whatever the file: one
    /// page of 256 counters of 8 bytes per 256 code points of Unicode that occur, and the list
    /// of the pages, about 8.9 MB when every character occurs. It does not grow with the
    /// number of entries; text in a few scripts takes a few kilobytes.
    pub const CHARACTER_COUNT_BYTES: u64 = (CHARACTER_PAGES
        * (size_of::<Option<Box<[u64; CHARACTER_PAGE]>>>() + size_of::<[u64; CHARACTER_PAGE]>()))
        as u64;

    /// The most records a journal of an import or a split may hold that is read back: 64 for
    /// the few files of an import or a split of text, and 6 for every file of a media dataset,
    /// which writes 4 records per file and one more for every temporary name that was taken.
    pub fn max_journal_records(&self) -> usize {
        64_usize.saturating_add(self.media.max_files.saturating_mul(6))
    }

    /// The most entries the folder `data/<name>` of a dataset may hold for a step that removes
    /// it: the files of a media dataset and as many temporary files besides, or the
    /// `project.files.max_entries` of a dataset of text, whichever is more.
    pub fn max_folder_entries(&self) -> usize {
        self.project
            .files
            .max_entries
            .max(self.media.max_files.saturating_mul(2))
    }

    /// The most bytes any step holds for its entries under these limits: the largest of the
    /// bounds per entry times `max_entries`. Besides this a step needs memory for one line
    /// (`max_line_bytes`, and its JSON tree), for buffers, and for the lists of a
    /// description (`max_listed`).
    pub fn max_entry_memory_bytes(&self) -> u64 {
        let per_entry = Self::READER_BYTES_PER_ENTRY
            .max(Self::SCAN_BYTES_PER_ENTRY)
            .max(Self::SPLIT_BYTES_PER_ENTRY);
        per_entry.saturating_mul(self.max_entries)
    }

    /// The most entries of a file whose parts can be decided within the memory the safety
    /// profile gives a step (`project.worker.memory_mib`), at
    /// [`DataLimits::SPLIT_BYTES_PER_ENTRY`] bytes each; never more than `max_entries`.
    pub fn max_split_entries(&self) -> u64 {
        let memory = u64::from(self.project.worker.memory_mib).saturating_mul(1024 * 1024);
        (memory / Self::SPLIT_BYTES_PER_ENTRY).min(self.max_entries)
    }

    /// Refuses limits that cannot bound anything.
    pub fn check(&self) -> Result<(), DataError> {
        let zero = |field: &'static str| DataError::InvalidLimits {
            field,
            reason: "it is 0".to_owned(),
        };
        if self.max_file_bytes == 0 {
            return Err(zero("max_file_bytes"));
        }
        if self.max_line_bytes == 0 {
            return Err(zero("max_line_bytes"));
        }
        if self.max_entries == 0 {
            return Err(zero("max_entries"));
        }
        if self.max_listed == 0 {
            return Err(zero("max_listed"));
        }
        self.media.check()?;
        Ok(())
    }
}

/// The size of an entry of the table that checks preference pairs: a key and a line.
const PAIR: usize = size_of::<(Key, u64)>();
/// The size of a key.
const KEY: usize = size_of::<Key>();
/// The size of an entry of the table of a split's nodes: a key and its node.
const NODE: usize = size_of::<(Key, usize)>();

/// What a split holds per entry while it reads the source: see
/// [`DataLimits::SPLIT_BYTES_PER_ENTRY`].
const SPLIT_READING: u64 = growing(size_of::<Occurrence>())
    + growing(size_of::<Key>())
    + growing(size_of::<usize>())
    + table(NODE)
    + table(PAIR);
/// What stays from reading while the parts are planned.
const SPLIT_KEPT: u64 = 2 * size_of::<Occurrence>() as u64
    + 2 * size_of::<Key>() as u64
    + 2 * size_of::<usize>() as u64
    + filled_table(NODE);
/// The smallest key of every group while that table grows, and the group of every unit.
const SPLIT_GROUPS: u64 = table(NODE) + size_of::<usize>() as u64;
/// The count of joined blocks: the identities seen and the units per group, both growing.
const SPLIT_JOINED: u64 = table(KEY) + table(size_of::<(usize, u64)>());
/// The search for the largest group: the entries per group, growing.
const SPLIT_SIZES: u64 = table(size_of::<(usize, u64)>());
/// The ranking: the ranks, the groups of the validation part, the identities written and
/// the decisions.
const SPLIT_RANKED: u64 = size_of::<(u64, Key, usize)>() as u64
    + table(size_of::<usize>())
    + table(KEY)
    + size_of::<Action>() as u64;

/// The larger of `one` and `other`, in a constant.
const fn max(one: u64, other: u64) -> u64 {
    if one > other { one } else { other }
}

/// The bytes per item of a list that grows by doubling, at its peak: while it grows it
/// holds the old buffer and the new one of twice the size, and the new one may be filled
/// to just over half.
const fn growing(item: usize) -> u64 {
    3 * item as u64
}

/// The bytes per item of a hash table of the standard library at its peak. The table is
/// at most 7/8 full and doubles its slots when it is; while it does, it holds the old and
/// the new slots, 24/7 slots per item, each with one control byte besides the item.
const fn table(item: usize) -> u64 {
    ((item as u64 + 1) * 24).div_ceil(7)
}

/// The bytes per item of such a table that does not grow any more: just after doubling it
/// has 16/7 slots per item.
const fn filled_table(item: usize) -> u64 {
    ((item as u64 + 1) * 16).div_ceil(7)
}

#[cfg(test)]
mod tests {
    use super::DataLimits;

    #[test]
    fn the_bounds_per_entry_are_what_the_types_need() {
        // Values on a machine with 8-byte pointers; they follow from the types above.
        if size_of::<usize>() == 8 {
            assert_eq!(DataLimits::READER_BYTES_PER_ENTRY, 72 + 86);
            assert_eq!(DataLimits::SCAN_BYTES_PER_ENTRY, 2 * 59 + 86);
            assert_eq!(DataLimits::SPLIT_BYTES_PER_ENTRY, 387);
            // Counting joined blocks and finding the largest group need less than ranking,
            // which they never overlap.
            assert_eq!((super::SPLIT_JOINED, super::SPLIT_RANKED), (118, 123));
            assert_eq!(super::SPLIT_SIZES, 59);
            assert_eq!(DataLimits::CHARACTER_COUNT_BYTES, 4_352 * (8 + 2_048));
        }
    }
}

/// The bounds of a media dataset: a folder of pictures, sounds or videos taken into the
/// project with [`import_media`](crate::import_media). None is built in; the caller sets them.
///
/// Every structure that grows with the source folder or the manifest is bounded by one of
/// them (see [`DataLimits`]); a source folder that goes beyond `max_files`,
/// `max_total_bytes` or `max_source_entries` is refused as a whole before anything is
/// written, so that no dataset is ever silently cut short. A single file over
/// `max_file_bytes`, a name over `max_name_bytes`, a label over `max_label_bytes` or a file
/// deeper than `max_depth` is skipped and named in the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaLimits {
    /// The most files of one media dataset, at least 1.
    pub max_files: usize,
    /// The largest media file in bytes, at least 1.
    pub max_file_bytes: u64,
    /// The most bytes of all files of one media dataset together, at least 1.
    pub max_total_bytes: u64,
    /// The longest name of a file within a media dataset, its folders and the `/` between
    /// them included, in bytes, at least 1.
    pub max_name_bytes: usize,
    /// The longest label of a file in bytes, at least 1.
    pub max_label_bytes: usize,
    /// How many folders deep a file may lie below the source folder: 0 takes only the files
    /// directly in it.
    pub max_depth: usize,
    /// The most entries of the source folder and its subfolders that are looked at: files,
    /// folders and what is skipped together, at least 1.
    pub max_source_entries: usize,
}

impl MediaLimits {
    /// The most bytes a fixed part of one entry of a media manifest takes as JSON: field
    /// names, the kind and format, size, checksum, width and height, with room to spare.
    const ENTRY_BYTES: usize = 512;

    /// The most bytes a media manifest may have under these limits: a fixed head and, for
    /// each of `max_files` files, its name, label and file path besides the fixed part.
    /// Characters that JSON writes as escapes are refused in names and labels, so neither
    /// grows when it is written.
    pub fn max_manifest_bytes(&self, project: &easylabs_ir::Limits) -> u64 {
        let per_file = Self::ENTRY_BYTES
            .saturating_add(self.max_name_bytes)
            .saturating_add(self.max_label_bytes)
            .saturating_add(project.graph.max_identifier_bytes);
        (self.max_files.saturating_mul(per_file) as u64).saturating_add(1_024)
    }

    /// Refuses limits that cannot bound anything.
    pub fn check(&self) -> Result<(), DataError> {
        let zero = |field: &'static str| DataError::InvalidLimits {
            field,
            reason: "it is 0".to_owned(),
        };
        let fields = [
            ("media.max_files", self.max_files as u64),
            ("media.max_file_bytes", self.max_file_bytes),
            ("media.max_total_bytes", self.max_total_bytes),
            ("media.max_name_bytes", self.max_name_bytes as u64),
            ("media.max_label_bytes", self.max_label_bytes as u64),
            ("media.max_source_entries", self.max_source_entries as u64),
        ];
        match fields.iter().find(|(_, value)| *value == 0) {
            Some((field, _)) => Err(zero(field)),
            None => Ok(()),
        }
    }
}
