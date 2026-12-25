//! The published SmolLM2-135M, loaded from its own files: it names the capital of France,
//! and its scores agree with the second computation of the published definition.
//!
//! The files are not part of the repository and nothing is downloaded. The check runs only
//! when the environment variable `EASYLABS_SMOLLM2_DIR` names a folder with `config.json`,
//! `model.safetensors` and `tokenizer.json`; otherwise it is reported as skipped, never as
//! passed, and with `EASYLABS_HF_REQUIRE=1` the run fails. The program has its own runner
//! instead of the test harness, so that it can tell a skipped check from a passed one.

mod common;

use common::{
    Setup, largest_difference,
    llama_reference::{self, Published},
    runner::{self, HF_REQUIRE, Outcome},
};
use easylabs_api::{Batch, HostTensor, HostValues, WeightDType, WeightInfo, WeightSource};
use easylabs_engine::LlamaShape;
use safetensors::{Dtype, SafeTensors};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Instant,
};

fn main() -> ExitCode {
    runner::run(
        &[
            (
                "smollm2_names_the_capital_of_france_and_agrees_with_the_second_computation",
                smollm2_names_the_capital_of_france_and_agrees_with_the_second_computation,
            ),
            (
                "smollm2_takes_an_adapter_that_starts_exactly_and_leaves_it_unchanged",
                smollm2_takes_an_adapter_that_starts_exactly_and_leaves_it_unchanged,
            ),
            (
                "smollm2_learns_preference_pairs_with_an_adapter_from_exactly_ln_2",
                smollm2_learns_preference_pairs_with_an_adapter_from_exactly_ln_2,
            ),
        ],
        HF_REQUIRE,
    )
}

/// The variable that names the folder of the model.
const FOLDER: &str = "EASYLABS_SMOLLM2_DIR";

/// Writes a line to the error output directly, so that it shows also when the harness
/// captures what a test prints.
fn tell(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// The tensors of a safetensors file in main memory.
struct SafetensorsFile {
    bytes: Vec<u8>,
}

impl SafetensorsFile {
    fn file(&self) -> SafeTensors<'_> {
        SafeTensors::deserialize(&self.bytes).unwrap()
    }
}

impl WeightSource for SafetensorsFile {
    fn names(&self) -> Vec<String> {
        self.file().names().into_iter().map(str::to_owned).collect()
    }

    fn info(&self, name: &str) -> Option<WeightInfo> {
        let file = self.file();
        let view = file.tensor(name).ok()?;
        let dtype = match view.dtype() {
            Dtype::F32 => WeightDType::F32,
            Dtype::F16 => WeightDType::F16,
            Dtype::BF16 => WeightDType::BF16,
            _ => return None,
        };
        Some(WeightInfo {
            dtype,
            shape: view.shape().to_vec(),
        })
    }

    fn read(&mut self, name: &str, into: &mut [u8]) -> Result<(), String> {
        let file = self.file();
        let view = file.tensor(name).map_err(|error| error.to_string())?;
        if view.data().len() != into.len() {
            return Err(format!(
                "{} bytes asked for, {} stored",
                into.len(),
                view.data().len()
            ));
        }
        into.copy_from_slice(view.data());
        Ok(())
    }
}

/// Every tensor of the file decoded to `f32`, for the second computation.
fn decoded(file: &SafetensorsFile) -> Published {
    file.file()
        .tensors()
        .into_iter()
        .map(|(name, view)| {
            assert_eq!(view.dtype(), Dtype::BF16, "{name}");
            let values = view
                .data()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| f32::from_bits(u32::from(u16::from_le_bytes(*pair)) << 16))
                .collect();
            (name, values)
        })
        .collect()
}

/// The folder of the model, or the skipped outcome that says what is NOT CHECKED without it.
fn model_folder(not_checked: &str) -> Result<PathBuf, Outcome> {
    std::env::var_os(FOLDER)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            Outcome::Skipped(format!(
                "SmolLM2-135M was not loaded, {FOLDER} is not set; {not_checked} NOT CHECKED"
            ))
        })
}

/// The bytes of the file `name` of the model. A folder that is named but lacks the file is
/// a failure that names the file, not a skipped check.
fn model_file(folder: &Path, name: &str) -> Vec<u8> {
    std::fs::read(folder.join(name)).unwrap_or_else(|error| {
        panic!("{FOLDER} names a folder without a readable {name}: {error}")
    })
}

/// The JSON file `name` of the model.
fn model_json(folder: &Path, name: &str) -> serde_json::Value {
    serde_json::from_slice(&model_file(folder, name))
        .unwrap_or_else(|error| panic!("{name} of the model is not JSON: {error}"))
}

/// The id of `token` in the vocabulary of `tokenizer.json`.
fn token_id(tokenizer: &serde_json::Value, token: &str) -> usize {
    let id = tokenizer["model"]["vocab"][token]
        .as_u64()
        .unwrap_or_else(|| panic!("the vocabulary has no token {token:?}"));
    usize::try_from(id).unwrap()
}

fn smollm2_names_the_capital_of_france_and_agrees_with_the_second_computation() -> Outcome {
    let folder = match model_folder("its scores are") {
        Ok(folder) => folder,
        Err(skipped) => return skipped,
    };
    let shape = LlamaShape::from_config(&model_json(&folder, "config.json")).unwrap();
    assert_eq!(shape, LlamaShape::smollm2_135m());
    let tokenizer = model_json(&folder, "tokenizer.json");

    let started = Instant::now();
    let mut source = SafetensorsFile {
        bytes: model_file(&folder, "model.safetensors"),
    };
    assert_eq!(source.names().len(), 272);
    let mut session = Setup::new(shape.graph().unwrap()).cpu();
    let compiled = started.elapsed();
    session
        .load_weights(&mut source, &shape.weight_plan())
        .unwrap();
    let loaded = started.elapsed();

    // "The capital of France is", as the byte-level vocabulary writes it.
    let prompt = ["The", "Ġcapital", "Ġof", "ĠFrance", "Ġis"];
    let ids: Vec<usize> = prompt
        .iter()
        .map(|token| token_id(&tokenizer, token))
        .collect();
    let paris = token_id(&tokenizer, "ĠParis");
    let batch = Batch::from([(
        "ids".to_owned(),
        HostTensor::i64(
            vec![1, ids.len()],
            ids.iter().map(|id| *id as i64).collect(),
        )
        .unwrap(),
    )]);
    let report = session.eval(&batch).unwrap();
    let evaluated = started.elapsed();
    let HostValues::F32(scores) = report.outputs[0].values() else {
        panic!("scores are floating point numbers");
    };
    let vocab = shape.vocab;
    let last = &scores[(ids.len() - 1) * vocab..ids.len() * vocab];
    let mut ranked: Vec<usize> = (0..vocab).collect();
    ranked.sort_by(|a, b| last[*b].total_cmp(&last[*a]));
    let vocabulary = tokenizer["model"]["vocab"].as_object().unwrap();
    let name_of = |id: usize| {
        vocabulary
            .iter()
            .find(|(_, value)| value.as_u64() == Some(id as u64))
            .map_or_else(|| format!("#{id}"), |(token, _)| token.clone())
    };
    let top: Vec<String> = ranked[..5]
        .iter()
        .map(|id| format!("{} {:.3}", name_of(*id), last[*id]))
        .collect();
    tell(&format!(
        "SmolLM2-135M after \"The capital of France is\": {top:?}"
    ));

    let published = decoded(&source);
    drop(source);
    let expected = llama_reference::logits(&published, &shape, &ids);
    let compared = started.elapsed();
    let expected: Vec<f64> = expected.into_iter().flatten().collect();
    let largest = largest_difference(scores, &expected);
    tell(&format!(
        "SmolLM2-135M: largest difference to the second computation {largest:e}; compiled \
         after {compiled:?}, loaded after {loaded:?}, evaluated after {evaluated:?}, second \
         computation done after {compared:?}"
    ));
    assert_eq!(
        ranked[0],
        paris,
        "the first choice is {}",
        name_of(ranked[0])
    );
    assert!(largest < 1e-3, "{largest}");
    Outcome::Passed
}

/// SmolLM2-135M with an adapter on the query and value projections of every layer: it
/// starts with exactly the scores of the model, trains, and leaves every number of the
/// model as it was. The last is checked through the adapter file, which is refused on a
/// model whose numbers differ in a single bit: it loads onto a freshly loaded model.
fn smollm2_takes_an_adapter_that_starts_exactly_and_leaves_it_unchanged() -> Outcome {
    let folder = match model_folder("the adapter on it is") {
        Ok(folder) => folder,
        Err(skipped) => return skipped,
    };
    let shape = LlamaShape::from_config(&model_json(&folder, "config.json")).unwrap();
    let tokenizer = model_json(&folder, "tokenizer.json");
    let mut source = SafetensorsFile {
        bytes: model_file(&folder, "model.safetensors"),
    };
    let mut setup = Setup::new(shape.graph().unwrap()).with_adamw();
    setup.schedule = common::block_use(
        "std.constant",
        &[("lr", easylabs_ir::ParamValue::Float(1e-3))],
    );
    setup.total_steps = 3;
    let mut load = || {
        let mut session = setup.cpu();
        session
            .load_weights(&mut source, &shape.weight_plan())
            .unwrap();
        session
    };
    let mut session = load();
    let mut fresh = load();
    drop(source);

    let prompt = ["The", "Ġcapital", "Ġof", "ĠFrance", "Ġis", "ĠParis"];
    let ids: Vec<i64> = prompt
        .iter()
        .map(|token| token_id(&tokenizer, token) as i64)
        .collect();
    let field = |values: &[i64]| HostTensor::i64(vec![1, values.len()], values.to_vec()).unwrap();
    let inputs = Batch::from([("ids".to_owned(), field(&ids[..ids.len() - 1]))]);
    let mut batch = inputs.clone();
    batch.insert(easylabs_api::TARGET.to_owned(), field(&ids[1..]));
    let scores = |session: &mut dyn easylabs_api::Session| -> Vec<u32> {
        match session.eval(&inputs).unwrap().outputs[0].values() {
            HostValues::F32(values) => values.iter().map(|value| value.to_bits()).collect(),
            HostValues::I64(_) => panic!("scores are floating point numbers"),
        }
    };
    let before = scores(session.as_mut());
    let start_loss = session.eval(&batch).unwrap().loss.unwrap();

    let adapter = common::lora::spec(8, 16.0, &["l*_attn/query", "l*_attn/value"]);
    session.adapt(&adapter).unwrap();
    assert_eq!(
        scores(session.as_mut()),
        before,
        "the adapter changed the scores"
    );
    // 30 layers, each with query [576, 576] and value [576, 192], 8 * (d_in + d_out) each.
    let count = session.parameter_count().unwrap();
    assert_eq!(count.trainable, 30 * 8 * ((576 + 576) + (576 + 192)));
    assert_eq!(count.frozen, 134_515_008);

    for _ in 0..3 {
        session.train_step(&batch).unwrap();
    }
    let end_loss = session.eval(&batch).unwrap().loss.unwrap();
    tell(&format!(
        "SmolLM2-135M with an adapter of rank 8: loss on the prompt {start_loss} before, \
         {end_loss} after 3 steps; {} of {} numbers train",
        count.trainable,
        count.total()
    ));
    assert!(end_loss < start_loss, "{start_loss} -> {end_loss}");

    let scratch = common::Scratch::new("smollm2-adapter");
    let path = scratch.file("adapter.safetensors");
    session.save_adapter(&path).unwrap();
    fresh
        .load_adapter(common::checked(&path), &adapter)
        .unwrap();
    assert_eq!(scores(fresh.as_mut()), scores(session.as_mut()));
    Outcome::Passed
}

fn smollm2_learns_preference_pairs_with_an_adapter_from_exactly_ln_2() -> Outcome {
    let folder = match model_folder("preference pairs on it are") {
        Ok(folder) => folder,
        Err(skipped) => return skipped,
    };
    let shape = LlamaShape::from_config(&model_json(&folder, "config.json")).unwrap();
    let tokenizer = model_json(&folder, "tokenizer.json");
    let mut source = SafetensorsFile {
        bytes: model_file(&folder, "model.safetensors"),
    };
    let mut setup = Setup::new(shape.graph().unwrap()).with_adamw();
    setup.schedule = common::block_use(
        "std.constant",
        &[("lr", easylabs_ir::ParamValue::Float(1e-3))],
    );
    setup.total_steps = 3;
    let mut session = setup.cpu();
    session
        .load_weights(&mut source, &shape.weight_plan())
        .unwrap();
    drop(source);
    let ids = |tokens: &[&str]| -> Vec<i64> {
        tokens
            .iter()
            .map(|token| token_id(&tokenizer, token) as i64)
            .collect()
    };
    // Tokens the first check of this program uses: they are in the vocabulary.
    let pairs = [
        easylabs_api::PreferencePair {
            prompt: ids(&["The", "Ġcapital", "Ġof", "ĠFrance", "Ġis"]),
            chosen: ids(&["ĠParis"]),
            rejected: ids(&["ĠFrance"]),
        },
        easylabs_api::PreferencePair {
            prompt: ids(&["The", "Ġcapital", "Ġof"]),
            chosen: ids(&["ĠFrance", "Ġis", "ĠParis"]),
            rejected: ids(&["ĠParis", "Ġis", "ĠFrance"]),
        },
    ];
    session
        .adapt(&common::lora::spec(
            8,
            16.0,
            &["l*_attn/query", "l*_attn/value"],
        ))
        .unwrap();
    let count = session.parameter_count().unwrap();
    session
        .prefer(&easylabs_ir::PreferenceSpec { beta: 0.1 })
        .unwrap();
    assert_eq!(session.parameter_count().unwrap(), count);
    let reference = session.preference_reference(&pairs).unwrap();
    let before = session.eval_preferences(&pairs, None).unwrap().measures;
    let reports: Vec<_> = (0..3)
        .map(|_| session.train_preferences(&pairs, &reference).unwrap())
        .collect();
    let after = session.eval_preferences(&pairs, Some(&reference)).unwrap();
    let reward = after.reward.unwrap();
    tell(&format!(
        "SmolLM2-135M on 2 preference pairs with an adapter: loss {} at the start, {} after 3 \
         steps; margin of the model {:.3} before, {:.3} after",
        reports[0].loss, reward.loss, before.mean_margin, after.measures.mean_margin
    ));
    assert_eq!(reports[0].loss.to_bits(), std::f32::consts::LN_2.to_bits());
    assert!(reward.loss < reports[0].loss, "{reports:?} {reward:?}");
    assert!(after.measures.mean_margin > before.mean_margin);
    Outcome::Passed
}
