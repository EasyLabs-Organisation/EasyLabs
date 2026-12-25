//! What was run from the palette lately, the latest first.

use super::PaletteTarget;

/// The entries of the palette that were run lately, the latest first, each once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentActions {
    limit: usize,
    items: Vec<PaletteTarget>,
}

impl Default for RecentActions {
    fn default() -> Self {
        Self::new(Self::DEFAULT_LIMIT)
    }
}

impl RecentActions {
    /// How many entries [`RecentActions::default`] remembers.
    pub const DEFAULT_LIMIT: usize = 20;

    /// An empty list that remembers at most `limit` entries; 0 remembers nothing.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            items: Vec::new(),
        }
    }

    /// Notes that `target` was run: it moves to the front, and the oldest entry beyond
    /// the limit is forgotten.
    pub fn record(&mut self, target: PaletteTarget) {
        self.items.retain(|item| *item != target);
        self.items.insert(0, target);
        self.items.truncate(self.limit);
    }

    /// Where `target` stands: 0 for the latest; `None` if it is not in the list.
    pub fn position(&self, target: &PaletteTarget) -> Option<usize> {
        self.items.iter().position(|item| item == target)
    }

    /// The entries, the latest first.
    pub fn iter(&self) -> impl Iterator<Item = &PaletteTarget> {
        self.items.iter()
    }

    /// How many entries are remembered.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether nothing is remembered.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The most entries the list remembers.
    pub fn limit(&self) -> usize {
        self.limit
    }
}
