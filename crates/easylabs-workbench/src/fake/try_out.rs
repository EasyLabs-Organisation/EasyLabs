//! Trying a trained model out, in [`FakeCore`].

use super::{FakeCore, Script, evaluate::on_the_graphics_card, planned::offered, state::not_found};
use crate::{
    CoreFailure, CoreMethod, JobEnd, JobKind, JobMessage, JobTicket, LocalizedText, ProjectInfo,
    RunId, TaskContext, TryOutChance, TryOutInput, TryOutModel, TryOutOutput, TryOutReason,
    TryOutRequest, TryOutSettings, gateway::number_entries,
};

/// How many of the most likely tokens a piece of an answer names.
const BEST: usize = 5;

/// What [`FakeCore`] answers to [`Core::try_out_model`](crate::Core::try_out_model) and
/// [`Core::try_out`](crate::Core::try_out). The default offers nothing.
///
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::TryOutModel`] or [`CoreMethod::TryOut`].
/// - A run without a checkpoint: a model without [`TryOutModel::checkpoints`].
/// - An input the core refuses: empty (`EL-CORE-141`), unknown to the model (`EL-CORE-142`),
///   too long (`EL-CORE-143`), a checkpoint that is not there (`EL-CORE-144`), a setting
///   outside its range (`EL-CORE-146`).
/// - An answer that takes time: [`pace_ms`](Self::pace_ms). One that fails or breaks off:
///   [`script`](Self::script); so is one of a checkpoint that an earlier revision of the
///   built-in blocks wrote, or one nobody can tell.
#[derive(Debug, Clone, Default)]
pub struct FakeTryOut {
    /// The models that can be tried out, one per run; a run without one is not found
    /// (`EL-WB-101`).
    pub models: Option<Vec<TryOutModel>>,
    /// The milliseconds before each piece of an answer, by the clock of the core.
    pub pace_ms: u64,
    /// The messages of every answer from now on, each with its time after the start in
    /// milliseconds, instead of those worked out from the input.
    pub script: Option<Vec<(u64, JobMessage)>>,
    /// The answers asked for, in order, those refused included.
    pub asked: Vec<TryOutRequest>,
}

impl FakeCore {
    pub(super) fn answer_try_out_model(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<TryOutModel, CoreFailure> {
        self.enter(CoreMethod::TryOutModel, Some(task))?;
        self.model_of(project, run, CoreMethod::TryOutModel)
    }

    fn model_of(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        method: CoreMethod,
    ) -> Result<TryOutModel, CoreFailure> {
        let models = offered(self.planned().try_out.models.clone(), method)?;
        self.lock().project(&project.folder)?;
        models
            .into_iter()
            .find(|model| model.run == *run)
            .ok_or_else(|| not_found("run", run))
    }

    /// Answers "Try it": the same input, checkpoint, settings and seed give the same answer.
    pub(super) fn answer_try_out(
        &self,
        project: &ProjectInfo,
        request: &TryOutRequest,
    ) -> Result<JobTicket, CoreFailure> {
        self.planned().try_out.asked.push(request.clone());
        self.enter(CoreMethod::TryOut, None)?;
        self.refuse_run_when_read_only(project, &request.run, on_the_graphics_card)?;
        let model = self.model_of(project, &request.run, CoreMethod::TryOut)?;
        check_settings(&request.settings)?;
        check_input(&model, &request.prompt)?;
        let step = match &request.checkpoint {
            None => model.checkpoints.last(),
            Some(asked) => model.checkpoints.iter().find(|known| known.name == *asked),
        }
        .map(|checkpoint| checkpoint.step)
        .ok_or_else(|| CoreFailure::other("EL-CORE-144", "there is no such checkpoint"))?;
        let (script, pace) = {
            let planned = self.planned();
            (planned.try_out.script.clone(), planned.try_out.pace_ms)
        };
        let script = script.unwrap_or_else(|| spaced(answer(&model, request, step), pace));
        let mut state = self.lock();
        Ok(self.start_job(
            &mut state,
            JobKind::TryOut,
            &project.folder,
            request.run.clone(),
            Script(script),
        ))
    }
}

fn check_settings(settings: &TryOutSettings) -> Result<(), CoreFailure> {
    let fine = settings.temperature >= 0.0
        && settings.temperature.is_finite()
        && settings.top_p > 0.0
        && settings.top_p <= 1.0
        && settings.penalty > 0.0
        && settings.penalty.is_finite()
        && (1..=TryOutSettings::MAX_LENGTH).contains(&settings.length);
    if fine {
        Ok(())
    } else {
        Err(CoreFailure::other(
            "EL-CORE-146",
            "a setting is outside its range",
        ))
    }
}

fn check_input(model: &TryOutModel, input: &str) -> Result<(), CoreFailure> {
    let knows = |known: &[String], entry: &str| known.iter().any(|one| one == entry);
    let unknown = match &model.input {
        TryOutInput::Text => None,
        TryOutInput::Characters { known } => input
            .chars()
            .map(String::from)
            .find(|entry| !knows(known, entry)),
        TryOutInput::Names { known } => input
            .split_whitespace()
            .find(|entry| !knows(known, entry))
            .map(str::to_owned),
        TryOutInput::Numbers { count } => number_entries(input)
            .find(|entry| !entry.parse::<u32>().is_ok_and(|id| id < *count))
            .map(str::to_owned),
    };
    if let Some(entry) = unknown {
        let message = format!("the model does not know \"{entry}\"");
        return Err(CoreFailure::other("EL-CORE-142", message));
    }
    match model.input.tokens(input) {
        0 => Err(CoreFailure::other("EL-CORE-141", "the input is empty")),
        tokens if tokens > model.context => Err(CoreFailure::other(
            "EL-CORE-143",
            format!("{tokens} tokens, the model reads {}", model.context),
        )),
        _ => Ok(()),
    }
}

/// The pieces of the answer of the checkpoint at `step`, with the end of the job.
fn answer(model: &TryOutModel, request: &TryOutRequest, step: u64) -> Vec<JobMessage> {
    let settings = &request.settings;
    let start = mixed(hash(&request.prompt), step);
    let mut pieces = Vec::new();
    let reason = if model.classes.is_empty() {
        let names = token_names(&model.input);
        let apart = matches!(
            model.input,
            TryOutInput::Names { .. } | TryOutInput::Numbers { .. }
        );
        for index in 0..settings.length {
            let mut seed = mixed(start, u64::from(index));
            let best = chances(&names, seed, BEST);
            // Without a temperature the most likely token, else one drawn by the seed.
            let place = if settings.temperature > 0.0 {
                seed = mixed(seed, settings.seed);
                usize::try_from(seed % 1_009).unwrap_or(0) % best.len().max(1)
            } else {
                0
            };
            let Some(chosen) = best.get(place).cloned() else {
                break;
            };
            let gap = if apart && index > 0 { " " } else { "" };
            pieces.push(TryOutOutput::Token {
                index,
                text: format!("{gap}{}", chosen.name.en),
                chosen,
                best,
            });
        }
        TryOutReason::Length
    } else {
        pieces.push(TryOutOutput::Classes {
            count: u32::try_from(model.classes.len()).unwrap_or(u32::MAX),
            best: chances(&model.classes, start, model.classes.len()),
        });
        TryOutReason::Answered
    };
    pieces.push(TryOutOutput::End { reason });
    let mut messages: Vec<JobMessage> = pieces.into_iter().map(JobMessage::Output).collect();
    messages.push(JobMessage::Ended(JobEnd::Finished));
    messages
}

/// `messages`, each `pace` milliseconds after the one before it; the end of the job comes
/// with the last piece.
fn spaced(messages: Vec<JobMessage>, pace: u64) -> Vec<(u64, JobMessage)> {
    let last = u64::try_from(messages.len().saturating_sub(1)).unwrap_or(u64::MAX);
    (1_u64..)
        .zip(messages)
        .map(|(place, message)| (pace.saturating_mul(last.min(place)), message))
        .collect()
}

/// The names of the tokens a model can answer with.
fn token_names(input: &TryOutInput) -> Vec<LocalizedText> {
    let same = |name: String| LocalizedText {
        de: name.clone(),
        en: name,
    };
    match input {
        TryOutInput::Text => ('a'..='z').map(|letter| same(letter.to_string())).collect(),
        TryOutInput::Characters { known } | TryOutInput::Names { known } => {
            known.iter().cloned().map(same).collect()
        }
        TryOutInput::Numbers { count } => (0..*count).map(|id| same(id.to_string())).collect(),
    }
}

/// The `most` likeliest of `names`, the likeliest first. Each is half as likely as the one
/// before it; the last one named has what is left if all are named.
fn chances(names: &[LocalizedText], seed: u64, most: usize) -> Vec<TryOutChance> {
    let count = names.len();
    let start = usize::try_from(seed % 65_521).unwrap_or(0);
    let mut left = 1.0;
    (0..count.min(most))
        .filter_map(|place| {
            let index = start.wrapping_add(place) % count;
            let probability = if place + 1 == count { left } else { left / 2.0 };
            left -= probability;
            Some(TryOutChance {
                id: u32::try_from(index).ok()?,
                name: names.get(index)?.clone(),
                probability,
            })
        })
        .collect()
}

/// A number made from the bytes of `text`.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A number made from two others.
fn mixed(one: u64, other: u64) -> u64 {
    let value =
        (one ^ other.wrapping_mul(0x9e37_79b9_7f4a_7c15)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    value ^ (value >> 33)
}
