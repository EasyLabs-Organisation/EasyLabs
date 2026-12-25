//! The details of the chosen block: its state and why, what can be done with it, its
//! parameters, its source with the numbers of the lines, and what a variant changed. Of a block
//! with a fault in its source, the place and the fault come first, and its line is marked.

use super::{
    Action, Arrival, OwnBlocks, find, is_approved, is_edited, is_own, is_usable, state_word,
};
use crate::areas::AreaContext;
use crate::areas::design::{block_summary, block_title, param_summary};
use crate::areas::library::{shown::visible, widgets, words::Words};
use easylabs_api::{BlockKind, GradientCheck, Source, SourceFault, ValueCheck};
use easylabs_egui_kit::{
    CardContent, Severity, Sign, ViewState, a11y, edge_stripe, focus, message_card, page,
    primary_button, progress_row, state_view, theme,
};
use easylabs_theme::Role;
use easylabs_workbench::{
    Acceptance, Arrangement, BlockInfo, ComparedWith, CoreFailure, Msg, SourceChange, SourcePlace,
    VariantDifference, value_text,
};
use egui::accesskit::Role as A11yRole;
use egui::text::LayoutJob;
use egui::{Button, CornerRadius, Frame, Id, Label, RichText, Stroke, TextFormat, TextStyle, Ui};

/// The id of the title of the details: where they take the place of the list, whoever opens them
/// with the keyboard goes on there.
pub(super) fn title_id() -> Id {
    Id::unique("easylabs.library.blocks.title")
}

/// Draws the details of the chosen block, or what to do when none is chosen.
pub(crate) fn show(
    ui: &mut Ui,
    own_blocks: &mut OwnBlocks,
    words: &Words<'_>,
    ctx: &AreaContext<'_>,
    actions: &mut Vec<Action>,
) {
    if let Some(problem) = &own_blocks.problem {
        message_card(
            ui,
            &card(words, words.t(problem.title), &problem.failure, &[]),
        );
    }
    let chosen = own_blocks
        .selected
        .as_ref()
        .and_then(|id| find(ctx.blocks, id));
    let Some(block) = chosen else {
        no_block(ui, own_blocks.arrival, words, actions);
        return;
    };
    let language = words.language();
    if own_blocks.keys_go_on > 0 {
        own_blocks.keys_go_on -= 1;
        let is_free = ui.memory(|memory| memory.focused().is_none());
        if is_free && focus::by_keyboard(ui.ctx()) {
            own_blocks.keys_go_on = 0;
            ui.memory_mut(|memory| memory.request_focus(title_id()));
        }
        ui.ctx().request_repaint();
    }
    page::details_title(ui, title_id(), &block_title(block, language));
    ui.add(Label::new(block_summary(block, language)).wrap());
    ui.add_space(theme(ui).metrics().gap_s);
    let id = visible(block.spec.id.as_str(), false);
    page::fact(ui, &words.t("blocks.name"), &id, true);
    widgets::fact(ui, &words.t("blocks.kind"), &words.t(kind(block.spec.kind)));
    let written = match block.spec.source {
        Source::Formula(_) => "blocks.written.formula",
        Source::Script(_) => "blocks.written.script",
        Source::Native => "blocks.written.native",
    };
    widgets::fact(ui, &words.t("blocks.written_as"), &words.t(written));
    if let Some(origin) = &block.spec.origin {
        widgets::fact(
            ui,
            &words.t("blocks.variant_of"),
            &visible(origin.as_str(), false),
        );
        if find(ctx.blocks, origin).is_some()
            && ui.button(words.t("blocks.show_original")).clicked()
        {
            actions.push(Action::Select(origin.clone()));
        }
    }
    let expert = ctx.state.arrangement == Arrangement::Expert;
    state(ui, words, block, expert);
    buttons(ui, own_blocks, words, ctx, block, actions);
    // The marked line belongs to what the card above says about it.
    let marked = fault_place(block).is_some();
    if marked {
        source(ui, words, block);
    }
    parameters(ui, words, block);
    if block.spec.origin.is_some() {
        difference(ui, own_blocks, words, block);
    }
    if !marked {
        source(ui, words, block);
    }
}

/// Draws what stands in the place of the details while there is no block to show.
fn no_block(ui: &mut Ui, arrival: Arrival, words: &Words<'_>, actions: &mut Vec<Action>) {
    let [title, hint] = match arrival {
        Arrival::Awaited => {
            let label = words.t("new_block.making");
            let working = ViewState::Working {
                label: &label,
                progress: None,
                cancel: false,
            };
            state_view(ui, working);
            return;
        }
        Arrival::Missed => ["blocks.not_read", "blocks.not_read_hint"],
        Arrival::Settled => ["blocks.pick", "blocks.pick_hint"],
    };
    let again = words.t("blocks.read_again");
    let shown = state_view(
        ui,
        ViewState::Empty {
            title: &words.t(title),
            hint: &words.t(hint),
            action: (arrival == Arrival::Missed).then_some(again.as_str()),
        },
    );
    if shown.action {
        actions.push(Action::ReadAgain);
    }
}

/// The key of the name of a kind of block.
fn kind(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Layer => "blocks.kinds.layer",
        BlockKind::Loss => "blocks.kinds.loss",
        BlockKind::Metric => "blocks.kinds.metric",
        BlockKind::Optimizer => "blocks.kinds.optimizer",
        BlockKind::Schedule => "blocks.kinds.schedule",
        BlockKind::Sampler => "blocks.kinds.sampler",
        BlockKind::DataStep => "blocks.kinds.data_step",
    }
}

/// The card for `failure` with the headline `title`, explained from its code with `fields`.
/// A part that needs a value only the message of the core holds is left out: the technical
/// details show that message.
fn card(
    words: &Words<'_>,
    title: String,
    failure: &CoreFailure,
    fields: &[(&str, &str)],
) -> CardContent {
    let explained = words.explain(&failure.code, fields);
    let part = |text: &str| {
        if text.contains("[missing") {
            String::new()
        } else {
            visible(text, true)
        }
    };
    CardContent {
        severity: Severity::Error,
        title,
        what: part(&explained.what),
        why: part(&explained.why),
        fix: part(&explained.fix),
        code: failure.code.clone(),
        technical: visible(&failure.message, true),
        actions: Vec::new(),
    }
}

/// A line of a source as it is shown: a tab as spaces, every other hidden character written
/// out.
fn code_line(line: &str) -> String {
    visible(&line.replace('\t', "    "), false)
}

/// Why `block` cannot be used. A fault in its source is told with its place in the headline,
/// because that is what the person has to find.
fn refusal(
    words: &Words<'_>,
    block: &BlockInfo,
    refused: &CoreFailure,
    place: Option<&SourcePlace>,
    fault: Option<&SourceFault>,
) -> CardContent {
    let headline = words.t("blocks.refused");
    let mut content = match fault {
        Some(fault) => {
            let fields: Vec<(&str, &str)> = fault
                .values
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            // The code of the fault says more than that of the block, which stays below it.
            let message = if fault.code == refused.code {
                refused.message.clone()
            } else {
                format!("{}\n{}", refused.code, refused.message)
            };
            let told = CoreFailure::other(fault.code.as_str(), message);
            card(words, headline, &told, &fields)
        }
        None => {
            let file = block
                .file
                .as_ref()
                .map(|file| file.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let fields = [("block", block.spec.id.as_str()), ("file", file.as_str())];
            card(words, headline, refused, &fields)
        }
    };
    if is_edited(block) {
        content.severity = Severity::Warning;
    }
    let line = place.and_then(|place| place.line);
    if let Some(line) = line.filter(|_| !content.what.is_empty()) {
        let what = std::mem::take(&mut content.what);
        let column = place.and_then(|place| place.column);
        content.title = placed(words, line, column, &what);
        if let Some(similar) = fault.and_then(|fault| fault.values.get("similar")) {
            let name = visible(similar, false);
            content.what = words.f("blocks.at.similar", &[("name", &name)]);
        }
    }
    content
}

/// `what` with its place before it.
fn placed(words: &Words<'_>, line: u32, column: Option<u32>, what: &str) -> String {
    let line = line.to_string();
    match column {
        Some(column) => words.f(
            "blocks.at.column",
            &[
                ("line", &line),
                ("column", &column.to_string()),
                ("what", what),
            ],
        ),
        None => words.f("blocks.at.line", &[("line", &line), ("what", what)]),
    }
}

/// What to do about a loss that passed its check and that no run can learn with, because it does
/// not take the right answers every dataset gives: the text that the recipe shows, too.
fn unsuited(block: &BlockInfo) -> Option<&'static str> {
    block.refuses_tokens.then_some(match block.spec.source {
        Source::Formula(_) => "train_loss.formula",
        Source::Native | Source::Script(_) => "train_loss.script",
    })
}

/// The state of `block` and what is wrong with it. What its check showed is behind a line to open,
/// which is open for an `expert`.
fn state(ui: &mut Ui, words: &Words<'_>, block: &BlockInfo, expert: bool) {
    let told = |ui: &mut Ui, text: &str, sign: Sign| {
        widgets::subheading(ui, &words.t("blocks.state_title"));
        widgets::marked(ui, text, sign);
    };
    let word = state_word(words, block);
    match &block.acceptance {
        Acceptance::Passed { gradient, values } => {
            match unsuited(block) {
                Some(advice) => told(ui, &words.shell(advice), Sign::Attention),
                None => told(ui, &words.t("blocks.checked"), Sign::Done),
            }
            let salt = ("easylabs.library.blocks.checked", expert);
            page::fold(ui, salt, &words.t("blocks.checked_how"), expert, |ui| {
                shown_by_the_check(ui, words, gradient, values.as_ref());
            });
        }
        Acceptance::GradientUnchecked => {
            told(ui, &word, Sign::Attention);
            widgets::quiet(ui, &words.t("blocks.gradient_unchecked"));
        }
        Acceptance::NotChecked => {
            told(ui, &word, Sign::Hint);
            widgets::quiet(ui, &words.t("blocks.draft"));
        }
        Acceptance::Failed {
            code,
            message,
            place,
            fault,
        } => {
            // The card says it all: a state above it would say it twice.
            ui.add_space(theme(ui).metrics().gap_s);
            let refused = CoreFailure::other(code.as_str(), message.as_str());
            let content = refusal(words, block, &refused, place.as_ref(), fault.as_ref());
            message_card(ui, &content);
        }
    }
}

/// What the check of a block showed that passed it: what its numbers were held to, and at how many
/// points its gradient was measured. A built-in block has no such `values`.
fn shown_by_the_check(
    ui: &mut Ui,
    words: &Words<'_>,
    gradient: &GradientCheck,
    values: Option<&ValueCheck>,
) {
    let shows = match values {
        Some(ValueCheck::Reference) => "blocks.values.reference",
        Some(ValueCheck::Recomputed) => "blocks.values.recomputed",
        Some(ValueCheck::ConsistentOnly) => "blocks.values.consistent",
        None => "blocks.values.built_in",
    };
    widgets::quiet(ui, &words.t(shows));
    if let GradientCheck::Passed { points } = gradient {
        let points = points.to_string();
        widgets::quiet(ui, &words.f("blocks.gradient", &[("points", &points)]));
    }
}

/// The text of the source of `block`, if it has one.
fn text_of(block: &BlockInfo) -> Option<&str> {
    match &block.spec.source {
        Source::Formula(text) | Source::Script(text) if !text.is_empty() => Some(text),
        _ => None,
    }
}

/// The line of the source of `block` with a fault, and the place in it, both counted from 0.
fn fault_place(block: &BlockInfo) -> Option<(usize, Option<usize>)> {
    let Acceptance::Failed {
        place: Some(place), ..
    } = &block.acceptance
    else {
        return None;
    };
    let index = |number: u32| usize::try_from(number).ok()?.checked_sub(1);
    Some((index(place.line?)?, place.column.and_then(index)))
}

/// Why no variant of `block` can be made in this project; none if it can.
fn no_variant(words: &Words<'_>, ctx: &AreaContext<'_>, block: &BlockInfo) -> Option<String> {
    if block.spec.source == Source::Native || !is_own(block) {
        Some(ctx.texts.msg(&Msg::new("form.variant.native")))
    } else if !is_approved(ctx) {
        Some(words.t("blocks.variant_read_only"))
    } else {
        None
    }
}

/// The main button of `block`, the only one that is filled: its text and what it does. A block
/// that can be used goes where it is used. One that cannot leads to its file; what an editor
/// changed there is taken over first.
fn main_action(ctx: &AreaContext<'_>, block: &BlockInfo) -> Option<(&'static str, Action)> {
    let id = block.spec.id.clone();
    if is_edited(block) {
        return Some(("blocks.take_over", Action::TakeOver));
    }
    if !is_usable(block) {
        let file = block.file.clone()?;
        let checked = block.acceptance != Acceptance::NotChecked;
        return checked.then_some(("blocks.open_editor", Action::OpenEditor(file)));
    }
    if !is_approved(ctx) {
        return None;
    }
    match block.spec.kind {
        BlockKind::Layer => Some(("blocks.put_into_graph", Action::PutIntoGraph(id))),
        BlockKind::Loss | BlockKind::Optimizer | BlockKind::Schedule => {
            Some(("blocks.use_in_training", Action::UseInTraining(id)))
        }
        BlockKind::Metric | BlockKind::Sampler | BlockKind::DataStep => None,
    }
}

/// What can be done with `block`.
fn buttons(
    ui: &mut Ui,
    own_blocks: &OwnBlocks,
    words: &Words<'_>,
    ctx: &AreaContext<'_>,
    block: &BlockInfo,
    actions: &mut Vec<Action>,
) {
    let id = &block.spec.id;
    if own_blocks.asked_discard.as_ref() == Some(id) {
        widgets::marked(ui, &words.t("blocks.discard_question"), Sign::Attention);
        widgets::buttons(ui, |ui| {
            let keep = words.t("blocks.discard_no");
            if widgets::safe_answer(ui, "discard", &keep).clicked() {
                actions.push(Action::Keep);
            }
            if ui.button(words.t("blocks.discard_yes")).clicked() {
                actions.push(Action::Discard(id.clone()));
            }
        });
        return;
    }
    // A block that does not work leads to its file: a variant of it would not work either.
    let broken = matches!(
        block.acceptance,
        Acceptance::Failed { .. } | Acceptance::GradientUnchecked
    );
    let reason = no_variant(words, ctx, block).filter(|_| !broken);
    let busy = own_blocks.writes();
    let main = main_action(ctx, block);
    let opens = matches!(&main, Some((_, Action::OpenEditor(_))));
    widgets::buttons(ui, |ui| {
        if let Some((text, action)) = main
            && primary_button(ui, &words.t(text)).clicked()
        {
            actions.push(action);
        }
        if !broken {
            let make = Button::new(words.t("blocks.make_variant"));
            let mut made = ui.add_enabled(reason.is_none() && !busy, make);
            if let Some(reason) = &reason {
                made = made.on_disabled_hover_text(reason.as_str());
            }
            if made.clicked() {
                actions.push(Action::MakeVariant(id.clone()));
            }
        }
        if let Some(file) = block.file.as_ref().filter(|_| !opens)
            && ui.button(words.t("blocks.open_editor")).clicked()
        {
            actions.push(Action::OpenEditor(file.clone()));
        }
        // Only what the project may change is offered for removal.
        if is_own(block)
            && block.spec.origin.is_some()
            && widgets::asking_button(
                ui,
                "discard",
                is_approved(ctx) && !busy,
                &words.t("blocks.discard"),
            )
            .clicked()
        {
            actions.push(Action::AskDiscard(id.clone()));
        }
    });
    if let Some(reason) = reason {
        widgets::quiet(ui, &reason);
    }
    if own_blocks.making.is_some() {
        progress_row(ui, &words.t("blocks.making"), None, false);
    }
    if own_blocks.discarding.is_some() {
        progress_row(ui, &words.t("blocks.discarding"), None, false);
    }
}

fn parameters(ui: &mut Ui, words: &Words<'_>, block: &BlockInfo) {
    if block.spec.params.is_empty() {
        return;
    }
    let language = words.language();
    widgets::subheading(ui, &words.t("blocks.params"));
    for param in &block.spec.params {
        let default = param.default.as_ref().map_or_else(
            || words.t("blocks.param_needed"),
            |value| {
                words.f(
                    "blocks.param_default",
                    &[("value", &visible(&value_text(value, language), false))],
                )
            },
        );
        let summary = param_summary(block, &param.name, &param.summary, language);
        widgets::fact(
            ui,
            &visible(&param.name, false),
            &format!("{summary} {default}"),
        );
    }
}

/// The frame of a source, in which `add` draws its lines without a gap between them.
fn listing_frame(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let kit = theme(ui);
    Frame::new()
        .fill(kit.color(Role::InsetBg))
        .corner_radius(kit.corner(kit.metrics().radius_s))
        .inner_margin(kit.margin_xy(0.0, kit.metrics().gap_s))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
}

/// `lines` of a source as one text that can be selected and copied.
fn code_lines(ui: &mut Ui, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let kit = theme(ui);
    Frame::new()
        .inner_margin(kit.margin_xy(kit.metrics().gap_s, 0.0))
        .show(ui, |ui| {
            ui.add(
                Label::new(RichText::new(lines.join("\n")).monospace())
                    .wrap()
                    .selectable(true),
            );
        });
}

/// The line of a source with a fault: on a ground and with a stripe of its own, and named
/// `name` for a screen reader.
fn marked_line(ui: &mut Ui, name: &str, line: LayoutJob) {
    let kit = theme(ui);
    let metrics = kit.metrics();
    a11y::named_scope(ui, A11yRole::Group, name, None, |ui| {
        let shown = Frame::new()
            .fill(kit.color(Role::HoverBg))
            .inner_margin(kit.margin_xy(metrics.gap_s, 0.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(line).wrap().selectable(true));
            });
        edge_stripe(
            ui.painter(),
            shown.response.rect,
            CornerRadius::ZERO,
            metrics.stripe_width,
            kit.color(Sign::Problem.role()),
        );
    });
}

/// `line` in three parts around what stands `at` the character counted from 0: a whole name
/// or number, or any other character alone. Behind the end of the line nothing stands.
fn around(line: &str, at: usize) -> (&str, &str, &str) {
    let part_of_name = |character: char| character.is_alphanumeric() || character == '_';
    let start = line
        .char_indices()
        .nth(at)
        .map_or(line.len(), |(index, _)| index);
    let (before, rest) = line.split_at(start);
    let end = match rest.chars().next() {
        Some(first) if part_of_name(first) => rest
            .find(|character: char| !part_of_name(character))
            .unwrap_or(rest.len()),
        Some(first) => first.len_utf8(),
        None => 0,
    };
    let (found, after) = rest.split_at(end);
    (before, found, after)
}

/// The text of a line after its `number`, with a line in `mark` under what stands at `place`.
fn underlined(
    number: &str,
    line: &str,
    place: Option<usize>,
    format: TextFormat,
    mark: Stroke,
) -> LayoutJob {
    let (before, found, after) = match place {
        Some(at) => around(line, at),
        None => (line, "", ""),
    };
    let mut job = LayoutJob::default();
    job.append(
        &format!("{number}{}", code_line(before)),
        0.0,
        format.clone(),
    );
    if place.is_some() {
        // Behind the end of the line a space stands in for the character that is missing.
        let found = if found.is_empty() { " " } else { found };
        let marked = TextFormat {
            underline: mark,
            ..format.clone()
        };
        job.append(&code_line(found), 0.0, marked);
        if !after.is_empty() {
            job.append(&code_line(after), 0.0, format);
        }
    }
    job
}

/// The source with the numbers of its lines, which a fault names. The line of the fault is
/// marked.
fn source(ui: &mut Ui, words: &Words<'_>, block: &BlockInfo) {
    let Some(text) = text_of(block) else {
        return;
    };
    widgets::subheading(ui, &words.t("blocks.source"));
    let mut lines: Vec<&str> = text.lines().collect();
    let fault = fault_place(block).filter(|(line, _)| *line <= lines.len());
    if fault.is_some_and(|(line, _)| line == lines.len()) {
        // Something is missing behind the last line.
        lines.push("");
    }
    let width = lines.len().to_string().len();
    let number = |index: usize| format!("{:>width$}  ", index + 1);
    let numbered: Vec<String> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| format!("{}{}", number(index), code_line(line)))
        .collect();
    listing_frame(ui, |ui| {
        let Some((line, place)) = fault else {
            code_lines(ui, &numbered);
            return;
        };
        code_lines(ui, &numbered[..line]);
        let kit = theme(ui);
        let format = TextFormat::simple(
            TextStyle::Monospace.resolve(ui.style()),
            kit.color(Role::Text),
        );
        let mark = Stroke::new(kit.metrics().strong_stroke, kit.color(Sign::Problem.role()));
        let marked = underlined(&number(line), lines[line], place, format, mark);
        marked_line(ui, &words.t("blocks.at.mark"), marked);
        code_lines(ui, &numbered[line + 1..]);
    });
}

/// What differs between the variant `block` and its original.
fn difference(ui: &mut Ui, own_blocks: &OwnBlocks, words: &Words<'_>, block: &BlockInfo) {
    widgets::subheading(ui, &words.t("blocks.difference"));
    if is_edited(block) {
        widgets::quiet(ui, &words.t("blocks.difference_edited"));
        return;
    }
    let found = own_blocks
        .difference
        .as_ref()
        .filter(|(of, _)| of.variant == block.spec.id && of.sources.0 == block.spec.source);
    match found {
        None => {
            progress_row(ui, &words.t("blocks.comparing"), None, false);
        }
        Some((_, Err(failure))) => {
            message_card(
                ui,
                &card(words, words.t("blocks.compare_failed"), failure, &[]),
            );
        }
        Some((_, Ok(difference))) => changes(ui, words, difference),
    }
}

fn changes(ui: &mut Ui, words: &Words<'_>, difference: &VariantDifference) {
    match difference.with {
        ComparedWith::Original => {}
        ComparedWith::KeptCopy => {
            widgets::marked(ui, &words.t("blocks.with.kept_copy"), Sign::Hint);
        }
        ComparedWith::KeptCopyAlone => {
            widgets::marked(ui, &words.t("blocks.with.kept_copy_alone"), Sign::Hint);
        }
        ComparedWith::ChangedOriginal => {
            widgets::marked(
                ui,
                &words.t("blocks.with.changed_original"),
                Sign::Attention,
            );
        }
    }
    if difference.same {
        widgets::quiet(ui, &words.t("blocks.same"));
        return;
    }
    widgets::quiet(ui, &words.t("blocks.difference_legend"));
    let lines: Vec<String> = difference
        .lines
        .iter()
        .map(|line| {
            let mark = match line.change {
                SourceChange::Same => ' ',
                SourceChange::Removed => '-',
                SourceChange::Added => '+',
            };
            format!("{mark} {}", code_line(&line.text))
        })
        .collect();
    listing_frame(ui, |ui| code_lines(ui, &lines));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiTexts;
    use easylabs_api::{BlockError, CheckError, OpsError, ParamKind, UseError};
    use easylabs_i18n::Language;
    use easylabs_ir::BlockId;
    use egui::Color32;

    #[test]
    fn a_name_is_marked_whole_and_any_other_character_alone() {
        assert_eq!(around("relu(x", 4), ("relu", "(", "x"));
        assert_eq!(around("gathr(x)", 0), ("", "gathr", "(x)"));
        assert_eq!(around("ä * β_2", 4), ("ä * ", "β_2", ""));
        assert_eq!(around("relu(x", 6), ("relu(x", "", ""));
        assert_eq!(around("relu(x", 99), ("relu(x", "", ""));
        assert_eq!(around("", 0), ("", "", ""));
    }

    #[test]
    fn the_place_of_a_fault_is_underlined_and_a_missing_character_too() {
        let mark = Stroke::new(2.0, Color32::RED);
        let marked = |line: &str, place| {
            let job = underlined("2  ", line, place, TextFormat::default(), mark);
            let under: Vec<String> = job
                .sections
                .iter()
                .filter(|section| section.format.underline == mark)
                .map(|section| {
                    let range = section.byte_range.start.0..section.byte_range.end.0;
                    job.text[range].to_owned()
                })
                .collect();
            (job.text, under.concat())
        };
        let of = |text: &str, under: &str| (text.to_owned(), under.to_owned());
        assert_eq!(marked("relu(x", Some(4)), of("2  relu(x", "("));
        assert_eq!(marked("relu(x", Some(6)), of("2  relu(x ", " "));
        assert_eq!(
            marked("\tx\u{202e}", Some(2)),
            of("2      x[U+202E]", "[U+202E]")
        );
        assert_eq!(marked("relu(x", None), of("2  relu(x", ""));
    }

    /// A part of an explanation that names a value the fault does not have is left out, so the
    /// person would not learn it.
    #[test]
    fn every_fault_the_check_finds_is_explained_without_a_gap() {
        let block = BlockId::new("my.example_loss");
        let text = || "x".to_owned();
        let source = || BlockError::Invalid { reason: text() };
        let faults = [
            CheckError::Settings { reason: text() },
            CheckError::Example {
                block: block.clone(),
                reason: text(),
            },
            CheckError::Use(UseError::UnknownBlock {
                block: block.clone(),
            }),
            CheckError::Use(UseError::WrongKind {
                block: block.clone(),
                expected: BlockKind::Loss,
                found: BlockKind::Layer,
            }),
            CheckError::Use(UseError::UnknownParam {
                block: block.clone(),
                param: text(),
            }),
            CheckError::Use(UseError::MissingParam {
                block: block.clone(),
                param: text(),
            }),
            CheckError::Use(UseError::ParamType {
                block: block.clone(),
                param: text(),
                expected: ParamKind::Int,
                found: "text",
            }),
            CheckError::Use(UseError::Rejected {
                block: block.clone(),
                source: source(),
            }),
            CheckError::Shape {
                block: block.clone(),
                reason: text(),
            },
            CheckError::NotFinite {
                block: block.clone(),
                what: text(),
            },
            CheckError::NotDeterministic {
                block: block.clone(),
                what: text(),
            },
            CheckError::Gradient {
                block: block.clone(),
                variable: text(),
                entry: text(),
                derived: 1.5,
                measured: 2.5,
            },
            CheckError::Unmeasurable {
                block: block.clone(),
                variable: text(),
                points: 4,
                difference: 0.01,
            },
            CheckError::Block {
                block: block.clone(),
                source: source(),
            },
            CheckError::Ops {
                block: block.clone(),
                source: OpsError::Shape {
                    operation: "add",
                    reason: text(),
                },
            },
            CheckError::Reference {
                block: block.clone(),
                reason: text(),
            },
            CheckError::NoReference {
                block: block.clone(),
                kind: BlockKind::Loss,
            },
            CheckError::Behaviour {
                block: block.clone(),
                kind: BlockKind::Schedule,
                reason: text(),
            },
            CheckError::InputChanged {
                block,
                what: text(),
            },
        ];
        for language in [Language::En, Language::De] {
            let window = UiTexts::new(language).unwrap();
            let words = Words::new(&window).unwrap();
            for error in &faults {
                let fault = error.fault();
                let fields: Vec<(&str, &str)> = fault
                    .values
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect();
                let told = words.explain(&fault.code, &fields);
                let known = told.known;
                let parts = [told.what, told.why, told.fix].join(" ");
                assert!(
                    known && !parts.contains("[missing"),
                    "{language:?} {}: {parts}",
                    fault.code
                );
            }
        }
    }
}
