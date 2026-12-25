//! Runs that learn from preference pairs (DPO), computed by the real worker through the core:
//! the first step starts at exactly ln 2, a run that stops goes on as if it had not and never
//! computes its reference again, and what it learned is what an evaluation, a try-out, an
//! export and a run that starts from it compute with.

mod common;

use common::{
    KeptRun, Lab, checkpoint_of, finish, finished, from_run, kept_run, lines, pieces, plain_steps,
    steps, weights, write_dataset,
};
use easylabs_core::{
    EvaluateOptions, EvaluationReport, ExportOptions, JobEnd, RunOptions, RunState, TryOutInput,
    TryOutOptions, TryOutOutput,
};
use easylabs_ir::{
    DatasetFormat, Event, Graph, JsonFile, LoraSpec, LoraTarget, Measure, ParamValue,
    PreferenceSpec, Recipe, RunFileKind, fingerprint,
};
use std::{collections::BTreeMap, f32::consts::LN_2, fs, sync::OnceLock};

/// Pairs to learn from: the preferred answer is in lower case.
const PAIRS: [[&str; 3]; 8] = [
    ["say one: ", "one", "ONE!"],
    ["say two: ", "two two", "TWO"],
    ["a ", "cat", "CAT"],
    ["the ", "dog runs", "DOG RUNS"],
    ["my ", "house", "HOUSE"],
    ["we go ", "home", "HOME"],
    ["b: ", "b", "B"],
    ["say it: ", "it is so", "IT"],
];
/// Pairs that are held out.
const KEPT: [[&str; 3]; 3] = [
    ["say three: ", "three", "THREE"],
    ["her ", "garden", "GARDEN"],
    ["c: ", "c", "C"],
];
const FOUR_MEASURES: [&str; 4] = [
    "chosen_share",
    "mean_margin",
    "reference_share",
    "reference_margin",
];

/// The names of the measures of the pairs held out.
const HELD_OUT_MEASURES: [&str; 2] = ["held_out_chosen_share", "held_out_mean_margin"];

/// Writes the graph `file` of a template once more with a vocabulary of all bytes, and returns
/// the new file.
fn reads_bytes(lab: &Lab, file: &str) -> String {
    let graph = fs::read(lab.project.folder.join(file)).unwrap();
    let mut graph = Graph::from_json(&graph).unwrap();
    for node in &mut graph.nodes {
        if let Some(vocab) = node.params.get_mut("vocab") {
            *vocab = ParamValue::Int(256);
        }
    }
    let written = "graphs/bytes.json".to_owned();
    lab.write(&written, &graph.to_json().unwrap());
    written
}

/// A lab in the standard profile with a small transformer that reads bytes, a run that trained
/// it on text, and a recipe that trains it further on pairs: three steps of four pairs, a
/// checkpoint after the second one. The optimizer keeps state between the steps. The run on
/// text is the same in every lab.
fn preferring(name: &str) -> (Lab, Recipe, String) {
    static ON_TEXT: OnceLock<KeptRun> = OnceLock::new();
    let mut lab = Lab::from_template(name, "char-lm");
    lab.use_standard_profile();
    let template = lab.recipe("recipes/default.json");
    let graph = reads_bytes(&lab, &template.graph);
    let text = "say one: one. the dog runs. we go home. say it: it is so. ".repeat(20);
    let parts = [("train", text.clone()), ("validation", text)];
    write_dataset(&lab, "text", DatasetFormat::Text, &parts);
    let parts = [("train", lines(&PAIRS)), ("validation", lines(&KEPT))];
    write_dataset(&lab, "pairs", DatasetFormat::JsonLines, &parts);
    let mut recipe = Recipe {
        optimizer: template.optimizer.clone(),
        ..plain_steps(&template, 0.01)
    };
    recipe.graph = graph;
    recipe.data = "data/text.json".to_owned();
    recipe.batch = 4;
    recipe.steps = 30;
    recipe.checkpoint_every = 30;
    let first = kept_run(&ON_TEXT, &lab, &recipe);
    let mut recipe = from_run(&recipe, &first, None);
    recipe.data = "data/pairs.json".to_owned();
    recipe.preference = Some(PreferenceSpec { beta: 0.1 });
    recipe.steps = 3;
    recipe.checkpoint_every = 2;
    (lab, recipe, first)
}

/// `recipe` with an adapter on the queries and values of the attention.
fn with_adapter(recipe: &Recipe) -> Recipe {
    Recipe {
        adapter: Some(LoraSpec {
            rank: 2,
            alpha: 4.0,
            targets: ["*attn/query", "*attn/value"]
                .map(|tensor| LoraTarget {
                    tensor: tensor.to_owned(),
                    block: None,
                })
                .into(),
        }),
        ..recipe.clone()
    }
}

/// The measures of `events`, by their step.
fn measured(events: &[Event]) -> Vec<(u64, Vec<Measure>)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Measures { step, values } => Some((*step, values.clone())),
            _ => None,
        })
        .collect()
}

/// The files of references `events` record.
fn references(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::File {
                kind: RunFileKind::PreferenceReference,
                file,
                ..
            } => Some(file.clone()),
            _ => None,
        })
        .collect()
}

fn evaluated(lab: &Lab, run: &str, split: &str) -> EvaluationReport {
    lab.core
        .evaluate_run(&lab.project, run, &EvaluateOptions::split(split))
        .unwrap()
}

#[test]
fn a_run_on_pairs_starts_at_exactly_ln_2_and_records_its_reference() {
    let (lab, recipe, _) = preferring("dpo-start");
    let checked = lab.core.check(&lab.project, &recipe).unwrap();
    assert_eq!(checked.pairs, Some(8));
    let (run, events) = finished(&lab, &recipe);
    let losses = steps(&events);
    assert_eq!(losses.len(), 3);
    assert_eq!(losses[0].1.to_bits(), f64::from(LN_2).to_bits());
    assert_ne!(losses[2].1.to_bits(), losses[0].1.to_bits());

    // The reference stands before the first step, with the checksum of its file.
    let (step, file, sha256, bytes) = events
        .iter()
        .take_while(|event| !matches!(event, Event::Step { .. }))
        .find_map(|event| match event {
            Event::File {
                step,
                file,
                sha256,
                bytes,
                ..
            } => Some((*step, file.clone(), sha256.clone(), *bytes)),
            _ => None,
        })
        .unwrap();
    assert_eq!(step, 0);
    assert_eq!(file, "files/part1/preference-reference.safetensors");
    let written = fs::read(lab.run_path(&run).join(&file)).unwrap();
    assert_eq!(
        (fingerprint(&written), written.len() as u64),
        (sha256, bytes)
    );

    // Every step is measured, and before the first one and where a checkpoint is due the
    // pairs held out are too.
    let measures = measured(&events);
    let names = |at: usize| -> Vec<&str> {
        let values = &measures[at].1;
        values.iter().map(|measure| measure.name.as_str()).collect()
    };
    let steps: Vec<u64> = measures.iter().map(|(step, _)| *step).collect();
    assert_eq!(steps, [0, 1, 2, 3]);
    assert_eq!(names(0), HELD_OUT_MEASURES);
    assert_eq!(names(1), FOUR_MEASURES);
    for at in [2, 3] {
        assert_eq!(names(at)[..4], FOUR_MEASURES);
        assert_eq!(names(at)[4..], HELD_OUT_MEASURES);
    }
    // Training moved what the model says about pairs it did not learn from.
    let (before, after) = (&measures[0].1[1], &measures[3].1[5]);
    assert_ne!(before.value.to_bits(), after.value.to_bits());
    // At the start the model has not moved from the reference.
    let first: BTreeMap<&str, f64> = measures[1]
        .1
        .iter()
        .map(|measure| (measure.name.as_str(), measure.value))
        .collect();
    assert_eq!(first["reference_margin"].to_bits(), 0.0_f64.to_bits());
    let detail = lab.core.run_detail(&lab.project, &run).unwrap();
    assert_eq!(detail.summary.state, RunState::Finished);
    assert_eq!(detail.log.reference.unwrap().file, file);

    // An evaluation on the pairs held out gives what the run measured after its last step.
    let report = evaluated(&lab, &run, "validation");
    let judged = report.pairs.unwrap();
    let last = &measures[3].1;
    assert_eq!(judged.chosen_share.to_bits(), last[4].value.to_bits());
    assert_eq!(judged.mean_margin.to_bits(), last[5].value.to_bits());
    // That loss is the same for every recipe, whatever loss it names.
    assert!(report.measure.from_pairs && report.measure.loss.is_none());
    assert_eq!(report.sequences, 3);
    // The letters of "three", "garden" and "c".
    assert_eq!(report.positions, 12);
    assert!(report.loss > 0.0 && !report.trained_on, "{report:?}");
    assert!(evaluated(&lab, &run, "train").trained_on);
    // On text it is evaluated as every other model.
    let options = EvaluateOptions {
        step: Some(2),
        dataset: Some("data/text.json".to_owned()),
        split: "validation".to_owned(),
    };
    let on_text = lab.core.evaluate_run(&lab.project, &run, &options).unwrap();
    assert!(on_text.pairs.is_none() && on_text.correct.is_some());
    assert_eq!(on_text.measure.loss.as_ref(), Some(&recipe.loss));
    assert_eq!(on_text.measure.data_sha256, on_text.split_sha256);
}

#[test]
fn a_stopped_run_on_pairs_continues_bit_for_bit_with_the_reference_of_its_start() {
    let (lab, plain, first) = preferring("dpo-resume");
    let adapted = with_adapter(&plain);
    for recipe in [&plain, &adapted] {
        let (whole, events) = finished(&lab, recipe);
        let (wanted, measures) = (steps(&events), measured(&events));
        let trained = weights(&checkpoint_of(&lab, &whole));
        for after in [0, 2] {
            let job = lab.start(recipe, Some(after));
            let (begun, end) = finish(&job);
            assert_eq!(end, JobEnd::Cancelled);
            assert_eq!(references(&begun).len(), 1);
            let run = job.run_id();
            let (events, end) = finish(&lab.resume(run));
            assert_eq!(end, JobEnd::Finished, "{events:?}");
            // Only a run without a checkpoint begins once more; the other one reads the file.
            assert_eq!(references(&events).len(), usize::from(after == 0));
            let done = usize::try_from(after).unwrap();
            assert_eq!(steps(&events), wanted[done..]);
            // The measures before the first step are taken where the run begins, not again
            // where it goes on.
            let missing = if after == 0 { 0 } else { done + 1 };
            assert_eq!(measured(&events), measures[missing..]);
            assert_eq!(weights(&checkpoint_of(&lab, run)), trained);
        }
    }

    let stopped = |recipe: &Recipe| {
        let job = lab.start(recipe, Some(2));
        assert_eq!(finish(&job).1, JobEnd::Cancelled);
        job.run_id().to_owned()
    };
    let (whole_model, with_adapter) = (stopped(&plain), stopped(&adapted));
    // One changed byte in the reference, and the run neither goes on nor counts.
    let place = "files/part1/preference-reference.safetensors";
    let path = lab.run_path(&whole_model).join(place);
    let bytes = fs::read(&path).unwrap();
    let mut changed = bytes.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&path, &changed).unwrap();
    let resume = |run: &str| {
        lab.core
            .resume_run(&lab.project, run, RunOptions::default())
            .map(|_| ())
    };
    let refused = resume(&whole_model).unwrap_err();
    assert_eq!(refused.code(), "EL-CORE-017", "{refused}");
    assert!(refused.to_string().contains(place), "{refused}");
    fs::write(&path, &bytes).unwrap();

    // Without the run it started from, the whole model cannot go on: its checkpoint belongs to
    // that model. Under an adapter that model is still there.
    fs::remove_dir_all(lab.run_path(&first)).unwrap();
    assert!(resume(&whole_model).is_err());
    assert!(evaluated(&lab, &whole_model, "validation").pairs.is_some());
    let (events, end) = finish(&lab.resume(&with_adapter));
    assert_eq!(end, JobEnd::Finished, "{events:?}");
}

#[test]
fn with_an_adapter_only_the_adapter_learns_from_the_pairs() {
    let (lab, recipe, first) = preferring("dpo-lora");
    let (run, events) = finished(&lab, &with_adapter(&recipe));
    assert_eq!(steps(&events)[0].1.to_bits(), f64::from(LN_2).to_bits());
    let (adapter, model): (BTreeMap<_, _>, BTreeMap<_, _>) = weights(&checkpoint_of(&lab, &run))
        .into_iter()
        .partition(|(name, _)| name.starts_with("lora:"));
    assert_eq!(model, weights(&checkpoint_of(&lab, &first)));
    assert_eq!(adapter.len(), 8);
    let learned = adapter
        .iter()
        .filter(|(name, _)| name.ends_with(":b"))
        .any(|(_, bits)| bits.iter().any(|bits| f32::from_bits(*bits) != 0.0));
    assert!(learned);
    let log = lab.core.run_detail(&lab.project, &run).unwrap().log;
    assert!(log.adapter.is_some() && log.reference.is_some());
    assert!(evaluated(&lab, &run, "validation").pairs.is_some());
    // It is exported as one model.
    let target = lab.scratch.path("export");
    let options = ExportOptions::default();
    let report = lab
        .core
        .export_run(&lab.project, &run, &target, &options)
        .unwrap();
    assert!(report.description.adapter.is_some());
}

#[test]
fn what_a_run_learned_from_pairs_is_tried_out_exported_and_trained_further() {
    let (lab, recipe, _) = preferring("dpo-used");
    let (run, _) = finished(&lab, &recipe);
    // Its pairs are text, and so is what it is asked.
    let model = lab.core.try_out_model(&lab.project, &run).unwrap();
    assert_eq!(model.input, TryOutInput::Text);
    assert_eq!(model.examples[0].input, "say three:");
    let job = lab
        .core
        .try_out(&lab.project, &run, &TryOutOptions::input("say "))
        .unwrap();
    let answered = pieces(&job);
    assert!(!answered.is_empty());
    // This version wrote the checkpoint, so nothing is said about its blocks.
    assert!(
        !answered.iter().any(|piece| matches!(
            piece,
            TryOutOutput::UnknownBlocks { .. } | TryOutOutput::EarlierBlocks { .. }
        )),
        "{answered:?}"
    );

    let target = lab.scratch.path("export");
    let options = ExportOptions::default();
    let report = lab
        .core
        .export_run(&lab.project, &run, &target, &options)
        .unwrap();
    assert_eq!(report.description.training.preference, recipe.preference);

    // A run on text begins with exactly the numbers this one ended with.
    let mut next = from_run(&recipe, &run, None);
    next.preference = None;
    next.data = "data/text.json".to_owned();
    next = plain_steps(&next, 0.0);
    next.steps = 1;
    let (next, _) = finished(&lab, &next);
    assert_eq!(
        weights(&checkpoint_of(&lab, &next)),
        weights(&checkpoint_of(&lab, &run))
    );
}

/// Token ids may be bytes by chance, as they are here: nothing would fail, and the model would
/// learn nonsense.
#[test]
fn a_model_that_learned_token_ids_never_learns_from_pairs() {
    let (lab, recipe, first) = preferring("dpo-token-ids");
    let row: Vec<String> = (0..16).map(|id| id.to_string()).collect();
    let row = row.join(",");
    let ids = format!("{{\"ids\":[{row}],\"target\":[{row}]}}\n").repeat(8);
    write_dataset(&lab, "ids", DatasetFormat::JsonLines, &[("train", ids)]);
    let on = |data: &str, from: &str| {
        let mut next = plain_steps(&from_run(&recipe, from, None), 0.01);
        next.preference = None;
        next.data = data.to_owned();
        next.steps = 1;
        finished(&lab, &next).0
    };
    // The run on ids itself, and one on text that started from it.
    let numbers = on("data/ids.json", &first);
    let after = on("data/text.json", &numbers);
    let before = lab.core.runs(&lab.project).unwrap().len();
    for start in [&numbers, &after] {
        let refused = from_run(&recipe, start, None);
        let checked = lab.core.check(&lab.project, &refused).unwrap_err();
        assert_eq!(checked.code(), "EL-CORE-155", "{checked}");
        let text = checked.to_string();
        assert!(
            text.contains(&numbers) && text.contains("\"ids\""),
            "{text}"
        );
        let options = RunOptions::default();
        let started = lab.core.start_run(&lab.project, &refused, options);
        assert_eq!(started.map(|_| ()).unwrap_err().code(), "EL-CORE-155");
        lab.write("recipes/pairs.json", &refused.to_json().unwrap());
        let grouped = lab
            .core
            .create_seed_group(&lab.project, "recipes/pairs.json", &[1, 2])
            .map(|_| ());
        assert_eq!(grouped.unwrap_err().code(), "EL-CORE-155");
    }
    assert_eq!(lab.core.runs(&lab.project).unwrap().len(), before);
    // A run on text, and a run on pairs that started from it, work as a start.
    let (pairs, _) = finished(&lab, &recipe);
    lab.core
        .check(&lab.project, &from_run(&recipe, &pairs, None))
        .unwrap();
}

#[test]
fn data_without_pairs_and_a_model_with_a_router_are_refused_before_a_run_is_made() {
    let (lab, recipe, _) = preferring("dpo-refused");
    let ids = "{\"ids\":[1,2],\"target\":[2,3]}\n".repeat(8);
    write_dataset(&lab, "ids", DatasetFormat::JsonLines, &[("train", ids)]);
    let long = lines(&[["a prompt that is longer than ", "the model reads", "NO"]]);
    write_dataset(&lab, "long", DatasetFormat::JsonLines, &[("train", long)]);
    let before = lab.core.runs(&lab.project).unwrap().len();
    for (data, code) in [
        ("data/text.json", "EL-CORE-150"),
        ("data/ids.json", "EL-DATA-"),
        ("data/long.json", "EL-WORKER-018"),
    ] {
        let refused = Recipe {
            data: data.to_owned(),
            ..recipe.clone()
        };
        let checked = lab.core.check(&lab.project, &refused).unwrap_err();
        assert!(checked.code().starts_with(code), "{data}: {checked}");
        let started = lab
            .core
            .start_run(&lab.project, &refused, RunOptions::default());
        match started {
            Ok(job) => {
                let (events, end) = finish(&job);
                assert!(events.is_empty(), "{events:?}");
                let JobEnd::Failed(failure) = end else {
                    panic!("{end:?}");
                };
                assert_eq!(failure.code, checked.code(), "{failure}");
            }
            Err(error) => assert_eq!(error.code(), checked.code()),
        }
    }
    assert_eq!(lab.core.runs(&lab.project).unwrap().len(), before);

    let mut lab = Lab::from_template("dpo-router", "moe-experts");
    lab.use_standard_profile();
    let parts = [("train", lines(&PAIRS))];
    write_dataset(&lab, "pairs", DatasetFormat::JsonLines, &parts);
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.graph = reads_bytes(&lab, &recipe.graph);
    let text = "the dog runs. ".repeat(20);
    write_dataset(&lab, "text", DatasetFormat::Text, &[("train", text)]);
    recipe.data = "data/text.json".to_owned();
    recipe.steps = 1;
    recipe.batch = 4;
    recipe.checkpoint_every = 1;
    recipe.schedule = plain_steps(&recipe, 0.01).schedule;
    let (first, _) = finished(&lab, &recipe);
    let mut recipe = from_run(&recipe, &first, None);
    recipe.data = "data/pairs.json".to_owned();
    recipe.preference = Some(PreferenceSpec { beta: 0.1 });
    let refused = lab.core.check(&lab.project, &recipe).unwrap_err();
    assert_eq!(refused.code(), "EL-WORKER-019", "{refused}");
}
