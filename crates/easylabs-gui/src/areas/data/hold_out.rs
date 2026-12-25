//! What a dataset holds back for checking: both parts with what is in them, or why there is
//! only the part to train on, and the way from such a dataset to a new one with both.
//!
//! What a file was divided in is known from the moment it was added until the project is
//! closed; later only the sizes of the parts are. The share and the seed ([`Share`]) are the
//! same for a file that is added and for a dataset that is there.

use super::DataArea;
use super::detail::number_row;
use super::leftovers::{clean_label, is_unfinished};
use super::media::card;
use super::parts::{DataPart, End, look};
use super::project_of;
use super::view::{free_name, name_problem, part_fact, size_text, whole};
use crate::areas::part::AreaPart;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    CardContent, FieldState, FieldView, Sign, a11y, message_card, page, param_field,
    primary_button, progress_row, status_line, theme,
};
use easylabs_ir::DatasetSplit;
use easylabs_workbench::{
    Arrangement, CoreFailure, DatasetAdded, DatasetInfo, EvaluationChoice, HeldOut, HoldOut, Msg,
    SplitIntegrity, SplitUnit, TRAINING_PART, TaskHandle, TaskId,
};
use egui::accesskit::Role as A11yRole;
use egui::{Button, DragValue, Ui};
use std::sync::Arc;

/// The largest seed the field takes: a field of numbers keeps every digit up to here.
const MOST_SEED: u64 = u32::MAX as u64;

/// How much is held back, and the seed it is drawn with, as the person sets them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Share {
    /// From 1 to 99.
    pub(super) percent: u16,
    pub(super) seed: u64,
}

impl Default for Share {
    fn default() -> Self {
        let usual = HoldOut::default();
        Self {
            percent: usual.per_mille / 10,
            seed: usual.seed,
        }
    }
}

impl Share {
    pub(super) fn hold_out(self) -> HoldOut {
        HoldOut {
            seed: self.seed,
            per_mille: self.percent.saturating_mul(10),
        }
    }
}

/// The share and the seed, behind a fold.
pub(super) fn share_ui(ui: &mut Ui, id: &str, share: &mut Share, expert: bool, texts: &UiTexts) {
    let title = texts.text("data.hold_out.advanced");
    page::fold(ui, id, &title, expert, |ui| {
        let names = [
            texts.text("data.hold_out.share"),
            texts.text("data.hold_out.seed"),
        ];
        let width = page::fact_width(ui, &names.each_ref().map(String::as_str));
        let percent = DragValue::new(&mut share.percent).range(1..=99);
        number_row(ui, width, &names[0], percent);
        page::hint(ui, &texts.text("data.hold_out.share_hint"));
        let seed = DragValue::new(&mut share.seed).range(0..=MOST_SEED);
        number_row(ui, width, &names[1], seed);
        page::hint(ui, &texts.text("data.hold_out.seed_hint"));
        page::hint(ui, &texts.text("data.hold_out.together"));
    });
}

/// What became of the part to hold back, in a sentence or two.
pub(super) fn verdict(held_out: &HeldOut, texts: &UiTexts) -> String {
    match held_out {
        HeldOut::Parts(parts) => texts.format(
            "data.hold_out.done",
            &[
                ("train", &whole(parts.train.entries, texts)),
                ("held", &whole(parts.validation.entries, texts)),
            ],
        ),
        HeldOut::TooFew { .. } => texts.text("data.hold_out.too_few"),
        HeldOut::TooMany { entries, most } => texts.format(
            "data.hold_out.too_many",
            &[
                ("entries", &whole(*entries, texts)),
                ("most", &whole(*most, texts)),
            ],
        ),
    }
}

/// What was kept together when a file was divided.
fn kept_together(unit: &SplitUnit, texts: &UiTexts) -> String {
    match unit {
        SplitUnit::Paragraphs => texts.text("data.hold_out.by_paragraphs"),
        SplitUnit::Lines(count) => texts.format(
            "data.hold_out.by_lines",
            &[("count", &whole(*count, texts))],
        ),
        SplitUnit::Field(_) => texts.text("data.hold_out.by_question"),
        SplitUnit::Entries => texts.text("data.hold_out.by_entries"),
    }
}

/// Both parts with what is in them, as far as `found` knows it.
fn parts_ui(
    ui: &mut Ui,
    train: &DatasetSplit,
    held: &DatasetSplit,
    found: Option<&HeldOut>,
    expert: bool,
    texts: &UiTexts,
) {
    let parts = match found {
        Some(HeldOut::Parts(parts)) => Some(parts),
        _ => None,
    };
    for (split, entries) in [
        (train, parts.map(|parts| parts.train.entries)),
        (held, parts.map(|parts| parts.validation.entries)),
    ] {
        let size = size_text(split.bytes, texts);
        let amount = match entries {
            Some(1) => texts.format("data.hold_out.amount_one", &[("size", &size)]),
            Some(entries) => texts.format(
                "data.hold_out.amount",
                &[("entries", &whole(entries, texts)), ("size", &size)],
            ),
            None => size,
        };
        part_fact(ui, &split.name, &amount, expert, texts);
    }
    if let Some(parts) = parts {
        page::hint(ui, &kept_together(&parts.unit, texts));
    }
    page::hint(ui, &texts.text("data.hold_out.use"));
}

/// Whether every file of `dataset` is there and none is known to have changed.
fn is_as_added(dataset: &DatasetInfo) -> bool {
    !dataset.splits.iter().any(|(_, state)| {
        matches!(
            state,
            SplitIntegrity::Changed { .. } | SplitIntegrity::Missing
        )
    })
}

/// The card for a dataset that was not divided, whose parts would have been called `name`. The
/// general explanation of a dataset that is too small names ways the window does not have.
/// What a stopped step left under `name` can be removed from the card.
fn refused_card(failure: &CoreFailure, name: &str, texts: &UiTexts) -> CardContent {
    let title = texts.text("data.hold_out.failed");
    let close = texts.text("data.import.dismiss");
    if is_unfinished(failure) {
        let actions = vec![clean_label(name, texts), close];
        return card(failure, title, &[("dataset", name)], texts, actions);
    }
    let card = card(failure, title, &[("dataset", name)], texts, vec![close]);
    if failure.code != "EL-DATA-040" {
        return card;
    }
    CardContent {
        what: texts.text("data.hold_out.small_what"),
        why: texts.text("data.hold_out.small_why"),
        fix: texts.text("data.hold_out.small_fix"),
        ..card
    }
}

/// A new dataset with both parts, about to be made.
struct Draft {
    /// The dataset it is made of.
    of: String,
    name: String,
    share: Share,
    /// Why the last try failed.
    failure: Option<CoreFailure>,
}

/// What takes the keyboard focus in the next frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    /// The button that opens the form.
    Open,
    /// The name of the new dataset.
    Name,
}

/// What the person did in the section this frame.
enum Act {
    Open,
    Make,
    Cancel,
    /// Remove what a stopped step left under the name of the new dataset.
    Clean,
    CloseFailure,
    Leave,
}

/// The part held back, in the details of the dataset chosen.
#[derive(Default)]
pub(super) struct HoldOutPart {
    draft: Option<Draft>,
    /// The new dataset is made.
    work: Option<TaskHandle<DatasetAdded>>,
    /// How far that is, from 0 to 1, if known.
    progress: Option<f32>,
    focus: Option<Focus>,
}

impl HoldOutPart {
    /// Opens the form for a new dataset made of `dataset`.
    fn open(&mut self, dataset: &str, area: &DataArea) {
        let name = free_name(format!("{dataset}_parts"), |name| area.is_taken(name));
        self.draft = Some(Draft {
            of: dataset.to_owned(),
            name,
            share: Share::default(),
            failure: None,
        });
        self.focus = Some(Focus::Name);
    }

    /// Makes the new dataset of the form.
    fn make(&mut self, area: &DataArea, ctx: &AreaContext<'_>) {
        let (Some(project), Some(draft)) = (project_of(ctx), &mut self.draft) else {
            return;
        };
        draft.failure = None;
        let source = Arc::clone(&area.source);
        let dataset = draft.of.clone();
        let name = draft.name.clone();
        let hold_out = draft.share.hold_out();
        let task = ctx
            .tasks
            .spawn(Msg::new("data.hold_out.task"), true, move |task| {
                source.hold_out_part(&project, &dataset, &name, hold_out, task)
            });
        self.work = Some(task);
    }

    /// Cancels what runs; `true` if something did.
    fn cancel(&self) -> bool {
        self.work.as_ref().is_some_and(TaskHandle::cancel)
    }

    /// Why `dataset` has only the part to train on, and how a part is held back of it.
    fn missing_ui(
        &mut self,
        ui: &mut Ui,
        dataset: &DatasetInfo,
        area: &DataArea,
        ctx: &AreaContext<'_>,
    ) -> Option<Act> {
        let texts = ctx.texts;
        match area.held_out.get(&dataset.manifest.name) {
            Some(found @ HeldOut::TooFew { .. }) => {
                status_line(ui, Sign::Attention, &verdict(found, texts));
                page::hint(ui, &texts.text("data.hold_out.too_few_fix"));
                return None;
            }
            Some(found @ HeldOut::TooMany { .. }) => {
                status_line(ui, Sign::Attention, &verdict(found, texts));
                page::hint(ui, &texts.text("data.hold_out.too_many_fix"));
            }
            _ => {
                status_line(ui, Sign::Hint, &texts.text("data.hold_out.none"));
            }
        }
        ui.add_space(theme(ui).metrics().gap_s);
        let of = self.draft.as_ref().map(|draft| draft.of.as_str());
        if of == Some(dataset.manifest.name.as_str()) {
            return self.form_ui(ui, area, ctx);
        }
        let reason = if !is_as_added(dataset) {
            Some("data.hold_out.files_first")
        } else if self.work.is_some() {
            Some("data.hold_out.busy")
        } else {
            None
        };
        if let Some(reason) = reason {
            status_line(ui, Sign::Hint, &texts.text(reason));
        }
        let start = Button::new(texts.text("data.hold_out.start"));
        let start = ui.add_enabled(reason.is_none(), start);
        if self.focus.take_if(|focus| *focus == Focus::Open).is_some() {
            start.request_focus();
        }
        start.clicked().then_some(Act::Open)
    }

    /// The form of the new dataset, its progress while it is made, or why it was not.
    fn form_ui(&mut self, ui: &mut Ui, area: &DataArea, ctx: &AreaContext<'_>) -> Option<Act> {
        let texts = ctx.texts;
        let gap = theme(ui).metrics().gap_s;
        let expert = ctx.state.arrangement == Arrangement::Expert;
        let running = self.work.is_some();
        let progress = self.progress;
        let focus = self.focus.take_if(|focus| *focus == Focus::Name);
        let draft = self.draft.as_mut()?;
        let old = area.shown_name(&draft.of, ctx);
        // The dataset that is being made can have its name already.
        let problem = if running {
            None
        } else {
            name_problem(&draft.name, area.is_taken(&draft.name), ctx)
        };
        page::hint(
            ui,
            &texts.format(
                "data.hold_out.new",
                &[
                    ("percent", &draft.share.percent.to_string()),
                    ("name", &old),
                ],
            ),
        );
        ui.add_space(gap);
        ui.add_enabled_ui(!running, |ui| {
            let field = param_field(
                ui,
                &mut draft.name,
                &FieldView {
                    label: &texts.text("data.hold_out.name"),
                    summary: &texts.text("media.window.name_hint"),
                    hint: "",
                    state: problem
                        .as_deref()
                        .map_or(FieldState::Default, FieldState::Invalid),
                },
            );
            if focus.is_some() {
                field.response.request_focus();
            }
            ui.add_space(gap);
            share_ui(ui, "hold_out.advanced", &mut draft.share, expert, texts);
        });
        ui.add_space(gap);
        if running {
            let label = texts.format("data.hold_out.running", &[("name", &old)]);
            let row = a11y::named_scope(ui, A11yRole::Group, &label, None, |ui| {
                progress_row(ui, &label, progress, true)
            });
            return row.inner.then_some(Act::Cancel);
        }
        let mut act = None;
        if let Some(failure) = &draft.failure {
            let content = refused_card(failure, &draft.name, texts);
            let card = ui.push_id("hold_out_failed", |ui| message_card(ui, &content));
            act = card.inner.map(|chosen| match chosen {
                0 if is_unfinished(failure) => Act::Clean,
                _ => Act::CloseFailure,
            });
            ui.add_space(gap);
        }
        page::button_row(ui, |ui| {
            let make = texts.text("data.hold_out.make");
            let button = ui
                .add_enabled_ui(problem.is_none(), |ui| primary_button(ui, &make))
                .inner;
            if button.clicked() {
                act = Some(Act::Make);
            }
            if ui.button(texts.text("data.hold_out.leave")).clicked() {
                act = Some(Act::Leave);
            }
        });
        act
    }
}

impl AreaPart<DataArea> for HoldOutPart {
    fn forget(&mut self) {
        self.cancel();
        *self = Self::default();
    }

    fn update(&mut self, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        self.progress = None;
        let Some(task) = self.work.take() else {
            return;
        };
        match look(&task) {
            End::Running(progress) => {
                self.progress = progress.and_then(|progress| progress.fraction());
                self.work = Some(task);
            }
            End::Done(added) => {
                self.draft = None;
                area.dataset_added(added, "data.hold_out.made", ctx);
            }
            End::Failed(failure) => {
                let text = ctx.texts.text("data.hold_out.failed");
                ctx.request(ShellRequest::Announce(text));
                if is_unfinished(&failure) {
                    // What holds the name may have been left since the list was read.
                    area.read(ctx);
                }
                if let Some(draft) = &mut self.draft {
                    draft.failure = Some(failure);
                }
            }
            End::Cancelled => {
                let text = ctx.texts.text("data.hold_out.cancelled");
                ctx.request(ShellRequest::Announce(text));
                self.focus = Some(Focus::Name);
            }
        }
    }

    fn cancel_task(&mut self, id: TaskId) -> bool {
        let own = self.work.as_ref().is_some_and(|task| task.id() == id);
        own && self.cancel()
    }

    fn is_busy(&self) -> bool {
        self.work.is_some()
    }

    /// The new dataset is written into the project: the window waits for its end.
    fn is_saving(&self) -> bool {
        self.work.is_some()
    }
}

impl DataPart for HoldOutPart {
    fn below_parts_ui(
        &mut self,
        ui: &mut Ui,
        dataset: &DatasetInfo,
        area: &mut DataArea,
        ctx: &mut AreaContext<'_>,
    ) {
        let part = |name: &str| {
            let mut splits = dataset.manifest.splits.iter();
            splits.find(|split| split.name == name)
        };
        let Some(train) = part(TRAINING_PART) else {
            return;
        };
        let texts = ctx.texts;
        let expert = ctx.state.arrangement == Arrangement::Expert;
        let act = page::section(
            ui,
            "hold_out",
            &texts.text("data.hold_out.title"),
            Some(&texts.text("data.hold_out.hint")),
            |ui| match part(EvaluationChoice::HELD_OUT) {
                Some(held) => {
                    let found = area.held_out.get(&dataset.manifest.name);
                    parts_ui(ui, train, held, found, expert, texts);
                    // Nobody was asked for the share of a file that was added just now: say where
                    // it is chosen. With any other dataset the person has no use for that.
                    let just_added = area.just_added.as_ref() == Some(&dataset.manifest.name);
                    if !expert && just_added {
                        page::hint(ui, &texts.text("data.hold_out.other_share"));
                    }
                    None
                }
                None => self.missing_ui(ui, dataset, area, ctx),
            },
        );
        match act {
            Some(Act::Open) => self.open(&dataset.manifest.name, area),
            Some(Act::Make) => self.make(area, ctx),
            Some(Act::Cancel) => {
                self.cancel();
            }
            Some(act @ (Act::Clean | Act::CloseFailure)) => {
                if let Some(draft) = &mut self.draft {
                    draft.failure = None;
                    if matches!(act, Act::Clean) {
                        area.clean_wanted = Some(draft.name.clone());
                    }
                }
                self.focus = Some(Focus::Name);
            }
            Some(Act::Leave) => {
                self.draft = None;
                self.focus = Some(Focus::Open);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_workbench::{HeldParts, PartReport};

    fn parts(train: u64, held: u64) -> HeldOut {
        let part = |entries| PartReport {
            units: entries,
            entries,
            bytes: entries * 10,
        };
        HeldOut::Parts(HeldParts {
            unit: SplitUnit::Entries,
            train: part(train),
            validation: part(held),
        })
    }

    #[test]
    fn the_usual_share_is_that_of_the_core() {
        assert_eq!(Share::default().hold_out(), HoldOut::default());
        let share = Share {
            percent: 99,
            seed: 3,
        };
        assert_eq!(share.hold_out().per_mille, 990);
    }

    #[test]
    fn every_outcome_is_said_in_full_in_both_languages() {
        for language in easylabs_i18n::LANGUAGES {
            let texts = UiTexts::new(language).unwrap();
            for held_out in [
                parts(1_080, 120),
                HeldOut::TooFew { units: 1 },
                HeldOut::TooMany {
                    entries: 9_000_000,
                    most: 1_000_000,
                },
            ] {
                let said = verdict(&held_out, &texts);
                assert!(!said.contains('{') && !said.contains("[missing"), "{said}");
            }
            for unit in [
                SplitUnit::Paragraphs,
                SplitUnit::Lines(4),
                SplitUnit::Field("prompt".to_owned()),
                SplitUnit::Entries,
            ] {
                let said = kept_together(&unit, &texts);
                assert!(!said.contains('{') && !said.contains("[missing"), "{said}");
            }
        }
        let german = UiTexts::new(easylabs_i18n::Language::De).unwrap();
        let said = verdict(&parts(1_080, 120), &german);
        assert!(said.contains("1.080") && said.contains("120"), "{said}");
    }

    #[test]
    fn a_dataset_too_small_is_not_sent_to_ways_the_window_lacks() {
        let texts = UiTexts::new(easylabs_i18n::Language::En).unwrap();
        let small = CoreFailure::other("EL-DATA-040", "1 unit");
        let card = refused_card(&small, "poems_parts", &texts);
        assert_eq!(card.what, texts.text("data.hold_out.small_what"));
        assert_eq!(card.code, "EL-DATA-040");
        let other = CoreFailure::other("EL-DATA-052", "no room");
        let card = refused_card(&other, "poems_parts", &texts);
        assert_ne!(card.what, texts.text("data.hold_out.small_what"));
    }

    #[test]
    fn a_name_a_stopped_step_holds_can_be_freed_from_the_card() {
        for language in easylabs_i18n::LANGUAGES {
            let texts = UiTexts::new(language).unwrap();
            let held = CoreFailure::other("EL-DATA-019", "it was not finished");
            let card = refused_card(&held, "poems_parts", &texts);
            assert!(card.what.contains("poems_parts"), "{}", card.what);
            assert_eq!(card.actions.len(), 2);
            assert!(card.actions[0].contains("poems_parts"), "{card:?}");
            // The advice names the button as it stands there, but for the quotes around the name.
            let plain = |text: &str| text.replace(['“', '”', '„', '‘', '’', '‚'], "");
            let button = plain(&card.actions[0]);
            assert!(plain(&card.fix).contains(&button), "{}", card.fix);
        }
    }
}
