//! Datasets of preference pairs: what the pairs of the dataset chosen look like, and what that
//! means for a training with them.
//!
//! Only a file of lines can hold pairs, so only of such a dataset the core is asked, once per
//! state of its files. It reads every pair for that; the reading shows how far it is and can
//! be cancelled. A dataset that holds something else gets no section.

use super::DataArea;
use super::parts::DataPart;
use super::project_of;
use super::view::{failure_card, part_label, whole, with_part_in_files};
use crate::areas::part::AreaPart;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{Sign, ViewState, page, state_view, status_line, theme};
use easylabs_ir::DatasetFormat;
use easylabs_workbench::{
    Area, Arrangement, CoreFailure, DatasetInfo, EvaluationChoice, FEW_HELD_OUT_PAIRS,
    LengthSummary, Msg, PreferenceDescription, PreferenceInfo, SplitIntegrity, TRAINING_PART,
    TaskHandle, TaskId, TaskPoll, WbError, chosen_longer_share,
};
use egui::Ui;
use std::sync::Arc;

/// From this share of the pairs on, one length wins so often that a model can learn the length
/// instead of the content.
const ONE_SIDED: f64 = 0.7;
/// Below this number of pairs a dataset is one for trying out.
const FEW_PAIRS: u64 = 100;

/// What is known of the pairs of a dataset.
#[derive(Default)]
enum State {
    /// Nothing to show: no dataset that can hold pairs is chosen, or it holds none.
    #[default]
    None,
    /// Being read, and how far, if that is known. The answer is none for a dataset without
    /// pairs.
    Reading(TaskHandle<Option<PreferenceInfo>>, Option<f32>),
    Ready(PreferenceInfo),
    /// Reading was cancelled; it starts again only when asked.
    Stopped,
    Failed(CoreFailure),
}

/// The description of the pairs, in the details of the dataset chosen.
#[derive(Default)]
pub(super) struct PreferencesPart {
    /// The dataset `state` is about, as it was then.
    of: Option<DatasetInfo>,
    state: State,
}

/// What a length wins: how often the preferred answer is the longer one, the shorter one, or
/// neither often enough to matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lean {
    Longer,
    Shorter,
    Neither,
}

impl Lean {
    fn of(pairs: &PreferenceDescription) -> Self {
        let shorter = pairs.rejected_longer as f64;
        if chosen_longer_share(pairs).is_some_and(|share| share >= ONE_SIDED) {
            Self::Longer
        } else if pairs.pairs > 0 && shorter / pairs.pairs as f64 >= ONE_SIDED {
            Self::Shorter
        } else {
            Self::Neither
        }
    }
}

/// Whether `dataset` can hold pairs and its files are as they were added.
fn can_be_read(dataset: &DatasetInfo) -> bool {
    dataset.manifest.format == DatasetFormat::JsonLines
        && !dataset.splits.iter().any(|(_, state)| {
            matches!(
                state,
                SplitIntegrity::Missing | SplitIntegrity::Changed { .. }
            )
        })
}

/// `part` of `whole` in whole percent.
fn percent(part: u64, whole: u64) -> String {
    let share = if whole == 0 {
        0.0
    } else {
        100.0 * part as f64 / whole as f64
    };
    format!("{share:.0}")
}

impl PreferencesPart {
    fn cancel(&mut self) {
        if let State::Reading(task, _) = &self.state {
            task.cancel();
        }
        self.state = State::None;
    }

    /// Asks what the pairs of `dataset` look like, if it holds some.
    fn read(&mut self, dataset: &DatasetInfo, ctx: &AreaContext<'_>) {
        self.cancel();
        let Some(project) = project_of(ctx) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let name = dataset.manifest.name.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("data.pairs.task"), true, move |task| {
                let names = match core.preference_datasets(&project, task) {
                    Ok(names) => names,
                    // A core without pairs has no dataset of them.
                    Err(failure) if is_not_offered(&failure) => return Ok(None),
                    Err(failure) => return Err(failure),
                };
                if !names.contains(&name) {
                    return Ok(None);
                }
                core.describe_preferences(&project, &name, task).map(Some)
            });
        self.state = State::Reading(task, None);
    }

    /// Takes the answer if it arrived.
    fn poll(&mut self) {
        let State::Reading(task, progress) = &mut self.state else {
            return;
        };
        self.state = match task.poll() {
            TaskPoll::Running(at) => {
                *progress = at.and_then(|at| at.fraction());
                return;
            }
            TaskPoll::Done(Ok(Some(info))) => State::Ready(info),
            TaskPoll::Done(Ok(None)) => State::None,
            TaskPoll::Done(Err(failure)) if !failure.is_cancelled() => State::Failed(failure),
            TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => State::Stopped,
        };
    }

    /// Draws what is known; `true` if the person wants it read again.
    fn body(&self, ui: &mut Ui, expert: bool, texts: &UiTexts) -> bool {
        match &self.state {
            State::None => false,
            State::Reading(task, progress) => {
                let view = state_view(
                    ui,
                    ViewState::Loading {
                        label: &texts.text("data.pairs.reading"),
                        progress: *progress,
                        cancel: true,
                    },
                );
                if view.cancel {
                    task.cancel();
                }
                false
            }
            State::Stopped => {
                page::hint(ui, &texts.text("data.pairs.stopped"));
                ui.button(texts.text("data.pairs.again")).clicked()
            }
            State::Failed(failure) => {
                let content = failure_card(
                    failure,
                    texts.text("data.pairs.failed"),
                    texts,
                    vec![texts.text("data.pairs.again")],
                );
                state_view(ui, ViewState::Error(&content)).card_action == Some(0)
            }
            State::Ready(info) => {
                for pairs in &info.splits {
                    facts_ui(ui, pairs, expert, texts);
                    ui.add_space(theme(ui).metrics().gap_m);
                }
                meaning_ui(ui, info, texts);
                false
            }
        }
    }
}

/// Whether `failure` says that the core knows nothing of pairs.
fn is_not_offered(failure: &CoreFailure) -> bool {
    failure.code == WbError::NotAvailable { method: "" }.code()
}

/// The numbers of one part.
fn facts_ui(ui: &mut Ui, pairs: &PreferenceDescription, expert: bool, texts: &UiTexts) {
    with_part_in_files(ui, &pairs.split, expert, |ui| {
        page::subheading(ui, &part_label(&pairs.split, texts));
    });
    let length = |of: &LengthSummary| {
        let mean = if pairs.pairs == 0 {
            0.0
        } else {
            of.total as f64 / pairs.pairs as f64
        };
        texts.format(
            "data.pairs.length",
            &[
                ("min", &whole(of.min, texts)),
                ("max", &whole(of.max, texts)),
                ("mean", &whole(mean.round() as u64, texts)),
            ],
        )
    };
    let longer = texts.format(
        "data.pairs.longer_value",
        &[
            ("count", &whole(pairs.chosen_longer, texts)),
            ("percent", &percent(pairs.chosen_longer, pairs.pairs)),
        ],
    );
    let rows = [
        ("data.pairs.count", whole(pairs.pairs, texts)),
        ("data.pairs.prompts", whole(pairs.distinct_prompts, texts)),
        ("data.pairs.prompt_length", length(&pairs.prompt)),
        ("data.pairs.chosen_length", length(&pairs.chosen)),
        ("data.pairs.rejected_length", length(&pairs.rejected)),
        ("data.pairs.longer", longer),
    ];
    for (name, value) in rows {
        page::fact(ui, &texts.text(name), &value, false);
    }
}

/// What the numbers mean for a training with these pairs.
fn meaning_ui(ui: &mut Ui, info: &PreferenceInfo, texts: &UiTexts) {
    page::subheading(ui, &texts.text("data.pairs.meaning"));
    if let Some(train) = info.split(TRAINING_PART).filter(|train| train.pairs > 0) {
        let (sign, key, share) = match Lean::of(train) {
            Lean::Longer => (
                Sign::Attention,
                "data.pairs.mostly_longer",
                train.chosen_longer,
            ),
            Lean::Shorter => (
                Sign::Attention,
                "data.pairs.mostly_shorter",
                train.rejected_longer,
            ),
            Lean::Neither => (Sign::Done, "data.pairs.balanced", 0),
        };
        let line = texts.format(key, &[("percent", &percent(share, train.pairs))]);
        status_line(ui, sign, &line);
        if train.pairs < FEW_PAIRS {
            let line = texts.format("data.pairs.few", &[("count", &whole(train.pairs, texts))]);
            status_line(ui, Sign::Hint, &line);
        }
        if train.duplicate_pairs > 0 {
            let line = texts.format(
                "data.pairs.repeated",
                &[("count", &whole(train.duplicate_pairs, texts))],
            );
            status_line(ui, Sign::Hint, &line);
        }
        let longest = train
            .prompt
            .max
            .saturating_add(train.chosen.max.max(train.rejected.max));
        let line = texts.format("data.pairs.fit", &[("count", &whole(longest, texts))]);
        status_line(ui, Sign::Hint, &line);
    }
    let held_out = info.split(EvaluationChoice::HELD_OUT);
    match held_out.filter(|held_out| held_out.pairs > 0) {
        Some(held_out) => {
            let line = texts.format(
                "data.pairs.held_out",
                &[("count", &whole(held_out.pairs, texts))],
            );
            status_line(ui, Sign::Done, &line);
            if held_out.pairs < FEW_HELD_OUT_PAIRS {
                let points = percent(1, held_out.pairs);
                let line = texts.format("data.pairs.held_out_few", &[("points", &points)]);
                status_line(ui, Sign::Attention, &line);
            }
        }
        None => {
            status_line(ui, Sign::Hint, &texts.text("data.pairs.none_held_out"));
        }
    }
}

impl AreaPart<DataArea> for PreferencesPart {
    fn forget(&mut self) {
        self.cancel();
        *self = Self::default();
    }

    fn update(&mut self, area: &mut DataArea, ctx: &mut AreaContext<'_>) {
        self.poll();
        if ctx.state.area != Area::Data {
            return;
        }
        let dataset = area.chosen().filter(|dataset| can_be_read(dataset));
        if self.of.as_ref() == dataset {
            return;
        }
        let dataset = dataset.cloned();
        match &dataset {
            Some(dataset) => self.read(dataset, ctx),
            None => self.cancel(),
        }
        self.of = dataset;
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        match &self.state {
            State::Reading(handle, _) if handle.id() == task => handle.cancel(),
            _ => false,
        }
    }

    fn is_busy(&self) -> bool {
        matches!(self.state, State::Reading(..))
    }
}

impl DataPart for PreferencesPart {
    fn dataset_ui(
        &mut self,
        ui: &mut Ui,
        dataset: &DatasetInfo,
        _area: &mut DataArea,
        ctx: &mut AreaContext<'_>,
    ) {
        if matches!(self.state, State::None) || self.of.as_ref() != Some(dataset) {
            return;
        }
        let texts = ctx.texts;
        let expert = ctx.state.arrangement == Arrangement::Expert;
        let again = page::section(
            ui,
            "pairs",
            &texts.text("data.pairs.title"),
            Some(&texts.text("data.pairs.hint")),
            |ui| self.body(ui, expert, texts),
        );
        if again {
            self.read(dataset, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(all: u64, chosen_longer: u64, rejected_longer: u64) -> PreferenceDescription {
        let length = LengthSummary {
            min: 1,
            max: 9,
            total: all * 5,
            buckets: Vec::new(),
        };
        PreferenceDescription {
            schema_version: easylabs_ir::SCHEMA_VERSION,
            dataset: "answers".to_owned(),
            split: TRAINING_PART.to_owned(),
            pairs: all,
            distinct_prompts: all,
            duplicate_pairs: 0,
            prompt: length.clone(),
            chosen: length.clone(),
            rejected: length,
            chosen_longer,
            rejected_longer,
            hints: Vec::new(),
        }
    }

    #[test]
    fn a_length_that_wins_most_pairs_is_named() {
        assert_eq!(Lean::of(&pairs(10, 7, 3)), Lean::Longer);
        assert_eq!(Lean::of(&pairs(10, 6, 4)), Lean::Neither);
        assert_eq!(Lean::of(&pairs(10, 1, 7)), Lean::Shorter);
        assert_eq!(Lean::of(&pairs(10, 0, 0)), Lean::Neither, "all as long");
        assert_eq!(Lean::of(&pairs(0, 0, 0)), Lean::Neither);
    }

    #[test]
    fn a_share_is_in_whole_percent() {
        assert_eq!(percent(2, 3), "67");
        assert_eq!(percent(0, 0), "0");
        assert_eq!(percent(5, 5), "100");
    }
}
