//! The bounds the area Data keeps to, so that no file can fill the memory or slow down a
//! frame. Experts can change them in the area; beginners never need to.

/// One mebibyte.
pub const MIB: u64 = 1024 * 1024;

/// The bounds of the area Data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataViewLimits {
    /// The largest file "Add a text file…" hands to the core, in bytes. The limits of the
    /// project bound it as well.
    pub max_import_bytes: u64,
    /// How many entries the preview asks for.
    pub preview_items: usize,
    /// How many characters of one entry are shown; the rest is counted, not drawn.
    pub entry_chars: usize,
    /// How many bytes of entries the area keeps in memory for one preview, together.
    pub preview_bytes: usize,
    /// How many words are counted at most when entries are split into words.
    pub max_words: usize,
    /// How many of the most frequent words are listed.
    pub listed_words: usize,
}

impl DataViewLimits {
    /// The smallest and largest number of entries in the preview.
    pub const PREVIEW_ITEMS: (usize, usize) = (1, 200);
    /// The smallest and largest number of characters shown of one entry.
    pub const ENTRY_CHARS: (usize, usize) = (40, 20_000);
    /// The smallest and largest file taken in, in MiB.
    pub const IMPORT_MIB: (u64, u64) = (1, 16 * 1024);

    /// The limit for an import into a project that reads files up to `project_max` bytes.
    pub fn import_limit(&self, project_max: u64) -> u64 {
        self.max_import_bytes.min(project_max)
    }

    /// The same bounds with every value a person can set held inside its range.
    #[must_use]
    pub fn held(mut self) -> Self {
        let (low, high) = Self::PREVIEW_ITEMS;
        self.preview_items = self.preview_items.clamp(low, high);
        let (low, high) = Self::ENTRY_CHARS;
        self.entry_chars = self.entry_chars.clamp(low, high);
        let (low, high) = Self::IMPORT_MIB;
        self.max_import_bytes = self.max_import_bytes.clamp(low * MIB, high * MIB);
        self
    }
}

impl Default for DataViewLimits {
    fn default() -> Self {
        Self {
            max_import_bytes: 512 * MIB,
            preview_items: 20,
            entry_chars: 2_000,
            preview_bytes: 4 * MIB as usize,
            max_words: 200_000,
            listed_words: 20,
        }
    }
}
