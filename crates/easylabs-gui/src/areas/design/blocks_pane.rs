//! The pane Block search: the blocks of the project that passed their check, sorted by what
//! they are for, searched, and put into the graph with a click or Enter. Once a project has
//! formulas or scripts they can be filtered by where they come from.

use super::forms::{block_summary, block_title, shared_titles};
use super::look::{self, caption, one_row, quiet, source_key, tag, tag_key, tag_width};
use super::session::Session;
use super::{DesignArea, Open, expert};
use crate::UiTexts;
use crate::areas::train::more_nodes_way;
use crate::areas::{AreaContext, ShellRequest};
use easylabs_api::{BlockKind, InputSource};
use easylabs_egui_kit::{Severity, focus, line_field, message_card, theme};
use easylabs_graph_model::{CanvasPoint, EditError};
use easylabs_graph_view::BlockTag;
use easylabs_ir::BlockId;
use easylabs_theme::Role;
use easylabs_workbench::{Acceptance, ActionId, Area, BlockInfo};
use egui::{
    Align, Key, Label, Layout, Rect, RichText, ScrollArea, Sense, TextStyle, TextWrapMode, Ui,
    WidgetInfo, WidgetText, pos2, vec2,
};
use std::collections::BTreeSet;

/// Which blocks the search shows by where they come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    /// Every block.
    #[default]
    All,
    /// Blocks built into EasyLabs.
    Rust,
    /// Blocks written as a formula.
    Formula,
    /// Blocks written as a script.
    Script,
}

impl Filter {
    const ALL: [Self; 4] = [Self::All, Self::Rust, Self::Formula, Self::Script];

    fn key(self) -> &'static str {
        match self {
            Self::All => "design.blocks.filter_all",
            Self::Rust => "design.tag.rust",
            Self::Formula => "design.tag.formula",
            Self::Script => "design.tag.script",
        }
    }

    fn admits(self, tag: BlockTag) -> bool {
        match self {
            Self::All => true,
            Self::Rust => tag == BlockTag::Rust,
            Self::Formula => tag == BlockTag::Formula,
            Self::Script => tag == BlockTag::Script,
        }
    }
}

/// The groups of the block search, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    /// Where the data comes in.
    Data,
    /// What works on it.
    Process,
    /// What keeps the training steady.
    Steady,
    /// What chooses and weighs experts.
    Experts,
    /// What makes the answer.
    Output,
    /// Blocks of the project: variants and own blocks.
    Own,
}

/// The built-in blocks with their group, in the order they are shown. Each has a short line
/// `design.block_line.<name>` that says what it is for.
static KNOWN: [(&str, Group); 18] = [
    ("std.input_ids", Group::Data),
    ("std.embedding", Group::Data),
    ("std.tied_embedding", Group::Data),
    ("std.position", Group::Data),
    ("std.rope", Group::Data),
    ("std.linear", Group::Process),
    ("std.gelu", Group::Process),
    ("std.attention", Group::Process),
    ("std.grouped_attention", Group::Process),
    ("std.ffn", Group::Process),
    ("std.swiglu", Group::Process),
    ("std.layernorm", Group::Steady),
    ("std.rmsnorm", Group::Steady),
    ("std.add", Group::Steady),
    ("std.moe_router", Group::Experts),
    ("std.moe_scale", Group::Experts),
    ("std.head", Group::Output),
    ("std.tied_head", Group::Output),
];

/// The place of `block` in [`KNOWN`].
fn known(block: &BlockInfo) -> Option<usize> {
    let id = block.spec.id.as_str();
    KNOWN.iter().position(|(known, _)| *known == id)
}

impl Group {
    const ALL: [Self; 6] = [
        Self::Data,
        Self::Process,
        Self::Steady,
        Self::Experts,
        Self::Output,
        Self::Own,
    ];

    /// The group of `block`. A built-in block that is not in the table counts as data if it
    /// reads the batch, else as something that works on it.
    fn of(block: &BlockInfo) -> Self {
        let mut inputs = block.spec.inputs.iter();
        if block.spec.origin.is_some() || block.file.is_some() {
            Self::Own
        } else if let Some((_, group)) = known(block).and_then(|place| KNOWN.get(place)) {
            *group
        } else if inputs.any(|input| input.source == InputSource::Batch) {
            Self::Data
        } else {
            Self::Process
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Data => "design.blocks.group_data",
            Self::Process => "design.blocks.group_process",
            Self::Steady => "design.blocks.group_steady",
            Self::Experts => "design.blocks.group_experts",
            Self::Output => "design.blocks.group_output",
            Self::Own => "design.blocks.group_own",
        }
    }
}

/// Where `block` stands in the list: in its group as the table has them, the others behind
/// those by their title.
fn place_of(block: &BlockInfo, texts: &UiTexts) -> (Group, usize, String) {
    let place = known(block).unwrap_or(KNOWN.len());
    let title = block_title(block, texts.language());
    (Group::of(block), place, title)
}

/// What a built-in block is for, in a few words.
fn line_of(block: &BlockInfo, texts: &UiTexts) -> Option<String> {
    let (id, _) = KNOWN.get(known(block)?)?;
    let name = id.strip_prefix("std.")?;
    Some(texts.text(&format!("design.block_line.{name}")))
}

/// What the block search keeps between frames.
#[derive(Debug, Default)]
pub struct BlockSearch {
    /// What is searched for.
    pub query: String,
    /// Which blocks are shown by their source.
    pub filter: Filter,
    /// Whether the search field takes the focus in the next frame.
    pub focus_search: bool,
    /// Where the next block goes, if the canvas said so.
    pub insert_at: Option<CanvasPoint>,
    /// Why the last block could not be put in.
    pub refused: Option<EditError>,
}

impl BlockSearch {
    /// Gives the search field the focus; the next block goes to `at` if given.
    pub fn open_for(&mut self, at: Option<CanvasPoint>) {
        self.focus_search = true;
        self.insert_at = at;
    }

    /// The status of the pane: how many blocks there are. The number alone fits a narrow
    /// column; the pane is called "Blocks" already.
    pub fn status(&self, session: &Session) -> String {
        let count = session
            .blocks
            .values()
            .filter(|block| insertable(block))
            .count();
        count.to_string()
    }
}

/// Whether a block can be put into a graph: a layer that passed its check.
pub fn insertable(block: &BlockInfo) -> bool {
    block.spec.kind == BlockKind::Layer && matches!(block.acceptance, Acceptance::Passed { .. })
}

/// Whether `block` matches `query` (title, id, short line or summary, ignoring case).
fn matches(block: &BlockInfo, query: &str, texts: &UiTexts) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let language = texts.language();
    [
        block_title(block, language),
        block.spec.id.as_str().to_owned(),
        line_of(block, texts).unwrap_or_default(),
        block_summary(block, language),
    ]
    .iter()
    .any(|text| text.to_lowercase().contains(&query))
}

impl DesignArea {
    /// Draws the pane Block search.
    pub(super) fn blocks_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let kit = theme(ui);
        let metrics = *kit.metrics();
        let ready = matches!(self.open, Open::Ready(_));
        let blocks: Vec<BlockInfo> = match &self.open {
            Open::Ready(session) => session
                .blocks
                .values()
                .filter(|b| insertable(b))
                .cloned()
                .collect(),
            _ => ctx
                .blocks
                .iter()
                .filter(|b| insertable(b))
                .cloned()
                .collect(),
        };
        // A project of built-in blocks alone has nothing to filter.
        let kind = |block: &BlockInfo| BlockTag::of_source(&block.spec.source);
        let filters = expert(ctx) || blocks.iter().any(|block| kind(block) != BlockTag::Rust);
        if !filters {
            self.search.filter = Filter::All;
        }
        let mut chosen: Option<BlockId> = None;
        let mut own_block = false;
        ScrollArea::vertical()
            .id_salt("design_blocks")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(metrics.gap_xs);
                let field = ui.add(
                    line_field(&mut self.search.query)
                        .hint_text(texts.text("design.blocks.search_hint"))
                        .desired_width(f32::INFINITY),
                );
                easylabs_egui_kit::a11y::name(
                    ui.ctx(),
                    field.id,
                    &texts.text("design.blocks.search"),
                    None,
                );
                if std::mem::take(&mut self.search.focus_search) {
                    field.request_focus();
                }
                let enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                if filters {
                    ui.add_space(metrics.gap_xs);
                    ui.horizontal_wrapped(|ui| {
                        for filter in Filter::ALL {
                            let label = texts.text(filter.key());
                            let picked = self.search.filter == filter;
                            if ui.selectable_label(picked, label).clicked() {
                                self.search.filter = filter;
                            }
                        }
                    });
                }
                if let Some(error) = &self.search.refused {
                    let presented = easylabs_workbench::present_edit_error(error);
                    let shown = look::render(&presented, texts.language());
                    let mut content = easylabs_egui_kit::CardContent {
                        severity: Severity::Warning,
                        title: texts.text("design.blocks.refused"),
                        what: shown.what,
                        why: shown.why,
                        fix: shown.fix,
                        code: error.code().to_owned(),
                        technical: look::safe(&error.to_string()),
                        actions: vec![texts.text("design.dismiss")],
                    };
                    if let EditError::TooManyNodes { maximum } = error
                        && let Some(open) = &ctx.state.project
                    {
                        content.fix = more_nodes_way(*maximum, &open.info, ctx);
                    }
                    if ui
                        .push_id("design_refused", |ui| message_card(ui, &content))
                        .inner
                        == Some(0)
                    {
                        self.search.refused = None;
                    }
                }
                let mut shown: Vec<&BlockInfo> = blocks
                    .iter()
                    .filter(|block| self.search.filter.admits(kind(block)))
                    .filter(|block| matches(block, &self.search.query, texts))
                    .collect();
                shown.sort_by_cached_key(|block| place_of(block, texts));
                if enter && let Some(first) = shown.first() {
                    chosen = Some(first.spec.id.clone());
                }
                if blocks.is_empty() {
                    ui.add_space(metrics.gap_s);
                    quiet(ui, &texts.text("design.blocks.none"));
                } else if shown.is_empty() {
                    ui.add_space(metrics.gap_s);
                    quiet(ui, &texts.text("design.blocks.no_match"));
                    if ui.button(texts.text("design.blocks.clear")).clicked() {
                        self.search.query.clear();
                        self.search.filter = Filter::All;
                    }
                }
                let with_tags = tags_fit(ui, &blocks, texts);
                let shared = shared_titles(&blocks, texts.language());
                for group in Group::ALL {
                    let members: Vec<&&BlockInfo> = shown
                        .iter()
                        .filter(|block| Group::of(block) == group)
                        .collect();
                    if members.is_empty() {
                        continue;
                    }
                    ui.add_space(metrics.gap_s);
                    caption(ui, &texts.text(group.key()), Some(members.len()));
                    ui.push_id(group.key(), |ui| {
                        for block in members {
                            if block_row(ui, block, ready, with_tags, &shared, texts) {
                                chosen = Some(block.spec.id.clone());
                            }
                        }
                    });
                }
                ui.add_space(metrics.gap_m);
                own_block = ui.button(texts.text("design.blocks.own")).clicked();
                quiet(ui, &texts.text("design.blocks.own_hint"));
            });
        if own_block {
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Library)));
        }
        if let Some(block) = chosen
            && ready
        {
            let at = self.search.insert_at.take();
            self.insert_block(&block, at, ctx);
        }
    }
}

/// The room a row has for its title and its tag: it is inset by a small gap.
fn title_room(ui: &Ui) -> f32 {
    ui.available_width() - 2.0 * theme(ui).metrics().gap_xs
}

/// The tag of a formula or a script; a built-in block has none, since most blocks are that.
fn tag_text(block: &BlockInfo, texts: &UiTexts) -> Option<String> {
    let kind = BlockTag::of_source(&block.spec.source);
    (kind != BlockTag::Rust).then(|| texts.text(tag_key(kind)))
}

/// How wide the title of a block is on one line, and how much its tag `tag` takes after it.
fn title_and_tag(ui: &Ui, block: &BlockInfo, tag: &str, texts: &UiTexts) -> (f32, f32) {
    let title = one_row(ui, block_title(block, texts.language()), TextStyle::Body);
    let gap = ui.spacing().item_spacing.x;
    (title.size().x, gap + tag_width(ui, tag))
}

/// Whether the rows of the list show their tags. The title matters more than the tag: where
/// one that fits on a line would need a second one to make room for its tag, no row has a tag. A
/// tag that is missing at one formula alone would seem to say something about that block.
fn tags_fit(ui: &Ui, blocks: &[BlockInfo], texts: &UiTexts) -> bool {
    let room = title_room(ui);
    blocks.iter().all(|block| {
        tag_text(block, texts).is_none_or(|tag| {
            let (title, tag) = title_and_tag(ui, block, &tag, texts);
            title > room || title + tag <= room
        })
    })
}

/// One block as a row: its title and, if the list shows them, its tag; below it, small, what it
/// is for, or, for a block of the project whose title is one of the `shared`, its id. Nothing is
/// cut: what is too long for the list goes on in a second line. The tip and the description say
/// more, and where the block comes from. `true` when it was chosen.
fn block_row(
    ui: &mut Ui,
    block: &BlockInfo,
    enabled: bool,
    with_tag: bool,
    shared: &BTreeSet<String>,
    texts: &UiTexts,
) -> bool {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let title = block_title(block, texts.language());
    let shown_tag = tag_text(block, texts).filter(|tag| {
        let (title, tag) = title_and_tag(ui, block, tag, texts);
        with_tag && title + tag <= title_room(ui)
    });
    let kind = source_key(BlockTag::of_source(&block.spec.source));
    let source = texts.format("design.blocks.source", &[("source", &texts.text(kind))]);
    let about = format!("{}\n{source}", block_summary(block, texts.language()));
    let room = title_room(ui);
    let laid_out = |text: String, style: TextStyle, role: Role| {
        let text = WidgetText::from(RichText::new(text).color(kit.color(role)));
        text.into_galley(ui, Some(TextWrapMode::Wrap), room, style)
    };
    let role = if enabled { Role::Text } else { Role::TextMuted };
    let words = laid_out(title.clone(), TextStyle::Body, role);
    let id = (Group::of(block) == Group::Own && shared.contains(&title))
        .then(|| look::safe(block.spec.id.as_str()));
    let named = id
        .as_ref()
        .map_or_else(|| title.clone(), |id| format!("{title} ({id})"));
    let line = line_of(block, texts).or(id);
    let line = line.map(|line| laid_out(line, TextStyle::Small, Role::TextMuted));
    let words_height = words.size().y;
    let line_height = line.as_ref().map_or(0.0, |line| line.size().y);
    let height = metrics
        .min_interactive
        .max(kit.fonts().body * 1.9)
        .max(words_height + line_height + 2.0 * metrics.gap_xs);
    let width = ui.available_width();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let name = texts.format("design.blocks.insert", &[("block", &named)]);
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, &name));
    easylabs_egui_kit::a11y::name(ui.ctx(), response.id, &name, Some(&about));
    let response = response.on_hover_text(&about);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, kit.corner(metrics.radius_s), kit.color(Role::HoverBg));
    }
    if response.has_focus() {
        focus::paint_ring(ui.painter(), &kit, rect);
    }
    let top = rect.center().y - (words_height + line_height) / 2.0;
    let strip = |top: f32, height: f32| {
        let center = pos2(rect.center().x, top + height / 2.0);
        let size = vec2(room, height + metrics.gap_xs);
        egui::UiBuilder::new()
            .max_rect(Rect::from_center_size(center, size))
            .layout(Layout::left_to_right(Align::Center))
    };
    let mut row = ui.new_child(strip(top, words_height));
    row.add(Label::new(words).selectable(false));
    if let Some(text) = shown_tag {
        row.with_layout(Layout::right_to_left(Align::Center), |ui| tag(ui, &text));
    }
    if let Some(line) = line {
        let mut below = ui.new_child(strip(top + words_height, line_height));
        below.add(Label::new(line).selectable(false));
    }
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::KNOWN;
    use crate::UiTexts;
    use easylabs_i18n::Language;
    use std::collections::BTreeSet;

    /// Every layer that comes with EasyLabs stands in the table with its group, and has a short
    /// line in both languages.
    #[test]
    fn the_list_knows_every_built_in_layer() {
        let blocks = include_str!("../../../../easylabs-std/texts/blocks.en.json");
        let blocks: serde_json::Value = serde_json::from_str(blocks).unwrap();
        let layers: BTreeSet<&str> = blocks["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|block| block["kind"] == "layer")
            .filter_map(|block| block["id"].as_str())
            .collect();
        let known: BTreeSet<&str> = KNOWN.iter().map(|(id, _)| *id).collect();
        assert_eq!(known, layers);
        assert_eq!(known.len(), KNOWN.len(), "each stands there once");
        for language in [Language::En, Language::De] {
            let texts = UiTexts::new(language).unwrap();
            for id in &known {
                let name = id.trim_start_matches("std.");
                let line = texts.text(&format!("design.block_line.{name}"));
                assert!(!line.contains("block_line"), "{language:?}: {line}");
            }
        }
    }
}
