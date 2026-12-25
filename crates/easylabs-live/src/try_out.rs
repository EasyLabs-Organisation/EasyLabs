//! Trying a model out, between the words of the window and those of the core.

use easylabs_core::{
    TryOutChance as CoreChance, TryOutInput as CoreInput, TryOutModel as CoreModel,
    TryOutOptions as CoreOptions, TryOutOutput as CoreOutput, TryOutReason as CoreReason,
    TryOutSettings as CoreSettings,
};
use easylabs_ir::ClassName;
use easylabs_workbench::{
    LocalizedText, RunId, TryOutChance, TryOutCheckpoint, TryOutExample, TryOutInput, TryOutModel,
    TryOutOutput, TryOutReason, TryOutRequest, TryOutSettings,
};

/// What the core is asked for `request`.
pub(crate) fn options(request: &TryOutRequest) -> CoreOptions {
    CoreOptions {
        checkpoint: request.checkpoint.clone(),
        input: request.prompt.clone(),
        settings: settings(&request.settings),
    }
}

fn settings(settings: &TryOutSettings) -> CoreSettings {
    CoreSettings {
        temperature: settings.temperature,
        top_k: settings.top_k,
        top_p: settings.top_p,
        penalty: settings.penalty,
        length: settings.length,
        seed: settings.seed,
    }
}

/// What the window learns about the model of a run.
pub(crate) fn model(model: CoreModel) -> TryOutModel {
    TryOutModel {
        run: RunId::new(&model.run_id),
        checkpoints: model
            .checkpoints
            .into_iter()
            .map(|checkpoint| TryOutCheckpoint {
                name: checkpoint.name,
                step: checkpoint.step,
            })
            .collect(),
        input: match model.input {
            CoreInput::Text => TryOutInput::Text,
            CoreInput::Characters { known } => TryOutInput::Characters { known },
            CoreInput::Names { known } => TryOutInput::Names { known },
            CoreInput::Numbers { count } => TryOutInput::Numbers { count },
        },
        context: model.context,
        classes: model.classes.into_iter().map(name).collect(),
        examples: model
            .examples
            .into_iter()
            .map(|example| TryOutExample {
                input: example.input,
                answer: example.answer.map(name),
            })
            .collect(),
    }
}

/// A piece of an answer.
pub(crate) fn output(piece: CoreOutput) -> TryOutOutput {
    match piece {
        CoreOutput::EarlierBlocks { written, current } => {
            TryOutOutput::EarlierBlocks { written, current }
        }
        CoreOutput::UnknownBlocks { current } => TryOutOutput::UnknownBlocks { current },
        CoreOutput::Token {
            index,
            text,
            chosen,
            best,
        } => TryOutOutput::Token {
            index,
            text,
            chosen: chance(chosen),
            best: best.into_iter().map(chance).collect(),
        },
        CoreOutput::Classes { count, best } => TryOutOutput::Classes {
            count,
            best: best.into_iter().map(chance).collect(),
        },
        CoreOutput::End { reason } => TryOutOutput::End {
            reason: match reason {
                CoreReason::Length => TryOutReason::Length,
                CoreReason::Answered => TryOutReason::Answered,
            },
        },
    }
}

fn chance(chance: CoreChance) -> TryOutChance {
    TryOutChance {
        id: chance.id,
        name: name(chance.name),
        probability: chance.probability,
    }
}

fn name(name: ClassName) -> LocalizedText {
    LocalizedText {
        en: name.en,
        de: name.de,
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreOutput, CoreSettings, output, settings};
    use easylabs_core::MAX_TRY_OUT_LENGTH;
    use easylabs_workbench::{TryOutOutput, TryOutSettings};

    #[test]
    fn the_window_and_the_core_start_from_the_same_settings() {
        let window = settings(&TryOutSettings::default());
        assert_eq!(window, CoreSettings::default());
        assert_eq!(TryOutSettings::MAX_LENGTH, MAX_TRY_OUT_LENGTH);
    }

    #[test]
    fn the_revisions_of_the_blocks_reach_the_window_in_their_places() {
        let piece = CoreOutput::EarlierBlocks {
            written: 3,
            current: 4,
        };
        let shown = TryOutOutput::EarlierBlocks {
            written: 3,
            current: 4,
        };
        assert_eq!(output(piece), shown);
        let unknown = output(CoreOutput::UnknownBlocks { current: 4 });
        assert_eq!(unknown, TryOutOutput::UnknownBlocks { current: 4 });
    }
}
