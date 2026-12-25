//! What a new block of a project starts as: a short source that passes its acceptance check and
//! can be used at once. Its first lines say what the names in it mean, so that a person can
//! change it without looking anything up.

use easylabs_api::{
    BlockKind, CheckCase, ExampleInput, InputSpec, OutputSpec, PARAMETER, ParamKind, ParamSpec,
    Source,
};
use easylabs_ir::{DType, Dim, Language, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The kinds of block a person can start, in the order a list shows them: those a graph or a
/// recipe uses.
pub const STARTING_KINDS: [BlockKind; 4] = [
    BlockKind::Loss,
    BlockKind::Layer,
    BlockKind::Schedule,
    BlockKind::Optimizer,
];

/// What a new block starts as, with its texts in one language.
#[derive(Debug, Clone, PartialEq)]
pub struct StartingBlock {
    /// The kind of block.
    pub kind: BlockKind,
    /// What the block does, in one sentence that stays true when its source is changed.
    pub summary: String,
    /// The source: a formula where the kind can be written as one, else a script.
    pub source: Source,
    /// The settings of a script. A formula names its own.
    pub params: Vec<ParamSpec>,
    /// The inputs of a layer.
    pub inputs: Vec<InputSpec>,
    /// The outputs of a layer.
    pub outputs: Vec<OutputSpec>,
    /// What the acceptance check runs a script on. A formula brings its own example.
    pub example: Option<CheckCase>,
}

const LOSS_EN: &str = "\
# How wrong the model is, as one number: the training makes it smaller.
# pred holds a score for every token, target the number of the right one.
-mean(pick(log_softmax(pred), target))
";
const LOSS_DE: &str = "\
# Wie falsch das Modell liegt, als eine Zahl: Das Training macht sie kleiner.
# pred enthält eine Bewertung für jedes Token, target die Nummer des richtigen.
-mean(pick(log_softmax(pred), target))
";

const LAYER_EN: &str = "\
# Changes every number on its own: of a negative one only a little passes.
# x is what comes in. What comes out has the same shape.
param slope = 0.2  # How much of a negative number passes.
relu(x) - slope * relu(-x)
";
const LAYER_DE: &str = "\
# Ändert jede Zahl für sich: Von einer negativen kommt nur wenig durch.
# x ist, was hineinkommt. Was herauskommt, hat dieselbe Form.
param slope = 0.2  # Wie viel von einer negativen Zahl durchkommt.
relu(x) - slope * relu(-x)
";

const SCHEDULE_EN: &str = "\
# The learning rate of every step: it falls in a straight line towards zero.
# lr is the learning rate of the recipe.
# step counts from 0, total_steps is the length of the run.
lr * (1 - step / total_steps)
";
const SCHEDULE_DE: &str = "\
# Die Lernrate jedes Schritts: Sie fällt in einer geraden Linie gegen null.
# lr ist die Lernrate des Rezepts.
# step zählt ab 0, total_steps ist die Länge des Laufs.
lr * (1 - step / total_steps)
";

const OPTIMIZER_EN: &str = include_str!("starting_block/optimizer.en.rhai");
const OPTIMIZER_DE: &str = include_str!("starting_block/optimizer.de.rhai");

/// What a new block of `kind` starts as, with its texts in `language`; `None` for a kind that is
/// not one of [`STARTING_KINDS`].
pub fn starting_block(kind: BlockKind, language: Language) -> Option<StartingBlock> {
    let said = |english: &str, german: &str| {
        match language {
            Language::En => english,
            Language::De => german,
        }
        .to_owned()
    };
    let plain = |summary: String, source: Source| StartingBlock {
        kind,
        summary,
        source,
        params: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        example: None,
    };
    Some(match kind {
        BlockKind::Loss => plain(
            said(
                "How wrong the model is, as a formula of your own.",
                "Wie falsch das Modell liegt, als eigene Formel.",
            ),
            Source::Formula(said(LOSS_EN, LOSS_DE)),
        ),
        BlockKind::Layer => StartingBlock {
            // A formula knows its input and its output by these names.
            inputs: vec![InputSpec::wired(
                "x",
                &said("What comes in.", "Was hineinkommt."),
            )],
            outputs: vec![OutputSpec::new(
                "out",
                &said(
                    "What comes out, in the same shape.",
                    "Was herauskommt, in derselben Form.",
                ),
            )],
            ..plain(
                said(
                    "A part of the model, as a formula of your own.",
                    "Ein Teil des Modells, als eigene Formel.",
                ),
                Source::Formula(said(LAYER_EN, LAYER_DE)),
            )
        },
        BlockKind::Schedule => plain(
            said(
                "The learning rate of every step, as a formula of your own.",
                "Die Lernrate jedes Schritts, als eigene Formel.",
            ),
            Source::Formula(said(SCHEDULE_EN, SCHEDULE_DE)),
        ),
        BlockKind::Optimizer => StartingBlock {
            params: vec![ParamSpec::optional(
                "momentum",
                ParamKind::Float,
                ParamValue::Float(0.9),
                &said(
                    "How much of the steps before goes on.",
                    "Wie viel von den Schritten davor weiterwirkt.",
                ),
            )],
            example: Some(optimizer_example()),
            ..plain(
                said(
                    "How one step changes the numbers of the model, as a script of your own.",
                    "Wie ein Schritt die Zahlen des Modells ändert, als eigenes Skript.",
                ),
                Source::Script(said(OPTIMIZER_EN, OPTIMIZER_DE)),
            )
        },
        BlockKind::Sampler | BlockKind::Metric | BlockKind::DataStep => return None,
    })
}

/// What the acceptance check runs an optimizer on: a small tensor, for a few steps, so that what
/// it keeps from one step to the next counts.
fn optimizer_example() -> CheckCase {
    let tensor = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(2), Dim::Fixed(3)],
        },
        low: -1.0,
        high: 1.0,
    };
    CheckCase {
        params: BTreeMap::new(),
        inputs: BTreeMap::from([(PARAMETER.to_owned(), tensor)]),
        sizes: BTreeMap::new(),
        steps: 4,
        learning_rate: 0.1,
    }
}
