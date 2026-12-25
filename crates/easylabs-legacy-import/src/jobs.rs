//! The jobs, orders and receipts of the earlier application: a readable summary of each,
//! and for the text jobs a graph and recipes.

use crate::{
    GraphImport, ImportReport, LegacyError, LegacyLimits, RecipeTargets, StageRecipe, Summary,
    facts_of,
    fields::{Object, expect_schema, parse_json},
    recipe::{SGD_BLOCK, Settings, make_recipe, note_recipe_assumptions, plain_sgd},
    summarize,
};
use easylabs_ir::{BlockId, Graph, Node, NodeId, ParamValue, PortRef, SCHEMA_VERSION};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, ops::RangeInclusive};

const JOB_V1: &str = "kb-text-worker-job-v1";
const JOB_V2: &str = "kb-native-text-worker-job-v2";
const JOB_MID: &str = "kb-native-text-mid-worker-job-v1";
const RECEIPT_V1: &str = "kb-lab-job-receipt-v1";
const RECEIPT_V2: &str = "kb-lab-job-receipt-v2";
const RECEIPT_MID: &str = "kb-lab-mid-job-receipt-v1";

/// The formats [`import_job`] reads.
pub const JOB_FORMATS: [&str; 10] = [
    JOB_V1,
    JOB_V2,
    JOB_MID,
    RECEIPT_V1,
    RECEIPT_V2,
    RECEIPT_MID,
    "kb-lab-order-v1",
    "kb-lab-order-v2",
    "kb-lab-flow-v1",
    "kb-text-worker-report-v1",
];

/// The number of byte tokens of the old text model: 256 bytes and three marks.
pub const BYTE_VOCABULARY: i64 = 259;

/// What a text job of the earlier application trains, as its file states or implies.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct TextTrainingSettings {
    /// The seed.
    pub seed: u64,
    /// The width of the byte model.
    pub width: u64,
    /// How many tokens the model looks back.
    pub context_tokens: u64,
    /// The updates of the first stage: pretraining, or midtraining for a midtraining job.
    pub first_updates: u64,
    /// The updates of the instruction tuning stage.
    pub sft_updates: u64,
    /// The learning rates of the first stage and of the instruction tuning stage, or `None`
    /// if they are not known: a midtraining job went on with those of its checkpoint.
    pub learning_rates: Option<(f64, f64)>,
    /// Whether the first stage continues a checkpoint (a midtraining job).
    pub midtraining: bool,
}

/// A job, order or receipt, read.
#[derive(Debug, Clone, PartialEq)]
pub struct JobImport {
    /// Every value of the file, for a reader.
    pub summary: Summary,
    /// What the job trains, for the formats that say it.
    pub settings: Option<TextTrainingSettings>,
    /// What was lost, assumed and carried elsewhere.
    pub report: ImportReport,
}

/// The learning rates the old worker used for pretraining and instruction tuning; a job
/// states none.
const WORKER_RATES: (f64, f64) = (0.08, 0.12);
/// The learning rates the old worker took from the checkpoint of a midtraining job.
const CHECKPOINT_RATES: RangeInclusive<f32> = 0.001..=0.5;
/// What a fixed job (`kb-text-worker-job-v1`) trained: seed, width, context, pretraining
/// and instruction updates, fixed in the old worker.
const FIXED_JOB: (u64, u64, u64, u64, u64) = (17, 12, 4, 96, 256);

/// Reads a job, order or receipt of the earlier application ([`JOB_FORMATS`]).
///
/// Every file gets a [`Summary`]. The text jobs and their receipts also give the
/// [`TextTrainingSettings`] they train with, from which [`text_job_recipes`] makes a graph
/// and recipes. A fixed job states no settings; it trained with the fixed values of the
/// worker, which the report lists as assumed, as it does the learning rates of every job
/// (only a receipt states them).
///
/// A midtraining job went on with the learning rates of the checkpoint it started from, the
/// file `mid-start.json` beside it. `start` holds the bytes of that file, if there is one.
/// If it has the checksum the job names, its learning rates are taken; otherwise they are
/// reported as lost, [`TextTrainingSettings::learning_rates`] is `None`, and the job gets no
/// recipe.
///
/// Orders, plans and worker reports have no settings to carry: a plan is not a run, and a
/// report records a run that is over. The summary takes at most
/// [`LegacyLimits::max_summary_bytes`].
pub fn import_job(
    value: &Value,
    start: Option<&[u8]>,
    limits: &LegacyLimits,
) -> Result<JobImport, LegacyError> {
    let format = expect_schema(value, &JOB_FORMATS)?;
    let mut report = ImportReport::new(format);
    let summary = summarize(format, value, limits.max_summary_bytes);
    let settings = match format {
        JOB_V1 | JOB_V2 | JOB_MID => Some(job_settings(format, value, start, &mut report)?),
        RECEIPT_V1 | RECEIPT_V2 | RECEIPT_MID => {
            Some(receipt_settings(format, value, start, &mut report)?)
        }
        _ => {
            report.lose_shown(
                "(file)",
                format.to_owned(),
                "nothing in EasyLabs takes this file over; the summary keeps every value",
            );
            None
        }
    };
    Ok(JobImport {
        summary,
        settings,
        report,
    })
}

fn job_settings(
    format: &str,
    value: &Value,
    start: Option<&[u8]>,
    report: &mut ImportReport,
) -> Result<TextTrainingSettings, LegacyError> {
    let mut file = Object::new(format, value, "")?;
    file.get("schema");
    let profile = file.require("profile")?;
    report.lose(
        "profile",
        profile,
        "a recipe has no compute budget; the safety profile of the project sets the limits of the worker",
    );
    let files = file.list("files")?;
    if files.len() != 3
        || !files
            .iter()
            .all(|item| item.as_str().is_some_and(crate::fields::is_sha256))
    {
        return Err(file.malformed(
            "files",
            "expected the three checksums of train.txt, sft.jsonl and eval.jsonl",
        ));
    }
    report.elsewhere(
        "files",
        &Value::from(files.to_vec()),
        "the dataset import (dataset_from_text_job)",
    );
    let midtraining = format == JOB_MID;
    if midtraining {
        let checkpoint = file.require("checkpoint_sha256")?;
        file.sha256("checkpoint_sha256")?;
        report.lose(
            "checkpoint_sha256",
            checkpoint,
            "the checkpoint it starts from is no run of the new project, so no recipe names it; the summary keeps it",
        );
    }
    let (seed, width, context_tokens, first_updates, sft_updates) = if format == JOB_V1 {
        report.assume(
            "(recipe)",
            &Value::from("seed 17, width 12, context 4, 96 + 256 updates"),
            "a fixed job states no settings; these are the fixed values of the old worker",
        );
        FIXED_JOB
    } else {
        let mut recipe = file.object("recipe")?;
        let read = text_recipe(&mut recipe)?;
        recipe.finish_strict()?;
        read
    };
    file.finish_strict()?;
    let learning_rates = if midtraining {
        midtraining_rates(value, start, report)
    } else {
        report.assume(
            "(learning rates)",
            &Value::from("0.08 and 0.12"),
            "a job states no learning rates; these are the constants of the old worker",
        );
        Some(WORKER_RATES)
    };
    Ok(TextTrainingSettings {
        seed,
        width,
        context_tokens,
        first_updates,
        sft_updates,
        learning_rates,
        midtraining,
    })
}

/// The learning rates the midtraining job or receipt `value` went on with: those of its
/// checkpoint, if `start` is that checkpoint. Lists in `report` where they are from, or that
/// they are unknown and with them what only a recipe would hold.
fn midtraining_rates(
    value: &Value,
    start: Option<&[u8]>,
    report: &mut ImportReport,
) -> Option<(f64, f64)> {
    let named = value.get("checkpoint_sha256").and_then(Value::as_str);
    let rates = start
        .filter(|bytes| named == Some(facts_of(bytes).sha256.as_str()))
        .and_then(checkpoint_rates);
    if let Some((first, second)) = rates {
        report.assume(
            "(learning rates)",
            &Value::from(format!("{first} and {second}")),
            "a midtraining went on with the learning rates of the checkpoint it started from; these are from the file mid-start.json in the same folder, which has the checksum stated as checkpoint_sha256",
        );
        return rates;
    }
    report.lose_shown(
        "(learning rates)",
        "unknown".to_owned(),
        "a midtraining went on with the learning rates of the checkpoint it started from, and the same folder holds no file mid-start.json that is this checkpoint and states them; no recipe is made, as its learning rates would be a guess",
    );
    for key in ["seed", "pre_updates", "sft_updates"] {
        if let Some(stated) = value.get("recipe").and_then(|recipe| recipe.get(key)) {
            report.lose(
                format!("recipe.{key}"),
                stated,
                "only a recipe has a place for it, and none is made, as the learning rates are unknown; the summary keeps it",
            );
        }
    }
    None
}

/// The learning rates a checkpoint of the old byte model states, if both are ones the old
/// worker took.
fn checkpoint_rates(bytes: &[u8]) -> Option<(f64, f64)> {
    let checkpoint = parse_json(bytes).ok()?;
    let rate = |key: &str| -> Option<f64> {
        let bits = checkpoint.get("payload")?.get(key)?.as_u64()?;
        let rate = f32::from_bits(u32::try_from(bits).ok()?);
        // The shortest decimal of the number, as the user typed it: 0.08 and not 0.0799999982.
        let decimal = rate.to_string().parse::<f64>().ok()?;
        CHECKPOINT_RATES.contains(&rate).then_some(decimal)
    };
    Some((rate("pre_lr_bits")?, rate("sft_lr_bits")?))
}

fn receipt_settings(
    format: &str,
    value: &Value,
    start: Option<&[u8]>,
    report: &mut ImportReport,
) -> Result<TextTrainingSettings, LegacyError> {
    let mut file = Object::new(format, value, "")?;
    file.get("schema");
    let mut recipe = file.object("recipe")?;
    let decimal = |recipe: &mut Object<'_>, key: &str| -> Result<f64, LegacyError> {
        let text = recipe.text(key)?;
        text.parse::<f64>()
            .ok()
            .filter(|rate| rate.is_finite() && *rate > 0.0)
            .ok_or_else(|| recipe.malformed(key, "expected a learning rate written as a decimal"))
    };
    let (seed, width, context_tokens, first_updates, sft_updates) = text_recipe(&mut recipe)?;
    let stated = (
        decimal(&mut recipe, "pre_lr_decimal")?,
        decimal(&mut recipe, "sft_lr_decimal")?,
    );
    let midtraining = format == RECEIPT_MID;
    let learning_rates = if midtraining {
        for key in ["pre_lr_decimal", "sft_lr_decimal"] {
            report.lose(
                format!("recipe.{key}"),
                recipe.require(key)?,
                "the old program always wrote its fixed learning rates here; a midtraining went on with those of the checkpoint it started from",
            );
        }
        midtraining_rates(value, start, report)
    } else {
        Some(stated)
    };
    let settings = TextTrainingSettings {
        seed,
        width,
        context_tokens,
        first_updates,
        sft_updates,
        learning_rates,
        midtraining,
    };
    let threads = recipe.require("worker_threads")?;
    report.lose(
        "recipe.worker_threads",
        threads,
        "a recipe has no thread count; the engine chooses it",
    );
    recipe.finish_strict()?;
    file.finish(
        report,
        "a receipt records how a job was prepared; the summary keeps it, no new file has a place for it",
    );
    Ok(settings)
}

/// Seed, width, context, first and second updates of a recipe of a text job, within the
/// bounds the earlier application checked them against.
fn text_recipe(recipe: &mut Object<'_>) -> Result<(u64, u64, u64, u64, u64), LegacyError> {
    let mut ranged = |key: &str, low: u64, high: u64| -> Result<u64, LegacyError> {
        let value = recipe.whole(key)?;
        if (low..=high).contains(&value) {
            Ok(value)
        } else {
            Err(recipe.malformed(
                key,
                format!("it is {value}, the old worker took {low} to {high}"),
            ))
        }
    };
    let seed = ranged("seed", 0, u64::from(u32::MAX))?;
    let width = ranged("width", 4, 24)?;
    let context = ranged("context_tokens", 4, 64)?;
    let first = ranged("pre_updates", 1, 256)?;
    let second = ranged("sft_updates", 1, 256)?;
    if ![4, 16, 32, 64].contains(&context) {
        return Err(recipe.malformed("context_tokens", "the old worker took 4, 16, 32 or 64"));
    }
    Ok((seed, width, context, first, second))
}

/// The fields of the text job or receipt `value` whose values only the recipe of `stage`
/// holds: the seed, and the updates and (in a receipt) the learning rate of that stage.
/// Width and context are in the graph; a fixed job states none of them. The learning rates of
/// a midtraining receipt are in no recipe: they are not those the training went on with.
pub(crate) fn stage_fields(value: &Value, stage: &str) -> Vec<(String, Value)> {
    let midtraining = value.get("schema").and_then(Value::as_str) == Some(RECEIPT_MID);
    let keys = if stage == "sft" {
        ["seed", "sft_updates", "sft_lr_decimal"]
    } else {
        ["seed", "pre_updates", "pre_lr_decimal"]
    };
    keys.into_iter()
        .filter(|key| !(midtraining && key.ends_with("_lr_decimal")))
        .filter_map(|key| {
            let found = value.get("recipe")?.get(key)?;
            Some((format!("recipe.{key}"), found.clone()))
        })
        .collect()
}

/// The graph and the recipes of a text job of the earlier application.
///
/// The graph is the old byte model as two nodes: `tokens` (`std.input_ids` with the byte
/// vocabulary of 259 and the context) and `model` (`legacy.byte_window_lm` with width and
/// window), which no block of EasyLabs runs yet. The recipes are the two stages of the old
/// worker: pretraining (or midtraining) on `targets.data`, then instruction tuning on
/// `targets.sft_data`, each with plain SGD, one example per update and a constant learning
/// rate, as the old worker trained; the report lists as assumed what the job does not state.
/// There are no recipes if the learning rates are not known.
pub fn text_job_recipes(
    settings: &TextTrainingSettings,
    targets: &RecipeTargets,
) -> Result<(GraphImport, Vec<StageRecipe>), LegacyError> {
    let int = |field: &str, value: u64| {
        i64::try_from(value)
            .map_err(|_| LegacyError::malformed("text job", field, "the number is too large"))
    };
    let (width, context) = (
        int("width", settings.width)?,
        int("context_tokens", settings.context_tokens)?,
    );
    let mut report = ImportReport::new("text job");
    let tokens = Node {
        id: NodeId::new("tokens"),
        block: BlockId::new("std.input_ids"),
        inputs: BTreeMap::new(),
        params: BTreeMap::from([
            ("vocab".to_owned(), ParamValue::Int(BYTE_VOCABULARY)),
            ("context".to_owned(), ParamValue::Int(context)),
        ]),
    };
    let model = Node {
        id: NodeId::new("model"),
        block: BlockId::new("legacy.byte_window_lm"),
        inputs: BTreeMap::from([(
            "x".to_owned(),
            PortRef {
                node: NodeId::new("tokens"),
                port: "out".to_owned(),
            },
        )]),
        params: BTreeMap::from([
            ("vocab".to_owned(), ParamValue::Int(BYTE_VOCABULARY)),
            ("width".to_owned(), ParamValue::Int(width)),
            ("window".to_owned(), ParamValue::Int(context)),
        ]),
    };
    report.assume(
        "(graph)",
        &Value::from("tokens -> model (legacy.byte_window_lm)"),
        "a job names no graph; this is the byte model of the old worker, which no block of EasyLabs runs yet",
    );
    let first = if settings.midtraining {
        "midtraining"
    } else {
        "pretraining"
    };
    let graph = Graph {
        schema_version: SCHEMA_VERSION,
        name: format!("Byte model of an old text job ({first} and sft)"),
        nodes: vec![tokens, model],
        outputs: vec![PortRef {
            node: NodeId::new("model"),
            port: "out".to_owned(),
        }],
    };
    let Some((first_rate, sft_rate)) = settings.learning_rates else {
        return Ok((GraphImport { graph, report }, Vec::new()));
    };
    let stage = |stage, data, steps, learning_rate| {
        make_recipe(
            &targets.graph,
            Settings {
                stage,
                data,
                steps,
                batch: 1,
                seed: settings.seed,
                learning_rate,
                optimizer: plain_sgd(),
            },
        )
    };
    let recipes = vec![
        stage(first, &targets.data, settings.first_updates, first_rate),
        stage("sft", &targets.sft_data, settings.sft_updates, sft_rate),
    ];
    report.assume(
        "(optimizer)",
        &Value::from(SGD_BLOCK),
        "a job names no optimizer; the old worker ran plain SGD without momentum",
    );
    report.assume(
        "(batch)",
        &Value::from(1),
        "a job states no batch; the old worker took one example per update",
    );
    note_recipe_assumptions(
        &mut report,
        &[
            ("(graph path)", &targets.graph),
            ("(data)", &targets.data),
            ("(sft_data)", &targets.sft_data),
        ],
    );
    report.lose_shown(
        "(stage order)",
        format!("sft continues from {first}"),
        "the recipe before it has no run in the new project yet, so this one cannot name it as its start",
    );
    Ok((GraphImport { graph, report }, recipes))
}
