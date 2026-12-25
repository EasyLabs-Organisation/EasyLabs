//! The command palette (Ctrl+K): every action, every block that can become a node, and the
//! settings of the view, found by a few letters in the language of the window or in
//! English. Before anything is typed it offers a few things that can be done now, those done
//! last first. Up and Down choose, Enter runs, Escape closes. An entry that cannot run now
//! says why.

use super::view_controls::SettingChoice;
use crate::UiTexts;
use easylabs_egui_kit::{a11y, dialog_frame, line_field, page, theme_of};
use easylabs_ir::BlockId;
use easylabs_workbench::{
    ActionId, Availability, Msg, PaletteEntry, PaletteTarget, RecentActions, rank,
};
use egui::accesskit::Role as A11yRole;
use egui::{
    Context, Id, Key, Label, Modifiers, RichText, ScrollArea, TextStyle, TextWrapMode, Ui,
    WidgetText,
};

/// The room a dialog keeps above and below: its margin and its distance to the edge.
const DIALOG_ROOM: f32 = 24.0;

/// The palette shows at least this much of its list.
const MIN_LIST: f32 = 60.0;

/// How many lines it offers before anything is typed: few enough to read them all.
const START_LINES: usize = 8;

/// What an entry of the palette does.
#[derive(Debug, Clone, PartialEq)]
pub enum PaletteChoice {
    /// Runs an action.
    Action(ActionId),
    /// Adds a node of a block.
    Block(BlockId),
    /// Changes a setting of the view.
    Setting(SettingChoice),
}

/// One line of the palette, ready to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct PaletteItem {
    /// What it does.
    pub choice: PaletteChoice,
    /// The title in the language of the window.
    pub title: String,
    /// Its keys, as people read them; may be empty.
    pub keys: String,
    /// Why it cannot run now, if it cannot.
    pub reason: Option<String>,
    /// How well it fits the query.
    score: i32,
}

/// The state of the open palette.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaletteState {
    /// What is typed.
    pub query: String,
    /// The line chosen with Up and Down.
    pub selected: usize,
    /// The search field still has to take the keyboard focus.
    pub focus_pending: bool,
    /// The line the list was last scrolled to; it scrolls again only when another line is
    /// chosen, so that the wheel can move the list freely.
    pub scrolled_to: Option<usize>,
    /// The id of the search field, from the frame before.
    pub field: Option<Id>,
    /// The chosen line as it was last said to a screen reader; none before the first frame.
    said: Option<String>,
}

impl PaletteState {
    /// A palette that just opened: empty, the first line chosen, the field about to take
    /// the focus.
    pub fn opened() -> Self {
        Self {
            query: String::new(),
            selected: 0,
            focus_pending: true,
            scrolled_to: None,
            field: None,
            said: None,
        }
    }
}

/// What the palette asks for after a frame.
#[derive(Debug, Clone, PartialEq)]
pub enum PaletteOutcome {
    /// Nothing; it stays open.
    Stay,
    /// Close it.
    Close,
    /// Close it and do this.
    Run(PaletteChoice),
    /// The chosen entry cannot run; say why and stay open.
    Refused(String),
}

/// The lines of the palette for `query`: the actions and blocks of `entries` and the
/// settings of the view, the best fit first. For an empty `query` only the first few that can run
/// now.
pub fn palette_items(
    query: &str,
    entries: &[PaletteEntry],
    texts: &UiTexts,
    recent: &RecentActions,
) -> Vec<PaletteItem> {
    let mut items: Vec<PaletteItem> = rank(
        query,
        entries,
        texts.actions_english(),
        texts.actions(),
        recent,
    )
    .into_iter()
    .filter_map(|hit| {
        let entry = entries.iter().find(|entry| entry.target == hit.id)?;
        let choice = match &entry.target {
            PaletteTarget::Action(action) => PaletteChoice::Action(*action),
            PaletteTarget::AddBlock(block) => PaletteChoice::Block(block.clone()),
        };
        let keys: Vec<String> = entry
            .shortcuts
            .iter()
            .map(|chord| texts.key_label(chord))
            .collect();
        Some(PaletteItem {
            choice,
            title: entry.title.render(texts.actions()),
            keys: keys.join(", "),
            reason: match &entry.availability {
                Availability::Enabled => None,
                Availability::Disabled(reason) => Some(texts.msg(reason)),
            },
            score: hit.score,
        })
    })
    .collect();

    // The settings are ranked like actions; each stands in for one action as its target,
    // because the palette of the workbench has no target for a setting yet.
    let choices = SettingChoice::all();
    let stand_ins = ActionId::all();
    let setting_entries: Vec<PaletteEntry> = choices
        .iter()
        .zip(&stand_ins)
        .map(|(choice, stand_in)| PaletteEntry {
            target: PaletteTarget::Action(*stand_in),
            title: Msg::new(choice.key()),
            english_title: Msg::new(choice.key()),
            words: Some(Msg::new("palette.setting_words")),
            keywords: Vec::new(),
            availability: Availability::Enabled,
            shortcuts: Vec::new(),
        })
        .collect();
    let no_recent = RecentActions::new(0);
    let settings = rank(
        query,
        &setting_entries,
        texts.shell_english(),
        texts.shell(),
        &no_recent,
    );
    for hit in settings {
        let PaletteTarget::Action(stand_in) = hit.id else {
            continue;
        };
        let Some(index) = stand_ins.iter().position(|known| *known == stand_in) else {
            continue;
        };
        if let Some(choice) = choices.get(index) {
            items.push(PaletteItem {
                choice: PaletteChoice::Setting(*choice),
                title: texts.text(&choice.key()),
                keys: String::new(),
                reason: None,
                score: hit.score,
            });
        }
    }
    // Stable: between equal fits the actions stay first, in their own order.
    items.sort_by_key(|item| std::cmp::Reverse(item.score));
    if query.trim().is_empty() {
        let itself = PaletteChoice::Action(ActionId::OpenPalette);
        items.retain(|item| item.reason.is_none() && item.choice != itself);
        items.truncate(START_LINES);
    }
    items
}

/// Draws the palette over the window and handles its keys.
pub fn palette_ui(
    ctx: &Context,
    state: &mut PaletteState,
    items: &[PaletteItem],
    texts: &UiTexts,
) -> PaletteOutcome {
    let mut outcome = PaletteOutcome::Stay;
    let last = items.len().saturating_sub(1);
    // Enter runs the chosen line while the search field has the focus (or nothing has); a
    // line that has the focus, reached with Tab, takes Enter itself, like any button.
    let focused = ctx.memory(|memory| memory.focused());
    let in_field = focused.is_none() || focused == state.field;
    let (up, down, enter) = ctx.input_mut(|input| {
        (
            input.consume_key(Modifiers::NONE, Key::ArrowUp),
            input.consume_key(Modifiers::NONE, Key::ArrowDown),
            in_field && input.consume_key(Modifiers::NONE, Key::Enter),
        )
    });
    if up {
        state.selected = state.selected.saturating_sub(1);
    }
    if down {
        state.selected = (state.selected + 1).min(last);
    }
    state.selected = state.selected.min(last);
    say_chosen(ctx, state, items, texts);
    if enter && let Some(item) = items.get(state.selected) {
        outcome = choose(item);
    }

    // Closer to its content than a question, which has less to show: the list needs the height.
    let kit = theme_of(ctx);
    let frame = dialog_frame(ctx).inner_margin(kit.margin(kit.metrics().gap_m));
    let modal = egui::Modal::new(Id::unique("easylabs.palette")).frame(frame);
    let modal = modal.show(ctx, |ui| {
        ui.set_width(easylabs_egui_kit::fit::dialog_width(ctx, 520.0));
        let title = texts.text("palette.title");
        a11y::named_scope(ui, A11yRole::Dialog, &title, None, |ui| {
            ui.add(Label::new(RichText::new(&title).strong()).selectable(false));
            let search = texts.text("palette.search");
            let field = ui.add(
                line_field(&mut state.query)
                    .id_salt("easylabs.palette.query")
                    .hint_text(texts.text("palette.ask"))
                    .desired_width(f32::INFINITY),
            );
            state.field = Some(field.id);
            // A hint is not a name: the field is named by what it searches.
            a11y::name(ctx, field.id, &search, None);
            if state.focus_pending {
                field.request_focus();
                state.focus_pending = false;
            }
            if field.changed() {
                state.selected = 0;
                state.scrolled_to = None;
            }
            ui.separator();
            if items.is_empty() {
                ui.label(nothing_found(&state.query, texts));
                return None;
            }
            if !state.query.trim().is_empty() {
                return list(ui, state, items, texts, 0.0);
            }
            let more = texts.text("palette.type_to_find");
            let room = ui.available_width();
            let lines = WidgetText::from(more.as_str()).into_galley(
                ui,
                Some(TextWrapMode::Wrap),
                room,
                TextStyle::Body,
            );
            let below = lines.size().y + ui.spacing().item_spacing.y;
            let clicked = list(ui, state, items, texts, below);
            page::hint(ui, &more);
            clicked
        })
        .inner
    });
    if let Some(item) = modal.inner.and_then(|index| items.get(index)) {
        outcome = choose(item);
    }
    if modal.should_close() && outcome == PaletteOutcome::Stay {
        outcome = PaletteOutcome::Close;
    }
    outcome
}

/// Says the chosen line to a screen reader when another one is chosen, with Up and Down or by
/// what is typed: the keyboard stays in the search field, so nothing else tells what Enter
/// runs. The palette that just opened is silent: its field is read then. Why a line cannot run
/// is said once Enter asks for it.
fn say_chosen(ctx: &Context, state: &mut PaletteState, items: &[PaletteItem], texts: &UiTexts) {
    let line = match items.get(state.selected) {
        Some(item) => item.title.clone(),
        None => nothing_found(&state.query, texts),
    };
    if state.said.as_ref() == Some(&line) {
        return;
    }
    if state.said.is_some() {
        a11y::announce(ctx, line.clone());
    }
    state.said = Some(line);
}

/// That no line fits `query`.
fn nothing_found(query: &str, texts: &UiTexts) -> String {
    texts.format("palette.nothing", &[("query", query.trim())])
}

fn choose(item: &PaletteItem) -> PaletteOutcome {
    match &item.reason {
        Some(reason) => PaletteOutcome::Refused(format!("{}: {reason}", item.title)),
        None => PaletteOutcome::Run(item.choice.clone()),
    }
}

/// The lines; the index of the one clicked, if any. They leave `below` points of the window for
/// what stands under them.
fn list(
    ui: &mut Ui,
    state: &mut PaletteState,
    items: &[PaletteItem],
    texts: &UiTexts,
    below: f32,
) -> Option<usize> {
    let mut clicked = None;
    let setting = texts.text("palette.setting");
    // At most 360 points, and in a low window only what the window has left after the title
    // and the field, the margins of the dialog and its distance to the edges.
    let used = ui.cursor().top() - ui.min_rect().top();
    let left = ui.ctx().content_rect().height() - used - 2.0 * DIALOG_ROOM - below;
    ScrollArea::vertical()
        .id_salt("easylabs.palette.list")
        .max_height(left.clamp(MIN_LIST, 360.0))
        .show(ui, |ui| {
            for (index, item) in items.iter().enumerate() {
                let chosen = index == state.selected;
                let mut right = item.keys.clone();
                if matches!(item.choice, PaletteChoice::Setting(_)) {
                    right = setting.clone();
                }
                let button = egui::Button::selectable(chosen, item.title.as_str())
                    .right_text(RichText::new(right).weak());
                let response = ui.add_enabled(item.reason.is_none(), button);
                if chosen && state.scrolled_to != Some(index) {
                    response.scroll_to_me(None);
                    state.scrolled_to = Some(index);
                }
                if response.clicked() {
                    clicked = Some(index);
                }
                if let Some(reason) = &item.reason {
                    ui.add(Label::new(RichText::new(reason).weak().small()).wrap());
                }
            }
        });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_i18n::Language;
    use easylabs_workbench::{
        ActionFacts, ActionRegistry, AppState, Arrangement, ShortcutSettings, palette_entries,
    };

    fn items(query: &str, language: Language) -> Vec<PaletteItem> {
        let registry = ActionRegistry::standard().unwrap();
        let keymap = registry.keymap(&ShortcutSettings::default());
        let state = AppState::new(Arrangement::Simple);
        let entries = palette_entries(
            &registry,
            &keymap,
            &state,
            &ActionFacts::default(),
            &[],
            language,
        );
        let texts = UiTexts::new(language).unwrap();
        palette_items(query, &entries, &texts, &RecentActions::new(8))
    }

    #[test]
    fn settings_are_found_beside_actions() {
        let found = items("dark", Language::En);
        assert!(found.iter().any(|item| item.choice
            == PaletteChoice::Setting(SettingChoice::Theme(
                easylabs_workbench::ThemeChoice::Dark
            ))));
        let found = items("hell", Language::De);
        assert!(
            found.iter().any(|item| item.title == "Aussehen: Hell"),
            "{:?}",
            found.iter().map(|item| &item.title).collect::<Vec<_>>()
        );
    }

    /// Without a project most actions cannot run; the list a person sees first holds none of them.
    #[test]
    fn before_anything_is_typed_there_are_a_few_lines_that_can_run() {
        for language in [Language::En, Language::De] {
            for query in ["", "  "] {
                let offered = items(query, language);
                assert!(!offered.is_empty() && offered.len() <= START_LINES);
                for item in offered {
                    assert_eq!(item.reason, None, "{}", item.title);
                    assert_ne!(item.choice, PaletteChoice::Action(ActionId::OpenPalette));
                }
            }
        }
    }

    #[test]
    fn an_action_that_cannot_run_says_why() {
        let found = items("close project", Language::En);
        let close = found
            .iter()
            .find(|item| item.choice == PaletteChoice::Action(ActionId::CloseProject))
            .unwrap();
        assert!(close.reason.is_some());
        assert!(matches!(choose(close), PaletteOutcome::Refused(_)));
    }
}
