//! What the window "Try it" draws, in every state: without a project, while it reads, with
//! nothing to try out, with an input to give, while an answer arrives, and at its end.

use super::answer::{Answer, OtherBlocks, Progress, is_text};
use super::chances::chance_rows;
use super::form::{Form, Setting};
use super::state::{Load, TryOutState};
use super::written::lines;
use crate::areas::visible_line;
use crate::names::ListedRuns;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::{
    CardContent, FieldState, FieldView, Severity, Sign, SmallButton, ViewState, a11y, message_card,
    page, param_field, primary_button, progress_row, sign, state_view, status_line, theme,
    window_head,
};
use easylabs_theme::Role;
use easylabs_workbench::{
    ActionId, Area, Arrangement, CoreFailure, RunId, TryOutInput, TryOutModel, TryOutSettings,
    WbError,
};
use egui::accesskit::Role as A11yRole;
use egui::{Frame, Key, Label, Rect, RichText, ScrollArea, Stroke, TextStyle, Ui, vec2};

/// How many lines of text wide a column needs to be, so that two answers stand beside each
/// other; in a narrower window they stand below each other.
const COLUMN_LINES: f32 = 13.0;
/// How many of the known characters or names the help of the input lists.
const KNOWN_LISTED: usize = 40;

/// What the person did this frame.
enum Act {
    Close,
    ReadAgain,
    ReadModel(RunId),
    Train,
    Beside(bool),
    Run(usize, RunId),
    Checkpoint(usize, String),
    Example(String),
    Defaults,
    Ask,
    Stop,
    GoOn(usize),
    Position(usize, usize),
    Copy(String),
}

/// Draws the body of the window and does what the person asked for.
pub(super) fn window_ui(ui: &mut Ui, state: &mut TryOutState, ctx: &mut AreaContext<'_>) {
    let mut acts = Vec::new();
    let title = ctx.texts.text("window.try_out");
    let close = ctx.texts.text("window_placeholder.close");
    if window_head(ui, &title, &close).clicked() {
        acts.push(Act::Close);
    }
    ui.separator();
    ScrollArea::vertical()
        .id_salt("easylabs.try_out.scroll")
        .max_height(ui.available_height())
        .auto_shrink([false, true])
        .show(ui, |ui| body(ui, state, ctx, &mut acts));
    for act in acts {
        match act {
            Act::Close => ctx.state.try_out_open = false,
            Act::ReadAgain => state.read_again(),
            Act::ReadModel(run) => state.read_model_again(&run),
            Act::Train => ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Train))),
            Act::Beside(beside) => {
                state.asks_itself = None;
                state.set_beside(beside);
            }
            Act::Run(side, run) => {
                state.asks_itself = None;
                if let Some(side) = state.sides.get_mut(side) {
                    side.run = Some(run);
                    side.checkpoint = None;
                }
            }
            Act::Checkpoint(side, checkpoint) => {
                state.asks_itself = None;
                if let Some(side) = state.sides.get_mut(side) {
                    side.checkpoint = Some(checkpoint);
                }
            }
            Act::Example(input) => {
                state.asks_itself = None;
                state.input = input;
                state.written = false;
            }
            Act::Defaults => state.form = Some(Form::new(ctx.texts.language())),
            Act::Ask => state.ask(ctx),
            Act::Stop => state.stop(ctx),
            Act::GoOn(side) => state.go_on(side, ctx),
            Act::Position(side, position) => {
                if let Some(answer) = state
                    .sides
                    .get_mut(side)
                    .and_then(|side| side.answer.as_mut())
                {
                    answer.shown = position;
                }
            }
            Act::Copy(line) => {
                ui.ctx().copy_text(line);
                ctx.request(ShellRequest::Announce(ctx.texts.text("shell.copied")));
            }
        }
        // What was asked for shows in the next frame.
        ui.ctx().request_repaint();
    }
}

fn body(ui: &mut Ui, state: &mut TryOutState, ctx: &AreaContext<'_>, acts: &mut Vec<Act>) {
    let texts = ctx.texts;
    let empty = |ui: &mut Ui, key: &str, action: Option<&str>| {
        let shown = state_view(
            ui,
            ViewState::Empty {
                title: &texts.text(&format!("try_out.empty.{key}")),
                hint: &texts.text(&format!("try_out.empty.{key}_hint")),
                action,
            },
        );
        shown.action
    };
    if ctx.state.project.is_none() {
        empty(ui, "no_project", None);
        return;
    }
    match state.runs() {
        None | Some(Load::Loading(_)) => loading(ui, &texts.text("try_out.loading_runs")),
        Some(Load::Failed(failure)) => {
            let title = texts.text("try_out.problem.runs");
            let retry = vec![texts.text("action.retry")];
            if message_card(ui, &failure_card(texts, title, failure, retry)) == Some(0) {
                acts.push(Act::ReadAgain);
            }
        }
        Some(Load::Ready(runs)) if runs.usable.is_empty() => {
            let key = if runs.any { "no_checkpoint" } else { "no_run" };
            if empty(ui, key, Some(&texts.text("try_out.empty.go_to_train"))) {
                acts.push(Act::Train);
            }
        }
        Some(Load::Ready(_)) => {
            let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
            models(ui, state, expert, texts, acts);
            input(ui, state, expert, texts, acts);
            let show = std::mem::take(&mut state.show_answers);
            answers(ui, state, show, expert, texts, acts);
        }
    }
}

/// Something that is being read.
fn loading(ui: &mut Ui, label: &str) {
    state_view(
        ui,
        ViewState::Loading {
            label,
            progress: None,
            cancel: false,
        },
    );
}

/// A card for `failure`, explained from its code where the texts know it.
fn failure_card(
    texts: &UiTexts,
    title: String,
    failure: &CoreFailure,
    actions: Vec<String>,
) -> CardContent {
    let explained = texts.general().explain(&failure.code, &[]);
    let code = visible_line(&failure.code);
    // A part that needs a value the failure carries only in its message is left out: the
    // technical details show the message.
    let part = |text: String| (explained.known && !text.contains("[missing")).then_some(text);
    let what = part(explained.what)
        .unwrap_or_else(|| texts.format("try_out.problem.general", &[("code", &code)]));
    let why = part(explained.why).unwrap_or_default();
    let fix = part(explained.fix).unwrap_or_else(|| texts.text("try_out.problem.general_fix"));
    CardContent {
        severity: Severity::Error,
        title,
        what,
        why,
        fix,
        code,
        technical: visible_line(&failure.message),
        actions,
    }
}

/// Draws `first` and `second` beside each other where the room is wide enough, else below
/// each other.
fn side_by_side(ui: &mut Ui, sides: usize, mut add: impl FnMut(&mut Ui, usize)) {
    let line = ui.text_style_height(&TextStyle::Body);
    let wide = ui.available_width() >= line * COLUMN_LINES * 2.0;
    if sides > 1 && wide {
        ui.columns(sides, |columns| {
            for (side, ui) in columns.iter_mut().enumerate() {
                ui.push_id(("try_out.side", side), |ui| add(ui, side));
            }
        });
        return;
    }
    let gap = theme(ui).metrics().gap_m;
    for side in 0..sides {
        if side > 0 {
            ui.add_space(gap);
        }
        ui.push_id(("try_out.side", side), |ui| add(ui, side));
    }
}

/// A choice from `entries` below its `label`; the one picked, if it is another one. Pointed at,
/// an entry shows its `tip`, if it has one.
fn choice(
    ui: &mut Ui,
    label: &str,
    shown: &str,
    entries: &[String],
    tip: impl Fn(usize) -> Option<String>,
    selected: Option<usize>,
) -> Option<usize> {
    ui.add(Label::new(label).selectable(false));
    let mut picked = None;
    let combo = egui::ComboBox::from_id_salt(("try_out.choice", label))
        .width(ui.available_width())
        .truncate()
        .selected_text(one_line(shown).into_owned())
        .show_ui(ui, |ui| {
            for (index, entry) in entries.iter().enumerate() {
                let entry = one_line(entry).into_owned();
                let mut offered = ui.selectable_label(selected == Some(index), entry);
                if let Some(tip) = tip(index) {
                    offered = offered.on_hover_text(tip);
                }
                if offered.clicked() {
                    picked = Some(index);
                }
            }
        });
    let tip = selected.and_then(tip);
    a11y::name(ui.ctx(), combo.response.id, label, tip.as_deref());
    if let Some(tip) = tip {
        combo.response.on_hover_text(tip);
    }
    picked.filter(|index| Some(*index) != selected)
}

/// The name of the first or the second model.
fn side_name(texts: &UiTexts, side: usize) -> String {
    texts.text(if side == 0 {
        "try_out.model.first"
    } else {
        "try_out.model.second"
    })
}

/// The choice of the one or two models that answer, behind a line that says which one does. It
/// is open for an `expert`, and for everybody while two models are compared or one of them
/// cannot be asked.
fn models(ui: &mut Ui, state: &TryOutState, expert: bool, texts: &UiTexts, acts: &mut Vec<Act>) {
    let run = state.sides[0].run.as_ref().map_or("", RunId::as_str);
    let called = state.listed.name(run, texts);
    let title = texts.format("try_out.model.now", &[("run", &called)]);
    let is_needed = state.beside || state.needs_another_model();
    let shown = page::fold_header(ui, RichText::new(&title).strong())
        .id_salt("models")
        .default_open(expert)
        .open(is_needed.then_some(true))
        .show(ui, |ui| {
            side_by_side(ui, state.used(), |ui, side| {
                if state.beside {
                    let name = side_name(texts, side);
                    a11y::named_scope(ui, A11yRole::Group, &name, None, |ui| {
                        page::subheading(ui, &name);
                        model(ui, side, state, texts, acts);
                    });
                } else {
                    model(ui, side, state, texts, acts);
                }
            });
            page::button_row(ui, |ui| {
                let mut beside = state.beside;
                if ui
                    .checkbox(&mut beside, texts.text("try_out.model.beside"))
                    .changed()
                {
                    acts.push(Act::Beside(beside));
                }
                if ui.button(texts.text("try_out.model.reload")).clicked() {
                    acts.push(Act::ReadAgain);
                }
            });
        });
    let header = shown.header_response;
    let file = Some(visible_line(run)).filter(|file| *file != called);
    a11y::name(ui.ctx(), header.id, &title, file.as_deref());
    if let Some(file) = file {
        header.on_hover_text(file);
    }
    ui.add_space(theme(ui).metrics().gap_s);
}

/// The choice of the run and the checkpoint of one side.
fn model(ui: &mut Ui, side: usize, state: &TryOutState, texts: &UiTexts, acts: &mut Vec<Act>) {
    let (Some(runs), Some(chosen)) = (state.known_runs(), state.sides.get(side)) else {
        return;
    };
    let names = state.listed.names();
    let file = |index: usize| {
        let file = visible_line(runs.usable.get(index)?.run.as_str());
        Some(file).filter(|file| names.get(index) != Some(file))
    };
    let selected = runs
        .usable
        .iter()
        .position(|run| Some(&run.run) == chosen.run.as_ref());
    let shown = selected
        .and_then(|index| names.get(index))
        .map_or("", String::as_str);
    let label = texts.text("try_out.model.run");
    let picked = choice(ui, &label, shown, names, file, selected);
    if let Some(run) = picked.and_then(|index| runs.usable.get(index)) {
        acts.push(Act::Run(side, run.run.clone()));
    }
    let Some(run) = &chosen.run else {
        return;
    };
    match state.model(run) {
        None | Some(Load::Loading(_)) => loading(ui, &texts.text("try_out.loading_model")),
        Some(Load::Failed(failure)) => {
            let title = texts.text("try_out.problem.model");
            let retry = vec![texts.text("action.retry")];
            if message_card(ui, &failure_card(texts, title, failure, retry)) == Some(0) {
                acts.push(Act::ReadModel(run.clone()));
            }
        }
        Some(Load::Ready(model)) => checkpoint(ui, side, state, model, texts, acts),
    }
}

/// The choice of the checkpoint, the last one first.
fn checkpoint(
    ui: &mut Ui,
    side: usize,
    state: &TryOutState,
    model: &TryOutModel,
    texts: &UiTexts,
    acts: &mut Vec<Act>,
) {
    let newest: Vec<_> = model.checkpoints.iter().rev().collect();
    let names: Vec<String> = newest
        .iter()
        .enumerate()
        .map(|(index, checkpoint)| {
            let key = if index == 0 {
                "try_out.model.last_step"
            } else {
                "try_out.model.step"
            };
            texts.format(key, &[("step", &checkpoint.step.to_string())])
        })
        .collect();
    let Some(current) = state.checkpoint_of(side) else {
        status_line(
            ui,
            Sign::Attention,
            &texts.text("try_out.model.no_checkpoint"),
        );
        return;
    };
    let selected = newest.iter().position(|known| known.name == current.name);
    let shown = selected
        .and_then(|index| names.get(index))
        .map_or("", String::as_str);
    let label = texts.text("try_out.model.checkpoint");
    let picked = choice(ui, &label, shown, &names, |_| None, selected);
    if let Some(checkpoint) = picked.and_then(|index| newest.get(index)) {
        acts.push(Act::Checkpoint(side, checkpoint.name.clone()));
    }
}

/// `known` as one line: a space by its name, everything else as it is, and how many more
/// there are when they are too many to list.
fn listed(texts: &UiTexts, known: &[String]) -> String {
    let mut shown: Vec<String> = known
        .iter()
        .take(KNOWN_LISTED)
        .map(|entry| {
            if entry == " " {
                texts.text("try_out.input.space")
            } else {
                visible_line(entry)
            }
        })
        .collect();
    if known.len() > KNOWN_LISTED {
        let more = (known.len() - KNOWN_LISTED).to_string();
        shown.push(texts.format("try_out.input.more", &[("count", &more)]));
    }
    shown.join(" ")
}

/// How an input for `model` is written.
fn input_help(texts: &UiTexts, model: &TryOutModel) -> String {
    match &model.input {
        TryOutInput::Text => texts.text("try_out.input.text"),
        TryOutInput::Characters { known } => texts.format(
            "try_out.input.characters",
            &[("known", &listed(texts, known))],
        ),
        TryOutInput::Names { known } => {
            texts.format("try_out.input.names", &[("known", &listed(texts, known))])
        }
        TryOutInput::Numbers { count } => texts.format(
            "try_out.input.numbers",
            &[("last", &count.saturating_sub(1).to_string())],
        ),
    }
}

/// The button that puts an example into the input, with each click the next one after the one
/// that is `chosen`. It is off while the only one stands there. The place of the one to put in.
fn next_example(
    ui: &mut Ui,
    chosen: Option<usize>,
    count: usize,
    texts: &UiTexts,
) -> Option<usize> {
    let next = chosen.map_or(0, |index| (index + 1) % count.max(1));
    let label = texts.text("try_out.input.next_example");
    let hint = texts.text("try_out.input.examples");
    let button = ui.add_enabled(chosen != Some(next), SmallButton::new(&label));
    a11y::name(ui.ctx(), button.id, &label, Some(&hint));
    button.on_hover_text(hint).clicked().then_some(next)
}

/// The input, the settings of the answer, and the button that asks. An `expert` chooses among all
/// examples; for everybody else a button puts in one after the other.
fn input(ui: &mut Ui, state: &mut TryOutState, expert: bool, texts: &UiTexts, acts: &mut Vec<Act>) {
    // A model that writes text goes on from what it reads; any other one answers to it.
    let writes = state
        .model_of(0)
        .is_some_and(|model| model.classes.is_empty() && is_text(&model.input));
    let title = if writes {
        "try_out.input.title_text"
    } else {
        "try_out.input.title"
    };
    page::section(ui, "input", &texts.text(title), None, |ui| {
        let Some(model) = state.model_of(0) else {
            page::hint(ui, &texts.text("try_out.input.waiting"));
            return;
        };
        let help = input_help(texts, model);
        let numbers = matches!(model.input, TryOutInput::Numbers { .. });
        let tokens = model.input.tokens(&state.input);
        let context = model.context;
        let classes: Vec<String> = model
            .classes
            .iter()
            .map(|class| visible_line(class.get(texts.language())))
            .collect();
        let examples: Vec<String> = model
            .examples
            .iter()
            .map(|example| example.input.clone())
            .collect();

        if !classes.is_empty() {
            let known = classes.join(", ");
            page::hint(
                ui,
                &texts.format("try_out.input.classes", &[("known", &known)]),
            );
        }
        let counts = [("count", tokens.to_string()), ("most", context.to_string())];
        let counts: Vec<(&str, &str)> = counts
            .iter()
            .map(|(name, count)| (*name, count.as_str()))
            .collect();
        let too_long = texts.format("try_out.input.too_long", &counts);
        let field = param_field(
            ui,
            &mut state.input,
            &FieldView {
                label: &texts.text("try_out.input.label"),
                summary: &help,
                hint: "",
                state: if tokens > context {
                    FieldState::Invalid(&too_long)
                } else {
                    FieldState::Default
                },
            },
        );
        if field.changed {
            state.written = true;
            state.asks_itself = None;
        }
        if field.committed && ui.input(|input| input.key_pressed(Key::Enter)) {
            acts.push(Act::Ask);
        }
        // How much room there is matters only once most of it is used.
        if tokens * 5 >= context * 4 {
            page::hint(ui, &texts.format("try_out.input.length", &counts));
        }
        if numbers {
            page::hint(ui, &texts.text("try_out.input.numbers_why"));
        }
        if !examples.is_empty() {
            let selected = examples.iter().position(|example| *example == state.input);
            let picked = if expert {
                let shown = selected.and_then(|index| examples.get(index)).map_or_else(
                    || texts.text("try_out.input.own"),
                    |example| visible_line(example),
                );
                let label = texts.text("try_out.input.examples");
                choice(ui, &label, &shown, &examples, |_| None, selected)
            } else {
                next_example(ui, selected, examples.len(), texts)
            };
            if let Some(example) = picked.and_then(|index| examples.get(index)) {
                acts.push(Act::Example(example.clone()));
            }
        }
        ui.add_space(theme(ui).metrics().gap_s);
        settings(ui, state, !classes.is_empty(), texts, acts);
        ui.add_space(theme(ui).metrics().gap_s);
        ask_row(ui, state, texts, acts);
    });
}

/// The settings of the answer, behind a fold.
fn settings(
    ui: &mut Ui,
    state: &mut TryOutState,
    with_classes: bool,
    texts: &UiTexts,
    acts: &mut Vec<Act>,
) {
    let usable = state.settings().is_some();
    let Some(form) = &mut state.form else {
        return;
    };
    let title = texts.text("try_out.settings.title");
    page::fold(ui, "settings", &title, false, |ui| {
        page::hint(
            ui,
            &texts.text(if with_classes {
                "try_out.settings.unused"
            } else {
                "try_out.settings.hint"
            }),
        );
        for (setting, text) in form.fields() {
            setting_field(ui, setting, text, texts);
        }
        if ui.button(texts.text("try_out.settings.defaults")).clicked() {
            acts.push(Act::Defaults);
        }
    });
    if !usable {
        // Said outside the fold as well, which may be closed.
        let text = texts.text("try_out.settings.unusable");
        status_line(ui, Sign::Problem, &text);
    }
}

/// The field of one setting, with its range when the text cannot be used.
fn setting_field(ui: &mut Ui, setting: Setting, text: &mut String, texts: &UiTexts) {
    let key = |part: &str| format!("try_out.setting.{}{part}", setting.name());
    let most = TryOutSettings::MAX_LENGTH.to_string();
    let range = texts.format(&key("_range"), &[("most", &most)]);
    let language = texts.language();
    let state = if !Form::accepts(setting, text, language) {
        FieldState::Invalid(&range)
    } else if Form::changes(setting, text, language) {
        FieldState::Set
    } else {
        FieldState::Default
    };
    param_field(
        ui,
        text,
        &FieldView {
            label: &texts.text(&key("")),
            summary: &texts.text(&key("_help")),
            hint: "",
            state,
        },
    );
}

/// The button that asks, or while an answer is under way the one that stops it.
fn ask_row(ui: &mut Ui, state: &TryOutState, texts: &UiTexts, acts: &mut Vec<Act>) {
    if state.is_answering() {
        let stopping = state
            .sides
            .iter()
            .filter_map(|side| side.answer.as_ref())
            .filter(|answer| answer.is_under_way())
            .all(Answer::is_stopping);
        let cancel = egui::Button::new(texts.text("action.cancel"));
        if ui.add_enabled(!stopping, cancel).clicked() {
            acts.push(Act::Stop);
        }
        return;
    }
    let asked = ui.add_enabled_ui(state.can_ask(), |ui| {
        primary_button(ui, &texts.text("try_out.ask"))
    });
    if asked.inner.clicked() {
        acts.push(Act::Ask);
    }
}

/// What the answers are called beside each other: by the run and the step of the checkpoint each
/// was `asked` from. A run is called as among the runs `listed`; two different ones never look
/// alike, also not those of one minute.
fn answer_names(asked: &[(&str, u64)], listed: &ListedRuns, texts: &UiTexts) -> Vec<String> {
    let runs: Vec<&str> = asked.iter().map(|(run, _)| *run).collect();
    let of_list: Option<Vec<String>> = runs
        .iter()
        .map(|run| listed.listed(run).map(str::to_owned))
        .collect();
    // One of them can be gone from the list since it was asked.
    let names = of_list.unwrap_or_else(|| {
        let names = texts.run_names(&runs);
        names.iter().map(|name| visible_line(name)).collect()
    });
    names
        .iter()
        .zip(asked)
        .map(|(run, (_, step))| {
            texts.format(
                "try_out.answer.of",
                &[("run", run), ("step", &step.to_string())],
            )
        })
        .collect()
}

/// The answers, two of them beside each other. With `show` what they say comes into view,
/// with as much of the input above it as there is room for.
fn answers(
    ui: &mut Ui,
    state: &TryOutState,
    show: bool,
    expert: bool,
    texts: &UiTexts,
    acts: &mut Vec<Act>,
) {
    let answers: Vec<(usize, &Answer)> = state
        .sides
        .iter()
        .enumerate()
        .filter_map(|(side, known)| Some((side, known.answer.as_ref()?)))
        .collect();
    if answers.is_empty() {
        return;
    }
    let asked: Vec<(&str, u64)> = answers
        .iter()
        .map(|(_, answer)| (answer.question.run.as_str(), answer.step))
        .collect();
    let names = answer_names(&asked, &state.listed, texts);
    let title = texts.text("try_out.answer.title");
    // Said once: right below what the model wrote, or below both answers.
    let wrote = answers
        .iter()
        .any(|(_, answer)| !answer.positions.is_empty());
    let nonsense = |ui: &mut Ui| {
        ui.add_space(theme(ui).metrics().gap_s);
        page::hint(ui, &texts.text("try_out.answer.nonsense"));
    };
    let mut said = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 0.0));
    page::section(ui, "answers", &title, None, |ui| {
        side_by_side(ui, answers.len(), |ui, index| {
            let (Some((side, answer)), Some(name)) = (answers.get(index), names.get(index)) else {
                return;
            };
            a11y::named_scope(ui, A11yRole::Group, name, None, |ui| {
                page::subheading(ui, name);
                answer_ui(ui, answer, texts);
                said.extend_with_y(ui.min_rect().bottom());
                if answer.is_cut() && cut_ui(ui, answer, texts) {
                    acts.push(Act::GoOn(*side));
                }
                if wrote && answers.len() == 1 {
                    nonsense(ui);
                }
                closer(ui, *side, state, answer, expert, texts, acts);
            });
        });
        if wrote && answers.len() > 1 {
            nonsense(ui);
        }
    });
    if show {
        ui.scroll_to_rect(said, None);
    }
}

/// Says that the answer ends only because of the length that was set, beside the button that lets
/// it go on; the longest one there can be has none. Whether the button was clicked.
fn cut_ui(ui: &mut Ui, answer: &Answer, texts: &UiTexts) -> bool {
    ui.add_space(theme(ui).metrics().gap_s);
    page::button_row(ui, |ui| {
        let color = theme(ui).color(Sign::Hint.role());
        let said = RichText::new(texts.text("try_out.answer.cut")).color(color);
        sign(ui, Sign::Hint);
        ui.add(Label::new(said).wrap());
        answer.can_go_on() && ui.button(texts.text("try_out.answer.go_on")).clicked()
    })
}

/// One answer: how far it is, its text or its classes, and what went wrong.
fn answer_ui(ui: &mut Ui, answer: &Answer, texts: &UiTexts) {
    let gap = theme(ui).metrics().gap_s;
    match &answer.progress {
        Progress::Starting(_) => {
            progress_row(ui, &texts.text("try_out.answer.starting"), None, false);
        }
        Progress::Answering(_) => {
            let done = answer.positions.len();
            let length = answer.question.settings.length;
            // An answer with classes comes at once, so no number of tokens is promised.
            let label = if done == 0 {
                texts.text("try_out.answer.starting")
            } else {
                texts.format(
                    "try_out.answer.progress",
                    &[("done", &done.to_string()), ("length", &length.to_string())],
                )
            };
            let share = (done > 0).then(|| done as f32 / length.max(1) as f32);
            progress_row(ui, &label, share, false);
        }
        Progress::Stopping(_) => {
            progress_row(ui, &texts.text("try_out.answer.stopping"), None, false);
        }
        // Where the length ended a text, that is said at its end ([`cut_ui`]).
        Progress::Finished if answer.is_cut() => {}
        Progress::Finished => {
            status_line(ui, Sign::Done, &texts.text("try_out.answer.finished"));
        }
        Progress::Stopped => {
            status_line(ui, Sign::Attention, &texts.text("try_out.answer.stopped"));
        }
        Progress::Refused(failure) => {
            let title = texts.text("try_out.problem.refused");
            message_card(ui, &failure_card(texts, title, failure, Vec::new()));
        }
        Progress::Failed(failure) => {
            let title = texts.text("try_out.problem.failed");
            message_card(ui, &failure_card(texts, title, failure, Vec::new()));
        }
    }
    if let Some(blocks) = answer.other_blocks {
        ui.add_space(gap);
        let text = match blocks {
            OtherBlocks::Earlier { written, current } => texts.format(
                "try_out.answer.earlier_blocks",
                &[
                    ("written", &written.to_string()),
                    ("current", &current.to_string()),
                ],
            ),
            OtherBlocks::Unknown { current } => texts.format(
                "try_out.answer.unknown_blocks",
                &[("current", &current.to_string())],
            ),
        };
        status_line(ui, Sign::Attention, &text);
    }
    if let Some(right) = &answer.right {
        let right = visible_line(right.get(texts.language()));
        page::fact(ui, &texts.text("try_out.answer.right"), &right, false);
    }
    if !answer.positions.is_empty() {
        ui.add_space(gap);
        written(ui, answer, texts);
    }
    if let Some((count, best)) = &answer.classes {
        ui.add_space(gap);
        chance_rows(ui, texts, best, None);
        let others = usize::try_from(*count)
            .unwrap_or(usize::MAX)
            .saturating_sub(best.len());
        if others > 0 {
            let others = others.to_string();
            page::hint(
                ui,
                &texts.format("try_out.answer.others", &[("count", &others)]),
            );
        }
    }
}

/// The text of an answer in a recessed field, to be read and copied: behind the input where it
/// goes on from that, so that one sees how the model writes on.
fn written(ui: &mut Ui, answer: &Answer, texts: &UiTexts) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let name = texts.text("try_out.answer.text");
    a11y::named_scope(ui, A11yRole::Group, &name, None, |ui| {
        Frame::new()
            .fill(kit.color(Role::InsetBg))
            .stroke(Stroke::new(metrics.hairline, kit.color(Role::Border)))
            .corner_radius(kit.corner(metrics.radius_s))
            .inner_margin(kit.margin(metrics.gap_s))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let input = if answer.runs_on {
                    answer.question.prompt.as_str()
                } else {
                    ""
                };
                // Line by line, so that a line break stays one and every other hidden
                // character is written out.
                let lines = lines(input, &answer.text);
                let last = lines.len().saturating_sub(1);
                for (at, line) in lines.iter().enumerate() {
                    if at == last && answer.is_cut() {
                        line.ui_cut(ui);
                    } else {
                        line.ui(ui);
                    }
                }
            });
    });
}

/// What only some people look at, behind a fold that is open for an `expert`: how likely the
/// model found each token, and the same question on the command line.
fn closer(
    ui: &mut Ui,
    side: usize,
    state: &TryOutState,
    answer: &Answer,
    expert: bool,
    texts: &UiTexts,
    acts: &mut Vec<Act>,
) {
    let line = state.command(answer);
    if answer.positions.is_empty() && line.is_none() {
        return;
    }
    ui.add_space(theme(ui).metrics().gap_s);
    let title = texts.text("try_out.answer.closer");
    page::fold(ui, "closer", &title, expert, |ui| {
        position(ui, side, answer, texts, acts);
        if let Some(line) = line {
            command(ui, line, texts, acts);
        }
    });
}

/// The probabilities of one position of the answer, and the way to the others.
fn position(ui: &mut Ui, side: usize, answer: &Answer, texts: &UiTexts, acts: &mut Vec<Act>) {
    let last = answer.positions.len().saturating_sub(1);
    let shown = answer.shown.min(last);
    let Some(position) = answer.positions.get(shown) else {
        return;
    };
    ui.add_space(theme(ui).metrics().gap_s);
    page::subheading(ui, &texts.text("try_out.answer.chances"));
    page::button_row(ui, |ui| {
        let before = egui::Button::new(texts.text("try_out.answer.previous"));
        if ui.add_enabled(shown > 0, before).clicked() {
            acts.push(Act::Position(side, shown.saturating_sub(1)));
        }
        let next = egui::Button::new(texts.text("try_out.answer.next"));
        if ui.add_enabled(shown < last, next).clicked() {
            acts.push(Act::Position(side, shown + 1));
        }
        ui.add(Label::new(texts.format(
            "try_out.answer.position",
            &[
                ("position", &(shown + 1).to_string()),
                ("count", &(last + 1).to_string()),
            ],
        )));
    });
    chance_rows(ui, texts, &position.best, Some(&position.chosen));
}

/// The line that gives the same answer on the command line, with a button that copies it.
fn command(ui: &mut Ui, line: Result<String, WbError>, texts: &UiTexts, acts: &mut Vec<Act>) {
    ui.add_space(theme(ui).metrics().gap_s);
    page::subheading(ui, &texts.text("try_out.command.title"));
    match line {
        Ok(line) => {
            ui.add(Label::new(RichText::new(line.as_str()).monospace()).wrap());
            if ui.button(texts.text("try_out.command.copy")).clicked() {
                acts.push(Act::Copy(line));
            }
        }
        // The input holds something no line can carry safely, such as a quotation mark in
        // PowerShell.
        Err(error) => {
            let text = texts.format("try_out.command.none", &[("code", error.code())]);
            page::hint(ui, &text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_i18n::Language;

    #[test]
    fn answers_of_two_runs_of_one_minute_are_not_called_alike() {
        let texts = UiTexts::new(Language::En).unwrap();
        // Both runs are gone from the list since they were asked.
        let mut listed = ListedRuns::default();
        let two_runs = [("run-20261223-015105", 4), ("run-20261223-015148", 4)];
        assert_eq!(
            answer_names(&two_runs, &listed, &texts),
            [
                "Run of 23 Dec, 01:51:05, step 4",
                "Run of 23 Dec, 01:51:48, step 4"
            ]
        );
        // Two checkpoints of one run differ in their step.
        let one_run = [("run-20261223-015105", 4), ("run-20261223-015105", 2)];
        assert_eq!(
            answer_names(&one_run, &listed, &texts),
            [
                "Run of 23 Dec, 01:51, step 4",
                "Run of 23 Dec, 01:51, step 2"
            ]
        );
        // In the list another run of that minute stands beside it.
        listed.follow(two_runs.iter().map(|(run, _)| *run), &texts);
        assert_eq!(
            answer_names(&one_run, &listed, &texts),
            [
                "Run of 23 Dec, 01:51:05, step 4",
                "Run of 23 Dec, 01:51:05, step 2"
            ]
        );
    }
}
