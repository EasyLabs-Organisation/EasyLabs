//! The command palette: every action, and "Add a block: `<block>`" for every block that can
//! become a node, found by a few letters.
//!
//! [`palette_entries`] collects what the palette offers in the present state, each entry
//! with its title, its keys and whether it can run; [`rank`] orders them for a query.

mod fuzzy;
mod recent;

pub use recent::RecentActions;

use crate::{
    Acceptance, ActionFacts, ActionId, ActionRegistry, AppState, Arg, Availability, BlockInfo,
    KeyChord, Keymap, Msg,
};
use easylabs_api::BlockKind;
use easylabs_i18n::{Language, Translator};
use easylabs_ir::BlockId;
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// What an entry of the palette does when it is run.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PaletteTarget {
    /// Runs the action.
    Action(ActionId),
    /// Adds a node of the block where the focus is on the canvas, like
    /// [`ActionId::AddNode`] with the block already chosen.
    AddBlock(BlockId),
}

/// One entry of the palette.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteEntry {
    /// What it does.
    pub target: PaletteTarget,
    /// Its title, from [`action_texts`](crate::action_texts), in the language of the window.
    pub title: Msg,
    /// Its title as an English window shows it; the palette searches both.
    pub english_title: Msg,
    /// Further words for it, for whoever does not know its title. The palette searches them in the
    /// language of the window and in English.
    pub words: Option<Msg>,
    /// What the palette searches too in every language, such as the id of a block.
    pub keywords: Vec<String>,
    /// Whether it can run now, and if not, why not.
    pub availability: Availability,
    /// Its keys, with the user's changes.
    pub shortcuts: Vec<KeyChord>,
}

/// Where the query was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSource {
    /// Nothing was typed; every entry is listed.
    Listed,
    /// In the title shown.
    Title,
    /// In the English title, for someone who knows the English names.
    EnglishTitle,
    /// In the further search words.
    Keyword,
}

/// An entry that fits the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteHit {
    /// The entry.
    pub id: PaletteTarget,
    /// How well it fits; higher is better.
    pub score: i32,
    /// The characters of the title shown that match, counted in characters (not bytes), for
    /// highlighting. Empty unless [`via`](Self::via) is [`MatchSource::Title`].
    pub matched: Vec<usize>,
    /// Where the query was found.
    pub via: MatchSource,
}

/// What the palette offers now: every action of `registry` in its order, with the keys of
/// `keymap` and whether it can run in `state` with `facts`; then one entry "Add a block:
/// `<block>`" for every layer of `blocks` that passed its acceptance check (only those can
/// become nodes that run), titled in `language` where the block has texts, and with its id where
/// another one has the title of a block of the project. A block can be added to every open
/// project: where there is no graph yet, it begins one.
pub fn palette_entries(
    registry: &ActionRegistry,
    keymap: &Keymap,
    state: &AppState,
    facts: &ActionFacts,
    blocks: &[BlockInfo],
    language: Language,
) -> Vec<PaletteEntry> {
    let mut entries: Vec<PaletteEntry> = registry
        .specs()
        .iter()
        .map(|spec| PaletteEntry {
            target: PaletteTarget::Action(spec.id),
            title: Msg::new(spec.title),
            english_title: Msg::new(spec.title),
            words: Some(spec.id.words()),
            keywords: Vec::new(),
            availability: registry.availability(spec.id, state, facts),
            shortcuts: keymap.shortcuts(spec.id).to_vec(),
        })
        .collect();
    // The first block begins the graph of a project without one, so a block needs the project only.
    let add_node = match registry.availability(ActionId::AddNode, state, facts) {
        Availability::Disabled(_) if state.project.is_some() => Availability::Enabled,
        availability => availability,
    };
    let can_be_node = |block: &&BlockInfo| {
        block.spec.kind == BlockKind::Layer && matches!(block.acceptance, Acceptance::Passed { .. })
    };
    let nodes: Vec<&BlockInfo> = blocks.iter().filter(can_be_node).collect();
    let names = names_of(&nodes, language);
    let english_names = names_of(&nodes, Language::En);
    for ((block, name), english_name) in nodes.iter().zip(names).zip(english_names) {
        let id = &block.spec.id;
        let add = |name: String| Msg::new("palette.add_block").with("block", Arg::Text(name));
        entries.push(PaletteEntry {
            target: PaletteTarget::AddBlock(id.clone()),
            title: add(name),
            english_title: add(english_name),
            words: None,
            keywords: vec![id.as_str().to_owned()],
            availability: add_node.clone(),
            shortcuts: Vec::new(),
        });
    }
    entries
}

/// What each of `blocks` is called in `language`: its title and, for a block of the project that
/// shares its title with another one, its id. A variant keeps the title of the block it was made
/// from.
fn names_of(blocks: &[&BlockInfo], language: Language) -> Vec<String> {
    let mut uses: BTreeMap<&str, usize> = BTreeMap::new();
    for block in blocks {
        *uses.entry(title_of(block, language)).or_default() += 1;
    }
    let name = |block: &&BlockInfo| {
        let title = title_of(block, language);
        if block.is_own() && uses.get(title).is_some_and(|count| *count > 1) {
            format!("{title} ({})", block.spec.id.as_str())
        } else {
            title.to_owned()
        }
    };
    blocks.iter().map(name).collect()
}

/// The title of `block`, in `language` where the block has texts.
fn title_of(block: &BlockInfo, language: Language) -> &str {
    block
        .texts
        .as_ref()
        .map(|texts| texts.title.get(language))
        .filter(|title| !title.trim().is_empty())
        .unwrap_or(&block.spec.title)
}

/// The entries that fit `query`, the best first.
///
/// Each word of the query must appear in the title shown, in the English title, or in the
/// search words, its letters in order but not necessarily side by side, ignoring case; the
/// words themselves may come in any order. Titles are drawn with `current` (the language of
/// the window) and `english`, both from [`action_texts`](crate::action_texts).
///
/// Order: the better fit first; between equal fits, the one run more lately
/// (`recent`), then one that can run, then the order of `entries`. A query of only spaces
/// lists every entry in that order.
pub fn rank(
    query: &str,
    entries: &[PaletteEntry],
    english: &Translator<'_>,
    current: &Translator<'_>,
    recent: &RecentActions,
) -> Vec<PaletteHit> {
    let words = fuzzy::words(query);
    let mut hits: Vec<(PaletteHit, Option<usize>, bool, usize)> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let hit = if words.is_empty() {
            Some(PaletteHit {
                id: entry.target.clone(),
                score: 0,
                matched: Vec::new(),
                via: MatchSource::Listed,
            })
        } else {
            best_hit(&words, entry, english, current)
        };
        if let Some(hit) = hit {
            let latest = recent.position(&hit.id);
            hits.push((hit, latest, entry.availability.is_enabled(), index));
        }
    }
    hits.sort_by_key(|(hit, latest, enabled, index)| {
        (
            Reverse(hit.score),
            latest.unwrap_or(usize::MAX),
            !*enabled,
            *index,
        )
    });
    hits.into_iter().map(|(hit, ..)| hit).collect()
}

/// The best place `words` fit in `entry`; the title shown wins a tie, because only there
/// can the letters be highlighted.
fn best_hit(
    words: &[Vec<char>],
    entry: &PaletteEntry,
    english: &Translator<'_>,
    current: &Translator<'_>,
) -> Option<PaletteHit> {
    let mut best: Option<PaletteHit> =
        fuzzy::find(words, &entry.title.render(current)).map(|found| PaletteHit {
            id: entry.target.clone(),
            score: found.score,
            matched: found.positions,
            via: MatchSource::Title,
        });
    let mut others = vec![
        (
            entry.english_title.render(english),
            MatchSource::EnglishTitle,
        ),
        (entry.keywords.join(" "), MatchSource::Keyword),
    ];
    if let Some(further) = &entry.words {
        others.push((further.render(current), MatchSource::Keyword));
        others.push((further.render(english), MatchSource::Keyword));
    }
    for (text, via) in others {
        if let Some(found) = fuzzy::find(words, &text)
            && best.as_ref().is_none_or(|known| found.score > known.score)
        {
            best = Some(PaletteHit {
                id: entry.target.clone(),
                score: found.score,
                matched: Vec::new(),
                via,
            });
        }
    }
    best
}
