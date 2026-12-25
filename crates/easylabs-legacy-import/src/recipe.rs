//! Recipes from the training settings of the three graph formats `easylabs-ir` reads, and
//! from the graph SGD recipe of the earlier application.

use crate::{
    ImportReport, LegacyError,
    fields::{Object, expect_schema},
};
use easylabs_ir::{BlockId, BlockUse, DeviceChoice, ParamValue, Recipe, SCHEMA_VERSION};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// The block of the loss every recipe of the earlier application used.
pub const LOSS_BLOCK: &str = "std.cross_entropy";
/// The block of plain stochastic gradient descent.
pub const SGD_BLOCK: &str = "std.sgd";
/// The block of AdamW.
pub const ADAMW_BLOCK: &str = "std.adamw";
/// The block of a constant learning rate.
pub const CONSTANT_BLOCK: &str = "std.constant";

const ARCHITECTURE: &str = "studio-architecture-a01";
const TENSOR_GRAPH: &str = "easy-labs-tensor-graph-v1";
const PROJECT: &str = "ai-studio-project-v1";
const SGD_RECIPE: &str = "easylabs-graph-sgd-recipe-v1";
const GRAPH_IMPORT: &str = "the graph import (easylabs_ir::import_legacy)";

/// Where the files a recipe names are in the new project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeTargets {
    /// The path of the graph file, written with `/`.
    pub graph: String,
    /// The path of the dataset manifest of the training, or of the pretraining where there
    /// are two stages.
    pub data: String,
    /// The path of the dataset manifest of the second stage (instruction tuning), where
    /// there is one.
    pub sft_data: String,
}

/// One recipe and the stage of the old training it stands for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StageRecipe {
    /// `training` for a training of one stage; `pretraining`, `midtraining` and `sft` for
    /// the stages of a training of two.
    pub stage: String,
    /// The recipe.
    pub recipe: Recipe,
}

/// The recipes made from one old file, and the report of what was done.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeImport {
    /// The recipes, in the order of their stages. Empty when the file holds no training.
    pub recipes: Vec<StageRecipe>,
    /// What was lost, assumed and carried elsewhere.
    pub report: ImportReport,
}

/// The settings of one recipe, before the blocks are chosen.
pub(crate) struct Settings<'a> {
    pub stage: &'a str,
    pub data: &'a str,
    pub steps: u64,
    pub batch: u32,
    pub seed: u64,
    pub learning_rate: f64,
    pub optimizer: BlockUse,
}

/// Plain SGD without momentum and weight decay, as the earlier application ran it.
pub(crate) fn plain_sgd() -> BlockUse {
    block(
        SGD_BLOCK,
        &[
            ("momentum", ParamValue::Float(0.0)),
            ("weight_decay", ParamValue::Float(0.0)),
        ],
    )
}

fn block(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// A recipe of the current schema version from `settings`, with the graph at `graph`.
pub(crate) fn make_recipe(graph: &str, settings: Settings<'_>) -> StageRecipe {
    let recipe = Recipe {
        schema_version: SCHEMA_VERSION,
        graph: graph.to_owned(),
        data: settings.data.to_owned(),
        loss: block(LOSS_BLOCK, &[]),
        optimizer: settings.optimizer,
        schedule: block(
            CONSTANT_BLOCK,
            &[("lr", ParamValue::Float(settings.learning_rate))],
        ),
        steps: settings.steps,
        batch: settings.batch,
        seed: settings.seed,
        device: DeviceChoice::Cpu,
        checkpoint_every: settings.steps,
        // The earlier application had no starting weights, adapters or preference pairs.
        start: None,
        adapter: None,
        preference: None,
    };
    StageRecipe {
        stage: settings.stage.to_owned(),
        recipe,
    }
}

/// Lists in `report` what every recipe made by this crate assumes.
pub(crate) fn note_recipe_assumptions(report: &mut ImportReport, targets: &[(&str, &str)]) {
    let text = |value: &str| Value::from(value);
    report.assume(
        "(loss)",
        &text(LOSS_BLOCK),
        "the old file names no loss; the old trainers used cross-entropy on the next token",
    );
    report.assume(
        "(device)",
        &text("cpu"),
        "the old file names no device; the old trainers ran on the processor",
    );
    report.assume(
        "(schedule)",
        &text(CONSTANT_BLOCK),
        "the old file names no schedule; the old trainers kept the learning rate constant",
    );
    report.assume(
        "(checkpoint_every)",
        &text("the step count"),
        "the old trainers wrote weights only at the end",
    );
    for (field, path) in targets {
        report.assume(
            *field,
            &text(path),
            "the old file names no new file; the import places it here",
        );
    }
}

/// The recipes the training settings of a graph file of the earlier application make.
///
/// * `studio-architecture-a01`: one recipe from `training` (steps, batch, seed, learning
///   rate, optimizer `adamw` or `sgd`). AdamW gets the defaults of the old PyTorch program that
///   trained these files (betas 0.9 and 0.999, weight decay 0.01), SGD none.
/// * `easy-labs-tensor-graph-v1`: the file states only `batch`, which the old graph trainer
///   never read: it took one row per update. With `sgd`, a graph SGD recipe
///   (`easylabs-graph-sgd-recipe-v1`) the caller knows to belong to the graph, it makes a
///   pretraining recipe and, if the recipe has SFT updates, an SFT recipe, each with a
///   batch of 1; without one it makes none. `batch` is reported as lost either way. The
///   old program kept no link between the two files, so only the caller can pair them.
/// * `ai-studio-project-v1`: the file holds no training settings; its `mode` is reported as
///   lost.
///
/// Every recipe trains with cross-entropy and a constant learning rate on the processor,
/// and writes a checkpoint at its end, as the old trainers did; the report lists these as
/// assumed. The fields the graph import carries are listed as carried elsewhere. The values
/// are not checked against limits: call [`Recipe::check`] with the limits of the project.
pub fn recipes_from_graph(
    graph: &Value,
    sgd: Option<&Value>,
    targets: &RecipeTargets,
) -> Result<RecipeImport, LegacyError> {
    let format = expect_schema(graph, &[ARCHITECTURE, TENSOR_GRAPH, PROJECT])?;
    let mut report = ImportReport::new(format);
    let mut file = Object::new(format, graph, "")?;
    file.get("schema");
    let recipes = match format {
        ARCHITECTURE => vec![architecture(&mut file, targets, &mut report)?],
        TENSOR_GRAPH => tensor_graph(&mut file, sgd, targets, &mut report)?,
        _ => {
            if let Some(mode) = file.get("mode") {
                report.lose(
                    "mode",
                    mode,
                    "a graph has no mode, and the file holds no training",
                );
            }
            Vec::new()
        }
    };
    let own: &[&str] = match format {
        ARCHITECTURE => &["schema", "training"],
        TENSOR_GRAPH => &["schema", "batch"],
        _ => &["schema", "mode"],
    };
    for (key, value) in graph.as_object().into_iter().flatten() {
        if !own.contains(&key.as_str()) {
            report.elsewhere(key.clone(), value, GRAPH_IMPORT);
        }
    }
    Ok(RecipeImport { recipes, report })
}

fn architecture(
    file: &mut Object<'_>,
    targets: &RecipeTargets,
    report: &mut ImportReport,
) -> Result<StageRecipe, LegacyError> {
    let mut training = file.object("training")?;
    let steps = at_least_one(&mut training, "steps")?;
    let batch = batch(&mut training, "batch")?;
    let seed = training.whole("seed")?;
    let learning_rate = positive(&mut training, "lr")?;
    let optimizer = match training.text("optimizer")? {
        "adamw" => block(
            ADAMW_BLOCK,
            &[
                ("beta1", ParamValue::Float(0.9)),
                ("beta2", ParamValue::Float(0.999)),
                ("weight_decay", ParamValue::Float(0.01)),
            ],
        ),
        "sgd" => plain_sgd(),
        other => {
            return Err(training.malformed(
                "optimizer",
                format!(
                    "{} has no counterpart; the old program knew adamw and sgd",
                    crate::preview(&Value::from(other))
                ),
            ));
        }
    };
    training.finish(report, "the old program never read this field");
    note_recipe_assumptions(
        report,
        &[("(graph)", &targets.graph), ("(data)", &targets.data)],
    );
    report.assume(
        "training.optimizer",
        &Value::from("betas 0.9/0.999, weight decay 0.01 for adamw; none for sgd"),
        "the file names only the optimizer; these are the defaults of the old PyTorch program",
    );
    report.lose_shown(
        "(gradient clipping)",
        "norm 1.0".to_owned(),
        "the old program clipped the gradient norm to 1.0; a recipe has no place for clipping",
    );
    report.assume(
        "(dataset)",
        &Value::from(targets.data.as_str()),
        "the old program made up a synthetic next-token task; that task has no dataset file",
    );
    Ok(make_recipe(
        &targets.graph,
        Settings {
            stage: "training",
            data: &targets.data,
            steps,
            batch,
            seed,
            learning_rate,
            optimizer,
        },
    ))
}

fn tensor_graph(
    file: &mut Object<'_>,
    sgd: Option<&Value>,
    targets: &RecipeTargets,
    report: &mut ImportReport,
) -> Result<Vec<StageRecipe>, LegacyError> {
    let batch_value = file.require("batch")?;
    batch(file, "batch")?;
    let Some(sgd) = sgd else {
        report.lose(
            "batch",
            batch_value,
            "the old graph trainer took one row per update and never read it; a recipe also needs steps, seed and learning rate, which only a graph SGD recipe states, and none was given",
        );
        return Ok(Vec::new());
    };
    expect_schema(sgd, &[SGD_RECIPE])?;
    let mut recipe = Object::new(SGD_RECIPE, sgd, "sgd")?;
    recipe.get("schema");
    let seed = recipe.whole("seed")?;
    let pre = at_least_one(&mut recipe, "pre_updates")?;
    let sft = recipe.whole("sft_updates")?;
    let learning_rate = positive(&mut recipe, "learning_rate")?;
    recipe.finish(report, "the old graph trainer never read this field");
    note_recipe_assumptions(
        report,
        &[
            ("(graph)", &targets.graph),
            ("(data)", &targets.data),
            ("(sft_data)", &targets.sft_data),
        ],
    );
    report.assume(
        "(optimizer)",
        &Value::from(SGD_BLOCK),
        "the old graph trainer ran plain SGD without momentum",
    );
    report.lose(
        "batch",
        batch_value,
        "the old graph trainer took one row per update and never read the batch of the graph",
    );
    report.assume(
        "(batch)",
        &Value::from(1),
        "the old graph trainer took one row per update",
    );
    let stage = |stage, data, steps| {
        make_recipe(
            &targets.graph,
            Settings {
                stage,
                data,
                steps,
                batch: 1,
                seed,
                learning_rate,
                optimizer: plain_sgd(),
            },
        )
    };
    let mut recipes = vec![stage("pretraining", &targets.data, pre)];
    if sft > 0 {
        recipes.push(stage("sft", &targets.sft_data, sft));
        report.lose_shown(
            "(stage order)",
            "sft continues from pretraining".to_owned(),
            "the recipe before it has no run in the new project yet, so this one cannot name it as its start",
        );
    }
    Ok(recipes)
}

pub(crate) fn at_least_one(object: &mut Object<'_>, key: &str) -> Result<u64, LegacyError> {
    match object.whole(key)? {
        0 => Err(object.malformed(key, "it is 0, at least 1 is needed")),
        value => Ok(value),
    }
}

pub(crate) fn batch(object: &mut Object<'_>, key: &str) -> Result<u32, LegacyError> {
    let value = at_least_one(object, key)?;
    u32::try_from(value).map_err(|_| object.malformed(key, "it is larger than a batch can be"))
}

pub(crate) fn positive(object: &mut Object<'_>, key: &str) -> Result<f64, LegacyError> {
    let value = object.number(key)?;
    if value > 0.0 {
        Ok(value)
    } else {
        Err(object.malformed(key, "a learning rate has to be above 0"))
    }
}
