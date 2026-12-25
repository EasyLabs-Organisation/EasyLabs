//! The units of a split: grouping lines into units and deciding where each unit goes.

use crate::{
    Content, DataError, DataLimits, Entry, EntryContent, EntryProblem,
    check::scan_split,
    dataset::SplitFile,
    keys::Key,
    progress::{ProgressFn, Stage},
    shuffle,
    split::{SplitOptions, SplitUnit},
};
use easylabs_ir::DatasetFormat;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// Where a unit goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// To the part to train on.
    Train,
    /// To the part to validate on.
    Validation,
    /// Nowhere; it repeats an earlier unit.
    Drop,
}

/// What a line does to the units.
pub(crate) enum Step {
    /// It belongs to no unit.
    Skip,
    /// It belongs to the unit before it.
    Continue,
    /// It starts a new unit; its group key is known now (one JSON entry) or is made from
    /// its lines (a block of text).
    Start(Option<Key>),
}

/// Groups lines into units, the same way in both passes.
pub(crate) enum Grouping<'a> {
    /// Every JSON entry is a unit.
    Entries,
    /// JSON entries with the same value of this field are one unit.
    Field(&'a str),
    /// Blocks of `size` non-blank lines; `in_unit` lines of the current block are seen.
    Lines { size: u64, in_unit: u64 },
    /// Lines up to the next blank line; `open` while inside a paragraph.
    Paragraphs { open: bool },
}

impl<'a> Grouping<'a> {
    /// The grouping for `unit`, or [`DataError::InvalidRequest`] if it does not fit `format`.
    pub(crate) fn new(unit: &'a SplitUnit, format: DatasetFormat) -> Result<Self, DataError> {
        let refuse = |reason: &str| Err(DataError::request("options.unit", reason));
        match (unit, format) {
            (SplitUnit::Entries, DatasetFormat::JsonLines) => Ok(Self::Entries),
            (SplitUnit::Field(name), DatasetFormat::JsonLines) if !name.is_empty() => {
                Ok(Self::Field(name))
            }
            (SplitUnit::Field(_), DatasetFormat::JsonLines) => refuse("the field name is empty"),
            (SplitUnit::Lines(0), DatasetFormat::Text) => refuse("a block needs at least 1 line"),
            (SplitUnit::Lines(size), DatasetFormat::Text) => Ok(Self::Lines {
                size: *size,
                in_unit: 0,
            }),
            (SplitUnit::Paragraphs, DatasetFormat::Text) => Ok(Self::Paragraphs { open: false }),
            (SplitUnit::Entries | SplitUnit::Field(_), DatasetFormat::Text) => {
                refuse("a text file is split in lines or paragraphs")
            }
            (SplitUnit::Lines(_) | SplitUnit::Paragraphs, DatasetFormat::JsonLines) => {
                refuse("a JSON Lines file is split by entry or by field")
            }
        }
    }

    /// What the next line, `entry`, does to the units.
    pub(crate) fn step(&mut self, entry: &Entry) -> Result<Step, EntryProblem> {
        Ok(match self {
            Self::Entries => Step::Start(Some(entry.key())),
            Self::Field(name) => match &entry.content {
                EntryContent::Json(_) => match entry.field_key(name) {
                    Some(key) => Step::Start(Some(key)),
                    None => {
                        return Err(EntryProblem::MissingField {
                            field: (*name).to_owned(),
                        });
                    }
                },
                EntryContent::Text(_) => Step::Skip,
            },
            Self::Lines { size, in_unit } => {
                if entry.is_blank_line() {
                    Step::Skip
                } else if *in_unit == 0 || *in_unit >= *size {
                    *in_unit = 1;
                    Step::Start(None)
                } else {
                    *in_unit += 1;
                    Step::Continue
                }
            }
            Self::Paragraphs { open } => {
                if entry.is_blank_line() {
                    *open = false;
                    Step::Skip
                } else if *open {
                    Step::Continue
                } else {
                    *open = true;
                    Step::Start(None)
                }
            }
        })
    }
}

/// One unit as it occurs in the file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Occurrence {
    /// Its node in the [`Joiner`]: units whose nodes are joined go to the same part.
    pub(crate) node: usize,
    /// The key of its whole content, line boundaries included: an occurrence with the same
    /// identity as an earlier one is a repeat.
    pub(crate) identity: Key,
    /// The number of entries in it.
    pub(crate) entries: u64,
}

/// Joins keys into groups that have to stay in one part (union and find over the keys).
///
/// For JSON entries a node is the key of a group (an entry, or a value of the field). For
/// text a node is the key of one line with content, and all such lines of a block are joined:
/// two blocks that share one, white space aside, end up in one group, so that the line, which
/// the training reader hands out on its own, is never in both parts. A line that only divides
/// ([`Entry::only_divides`]) joins nothing: it stands between all the texts of a file and would
/// tie them into one group.
pub(crate) struct Joiner {
    nodes: HashMap<Key, usize>,
    keys: Vec<Key>,
    parent: Vec<usize>,
}

impl Joiner {
    fn new() -> Self {
        Self {
            nodes: HashMap::new(),
            keys: Vec::new(),
            parent: Vec::new(),
        }
    }

    /// The node of `key`, new if the key was not seen before.
    fn node(&mut self, key: Key) -> usize {
        let next = self.keys.len();
        let node = *self.nodes.entry(key).or_insert(next);
        if node == next {
            self.keys.push(key);
            self.parent.push(next);
        }
        node
    }

    /// The node that stands for the group of `node`.
    fn find(&mut self, mut node: usize) -> usize {
        while let Some(&parent) = self.parent.get(node) {
            if parent == node {
                break;
            }
            let grandparent = self.parent.get(parent).copied().unwrap_or(parent);
            if let Some(slot) = self.parent.get_mut(node) {
                *slot = grandparent;
            }
            node = grandparent;
        }
        node
    }

    /// Puts `first` and `second` into one group.
    fn join(&mut self, first: usize, second: usize) {
        let (first, second) = (self.find(first), self.find(second));
        if first != second
            && let Some(slot) = self.parent.get_mut(first.max(second))
        {
            *slot = first.min(second);
        }
    }
}

/// The units of a file, in file order, and how they are joined.
pub(crate) struct Units {
    /// Every unit as it occurs.
    pub(crate) occurrences: Vec<Occurrence>,
    /// The groups of their nodes.
    pub(crate) joiner: Joiner,
    /// Whether the units are blocks of text, whose lines can join them.
    pub(crate) blocks: bool,
}

/// A block of text being read.
struct Block {
    /// The hash of its line keys.
    hasher: Sha256,
    /// The key of its first line.
    first: Key,
    /// The node of its first line with content, which the others are joined with; none as long
    /// as its lines only divide.
    node: Option<usize>,
    /// The number of its lines.
    entries: u64,
}

impl Block {
    /// The block that begins with `line`.
    fn start(joiner: &mut Joiner, line: &Entry) -> Self {
        let mut block = Self {
            hasher: Sha256::new(),
            first: line.key(),
            node: None,
            entries: 0,
        };
        block.add(joiner, line);
        block
    }

    fn add(&mut self, joiner: &mut Joiner, line: &Entry) {
        let key = line.key();
        self.hasher.update(key);
        self.entries += 1;
        if line.only_divides() {
            return;
        }
        let node = joiner.node(key);
        match self.node {
            Some(first) => joiner.join(first, node),
            None => self.node = Some(node),
        }
    }

    /// The block as a unit. One whose lines all only divide goes by its first line, so that
    /// blocks that are the same stay in one group.
    fn finish(self, joiner: &mut Joiner) -> Occurrence {
        let node = self.node.unwrap_or_else(|| joiner.node(self.first));
        let mut identity = [0; 16];
        for (slot, byte) in identity.iter_mut().zip(self.hasher.finalize()) {
            *slot = byte;
        }
        Occurrence {
            node,
            identity,
            entries: self.entries,
        }
    }
}

/// The first pass: every unit of the file `found`, whose entries have to hold `content`, in
/// file order, and the groups they form.
pub(crate) fn group(
    found: &SplitFile,
    content: &Content,
    unit: &SplitUnit,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<Units, DataError> {
    let mut grouping = Grouping::new(unit, found.format)?;
    let blocks = matches!(unit, SplitUnit::Lines(_) | SplitUnit::Paragraphs);
    let mut joiner = Joiner::new();
    let mut occurrences = Vec::new();
    let mut current: Option<Block> = None;
    scan_split(
        found,
        content,
        limits,
        Stage::Grouping,
        progress,
        &mut |line, entry| {
            let step = grouping.step(entry).map_err(|problem| DataError::Entry {
                file: found.split.file.clone(),
                line: line.number,
                problem,
            })?;
            match step {
                Step::Skip => {}
                Step::Continue => {
                    if let Some(block) = &mut current {
                        block.add(&mut joiner, entry);
                    }
                }
                Step::Start(group) => {
                    if let Some(block) = current.take() {
                        occurrences.push(block.finish(&mut joiner));
                    }
                    match group {
                        Some(group) => occurrences.push(Occurrence {
                            node: joiner.node(group),
                            identity: entry.key(),
                            entries: 1,
                        }),
                        None => current = Some(Block::start(&mut joiner, entry)),
                    }
                }
            }
            Ok(())
        },
    )?;
    if let Some(block) = current {
        occurrences.push(block.finish(&mut joiner));
    }
    Ok(Units {
        occurrences,
        joiner,
        blocks,
    })
}

/// How many units go where.
pub(crate) struct Plan {
    /// The number of groups: units that have to stay together.
    pub(crate) units: u64,
    /// Different blocks that were joined with another one because they share a line with
    /// content.
    pub(crate) joined: u64,
    /// The number of groups the share asks for, rounded half up.
    pub(crate) wanted: u64,
    /// The number of groups that go to the validation part.
    pub(crate) validation: u64,
    /// The number of unit occurrences left out as repeats.
    pub(crate) dropped: u64,
    /// The number of entries in the occurrences left out.
    pub(crate) dropped_entries: u64,
    /// The number of entries in all occurrences.
    pub(crate) entries: u64,
}

/// Decides for every unit occurrence where it goes.
///
/// Each group is ranked by a hash of the seed and the smallest key in it, so its rank
/// depends on its content only, and the lowest ranks go to the validation part. The largest
/// group ([`largest_group`]) never does: one group can hold most of a file, for example when
/// many blocks share a line with content, and without it little would be left to train on.
/// With `deduplicate`, an occurrence whose identity was seen before is left out; equal content
/// is always in the same group, so its first occurrence is in the same part.
pub(crate) fn plan(units: &mut Units, options: &SplitOptions) -> (Vec<Action>, Plan) {
    let joiner = &mut units.joiner;
    let mut smallest: HashMap<usize, Key> = HashMap::new();
    for node in 0..joiner.keys.len() {
        let root = joiner.find(node);
        let key = joiner.keys.get(node).copied().unwrap_or_default();
        smallest
            .entry(root)
            .and_modify(|least| *least = (*least).min(key))
            .or_insert(key);
    }
    let roots: Vec<usize> = units
        .occurrences
        .iter()
        .map(|unit| joiner.find(unit.node))
        .collect();
    let groups = smallest.len() as u64;
    let joined = if units.blocks {
        joined_blocks(&units.occurrences, &roots)
    } else {
        0
    };
    let largest = largest_group(&units.occurrences, &roots, &smallest, options.seed);
    let share = u64::from(options.validation_per_mille);
    let wanted = groups.saturating_mul(share).saturating_add(500) / 1000;
    let validation_groups = wanted.clamp(1, groups.saturating_sub(1).max(1));
    let mut ranked: Vec<(u64, Key, usize)> = smallest
        .iter()
        .map(|(root, key)| (shuffle::rank(options.seed, key), *key, *root))
        .collect();
    ranked.sort_unstable();
    let validation: HashSet<usize> = ranked
        .iter()
        .filter(|(_, _, root)| Some(*root) != largest)
        .take(usize::try_from(validation_groups).unwrap_or(usize::MAX))
        .map(|(_, _, root)| *root)
        .collect();
    drop(ranked);
    let mut written = HashSet::new();
    let (mut dropped, mut dropped_entries, mut entries) = (0, 0_u64, 0_u64);
    let actions = units
        .occurrences
        .iter()
        .zip(&roots)
        .map(|(unit, root)| {
            entries = entries.saturating_add(unit.entries);
            if options.deduplicate && !written.insert(unit.identity) {
                dropped += 1;
                dropped_entries = dropped_entries.saturating_add(unit.entries);
                Action::Drop
            } else if validation.contains(root) {
                Action::Validation
            } else {
                Action::Train
            }
        })
        .collect();
    let plan = Plan {
        units: groups,
        joined,
        wanted,
        validation: validation_groups,
        dropped,
        dropped_entries,
        entries,
    };
    (actions, plan)
}

/// The group that holds the most entries, by its node; among several of that size the one
/// with the highest rank, which would be the last of them to go to the validation part.
fn largest_group(
    occurrences: &[Occurrence],
    roots: &[usize],
    smallest: &HashMap<usize, Key>,
    seed: u64,
) -> Option<usize> {
    let mut sizes: HashMap<usize, u64> = HashMap::new();
    for (unit, root) in occurrences.iter().zip(roots) {
        *sizes.entry(*root).or_insert(0) += unit.entries;
    }
    sizes
        .iter()
        .max_by_key(|(root, entries)| {
            let key = smallest.get(*root).copied().unwrap_or_default();
            (**entries, shuffle::rank(seed, &key), key)
        })
        .map(|(root, _)| *root)
}

/// The number of different blocks that share their group with another different block.
fn joined_blocks(occurrences: &[Occurrence], roots: &[usize]) -> u64 {
    let mut seen = HashSet::new();
    let mut per_group: HashMap<usize, u64> = HashMap::new();
    for (unit, root) in occurrences.iter().zip(roots) {
        if seen.insert(unit.identity) {
            *per_group.entry(*root).or_insert(0) += 1;
        }
    }
    per_group.values().filter(|count| **count > 1).sum()
}
