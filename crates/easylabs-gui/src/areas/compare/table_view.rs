//! The pane with the table of runs: search, filter, sort by a column, choose runs by their
//! check box, and go on to evaluate them. Every control is reached with Tab and used with
//! Space or Enter; within the rows only the check boxes take the focus, so Tab goes from one
//! run to the next.
//!
//! Where the pane is wide enough, the runs stand in a table under buttons that sort by their
//! column. Where it is not, the columns that say least leave first ([`leaving`]). Where the
//! others have no room either, each run takes two lines, its name and state above, the rest
//! below, and the same sort buttons stand in a row above the runs. Nothing runs out of the
//! pane at any width.
//!
//! The simple view has the columns that tell the runs apart, that of the variant where there is
//! room for it, the expert view all of them. What is copied has every column in both.

use super::numbers::{NonFinite, decimals_of, fixed, full, whole};
use super::style::{SeriesLook, sample};
use super::text::{outside, run_name};
use crate::names::ListedRuns;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{
    ActionButton, Icon, Sign, a11y, fit, icon, line_field, menu_item, more_menu, page, sign,
    small_button, theme,
};
use easylabs_i18n::Language;
use easylabs_ir::RunStatus;
use easylabs_theme::Role;
use easylabs_workbench::{
    Arrangement, RunColumn, RunFilter, RunId, RunRow, RunState, RunTable, SortDirection,
};
use egui::accesskit::Role as A11yRole;
use egui::{
    Align, Label, Layout, Rect, RichText, ScrollArea, Sense, TextStyle, TextWrapMode, Ui,
    UiBuilder, Vec2, WidgetText, vec2,
};
use std::collections::BTreeMap;
use std::ops::Range;

/// What the person did in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Chose a run or took it out of the choice.
    Toggle(RunId),
    /// Asked for the evaluation of runs on data.
    Evaluate,
    /// Took every run out of the choice.
    Clear,
    /// Asked for the rows of the chosen runs as text.
    Copy,
    /// Asked for the runs again.
    Refresh,
    /// Asked to delete the chosen runs.
    Remove,
}

/// What the pane shows of the choice of runs, which the area keeps.
#[derive(Debug, Clone, Copy)]
pub struct Choice<'a> {
    /// What all the runs are called, whatever the filter leaves of them.
    pub names: &'a ListedRuns,
    /// The chosen runs, in the order they were chosen.
    pub runs: &'a [RunId],
    /// How the curves of the runs look that were prepared last; a run chosen since has none yet.
    pub looks: &'a BTreeMap<RunId, SeriesLook>,
    /// Whether the way into the evaluation takes the keyboard focus, for somebody who comes
    /// back from there.
    pub focus_evaluate: bool,
    /// Why the chosen runs cannot be deleted now, as the key of the reason; none if they can.
    pub removal_blocked: Option<&'static str>,
}

impl Choice<'_> {
    /// How the curve of `run` looks, if it is chosen and has one.
    fn look_of(&self, run: &RunId) -> Option<SeriesLook> {
        let look = self.looks.get(run).copied();
        look.filter(|_| self.runs.contains(run))
    }
}

/// All columns, in their order, with the keys of their titles. The variant is known only once
/// runs are compared; it stands at the end, so that nothing moves when it comes.
const COLUMNS: [(RunColumn, &str); 9] = [
    (RunColumn::Run, "compare.table.col_run"),
    (RunColumn::Status, "compare.table.col_status"),
    (RunColumn::Created, "compare.table.col_created"),
    (RunColumn::Graph, "compare.table.col_graph"),
    (RunColumn::Seed, "compare.figure.seed"),
    (RunColumn::Steps, "compare.table.col_steps"),
    (RunColumn::Loss, "compare.table.col_loss"),
    (RunColumn::Checkpoint, "compare.table.col_checkpoint"),
    (RunColumn::Variant, "compare.figure.variant"),
];

/// The columns that leave the table where the pane has no room for all of them, the first one
/// first. The simple view has few, and the legend of the curves says the variant as well.
fn leaving(view: Arrangement) -> &'static [RunColumn] {
    match view {
        Arrangement::Expert => &[RunColumn::Checkpoint, RunColumn::Graph, RunColumn::Created],
        Arrangement::Simple => &[RunColumn::Variant],
    }
}

/// Whether `table` has `column` in this view. When a run was created stands in its name, nearly
/// every run trains the same graph and has a checkpoint, and the legend of the curves says the
/// seed: these columns are for experts. The one of the variant is there while the chosen runs are
/// of several.
fn is_shown(column: RunColumn, view: Arrangement, table: &RunTable) -> bool {
    match column {
        RunColumn::Run | RunColumn::Status | RunColumn::Steps | RunColumn::Loss => true,
        RunColumn::Created | RunColumn::Graph | RunColumn::Seed | RunColumn::Checkpoint => {
            view == Arrangement::Expert
        }
        RunColumn::Variant => !table.variants().is_empty(),
    }
}

/// Whether `column` holds numbers, which stand flush right, one below the other.
fn is_number(column: RunColumn) -> bool {
    matches!(column, RunColumn::Seed | RunColumn::Steps | RunColumn::Loss)
}

/// How many lines of body text the search field is wide at most.
const SEARCH_LINES: f32 = 11.0;

/// For how many runs the pane asks for room while runs are compared; more of them scroll.
const RUNS_IN_VIEW: usize = 6;

/// From how many runs on the search and the filters are offered: fewer are seen at a glance.
const RUNS_FOR_SEARCH: usize = 8;

/// The key of the name of what the log of a run says.
pub fn status_key(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Incomplete => "run_state.incomplete",
        RunStatus::Finished => "run_state.finished",
        RunStatus::Failed => "run_state.failed",
        RunStatus::Cancelled => "run_state.cancelled",
    }
}

/// The sign of a state of a run: what it means at a glance, besides its colour.
fn state_sign(state: RunState) -> Sign {
    match state {
        RunState::Finished => Sign::Done,
        RunState::Running | RunState::Interrupted => Sign::Hint,
        RunState::Cancelled => Sign::Attention,
        RunState::Failed | RunState::Damaged => Sign::Problem,
    }
}

/// What `value` is if it is not a number, in words.
fn not_finite_text(value: f64, texts: &UiTexts) -> String {
    NonFinite::of(value)
        .map(|kind| texts.text(kind.key()))
        .unwrap_or_default()
}

/// A loss in words: the number with the `decimals` every loss of the table has, or what it is
/// if it is not one.
fn loss_text(value: f64, decimals: usize, texts: &UiTexts) -> String {
    fixed(value, decimals, texts.language()).unwrap_or_else(|| not_finite_text(value, texts))
}

/// The loss with every digit it has, or what it is if it is not a number.
fn full_loss(value: f64, texts: &UiTexts) -> String {
    full(value, texts.language()).unwrap_or_else(|| not_finite_text(value, texts))
}

/// The rows of the runs `chosen` as lines of cells with a tab between them, under a line with
/// the titles of all columns: the form a table of another program takes. The numbers have
/// every digit, and the time is the one the core wrote, in world time: the window shows the time
/// of the computer, and nothing in another program would say so.
pub fn copied(table: &RunTable, chosen: &[RunId], texts: &UiTexts) -> String {
    let titles: Vec<String> = COLUMNS.iter().map(|(_, key)| texts.text(key)).collect();
    let mut lines = vec![titles.join("\t")];
    for row in table.rows().iter().filter(|row| chosen.contains(&row.run)) {
        let cells: [String; COLUMNS.len()] = [
            outside(row.run.as_str()),
            texts.text(row.state.text_key()),
            outside(row.created_utc.as_deref().unwrap_or_default()),
            outside(row.graph.as_deref().unwrap_or_default()),
            seed_text(row),
            row.last_step
                .map(|step| step.to_string())
                .unwrap_or_default(),
            row.last_loss
                .map(|loss| full_loss(loss, texts))
                .unwrap_or_default(),
            texts.text(checkpoint_key(row.has_checkpoint)),
            variant_text(row, table),
        ];
        lines.push(cells.join("\t"));
    }
    lines.join("\n")
}

/// The key of the word for whether a run has a checkpoint.
fn checkpoint_key(has_checkpoint: bool) -> &'static str {
    if has_checkpoint {
        "compare.table.yes"
    } else {
        "compare.table.no"
    }
}

/// The seed of the run of `row`: a name rather than an amount, so its digits stand together.
fn seed_text(row: &RunRow) -> String {
    row.seed.map(|seed| seed.to_string()).unwrap_or_default()
}

/// What the variant of the run of `row` is called, if `table` knows of one.
fn variant_text(row: &RunRow, table: &RunTable) -> String {
    let variant = table.variants().get(&row.run);
    variant
        .map(|variant| variant.name.clone())
        .unwrap_or_default()
}

/// When a run was created, as people read a date and time, in the time of the computer
/// ([`UiTexts::moment`]). What is not a moment is shown as it is, made safe.
pub fn created_text(created_utc: &str, texts: &UiTexts) -> String {
    outside(&texts.moment(created_utc))
}

/// What the search looks through for the run of `row`, which is called `name` in the window: its
/// name, its time and its graph as the expert view shows them, and the name of its files, which
/// shows under the pointer. The simple view finds the runs of a day or of a graph as well. The
/// time as the core wrote it, in world time, is not among them: whoever types the time of a run
/// would find another one that shows a different time.
fn searched(row: &RunRow, name: &str, texts: &UiTexts) -> [String; 4] {
    [
        name.to_owned(),
        row.created_utc
            .as_deref()
            .map(|created| created_text(created, texts))
            .unwrap_or_default(),
        outside(row.graph.as_deref().unwrap_or_default()),
        outside(row.run.as_str()),
    ]
}

/// The texts of one run, ready to draw.
struct Cells {
    run: RunId,
    name: String,
    /// The name of the run in its files, where it is shown under another one.
    technical: Option<String>,
    state: RunState,
    state_text: String,
    /// Why the run is damaged and what helps, with the message of the core below, if it is.
    problem: Option<String>,
    created: String,
    graph: String,
    seed: String,
    steps: String,
    loss: String,
    /// The loss with every digit, which shows over the short one.
    full_loss: Option<String>,
    checkpoint: String,
    variant: String,
}

impl Cells {
    /// The texts of `row` of `table`, which is called `name` in the window and has its loss
    /// written with so many `decimals`.
    fn of(
        row: &RunRow,
        table: &RunTable,
        name: String,
        decimals: usize,
        ctx: &AreaContext<'_>,
    ) -> Self {
        let texts = ctx.texts;
        let language = texts.language();
        let technical = outside(row.run.as_str());
        Self {
            run: row.run.clone(),
            technical: (technical != name).then_some(technical),
            name,
            state: row.state,
            state_text: texts.text(row.state.text_key()),
            problem: row.problem.as_ref().map(|problem| {
                let explained = texts.explained(&problem.code);
                let said = outside(&format!("{}: {}", problem.code, problem.message));
                format!("{} {}\n{said}", explained.what, explained.fix)
            }),
            created: row
                .created_utc
                .as_deref()
                .map(|created| created_text(created, texts))
                .unwrap_or_default(),
            graph: outside(row.graph.as_deref().unwrap_or_default()),
            seed: seed_text(row),
            steps: row
                .last_step
                .map(|step| whole(step, language))
                .unwrap_or_default(),
            loss: row
                .last_loss
                .map(|loss| loss_text(loss, decimals, texts))
                .unwrap_or_default(),
            full_loss: row.last_loss.map(|loss| full_loss(loss, texts)),
            checkpoint: texts.text(checkpoint_key(row.has_checkpoint)),
            variant: variant_text(row, table),
        }
    }

    /// The text of the run in `column`.
    fn text(&self, column: RunColumn) -> &str {
        match column {
            RunColumn::Run => &self.name,
            RunColumn::Status => &self.state_text,
            RunColumn::Created => &self.created,
            RunColumn::Graph => &self.graph,
            RunColumn::Seed => &self.seed,
            RunColumn::Steps => &self.steps,
            RunColumn::Loss => &self.loss,
            RunColumn::Checkpoint => &self.checkpoint,
            RunColumn::Variant => &self.variant,
        }
    }
}

/// The width `text` takes on one line in `style`.
fn width_of(ui: &Ui, text: &str, style: TextStyle) -> f32 {
    WidgetText::from(text)
        .into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, style)
        .size()
        .x
}

/// What stands above a column: its title, on the button that sorts by it.
struct Head {
    column: RunColumn,
    title: String,
    /// The name of the button: the title, and which way the runs are sorted if they are by this
    /// column.
    name: String,
    /// The angle that says the same to the eye.
    angle: Option<Icon>,
}

impl Head {
    /// Whether the column leaves where there is no room for all of them. The one the runs are
    /// sorted by never does, since it says why they stand as they do.
    fn leaves(&self, view: Arrangement) -> bool {
        leaving(view).contains(&self.column) && self.angle.is_none()
    }
}

/// The heads of the columns the table has in the view of the window.
fn heads_of(table: &RunTable, ctx: &AreaContext<'_>) -> Vec<Head> {
    let texts = ctx.texts;
    let view = ctx.settings.workspace.arrangement;
    let head = |column: RunColumn, key: &str| {
        let title = texts.text(key);
        let sorted = table.sort().filter(|(sorted, _)| *sorted == column);
        let Some((_, direction)) = sorted else {
            return Head {
                column,
                name: title.clone(),
                title,
                angle: None,
            };
        };
        let (way, angle) = match direction {
            SortDirection::Ascending => ("compare.table.sorted_up", Icon::Up),
            SortDirection::Descending => ("compare.table.sorted_down", Icon::Down),
        };
        Head {
            column,
            name: format!("{title} ({})", texts.text(way)),
            title,
            angle: Some(angle),
        }
    };
    COLUMNS
        .iter()
        .filter(|(column, _)| is_shown(*column, view, table))
        .map(|(column, key)| head(*column, key))
        .collect()
}

/// What the rows made ready to draw rest on. While it stays the same, so do they.
#[derive(Debug, Clone, PartialEq)]
struct LookKey {
    /// The number of what is in the table.
    list: u64,
    filter: RunFilter,
    sort: Option<(RunColumn, SortDirection)>,
    view: Arrangement,
    language: Language,
    /// The sizes the widths follow, which the settings of the view change.
    sizes: [f32; 7],
}

/// The rows of the table ready to draw. They are made once for a list of runs, not in every
/// frame, and a frame draws only those in view: a project can have thousands of runs.
#[derive(Default)]
pub struct Look {
    key: Option<LookKey>,
    rows: Vec<Cells>,
    /// The widths of the columns, for a pane where they fit side by side.
    widths: Vec<f32>,
    /// The width of the narrow form the heights below were measured at.
    narrow_width: f32,
    /// The height of every row in the narrow form, once it was drawn.
    heights: Vec<Option<f32>>,
    /// What [`Look::wanted`] says.
    wanted: f32,
}

impl Look {
    /// How high the pane has to be inside to show its controls and up to [`RUNS_IN_VIEW`] of
    /// the runs, whatever the filter leaves of them; 0 until runs were drawn.
    pub fn wanted(&self) -> f32 {
        self.wanted
    }

    /// Makes the rows of `table` that match `filter` ready, unless they are. `list` is the
    /// number of what is in the table: another one for other runs or other variants.
    fn follow(
        &mut self,
        ui: &Ui,
        ctx: &AreaContext<'_>,
        table: &RunTable,
        list: u64,
        filter: &RunFilter,
        names: &ListedRuns,
    ) {
        let spacing = ui.spacing();
        let key = LookKey {
            list,
            filter: filter.clone(),
            sort: table.sort(),
            view: ctx.settings.workspace.arrangement,
            language: ctx.texts.language(),
            sizes: [
                ui.text_style_height(&TextStyle::Body),
                ui.text_style_height(&TextStyle::Small),
                ui.text_style_height(&TextStyle::Button),
                spacing.button_padding.x,
                spacing.icon_width,
                theme(ui).metrics().min_interactive,
                ui.ctx().pixels_per_point(),
            ],
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let called = |row: &RunRow| run_name(row.run.as_str(), names, ctx.texts);
        let rows = table.filter_shown(filter, |row| searched(row, &called(row), ctx.texts));
        let decimals = decimals_of(rows.iter().filter_map(|row| row.last_loss));
        self.rows = rows
            .into_iter()
            .map(|row| Cells::of(row, table, called(row), decimals, ctx))
            .collect();
        self.widths = widths(ui, &heads_of(table, ctx), &self.rows);
        self.heights = vec![None; self.rows.len()];
        self.key = Some(key);
    }
}

/// How many rows beyond the edge of the view are drawn as well, so that Tab finds the next
/// check box there.
const SPARE_ROWS: usize = 2;

/// Which of `count` rows, one every `step` from `top` on, a frame draws with the view `clip`.
fn in_view(clip: Rect, top: f32, step: f32, count: usize) -> Range<usize> {
    let row_at = |y: f32| ((y - top) / step).floor().max(0.0) as usize;
    let end = row_at(clip.bottom()).saturating_add(1 + SPARE_ROWS);
    let start = row_at(clip.top()).saturating_sub(SPARE_ROWS);
    start.min(count)..end.min(count)
}

/// Where runs were drawn.
#[derive(Debug, Clone, Copy)]
struct Place {
    /// The top of the first one.
    top: f32,
    /// How far it is from the top of one to the top of the next.
    step: f32,
}

/// Draws the table, whose content has the number `list`; returns what the person did.
pub fn ui(
    ui: &mut Ui,
    ctx: &mut AreaContext<'_>,
    table: &mut RunTable,
    list: u64,
    filter: &mut RunFilter,
    choice: &Choice<'_>,
    look: &mut Look,
) -> Option<Act> {
    let texts = ctx.texts;
    let mut act = None;
    let mut sort_by = None;
    // A column that left with the expert view cannot say any more why the runs stand as they do.
    let view = ctx.settings.workspace.arrangement;
    if table
        .sort()
        .is_some_and(|(by, _)| !is_shown(by, view, table))
    {
        table.clear_sort();
    }
    ScrollArea::vertical()
        .id_salt("compare.table")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // No title and no introduction: the room is for the runs, and the panes below say
            // what to do with them.
            let top = ui.cursor().top();
            act = controls(ui, ctx, filter, choice, table.rows().len());
            ui.add_space(theme(ui).metrics().gap_s);
            look.follow(ui, ctx, table, list, filter, choice.names);
            if look.rows.is_empty() {
                page::hint(ui, &texts.text("compare.table.no_match"));
                return;
            }
            let heads = heads_of(table, ctx);
            a11y::named_scope(
                ui,
                A11yRole::Table,
                &texts.text("pane.run_table"),
                None,
                |ui| {
                    let (toggled, place) = match fitting(ui, view, &heads, &look.widths) {
                        Some(columns) => wide(ui, &columns, look, choice, &mut sort_by),
                        None => narrow(ui, ctx, &heads, look, choice, &mut sort_by),
                    };
                    let runs = table.rows().len().min(RUNS_IN_VIEW) as f32;
                    let gap = ui.spacing().item_spacing.y;
                    look.wanted = place.top - top + runs * place.step - gap;
                    if let Some(run) = toggled {
                        act = Some(Act::Toggle(run));
                    }
                },
            );
        });
    if let Some(column) = sort_by {
        table.toggle_sort(column);
    }
    act
}

/// The search and the filters where there are runs enough to filter, the button that clears
/// the choice, and behind "…" the way into the evaluation, copying the chosen rows, reading
/// the runs again and deleting the chosen ones. The expert view shows the filters for any number
/// of runs, and a filter that is set always shows.
fn controls(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    filter: &mut RunFilter,
    choice: &Choice<'_>,
    runs: usize,
) -> Option<Act> {
    let texts = ctx.texts;
    let mut act = None;
    let line = ui.text_style_height(&TextStyle::Body);
    let many = runs >= RUNS_FOR_SEARCH;
    let searching = many || !filter.text.is_empty();
    let filtering = filter.state.is_some()
        || filter.only_with_checkpoint
        || many
        || ctx.settings.workspace.arrangement == Arrangement::Expert;
    // One wrapping row, so that the rows of the table stay in view in a short pane.
    page::button_row(ui, |ui| {
        if searching {
            let search = texts.text("compare.table.search");
            let field = ui.add(
                line_field(&mut filter.text)
                    .hint_text(search.clone())
                    .desired_width(ui.available_width().min(line * SEARCH_LINES)),
            );
            a11y::name(ui.ctx(), field.id, &search, None);
        }
        if filtering {
            filters(ui, texts, filter);
        }
        // Always there, so that nothing moves with the first tick.
        let any = !choice.runs.is_empty();
        let clear = ActionButton::new(&texts.text("compare.table.clear")).quiet();
        if ui.add_enabled(any, clear).clicked() {
            act = Some(Act::Clear);
        }
        // The button the menu opens with is the next one, which has this id.
        let button = ui.next_auto_id();
        more_menu(ui, &texts.text("compare.table.more"), |ui| {
            if menu_item(ui, Icon::Chart, &texts.text("evaluate.open")).clicked() {
                act = Some(Act::Evaluate);
            }
            let copy = ui.add_enabled_ui(any, |ui| {
                menu_item(ui, Icon::Copy, &texts.text("compare.table.copy"))
                    .on_hover_text(texts.text("compare.table.copy_hint"))
            });
            if copy.inner.clicked() {
                act = Some(Act::Copy);
            }
            if menu_item(ui, Icon::Refresh, &texts.text("compare.table.refresh")).clicked() {
                act = Some(Act::Refresh);
            }
            // Apart from the others, since nothing brings a deleted run back.
            ui.separator();
            if remove_item(ui, choice.removal_blocked, texts) {
                act = Some(Act::Remove);
            }
        });
        if choice.focus_evaluate {
            ui.memory_mut(|memory| memory.request_focus(button));
        }
    });
    act
}

/// The entry of the menu that deletes the chosen runs; if that is `blocked`, it says why. Returns
/// whether it was chosen.
fn remove_item(ui: &mut Ui, blocked: Option<&str>, texts: &UiTexts) -> bool {
    let label = texts.text("remove_runs.chosen");
    let why = blocked.map(|reason| texts.text(reason));
    let entry = ui
        .add_enabled_ui(blocked.is_none(), |ui| menu_item(ui, Icon::Delete, &label))
        .inner;
    a11y::name(ui.ctx(), entry.id, &label, why.as_deref());
    match why {
        Some(why) => {
            entry.on_disabled_hover_text(why);
            false
        }
        None => entry.clicked(),
    }
}

/// The filter by state and the filter by checkpoint.
fn filters(ui: &mut Ui, texts: &UiTexts, filter: &mut RunFilter) {
    // The state filter is one choice box, so that the row stays short.
    let state = texts.text("compare.table.col_status");
    // The name and its box stay together on one line.
    let needed = width_of(ui, &state, TextStyle::Body)
        + ui.spacing().item_spacing.x
        + ui.spacing().combo_width;
    if ui.available_size_before_wrap().x < needed {
        page::next_row(ui);
    }
    ui.add(Label::new(state.as_str()).selectable(false));
    let current = filter
        .state
        .map_or("compare.table.filter_all", RunState::text_key);
    let states = egui::ComboBox::from_id_salt("compare.table.state")
        .selected_text(texts.text(current))
        .show_ui(ui, |ui| {
            ui.selectable_value(
                &mut filter.state,
                None,
                texts.text("compare.table.filter_all"),
            );
            for state in RunState::ALL {
                let name = texts.text(state.text_key());
                ui.selectable_value(&mut filter.state, Some(state), name);
            }
        });
    a11y::name(ui.ctx(), states.response.id, &state, None);
    ui.checkbox(
        &mut filter.only_with_checkpoint,
        texts.text("compare.table.filter_checkpoint"),
    );
}

/// The widths of the columns of the table: the sample of the line, then each column as wide as
/// its title or its widest text. Beside every title there is room for the angle of the
/// sorting, so that nothing moves when the runs are sorted.
fn widths(ui: &Ui, heads: &[Head], rows: &[Cells]) -> Vec<f32> {
    let metrics = *theme(ui).metrics();
    let spacing = ui.spacing();
    let check = spacing.icon_width + spacing.icon_spacing;
    let angle = ui.text_style_height(&TextStyle::Body) + spacing.item_spacing.x;
    let mut widths = vec![metrics.min_interactive];
    for head in heads {
        let cells = rows.iter().map(|row| {
            let text = row.text(head.column);
            match head.column {
                RunColumn::Run => check + width_of(ui, text, TextStyle::Body),
                // A small state, or the sign before a finished one.
                RunColumn::Status => page::chip_width(ui, Some(state_sign(row.state)), text)
                    .max(angle + width_of(ui, text, TextStyle::Small)),
                _ => width_of(ui, text, TextStyle::Body),
            }
        });
        // Of the room around the words of the button, one side lies beside the column.
        let title = width_of(ui, &head.title, TextStyle::Button) + spacing.button_padding.x;
        widths.push(cells.fold(title + angle, f32::max));
    }
    widths
}

/// The columns that stand side by side in the pane.
struct Columns<'a> {
    heads: Vec<&'a Head>,
    /// The width of the sample of the line, then that of each column.
    widths: Vec<f32>,
}

impl Columns<'_> {
    /// How wide they are together, with a `gap` beside each of them.
    fn total(&self, gap: f32) -> f32 {
        self.widths.iter().sum::<f32>() + gap * (self.widths.len() + 1) as f32
    }
}

/// The columns under `heads`, with their `widths`, that have room side by side: all of them, or
/// those that stay once the first ones that can leave ([`leaving`]) have left. `None` where not
/// even the rest has room.
fn fitting<'a>(
    ui: &Ui,
    view: Arrangement,
    heads: &'a [Head],
    widths: &[f32],
) -> Option<Columns<'a>> {
    let gap = theme(ui).metrics().gap_m;
    let room = ui.available_width();
    let mut columns = Columns {
        heads: heads.iter().collect(),
        widths: widths.to_vec(),
    };
    let mut leaving = leaving(view).iter();
    while columns.total(gap) > room {
        let next = leaving.next()?;
        let goes = |head: &&Head| head.column == *next && head.leaves(view);
        if let Some(at) = columns.heads.iter().position(goes) {
            columns.heads.remove(at);
            columns.widths.remove(at + 1);
        }
    }
    Some(columns)
}

/// The sample of the line of a chosen run, as it is drawn in the curves.
fn line_sample(ui: &mut Ui, rect: Rect, look: Option<SeriesLook>) {
    if let Some(look) = look {
        let kit = theme(ui);
        let style = look.style(kit.plot_series());
        let height = ui.text_style_height(&TextStyle::Small);
        let sample_rect = Rect::from_center_size(rect.center(), vec2(rect.width(), height));
        sample(
            ui.painter(),
            sample_rect,
            &style,
            kit.metrics().strong_stroke,
        );
    }
}

/// The check box that chooses a run; returns whether it was used.
fn choose_box(ui: &mut Ui, row: &Cells, chosen: &[RunId]) -> bool {
    let mut on = chosen.contains(&row.run);
    let mut shown = ui.checkbox(&mut on, row.name.as_str());
    if let Some(technical) = &row.technical {
        shown = shown.on_hover_text(technical);
    }
    shown.changed()
}

/// The state of a run: a finished one quietly with its sign, every other one as a small framed
/// word, so that it stands out.
fn status_chip(ui: &mut Ui, row: &Cells) {
    if row.state == RunState::Finished {
        ui.horizontal(|ui| {
            sign(ui, Sign::Done);
            let muted = theme(ui).color(Role::TextMuted);
            let word = RichText::new(row.state_text.as_str()).small().color(muted);
            ui.add(Label::new(word).selectable(false));
        });
        return;
    }
    let sign = state_sign(row.state);
    let chip = page::chip(ui, Some(sign), &row.state_text, sign.role());
    if let Some(problem) = &row.problem {
        chip.on_hover_text(problem);
    }
}

/// The table: a row of sort buttons over the columns, then one row per run on bands. Every
/// row is as high as the others, so only those in view are drawn. Returns the run whose check
/// box was used, and where the runs stand.
fn wide(
    ui: &mut Ui,
    columns: &Columns<'_>,
    look: &Look,
    choice: &Choice<'_>,
    sort_by: &mut Option<RunColumn>,
) -> (Option<RunId>, Place) {
    let rows = &look.rows;
    let Columns { heads, widths } = columns;
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let gap = metrics.gap_m;
    let height = metrics.min_interactive;
    // The bands of the rows run to the edge of the pane.
    let total = columns.total(gap).max(ui.available_width());
    // The place `number` counts the sample of the line as the first one; the columns follow it.
    let cell = |top_left: egui::Pos2, number: usize| {
        let x: f32 = widths[..number].iter().sum::<f32>() + gap * (number + 1) as f32;
        Rect::from_min_size(top_left + vec2(x, 0.0), vec2(widths[number], height))
    };
    let inside = |rect: Rect, column: RunColumn| {
        let layout = if is_number(column) {
            Layout::right_to_left(Align::Center)
        } else {
            Layout::left_to_right(Align::Center)
        };
        UiBuilder::new().max_rect(rect).layout(layout)
    };
    let (header, _) = ui.allocate_exact_size(vec2(total, height), Sense::hover());
    let muted = kit.color(Role::TextMuted);
    // The words of a title stand flush with the cells below it: the room its button has around
    // them reaches into the gap beside the column, which is never narrower.
    let around = ui.spacing().button_padding.x;
    for (index, head) in heads.iter().enumerate() {
        let mut rect = cell(header.min, index + 1);
        if is_number(head.column) {
            rect.max.x += around;
        } else {
            rect.min.x -= around;
        }
        ui.scope_builder(inside(rect, head.column), |ui| {
            let title = RichText::new(head.title.as_str()).color(muted);
            let button = ui.add(egui::Button::new(title).frame_when_inactive(false));
            // A screen reader also hears which way the runs are sorted.
            a11y::name(ui.ctx(), button.id, &head.name, None);
            if button.clicked() {
                *sort_by = Some(head.column);
            }
            // Towards the middle of the column: right of a title, left of one over numbers.
            if let Some(angle) = head.angle {
                icon(ui, angle, Role::TextMuted);
            }
        });
    }
    let mut toggled = None;
    let gap_below = ui.spacing().item_spacing.y;
    let step = height + gap_below;
    let all = vec2(total, rows.len() as f32 * step - gap_below);
    let (body, _) = ui.allocate_exact_size(all, Sense::hover());
    let shown = in_view(ui.clip_rect(), body.top(), step, rows.len());
    // Every row takes one id, drawn or not, so that a run keeps the focus while others come
    // into view.
    ui.skip_ahead_auto_ids(shown.start);
    let after = rows.len() - shown.end;
    for (number, row) in rows.iter().enumerate().take(shown.end).skip(shown.start) {
        let corner = body.min + vec2(0.0, number as f32 * step);
        let band = Rect::from_min_size(corner, vec2(total, height));
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(band));
        if number % 2 == 0 {
            ui.painter()
                .rect_filled(band, kit.corner(metrics.radius_s), kit.color(Role::InsetBg));
        }
        line_sample(ui, cell(band.min, 0), choice.look_of(&row.run));
        for (index, head) in heads.iter().enumerate() {
            let rect = cell(band.min, index + 1);
            ui.scope_builder(inside(rect, head.column), |ui| match head.column {
                RunColumn::Run => {
                    if choose_box(ui, row, choice.runs) {
                        toggled = Some(row.run.clone());
                    }
                }
                RunColumn::Status => status_chip(ui, row),
                column => {
                    let shown = ui.add(Label::new(row.text(column)).selectable(false));
                    let full = row.full_loss.as_ref();
                    if let Some(full) = full.filter(|_| column == RunColumn::Loss) {
                        shown.on_hover_text(full);
                    }
                }
            });
        }
    }
    ui.skip_ahead_auto_ids(after);
    let place = Place {
        top: body.top(),
        step,
    };
    (toggled, place)
}

/// The runs for a narrow pane: the sort buttons in a row, then each run on two lines or
/// more. A row outside the view keeps the height it had when it was drawn last, or that of
/// another row until then; before the first one was drawn, that is a guess, and the frame is
/// drawn once more with what turned out. Returns the same as [`wide`]; the runs need not be
/// equally high here, so the step is that of a usual one.
fn narrow(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    heads: &[Head],
    look: &mut Look,
    choice: &Choice<'_>,
    sort_by: &mut Option<RunColumn>,
) -> (Option<RunId>, Place) {
    let texts = ctx.texts;
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let muted = kit.color(Role::TextMuted);
    // The two lines have room for all that experts see. In the simple view they stay short.
    let view = ctx.settings.workspace.arrangement;
    let stays = |head: &&Head| view == Arrangement::Expert || !head.leaves(view);
    let heads: Vec<&Head> = heads.iter().filter(stays).collect();
    page::button_row(ui, |ui| {
        ui.add(
            Label::new(RichText::new(texts.text("compare.table.sort_by")).color(muted))
                .selectable(false),
        );
        for head in &heads {
            if small_button(ui, &head.name).clicked() {
                *sort_by = Some(head.column);
            }
        }
    });
    ui.add_space(metrics.gap_s);
    let mut toggled = None;
    let width = ui.available_width();
    if look.narrow_width != width {
        look.narrow_width = width;
        look.heights.fill(None);
    }
    let known = look.heights.iter().flatten().next().copied();
    let usual = known.unwrap_or(metrics.min_interactive * 2.0);
    let place = Place {
        top: ui.cursor().top(),
        step: usual + ui.spacing().item_spacing.y,
    };
    let view = ui.clip_rect().expand2(vec2(0.0, usual * SPARE_ROWS as f32));
    let mut other_than_guessed = false;
    for (number, (row, measured)) in look.rows.iter().zip(&mut look.heights).enumerate() {
        let height = measured.unwrap_or(usual);
        let top = ui.cursor().top();
        if top > view.bottom() || top + height < view.top() {
            let _ = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            continue;
        }
        let fill = if number % 2 == 0 {
            kit.color(Role::InsetBg)
        } else {
            kit.color(Role::PaneBg)
        };
        let frame = egui::Frame::new()
            .fill(fill)
            .corner_radius(kit.corner(metrics.radius_s))
            .inner_margin(kit.margin_xy(metrics.gap_s, metrics.gap_xs));
        let drawn = ui.scope(|ui| {
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                page::button_row(ui, |ui| {
                    let (rect, _) = ui
                        .allocate_exact_size(Vec2::splat(metrics.min_interactive), Sense::hover());
                    line_sample(ui, rect, choice.look_of(&row.run));
                    if choose_box(ui, row, choice.runs) {
                        toggled = Some(row.run.clone());
                    }
                    status_chip(ui, row);
                });
                let facts: Vec<String> = heads
                    .iter()
                    // The name and the state stand in the line above.
                    .filter(|head| !matches!(head.column, RunColumn::Run | RunColumn::Status))
                    .map(|head| (&head.title, row.text(head.column)))
                    .filter(|(_, value)| !value.is_empty())
                    .map(|(title, value)| format!("{title}: {value}"))
                    .collect();
                // A run that never came to a step has nothing to say here.
                if facts.is_empty() {
                    return;
                }
                let facts = Label::new(RichText::new(facts.join(" · ")).color(muted));
                let shown = ui.add(facts.wrap());
                if let Some(full) = &row.full_loss {
                    let name = texts.text("compare.table.col_loss");
                    shown.on_hover_text(format!("{name}: {full}"));
                }
            });
        });
        let drawn = drawn.response.rect.height();
        other_than_guessed |= known.is_none() && (drawn - height).abs() > 0.5;
        *measured = Some(drawn);
    }
    if other_than_guessed {
        fit::settle(ui.ctx(), "the runs were drawn and know their height");
    }
    (toggled, place)
}

#[cfg(test)]
mod tests {
    use super::{created_text, in_view};
    use crate::UiTexts;
    use easylabs_i18n::Language;
    use egui::{Rect, pos2};

    #[test]
    fn a_frame_draws_the_rows_in_view_and_a_few_beside_them() {
        let clip = Rect::from_min_max(pos2(0.0, 100.0), pos2(500.0, 200.0));
        // The rows begin above the view, which shows the rows 5 to 10.
        assert_eq!(in_view(clip, 0.0, 20.0, 1_000), 3..13);
        assert_eq!(in_view(clip, 0.0, 20.0, 8), 3..8);
        assert_eq!(in_view(clip, 90.0, 20.0, 1_000), 0..8);
        // Rows that end above the view, and a view without an end.
        assert_eq!(in_view(clip, -900.0, 20.0, 10), 10..10);
        assert_eq!(in_view(Rect::EVERYTHING, 0.0, 20.0, 10), 0..10);
    }

    #[test]
    fn a_creation_time_reads_as_a_date_and_a_clock_time() {
        let english = UiTexts::new(Language::En).unwrap();
        let german = UiTexts::new(Language::De).unwrap();
        assert_eq!(
            created_text("2026-12-19T08:00:00Z", &english),
            "19 Dec 2026, 08:00"
        );
        assert_eq!(
            created_text("2026-12-19T08:00:00Z", &german),
            "19.12.2026, 08:00"
        );
        assert_eq!(created_text("yesterday", &english), "yesterday");
        // A text from a file that is not a moment is shown as one, without hidden characters.
        assert_eq!(created_text("2026\u{202e}", &english), "2026[U+202E]");
    }
}
