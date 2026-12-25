//! The list of the section "Blocks": the blocks of the project first, with the way to a new one,
//! then the built-in ones, those of a model apart from those of a training.

use super::{Action, OwnBlocks, detail::title_id, is_approved, is_own, is_usable, state_word};
use crate::areas::AreaContext;
use crate::areas::design::{block_title, shared_titles};
use crate::areas::library::{shown::visible, widgets, words::Words};
use easylabs_api::BlockKind;
use easylabs_egui_kit::{Sign, ViewState, a11y, line_field, state_view};
use easylabs_workbench::BlockInfo;
use egui::Ui;
use std::collections::BTreeSet;

/// The parts of the list, in the order they are shown.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    /// The blocks of the project.
    Own,
    /// The built-in blocks a graph is made of: those the area Design offers.
    Models,
    /// The built-in blocks a recipe names, such as a loss and an optimizer.
    Training,
}

impl Group {
    const ALL: [Self; 3] = [Self::Own, Self::Models, Self::Training];

    fn of(block: &BlockInfo) -> Self {
        match block.spec.kind {
            _ if is_own(block) => Self::Own,
            BlockKind::Layer => Self::Models,
            _ => Self::Training,
        }
    }

    /// The key of its heading.
    fn heading(self) -> &'static str {
        match self {
            Self::Own => "blocks.group_own",
            Self::Models => "blocks.group_models",
            Self::Training => "blocks.group_training",
        }
    }
}

/// Whether `block` passes the search `query`, by its name in the language of the window, its
/// id and its state.
fn passes(words: &Words<'_>, block: &BlockInfo, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [
            block_title(block, words.language()),
            block.spec.id.to_string(),
            state_word(words, block),
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(&query))
}

/// The blocks of `part` that pass the search `query`, by the names on screen: the core sorts them
/// by their ids, which nobody sees there.
fn listed<'a>(
    blocks: &'a [BlockInfo],
    part: Group,
    query: &str,
    words: &Words<'_>,
) -> Vec<&'a BlockInfo> {
    let mut listed: Vec<&BlockInfo> = blocks
        .iter()
        .filter(|block| Group::of(block) == part && passes(words, block, query))
        .collect();
    listed.sort_by_cached_key(|block| block_title(block, words.language()).to_lowercase());
    listed
}

/// What the row of `block` says: its name, with the id only where another block has the same
/// name, and the state unless it is built in and works, which the heading above it says.
fn row(words: &Words<'_>, block: &BlockInfo, shared: &BTreeSet<String>) -> String {
    let title = block_title(block, words.language());
    let name = if shared.contains(&title) {
        let id = visible(block.spec.id.as_str(), false);
        words.f("blocks.name_with_id", &[("title", &title), ("id", &id)])
    } else {
        title
    };
    if !is_own(block) && is_usable(block) {
        return name;
    }
    words.f(
        "blocks.row",
        &[("name", &name), ("state", &state_word(words, block))],
    )
}

/// The short status in the header of the list pane: how many blocks of the project can be
/// used.
pub(crate) fn status(blocks: &[BlockInfo], words: &Words<'_>) -> String {
    let own = blocks.iter().filter(|block| is_own(block)).count();
    if own == 0 {
        return String::new();
    }
    let usable = blocks
        .iter()
        .filter(|block| is_own(block) && is_usable(block))
        .count();
    words.f(
        "blocks.status",
        &[("usable", &usable.to_string()), ("own", &own.to_string())],
    )
}

/// Draws the list below the choice of section.
pub(crate) fn show(
    ui: &mut Ui,
    own_blocks: &mut OwnBlocks,
    words: &Words<'_>,
    ctx: &AreaContext<'_>,
    actions: &mut Vec<Action>,
) {
    if ctx.state.project.is_none() {
        state_view(
            ui,
            ViewState::Empty {
                title: &words.t("blocks.no_project"),
                hint: &words.t("blocks.no_project_hint"),
                action: None,
            },
        );
        return;
    }
    if ctx.blocks.is_empty() {
        let shown = state_view(
            ui,
            ViewState::Empty {
                title: &words.t("blocks.not_read"),
                hint: &words.t("blocks.not_read_hint"),
                action: Some(&words.t("blocks.read_again")),
            },
        );
        if shown.action {
            actions.push(Action::ReadAgain);
        }
        return;
    }
    let approved = is_approved(ctx);
    if !approved {
        // The card above every area offers to approve the project.
        widgets::marked(ui, &words.t("blocks.read_only"), Sign::Hint);
    }
    let field = ui.add(
        line_field(&mut own_blocks.query)
            .id_salt("easylabs.library.blocks.search")
            .hint_text(words.t("blocks.search_hint"))
            .desired_width(f32::INFINITY),
    );
    a11y::name(ui.ctx(), field.id, &words.t("blocks.search_name"), None);

    let shared = shared_titles(ctx.blocks, words.language());
    let mut shown = 0;
    for part in Group::ALL {
        let own = part == Group::Own;
        let group = listed(ctx.blocks, part, &own_blocks.query, words);
        shown += group.len();
        let nothing_own = own && !ctx.blocks.iter().any(is_own);
        if group.is_empty() && !nothing_own {
            continue;
        }
        let heading = words.f(part.heading(), &[("count", &group.len().to_string())]);
        if own && approved {
            let new = words.t("new_block.button");
            if widgets::subheading_with_button(ui, &heading, &new).clicked() {
                actions.push(Action::AskNew);
            }
        } else {
            widgets::subheading(ui, &heading);
        }
        if nothing_own {
            widgets::quiet(ui, &words.t("blocks.none_own"));
        }
        for block in group {
            let selected = own_blocks.selected.as_ref() == Some(&block.spec.id);
            let row = ui.selectable_label(selected, row(words, block, &shared));
            // Also the chosen one: in a narrow window that is the way to its details.
            if row.clicked() {
                if own_blocks.in_tabs && row.has_focus() {
                    // The details take the place of the list, and the keyboard goes on there.
                    ui.memory_mut(|memory| memory.request_focus(title_id()));
                }
                actions.push(Action::Select(block.spec.id.clone()));
            }
        }
    }
    if shown == 0 {
        widgets::quiet(ui, &words.t("blocks.nothing_found"));
    }
}

#[cfg(test)]
mod tests {
    use super::{Group, listed};
    use crate::UiTexts;
    use crate::areas::library::words::Words;
    use easylabs_api::{BlockKind, BlockSpec};
    use easylabs_i18n::Language;
    use easylabs_workbench::{Acceptance, BlockInfo, BlockTexts, LocalizedText};
    use std::path::PathBuf;

    /// A built-in block with a name in each language.
    fn block(id: &str, kind: BlockKind, en: &str, de: &str) -> BlockInfo {
        BlockInfo {
            spec: BlockSpec::native(id, kind, en, "What it does."),
            texts: Some(BlockTexts {
                title: LocalizedText {
                    en: en.to_owned(),
                    de: de.to_owned(),
                },
                ..BlockTexts::default()
            }),
            acceptance: Acceptance::NotChecked,
            file: None,
            refuses_tokens: false,
        }
    }

    /// Whoever looks for a block looks for its name: the order follows what is on screen, in both
    /// languages, and what a training needs does not stand among the blocks of a model.
    #[test]
    fn the_blocks_stand_by_name_and_those_of_a_training_apart() {
        let mut own = block("my.loss", BlockKind::Loss, "Mine", "Mine");
        own.file = Some(PathBuf::from("blocks/my.loss.formula"));
        let blocks = [
            own,
            block("std.add", BlockKind::Layer, "Add", "plus"),
            block("std.adamw", BlockKind::Optimizer, "AdamW", "AdamW"),
            block("std.constant", BlockKind::Schedule, "Constant", "Steady"),
            block("std.cosine", BlockKind::Schedule, "Cosine", "Falling"),
            block("std.gelu", BlockKind::Layer, "GELU", "GELU"),
            block("std.head", BlockKind::Layer, "Output", "Answer"),
        ];
        for (language, models, training) in [
            (
                Language::En,
                ["std.add", "std.gelu", "std.head"],
                ["std.adamw", "std.constant", "std.cosine"],
            ),
            (
                Language::De,
                ["std.head", "std.gelu", "std.add"],
                ["std.adamw", "std.cosine", "std.constant"],
            ),
        ] {
            let window = UiTexts::new(language).unwrap();
            let words = Words::new(&window).unwrap();
            let ids = |part: Group, query: &str| -> Vec<String> {
                let listed = listed(&blocks, part, query, &words);
                listed.iter().map(|one| one.spec.id.to_string()).collect()
            };
            assert_eq!(ids(Group::Own, ""), ["my.loss"]);
            assert_eq!(ids(Group::Models, ""), models, "{language:?}");
            assert_eq!(ids(Group::Training, ""), training, "{language:?}");
            assert_eq!(ids(Group::Models, "gelu"), ["std.gelu"]);
            assert!(ids(Group::Training, "gelu").is_empty());
        }
    }
}
