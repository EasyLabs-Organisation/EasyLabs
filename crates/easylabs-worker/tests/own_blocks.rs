//! The blocks a project describes itself, with the real worker through the core: a loss, a
//! learning rate schedule and a layer of its own, as formulas and as scripts, train a model;
//! the run keeps the version it was made with; the list names the state of each block; and
//! nothing of a project from elsewhere runs before the user allows it.

mod common;

use common::{
    Lab, checkpoint_of, config, finish, finished, from_run, last_checkpoint, lines, steps, weights,
    write_dataset,
};
use easylabs_api::{
    BlockKind, CheckCase, ExampleInput, InputSource, PREDICTION, ParamKind, Registry, TARGET,
};
use easylabs_blocks::{
    ExampleFile, InputFile, NewBlock, OutputFile, ParamFile, SourceLanguage, check_own_id,
    create_block,
};
use easylabs_core::{
    BlockRequest, Core, CoreError, EvaluateOptions, ExportOptions, GroupEnd, GroupRunOptions,
    JobEnd, JobHandle, JobMessage, RunOptions, STARTING_KINDS, TryOutOptions, TryOutOutput,
    block_limits,
    protocol::{BlockSummary, BlockVerdict, GradientVerdict, ValueVerdict},
};
use easylabs_ir::{
    BlockId, BlockUse, DType, DatasetFormat, Dim, Event, Graph, JsonFile, Language, LoraSpec,
    LoraTarget, Node, NodeId, ParamValue, PreferenceSpec, Recipe, RunManifest, SafetyProfile,
    StartWeights, TensorType, fingerprint,
};
use easylabs_weights::WEIGHTS_FILE;
use std::{collections::BTreeMap, f32::consts::LN_2, fs, time::Duration};

const LOSS: &str = "my.loss";
const SCHEDULE: &str = "my.schedule";
const LAYER: &str = "my.layer";

// The three blocks as formulas. This loss reads the scores alone; one for text is
// `PICKING_FILE`.

const LOSS_FORMULA: &str = "\
param strength = 0.5  # How much the size of the scores counts.
strength * mean(square(pred - 1))
";
const SCHEDULE_FORMULA: &str = "\
param rate = 0.02  # The rate at the start.
rate * (1 - step / total_steps)
";
const LAYER_FORMULA: &str = "\
param slope = 0.2  # How much of a negative value passes.
relu(x) - slope * relu(-x)
";

/// The cross entropy as a formula, in a file as a person writes it by hand.
const PICKING_FILE: &[u8] = b"schema_version = 1\n\
    id = \"my.picking\"\n\
    kind = \"loss\"\n\
    title = \"Loss for text\"\n\
    summary = \"How surprised the model is by the right token.\"\n\
    source = \"-mean(pick(log_softmax(pred), target))\"\n";

// The same three kinds as scripts: the cross entropy, a schedule with a comparison
// calculation and a layer with trainable numbers.

const LOSS_SCRIPT: &str = r#"
fn accepts(prediction, target) { target.dtype == "i64" }

fn loss(prediction, target) {
    let places = shape(target);
    let scores = log_softmax(prediction, -1);
    -mean(gather(scores, -1, reshape(target, [places[0], places[1], 1])))
}

fn reference(prediction, target) {
    let total = 0.0;
    let count = 0;
    for row in 0..target.len() {
        for place in 0..target[row].len() {
            let sum = 0.0;
            for score in prediction[row][place] { sum += exp(score); }
            total += log(sum) - prediction[row][place][target[row][place]];
            count += 1;
        }
    }
    total / count
}
"#;
const SCHEDULE_SCRIPT: &str = include_str!("../../easylabs-script/scripts/own_schedule.en.rhai");
const LAYER_SCRIPT: &str = r#"
fn infer(inputs) { #{ out: inputs.x } }

fn params(inputs) {
    [#{ name: "gain", shape: [inputs.x.shape[-1]], init: "constant", value: 1.0, group: "gain" }]
}

fn forward(inputs, params) { #{ out: setting("size") * tanh(inputs.x * params.gain) } }
"#;

fn number(name: &str, default: f64) -> ParamFile {
    ParamFile {
        name: name.to_owned(),
        kind: ParamKind::Float,
        default: Some(ParamValue::Float(default)),
        range: None,
        summary: "A number of the block.".to_owned(),
        advanced: false,
    }
}

fn tensor(dtype: DType, shape: Vec<Dim>, low: f32, high: f32) -> ExampleInput {
    ExampleInput {
        tensor_type: TensorType { dtype, shape },
        low,
        high,
    }
}

fn example(inputs: &[(&str, ExampleInput)]) -> ExampleFile {
    ExampleFile::from(&CheckCase {
        params: BTreeMap::new(),
        inputs: inputs
            .iter()
            .map(|(name, input)| ((*name).to_owned(), input.clone()))
            .collect(),
        sizes: BTreeMap::from([("batch".to_owned(), 2), ("length".to_owned(), 3)]),
        steps: 8,
        learning_rate: 0.1,
    })
}

/// A block without parameters, ports or example, as a formula needs none of them.
fn block(id: &str, kind: BlockKind, language: SourceLanguage, source: &str) -> NewBlock {
    NewBlock {
        id: BlockId::new(id),
        kind,
        title: format!("Block {id}"),
        summary: "A block of the project.".to_owned(),
        language,
        source: source.to_owned(),
        params: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        example: None,
    }
}

fn create(lab: &Lab, block: &NewBlock) {
    let limits = block_limits(&lab.project.limits);
    if let Err(error) = create_block(&lab.project.folder, block, &limits, &Registry::new()) {
        panic!("{} is not created: {} {error}", block.id, error.code());
    }
}

/// Writes a loss, a schedule and a layer of the project in `language`.
fn create_all(lab: &Lab, language: SourceLanguage) {
    match language {
        SourceLanguage::Formula => {
            for (id, kind, source) in [
                (LOSS, BlockKind::Loss, LOSS_FORMULA),
                (SCHEDULE, BlockKind::Schedule, SCHEDULE_FORMULA),
                (LAYER, BlockKind::Layer, LAYER_FORMULA),
            ] {
                create(lab, &block(id, kind, language, source));
            }
        }
        SourceLanguage::Script => {
            create(lab, &script_loss(LOSS_SCRIPT));
            create(
                lab,
                &NewBlock {
                    params: vec![number("peak", 0.02)],
                    example: Some(example(&[])),
                    ..block(SCHEDULE, BlockKind::Schedule, language, SCHEDULE_SCRIPT)
                },
            );
            create(
                lab,
                &NewBlock {
                    params: vec![number("size", 1.5)],
                    inputs: vec![InputFile {
                        name: "x".to_owned(),
                        summary: "The values.".to_owned(),
                        from: InputSource::Node,
                    }],
                    outputs: vec![OutputFile {
                        name: "out".to_owned(),
                        summary: "The values, held between two bounds.".to_owned(),
                    }],
                    example: Some(example(&[(
                        "x",
                        tensor(
                            DType::F32,
                            vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(4)],
                            -1.0,
                            1.0,
                        ),
                    )])),
                    ..block(LAYER, BlockKind::Layer, language, LAYER_SCRIPT)
                },
            );
        }
    }
}

/// The loss of the project as the script `source`, which compares scores with token ids.
fn script_loss(source: &str) -> NewBlock {
    let places = || {
        vec![
            Dim::Symbol("batch".to_owned()),
            Dim::Symbol("length".to_owned()),
        ]
    };
    let mut scores = places();
    scores.push(Dim::Fixed(5));
    NewBlock {
        example: Some(example(&[
            (PREDICTION, tensor(DType::F32, scores, -2.0, 2.0)),
            (TARGET, tensor(DType::I64, places(), 0.0, 5.0)),
        ])),
        ..block(LOSS, BlockKind::Loss, SourceLanguage::Script, source)
    }
}

/// The recipe of the template with the three blocks of the project, its graph included.
fn own_recipe(lab: &Lab) -> Recipe {
    let graph = fs::read_to_string(lab.project.folder.join("graphs/main.json"))
        .unwrap()
        .replace(
            "\"block\": \"std.gelu\"",
            &format!("\"block\": \"{LAYER}\""),
        );
    assert!(graph.contains(LAYER));
    lab.write("graphs/own.json", graph.as_bytes());
    let own = |id: &str| BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    };
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.graph = "graphs/own.json".to_owned();
    recipe.loss = own(LOSS);
    recipe.schedule = own(SCHEDULE);
    lab.write("recipes/own.json", &recipe.to_json().unwrap());
    lab.recipe("recipes/own.json")
}

fn source_file(id: &str, language: SourceLanguage) -> String {
    match language {
        SourceLanguage::Formula => format!("blocks/{id}.formula"),
        SourceLanguage::Script => format!("blocks/{id}.rhai"),
    }
}

/// Saves other sources for the three blocks, as an editor does, and takes them over: a new
/// run computes something else from here on.
fn change_all(lab: &Lab, language: SourceLanguage) {
    let changes = match language {
        SourceLanguage::Formula => [
            (LOSS, LOSS_FORMULA.replace("pred - 1", "pred + 1")),
            (SCHEDULE, SCHEDULE_FORMULA.replace("0.02", "0.01")),
            (LAYER, LAYER_FORMULA.replace("0.2", "0.4")),
        ],
        SourceLanguage::Script => [
            (
                LOSS,
                LOSS_SCRIPT
                    .replace("    -mean(", "    -2.0 * mean(")
                    .replace("    total / count", "    2.0 * total / count"),
            ),
            (
                SCHEDULE,
                SCHEDULE_SCRIPT.replace("setting(\"peak\")", "setting(\"peak\") / 2.0"),
            ),
            (LAYER, LAYER_SCRIPT.replace("tanh(", "sigmoid(")),
        ],
    };
    for (id, text) in &changes {
        lab.write(&source_file(id, language), text.as_bytes());
    }
    let mut accepted = lab.core.accept_edited_blocks(&lab.project).unwrap();
    accepted.sort();
    assert_eq!(accepted, [LAYER, LOSS, SCHEDULE].map(BlockId::new));
}

/// The bytes of the last checkpoint of `events`, which belong to the run `run_id`.
fn last_state(lab: &Lab, run_id: &str, events: &[Event]) -> (u64, Vec<u8>) {
    let (step, file, _) = last_checkpoint(events);
    (step, fs::read(lab.run_path(run_id).join(file)).unwrap())
}

/// Trains with the three blocks in `language`: in one piece, in two pieces, and in two pieces
/// between which every block of the project changes.
fn trains_and_continues(name: &str, language: SourceLanguage) {
    let lab = Lab::new(name);
    create_all(&lab, language);
    let recipe = own_recipe(&lab);
    lab.core.check(&lab.project, &recipe).unwrap();

    let whole = lab.start(&recipe, None);
    let (whole_events, end) = finish(&whole);
    assert_eq!(end, JobEnd::Finished, "{whole_events:?}");
    let whole_steps = steps(&whole_events);
    assert_eq!(whole_steps.len(), 30);
    // The schedule of the project set the rate of every step.
    for (step, _, rate) in &whole_steps {
        let done = (step - 1) as f64 / 30.0;
        let expected = match language {
            SourceLanguage::Formula => 0.02 * (1.0 - done),
            SourceLanguage::Script => 0.02 * 0.5_f64.powf((done * 4.0).floor()),
        };
        assert!(
            (rate - expected).abs() < 1e-8,
            "step {step}: {rate} instead of {expected}"
        );
    }
    assert!(whole_steps[29].1 < whole_steps[0].1, "{whole_steps:?}");

    // The run keeps both files of each block, and its manifest names the description.
    let run = lab.run_path(whole.run_id());
    let manifest = RunManifest::from_json(&fs::read(run.join("manifest.json")).unwrap()).unwrap();
    let ids: Vec<&str> = manifest.blocks.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(ids, [LAYER, LOSS, SCHEDULE]);
    for source in &manifest.blocks {
        let description = format!("blocks/{}.block.json", source.id);
        assert_eq!(source.file, description);
        let text = source_file(source.id.as_str(), language);
        for file in [&description, &text] {
            let copy = fs::read(run.join(file)).unwrap();
            assert_eq!(
                copy,
                fs::read(lab.project.folder.join(file)).unwrap(),
                "{file}"
            );
        }
        let copy = fs::read(run.join(&description)).unwrap();
        assert_eq!(source.sha256, fingerprint(&copy));
    }

    let whole_state = last_state(&lab, whole.run_id(), &whole_events);
    for changed in [false, true] {
        let parts = lab.start(&recipe, Some(10));
        let (first, end) = finish(&parts);
        assert_eq!(end, JobEnd::Cancelled, "changed: {changed}");
        if changed {
            change_all(&lab, language);
        }
        let (second, end) = finish(&lab.resume(parts.run_id()));
        assert_eq!(end, JobEnd::Finished, "changed: {changed}: {second:?}");
        let mut pieced = steps(&first);
        pieced.extend(steps(&second));
        // Every loss and rate and the last state, bit for bit.
        assert_eq!(pieced, whole_steps, "changed: {changed}");
        assert_eq!(
            last_state(&lab, parts.run_id(), &second),
            whole_state,
            "changed: {changed}"
        );
    }

    // The changed blocks do compute something else, so the last comparison says something.
    let other = lab.start(&recipe, Some(1));
    let (events, _) = finish(&other);
    let first = steps(&events)[0];
    assert_ne!(first.1, whole_steps[0].1);
    assert_ne!(first.2, whole_steps[0].2);
}

#[test]
fn a_run_with_own_formulas_is_the_same_in_one_piece_and_in_two() {
    trains_and_continues("own-formulas", SourceLanguage::Formula);
}

#[test]
fn a_run_with_own_scripts_is_the_same_in_one_piece_and_in_two() {
    trains_and_continues("own-scripts", SourceLanguage::Script);
}

/// What a new block starts as can be used at once: every kind, in both languages, passes its
/// check, and a model learns with all four of them, in one piece and in two.
#[test]
fn what_a_new_block_starts_as_is_accepted_and_trains() {
    for language in [Language::En, Language::De] {
        let lab = Lab::new(&format!("own-started-{language:?}"));
        let made = STARTING_KINDS.map(|kind| {
            let request = BlockRequest {
                name: format!("Started {kind}"),
                kind,
                language,
            };
            lab.core.create_block(&lab.project, &request).unwrap().block
        });
        let blocks = lab.core.blocks(Some(&lab.project)).unwrap();
        for id in &made {
            let found = find(&blocks, id.as_str());
            assert_eq!(found.problem, None, "{id}");
            let accepted = matches!(found.verdict, BlockVerdict::Accepted { .. });
            assert!(accepted, "{id}: {:?}", found.verdict);
            assert!(!found.refuses_tokens, "{id}");
        }

        let [loss, layer, schedule, optimizer] = made;
        let graph = fs::read_to_string(lab.project.folder.join("graphs/main.json"))
            .unwrap()
            .replace("\"std.gelu\"", &format!("\"{layer}\""));
        assert!(graph.contains(layer.as_str()));
        lab.write("graphs/own.json", graph.as_bytes());
        let mut recipe = lab.recipe("recipes/default.json");
        recipe.graph = "graphs/own.json".to_owned();
        recipe.loss.id = loss;
        // The learning rate of the recipe stays: the schedule reads it as `lr`.
        recipe.schedule.id = schedule;
        recipe.optimizer = BlockUse {
            id: optimizer,
            params: BTreeMap::new(),
        };
        lab.core.check(&lab.project, &recipe).unwrap();
        let (_, events) = finished(&lab, &recipe);
        let whole = steps(&events);
        assert_eq!(whole.len(), 30);
        let mean = |part: &[(u64, f64, f64)]| {
            part.iter().map(|(_, loss, _)| loss).sum::<f64>() / part.len() as f64
        };
        assert!(mean(&whole[25..]) < mean(&whole[..5]), "{whole:?}");

        let job = lab.start(&recipe, Some(10));
        let run = job.run_id().to_owned();
        let (first, end) = finish(&job);
        assert_eq!(end, JobEnd::Cancelled, "{first:?}");
        let (second, end) = finish(&lab.resume(&run));
        assert_eq!(end, JobEnd::Finished, "{second:?}");
        let mut pieced = steps(&first);
        pieced.extend(steps(&second));
        assert_eq!(pieced, whole, "{language:?}");
    }
}

#[test]
fn the_cross_entropy_as_a_script_gives_the_number_of_the_engine() {
    let lab = Lab::new("own-cross-entropy");
    create(&lab, &script_loss(LOSS_SCRIPT));
    let mut recipe = lab.recipe("recipes/default.json");
    let (engine, _) = finish(&lab.start(&recipe, Some(1)));
    recipe.loss.id = BlockId::new(LOSS);
    let (script, _) = finish(&lab.start(&recipe, Some(1)));
    let (engine, script) = (steps(&engine)[0].1, steps(&script)[0].1);
    assert!((engine - script).abs() < 1e-5, "{engine} and {script}");
}

/// The formula does the operations of the built-in block in the same order, so the run is
/// the same to the bit: every loss, every number of the model and the loss on data it has
/// not seen, also when it stops in between and goes on.
#[test]
fn the_cross_entropy_as_a_formula_trains_the_model_of_the_built_in_one() {
    let lab = Lab::new("own-picking");
    lab.write("blocks/my.picking.toml", PICKING_FILE);
    let mut recipe = lab.recipe("recipes/default.json");
    assert_eq!(recipe.loss.id.as_str(), "std.cross_entropy");
    let (built_in, events) = finished(&lab, &recipe);
    let expected = steps(&events);
    assert_eq!(expected.len(), 30);

    recipe.loss.id = BlockId::new("my.picking");
    let job = lab.start(&recipe, Some(10));
    let own = job.run_id().to_owned();
    let (first, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled, "{first:?}");
    let (second, end) = finish(&lab.resume(&own));
    assert_eq!(end, JobEnd::Finished, "{second:?}");
    let mut found = steps(&first);
    found.extend(steps(&second));
    assert_eq!(found, expected);

    let model = |run: &str| weights(&checkpoint_of(&lab, run));
    assert_eq!(model(&own), model(&built_in));
    let measured = |run: &str| {
        let held_out = EvaluateOptions::split("validation");
        let report = lab.core.evaluate_run(&lab.project, run, &held_out);
        let report = report.unwrap();
        (report.loss.to_bits(), report.correct, report.positions)
    };
    assert_eq!(measured(&own), measured(&built_in));
}

/// The list says of a loss whether a run can train with it at all, so that nobody has to
/// start one to find out; the start refuses it with the same advice.
#[test]
fn a_loss_that_does_not_take_the_answers_of_a_dataset_is_listed_as_such() {
    let lab = Lab::new("own-refuses-tokens");
    lab.write("blocks/my.picking.toml", PICKING_FILE);
    let formula = |id: &str, kind: BlockKind, source: &str| {
        create(&lab, &block(id, kind, SourceLanguage::Formula, source));
    };
    formula(LOSS, BlockKind::Loss, LOSS_FORMULA);
    formula(LAYER, BlockKind::Layer, LAYER_FORMULA);
    let squares = "mean(square(pred - target))";
    formula("my.squares", BlockKind::Loss, squares);
    // The same as a metric is no loss a recipe could name.
    formula("my.measure", BlockKind::Metric, squares);
    // A script without `accepts` takes what a formula without `pick` takes.
    let decimal = || {
        let places = vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(5)];
        tensor(DType::F32, places, -2.0, 2.0)
    };
    create(
        &lab,
        &NewBlock {
            id: BlockId::new("my.plain_script"),
            example: Some(example(&[(PREDICTION, decimal()), (TARGET, decimal())])),
            ..script_loss(
                "fn loss(prediction, target) {\n    let error = prediction - target;\n    \
                 mean(error * error)\n}\n",
            )
        },
    );
    let accepting = NewBlock {
        id: BlockId::new("my.accepting_script"),
        ..script_loss(LOSS_SCRIPT)
    };
    create(&lab, &accepting);

    let blocks = lab.core.blocks(Some(&lab.project)).unwrap();
    for (id, refuses) in [
        ("std.cross_entropy", false),
        ("my.picking", false),
        // It never reads the target, so any will do.
        (LOSS, false),
        ("my.accepting_script", false),
        ("my.squares", true),
        ("my.plain_script", true),
        (LAYER, false),
        ("my.measure", false),
    ] {
        let found = find(&blocks, id);
        assert_eq!(found.problem, None, "{id}");
        assert_eq!(found.refuses_tokens, refuses, "{id}");
    }

    let mut recipe = lab.recipe("recipes/default.json");
    recipe.loss.id = BlockId::new("my.squares");
    let error = lab.core.check(&lab.project, &recipe).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("pick(values, target)"), "{message}");
    recipe.loss.id = BlockId::new("my.picking");
    lab.core.check(&lab.project, &recipe).unwrap();
}

/// The pieces of the answer of `job`, which has to finish.
fn answer(job: &JobHandle) -> Vec<TryOutOutput> {
    let mut pieces = Vec::new();
    loop {
        match job.next(Duration::from_secs(120)) {
            Some(JobMessage::Output(piece)) => pieces.push(piece),
            Some(JobMessage::Ended(end)) => {
                assert_eq!(end, JobEnd::Finished, "{pieces:?}");
                return pieces;
            }
            other => panic!("unexpected: {other:?}"),
        }
    }
}

#[test]
fn evaluating_and_trying_out_take_the_version_the_run_was_made_with() {
    let lab = Lab::new("own-recorded");
    create_all(&lab, SourceLanguage::Script);
    let recipe = own_recipe(&lab);
    let job = lab.start(&recipe, Some(3));
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    let run = job.run_id();
    let evaluate = || {
        lab.core
            .evaluate_run(&lab.project, run, &EvaluateOptions::split("validation"))
    };
    let try_out = || {
        let job = lab
            .core
            .try_out(&lab.project, run, &TryOutOptions::input("The cat"))
            .unwrap();
        answer(&job)
    };
    let (loss, said) = (evaluate().unwrap().loss, try_out());

    change_all(&lab, SourceLanguage::Script);
    assert_eq!(evaluate().unwrap().loss.to_bits(), loss.to_bits());
    assert_eq!(try_out(), said);

    // The project may lose the blocks altogether: the run has its own copies.
    fs::remove_dir_all(lab.project.folder.join("blocks")).unwrap();
    assert_eq!(evaluate().unwrap().loss.to_bits(), loss.to_bits());
    assert_eq!(try_out(), said);

    // A changed copy is not what the run was made with, so nothing computes with it.
    let copy = lab
        .run_path(run)
        .join(source_file(LAYER, SourceLanguage::Script));
    fs::write(&copy, LAYER_SCRIPT.replace("tanh(", "sigmoid(")).unwrap();
    let error = evaluate().unwrap_err();
    assert_eq!(error.code(), "EL-CORE-017", "{error}");
    assert!(error.to_string().contains(LAYER), "{error}");
    let error = lab
        .core
        .resume_run(&lab.project, run, RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-017", "{error}");
}

/// The runs of a group are compared with each other, so they compute with one version of the
/// graph, the loss and the schedule: a block that changes between two seeds stops the group.
#[test]
fn a_group_of_runs_goes_on_only_with_the_versions_of_its_blocks() {
    for language in [SourceLanguage::Formula, SourceLanguage::Script] {
        let lab = Lab::new(&format!("own-group-{}", language.extension()));
        create_all(&lab, language);
        let mut recipe = own_recipe(&lab);
        recipe.steps = 4;
        recipe.checkpoint_every = 2;
        lab.write("recipes/own.json", &recipe.to_json().unwrap());
        let create = || {
            lab.core
                .create_seed_group(&lab.project, "recipes/own.json", &[1, 2])
                .unwrap()
                .group_id
        };
        let run_all = |group: &str| {
            let options = GroupRunOptions::default();
            lab.core
                .run_seed_group(&lab.project, group, &options, &mut |_| {})
        };
        let first_run = |group: &str| {
            let group = lab.core.seed_group(&lab.project, group).unwrap();
            let run = group.members[0].run.as_ref().unwrap();
            steps(&lab.log(&run.run_id).events)
        };
        let before = create();
        let (seed, job) = lab
            .core
            .next_seed_group_run(&lab.project, &before, RunOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!((seed, finish(&job).1), (1, JobEnd::Finished));

        change_all(&lab, language);
        let error = run_all(&before).unwrap_err();
        assert_eq!(error.code(), "EL-CORE-112", "{error}");
        assert!(error.to_string().contains(LAYER), "{error}");
        assert_eq!(lab.core.runs(&lab.project).unwrap().len(), 1);

        // A new group takes the blocks as they are now; the same seed gives another run.
        let after = create();
        assert_eq!(run_all(&after).unwrap(), GroupEnd::Finished);
        assert_eq!(first_run(&after).len(), 4);
        assert_ne!(first_run(&after), first_run(&before));
    }
}

/// What the run `run` computes with: the bits of its loss on data it was not trained on, its
/// answer to an input, and the weights of its export to the new folder `export`.
fn used(
    lab: &Lab,
    run: &str,
    export: &str,
) -> (u64, Vec<TryOutOutput>, BTreeMap<String, Vec<u32>>) {
    let split = EvaluateOptions::split("validation");
    let evaluated = lab.core.evaluate_run(&lab.project, run, &split).unwrap();
    let job = lab
        .core
        .try_out(&lab.project, run, &TryOutOptions::input("The cat"))
        .unwrap();
    let said = answer(&job);
    let target = lab.scratch.path(export);
    lab.core
        .export_run(&lab.project, run, &target, &ExportOptions::default())
        .unwrap();
    (
        evaluated.loss.to_bits(),
        said,
        weights(&target.join(WEIGHTS_FILE)),
    )
}

/// An adapter on the model of a graph with a block of the project: the run is started,
/// continued, evaluated, tried out and exported with the copies in its own folder, whatever
/// becomes of the blocks of the project.
#[test]
fn a_run_with_an_adapter_computes_with_its_own_copies_of_the_blocks() {
    for language in [SourceLanguage::Formula, SourceLanguage::Script] {
        let lab = Lab::new(&format!("own-lora-{}", language.extension()));
        create_all(&lab, language);
        let mut recipe = own_recipe(&lab);
        recipe.steps = 6;
        recipe.checkpoint_every = 3;
        let (first, _) = finished(&lab, &recipe);
        let mut recipe = from_run(&recipe, &first, None);
        recipe.adapter = Some(LoraSpec {
            rank: 2,
            alpha: 4.0,
            targets: vec![LoraTarget {
                tensor: "*/weight".to_owned(),
                block: Some(BlockId::new("std.linear")),
            }],
        });
        let report = lab.core.check(&lab.project, &recipe).unwrap();
        assert_eq!(report.adapter_matrices.len(), 2, "{report:?}");
        let (whole, events) = finished(&lab, &recipe);
        let wanted = steps(&events);
        let before = used(&lab, &whole, "export-before");
        let stopped = [0, 3].map(|after| {
            let job = lab.start(&recipe, Some(after));
            let (events, end) = finish(&job);
            assert_eq!(end, JobEnd::Cancelled, "{events:?}");
            (after, job.run_id().to_owned())
        });

        // The layer is another one now, so a new run would not even start from these weights.
        change_all(&lab, language);
        let error = lab.core.check(&lab.project, &recipe).unwrap_err();
        assert_eq!(error.code(), "EL-CORE-132", "{error}");
        for (after, run) in &stopped {
            let (events, end) = finish(&lab.resume(run));
            assert_eq!(end, JobEnd::Finished, "after {after} steps: {events:?}");
            let done = usize::try_from(*after).unwrap();
            assert_eq!(steps(&events), wanted[done..], "after {after} steps");
            let after_change = used(&lab, run, &format!("export-{after}"));
            assert_eq!(after_change, before, "after {after} steps");
        }

        // The project may lose the blocks altogether.
        fs::remove_dir_all(lab.project.folder.join("blocks")).unwrap();
        assert_eq!(used(&lab, &whole, "export-after"), before);

        // Computing the adapter into the model runs the blocks of the run: not in a project
        // the user has not allowed, and then nothing is written.
        let other = Core::new(config(&lab.scratch.path("other-settings"), 16_384));
        let project = other.open_project(&lab.project.folder).unwrap();
        let target = lab.scratch.path("export-foreign");
        let error = other
            .export_run(&project, &whole, &target, &ExportOptions::default())
            .unwrap_err();
        assert_eq!(error.code(), "EL-BLOCKS-020", "{error}");
        assert!(!target.exists());
        assert!(!lab.run_path(&whole).join("staging").exists());
    }
}

/// The same for a run that learns from preference pairs, with the whole model and with an
/// adapter alone.
#[test]
fn a_run_on_preference_pairs_computes_with_its_own_copies_of_the_blocks() {
    let pairs = [
        ["a ", "cat", "CAT"],
        ["the ", "dog", "DOG"],
        ["we go ", "home", "HOME"],
        ["b: ", "b", "B"],
    ];
    for language in [SourceLanguage::Formula, SourceLanguage::Script] {
        let mut lab = Lab::new(&format!("own-dpo-{}", language.extension()));
        lab.use_standard_profile();
        create_all(&lab, language);
        let parts = [("train", lines(&pairs)), ("validation", lines(&pairs[..2]))];
        write_dataset(&lab, "pairs", DatasetFormat::JsonLines, &parts);
        let mut recipe = own_recipe(&lab);
        recipe.steps = 4;
        recipe.checkpoint_every = 2;
        recipe.batch = 2;
        let (first, _) = finished(&lab, &recipe);
        let mut whole_model = from_run(&recipe, &first, None);
        whole_model.data = "data/pairs.json".to_owned();
        whole_model.preference = Some(PreferenceSpec { beta: 0.1 });
        let mut adapted = whole_model.clone();
        adapted.adapter = Some(LoraSpec {
            rank: 2,
            alpha: 4.0,
            targets: vec![LoraTarget {
                tensor: "*/weight".to_owned(),
                block: Some(BlockId::new("std.linear")),
            }],
        });
        let runs = [("whole", whole_model), ("adapter", adapted)].map(|(kind, recipe)| {
            lab.core.check(&lab.project, &recipe).unwrap();
            let (whole, events) = finished(&lab, &recipe);
            let wanted = steps(&events);
            assert_eq!(wanted[0].1.to_bits(), f64::from(LN_2).to_bits(), "{kind}");
            let before = used(&lab, &whole, &format!("{kind}-before"));
            let stopped = [0, 2].map(|after| {
                let job = lab.start(&recipe, Some(after));
                let (events, end) = finish(&job);
                assert_eq!(end, JobEnd::Cancelled, "{events:?}");
                (after, job.run_id().to_owned())
            });
            (kind, recipe, whole, wanted, before, stopped)
        });

        change_all(&lab, language);
        for (kind, recipe, whole, wanted, before, stopped) in &runs {
            let error = lab.core.check(&lab.project, recipe).unwrap_err();
            assert_eq!(error.code(), "EL-CORE-132", "{error}");
            for (after, run) in stopped {
                let (events, end) = finish(&lab.resume(run));
                assert_eq!(end, JobEnd::Finished, "{kind} after {after}: {events:?}");
                let done = usize::try_from(*after).unwrap();
                assert_eq!(steps(&events), wanted[done..], "{kind} after {after}");
                let after_change = used(&lab, run, &format!("{kind}-{after}"));
                assert_eq!(after_change, *before, "{kind} after {after}");
            }
            let on_pairs = lab
                .core
                .evaluate_run(&lab.project, whole, &EvaluateOptions::split("train"))
                .unwrap();
            assert!(on_pairs.pairs.is_some(), "{on_pairs:?}");
        }
        fs::remove_dir_all(lab.project.folder.join("blocks")).unwrap();
        for (kind, _, whole, _, before, _) in &runs {
            assert_eq!(used(&lab, whole, &format!("{kind}-after")), *before);
        }

        // Nothing of these runs computes in a project the user has not allowed.
        let other = Core::new(config(&lab.scratch.path("other-settings"), 16_384));
        let project = other.open_project(&lab.project.folder).unwrap();
        for (kind, _, whole, ..) in &runs {
            let split = EvaluateOptions::split("train");
            let error = other.evaluate_run(&project, whole, &split).unwrap_err();
            assert_eq!(error.code(), "EL-BLOCKS-020", "{kind}: {error}");
            let asked = TryOutOptions::input("a ");
            let error = other.try_out(&project, whole, &asked).unwrap_err();
            assert_eq!(error.code(), "EL-BLOCKS-020", "{kind}: {error}");
        }
    }
}

fn find<'b>(blocks: &'b [BlockSummary], id: &str) -> &'b BlockSummary {
    blocks
        .iter()
        .find(|block| block.id.as_str() == id)
        .unwrap_or_else(|| panic!("{id} is not listed"))
}

#[test]
fn the_list_names_the_state_of_every_own_block_and_the_place_of_a_fault() {
    let lab = Lab::new("own-list");
    create_all(&lab, SourceLanguage::Script);
    let formula =
        |id: &str, source: &str| block(id, BlockKind::Layer, SourceLanguage::Formula, source);
    create(&lab, &formula("my.leaky", LAYER_FORMULA));
    create(&lab, &formula("my.broken", "# A comment.\nrelu(x"));
    // Its value is not the loss its comparison calculation says.
    create(
        &lab,
        &NewBlock {
            id: BlockId::new("my.wrong"),
            ..script_loss(&LOSS_SCRIPT.replace("    -mean(", "    -2.0 * mean("))
        },
    );
    create(
        &lab,
        &NewBlock {
            id: BlockId::new("my.misspelled"),
            ..script_loss(&LOSS_SCRIPT.replace("mean(gather(", "mean(gathr("))
        },
    );
    create(&lab, &formula("my.edited", "relu(x)"));
    lab.write("blocks/my.edited.formula", b"relu(x) * 2");

    let blocks = lab.core.blocks(Some(&lab.project)).unwrap();
    assert_eq!(find(&blocks, "std.linear").verdict, BlockVerdict::BuiltIn);
    for (id, source, derived, expected) in [
        ("my.leaky", "formula", true, ValueVerdict::Recomputed),
        (LOSS, "script", true, ValueVerdict::Reference),
        (SCHEDULE, "script", false, ValueVerdict::Reference),
        (LAYER, "script", true, ValueVerdict::Recomputed),
    ] {
        let found = find(&blocks, id);
        assert_eq!(found.problem, None, "{id}");
        assert_eq!(found.source, source, "{id}");
        let BlockVerdict::Accepted { gradient, values } = &found.verdict else {
            panic!("{id}: {:?}", found.verdict);
        };
        assert_eq!(*values, expected, "{id}");
        assert_eq!(
            matches!(gradient, GradientVerdict::Passed { points } if *points > 0),
            derived,
            "{id}"
        );
    }
    let layer = find(&blocks, LAYER);
    assert_eq!(layer.file.as_deref(), Some("blocks/my.layer.rhai"));
    assert_eq!(layer.inputs[0].name, "x");
    assert_eq!(layer.outputs[0].name, "out");
    assert_eq!(layer.params[0].name, "size");

    let broken = find(&blocks, "my.broken");
    let problem = broken.problem.as_ref().unwrap();
    assert_eq!(problem.code, "EL-BLOCKS-008", "{problem}");
    let BlockVerdict::Rejected { file, line, column } = &broken.verdict else {
        panic!("{:?}", broken.verdict);
    };
    assert_eq!(file.as_deref(), Some("blocks/my.broken.formula"));
    assert_eq!((*line, *column), (Some(2), Some(5)));
    // The bracket is never closed. The code of the problem says only who refused the block.
    assert_eq!(broken.fault.as_ref().unwrap().code, "EL-FORMULA-024");

    let wrong = find(&blocks, "my.wrong");
    let problem = wrong.problem.as_ref().unwrap();
    assert_eq!(problem.code, "EL-BLOCKS-011", "{problem}");
    let fault = wrong.fault.as_ref().unwrap();
    assert_eq!(fault.code, "EL-API-310", "{problem}");
    assert_eq!(fault.values["block"], "my.wrong");

    // Which functions there are shows only when the script runs.
    let misspelled = find(&blocks, "my.misspelled");
    let fault = misspelled.fault.as_ref().unwrap();
    assert_eq!(fault.code, "EL-SCRIPT-004");
    assert_eq!(fault.values["name"], "gathr");
    let BlockVerdict::Rejected { line, .. } = &misspelled.verdict else {
        panic!("{:?}", misspelled.verdict);
    };
    assert!(line.is_some());

    // What an editor saved counts once it is taken over, and the block is checked again.
    let edited = find(&blocks, "my.edited").problem.as_ref().unwrap();
    assert_eq!(edited.code, "EL-BLOCKS-007", "{edited}");
    let mark = lab.core.blocks_mark(&lab.project).unwrap();
    assert_eq!(
        lab.core.accept_edited_blocks(&lab.project).unwrap(),
        [BlockId::new("my.edited")]
    );
    assert_ne!(lab.core.blocks_mark(&lab.project).unwrap(), mark);
    let blocks = lab.core.blocks(Some(&lab.project)).unwrap();
    assert_eq!(find(&blocks, "my.edited").problem, None);
}

/// Only the blocks of the engine are called `std.…`, in any case of the letters, whether the
/// engine has a block of that very name or not. A variant of such a block gets a name that may be
/// used, and is a block like any other.
#[test]
fn a_formula_in_one_file_with_an_id_of_the_engine_is_refused_with_advice() {
    let lab = Lab::new("own-reserved");
    let ids = ["std.gelu", "std.mine", "Std.Mine2"];
    for id in ids {
        lab.write(
            &format!("blocks/{id}.toml"),
            format!(
                "schema_version = 1\nid = \"{id}\"\nkind = \"layer\"\ntitle = \"Mine\"\n\
                 summary = \"Doubles its input.\"\nsource = \"x * 2\"\n"
            )
            .as_bytes(),
        );
    }
    let blocks = lab.core.blocks(Some(&lab.project)).unwrap();
    for block in &blocks {
        let built_in = block.verdict == BlockVerdict::BuiltIn;
        assert_eq!(built_in, block.file.is_none(), "{}", block.id);
        assert!(!built_in || block.id.as_str().starts_with("std."));
    }
    let project = lab.core.open_project(&lab.project.folder).unwrap();
    for id in ids {
        let own = blocks
            .iter()
            .find(|block| block.id.as_str() == id && block.file.is_some())
            .unwrap();
        assert!(matches!(own.verdict, BlockVerdict::Rejected { .. }), "{id}");
        let problem = own.problem.as_ref().unwrap();
        assert_eq!(problem.code, "EL-BLOCKS-033", "{problem}");
        assert!(problem.message.contains(id), "{problem}");
        assert!(problem.message.contains("my."), "{problem}");

        // It is not used.
        let mut graph = lab.core.load_graph(&project, "graphs/main.json").unwrap();
        for node in &mut graph.nodes {
            if node.id.as_str() == "act" {
                node.block = BlockId::new(id);
            }
        }
        let error = lab.core.check_graph(&project, &graph).unwrap_err();
        assert_eq!(error.code(), "EL-BLOCKS-033", "{error}");
        assert_eq!(error.node().map(|node| node.as_str()), Some("act"));
        let made = lab
            .core
            .create_variant(&project, &BlockId::new(id))
            .unwrap();
        assert_eq!(made.origin.as_str(), id);
        assert!(check_own_id(&made.block).is_ok(), "{}", made.block);
    }
    let blocks = lab.core.blocks(Some(&lab.project)).unwrap();
    let variants: Vec<&BlockSummary> = blocks
        .iter()
        .filter(|block| block.file.is_some() && check_own_id(&block.id).is_ok())
        .collect();
    assert_eq!(variants.len(), ids.len());
    for variant in variants {
        assert_eq!(variant.problem, None, "{}", variant.id);
    }
}

#[test]
fn an_id_described_in_both_forms_names_neither_block() {
    let lab = Lab::new("own-twice");
    create(
        &lab,
        &block(
            LAYER,
            BlockKind::Layer,
            SourceLanguage::Formula,
            LAYER_FORMULA,
        ),
    );
    lab.write(
        "blocks/my.layer.toml",
        b"schema_version = 1\nid = \"my.layer\"\nkind = \"layer\"\ntitle = \"Double\"\n\
          summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    );
    let blocks = lab.core.blocks(Some(&lab.project)).unwrap();
    let twice: Vec<&BlockSummary> = blocks
        .iter()
        .filter(|block| block.id.as_str() == LAYER)
        .collect();
    assert_eq!(twice.len(), 2);
    for block in twice {
        let problem = block.problem.as_ref().unwrap();
        assert_eq!(problem.code, "EL-CORE-021");
        assert!(problem.message.contains("my.layer.block.json"), "{problem}");
    }
    let mut recipe = own_recipe(&lab);
    recipe.loss.id = BlockId::new("std.cross_entropy");
    recipe.schedule = lab.recipe("recipes/default.json").schedule;
    let error = lab.core.check(&lab.project, &recipe).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-021", "{error}");
}

#[test]
fn a_missing_or_rejected_block_is_named_with_its_reason() {
    let lab = Lab::new("own-missing");
    let recipe = own_recipe(&lab);
    let graph =
        Graph::from_json(&fs::read(lab.project.folder.join(&recipe.graph)).unwrap()).unwrap();
    let CoreError::Worker(missing) = lab.core.check_graph(&lab.project, &graph).unwrap_err() else {
        panic!("the worker says that the block is missing");
    };
    assert!(missing.message.contains(LAYER), "{missing}");
    assert_eq!(missing.node.as_ref().map(|node| node.as_str()), Some("act"));

    create(
        &lab,
        &block(LAYER, BlockKind::Layer, SourceLanguage::Formula, "relu(x"),
    );
    let CoreError::Worker(rejected) = lab.core.check_graph(&lab.project, &graph).unwrap_err()
    else {
        panic!("the worker says that the block is rejected");
    };
    assert_eq!(rejected.code, "EL-BLOCKS-008", "{rejected}");
    assert!(rejected.message.contains(LAYER), "{rejected}");
    assert!(rejected.message.contains("line 1"), "{rejected}");
    assert_eq!(
        rejected.node.as_ref().map(|node| node.as_str()),
        Some("act")
    );

    // A run is refused for the same reason.
    let mut only_layer = lab.recipe("recipes/default.json");
    only_layer.graph.clone_from(&recipe.graph);
    let (events, end) = finish(&lab.start(&only_layer, None));
    let JobEnd::Failed(failure) = end else {
        panic!("{events:?} {end:?}");
    };
    assert_eq!(failure.code, "EL-BLOCKS-008", "{failure}");
}

#[test]
fn a_layer_that_counts_the_sequences_is_checked_with_one_of_them() {
    const COUNTS: &str = "\
fn infer(inputs) {
    let shape = inputs.x.shape;
    #{ out: #{ dtype: inputs.x.dtype, shape: [shape[0] * 1, shape[1], shape[2]] } }
}

fn forward(inputs, params) { #{ out: inputs.x } }
";
    let lab = Lab::new("own-counts");
    let lengths = [2, 3, 4].map(Dim::Fixed).to_vec();
    create(
        &lab,
        &NewBlock {
            inputs: vec![InputFile {
                name: "x".to_owned(),
                summary: "The values.".to_owned(),
                from: InputSource::Node,
            }],
            outputs: vec![OutputFile {
                name: "out".to_owned(),
                summary: "The same values.".to_owned(),
            }],
            example: Some(example(&[("x", tensor(DType::F32, lengths, -1.0, 1.0))])),
            ..block(LAYER, BlockKind::Layer, SourceLanguage::Script, COUNTS)
        },
    );
    let recipe = own_recipe(&lab);
    let graph =
        Graph::from_json(&fs::read(lab.project.folder.join(&recipe.graph)).unwrap()).unwrap();
    let report = lab.core.survey_graph(&lab.project, &graph).unwrap();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.outputs, ["f32[1, 16, 256]"]);
    let act = report
        .nodes
        .iter()
        .find(|node| node.node.as_str() == "act")
        .unwrap();
    assert_eq!(act.outputs["out"].to_string(), "f32[1, 16, 64]");
}

/// What a script says of a number that is left open is no fault of the graph, and it hides the
/// one that is there: behind the layer, or in what the layer gets.
#[test]
fn a_fault_is_found_behind_a_layer_that_counts_the_sequences_and_at_it() {
    const COUNTS: &str = "\
fn infer(inputs) {
    let shape = inputs.x.shape;
    let values = shape[0] * shape[1] * shape[2];
    if shape[2] % 4 != 0 { throw \"the width has to be a multiple of 4\"; }
    #{ out: inputs.x }
}

fn forward(inputs, params) { #{ out: inputs.x } }
";
    let lab = Lab::new("own-counts-fault");
    let lengths = [2, 3, 4].map(Dim::Fixed).to_vec();
    create(
        &lab,
        &NewBlock {
            inputs: vec![InputFile {
                name: "x".to_owned(),
                summary: "The values.".to_owned(),
                from: InputSource::Node,
            }],
            outputs: vec![OutputFile {
                name: "out".to_owned(),
                summary: "The same values.".to_owned(),
            }],
            example: Some(example(&[("x", tensor(DType::F32, lengths, -1.0, 1.0))])),
            ..block(LAYER, BlockKind::Layer, SourceLanguage::Script, COUNTS)
        },
    );
    let recipe = own_recipe(&lab);
    let sound =
        Graph::from_json(&fs::read(lab.project.folder.join(&recipe.graph)).unwrap()).unwrap();
    let changed = |id: &str, change: &dyn Fn(&mut Node)| {
        let mut graph = sound.clone();
        let mut nodes = graph.nodes.iter_mut();
        change(nodes.find(|node| node.id.as_str() == id).unwrap());
        lab.core.survey_graph(&lab.project, &graph).unwrap()
    };

    let behind = changed("narrow", &|node| {
        node.inputs.get_mut("x").unwrap().port = "nothing".to_owned();
    });
    let [problem] = &behind.problems[..] else {
        panic!("{:?}", behind.problems);
    };
    assert_eq!(problem.failure.code, "EL-API-234", "{problem:?}");
    let node = problem.failure.node.as_ref().map(NodeId::as_str);
    assert_eq!(node, Some("narrow"), "{problem:?}");

    let at_it = changed("hidden", &|node| {
        node.params.insert("width".to_owned(), ParamValue::Int(50));
    });
    let [problem] = &at_it.problems[..] else {
        panic!("{:?}", at_it.problems);
    };
    let node = problem.failure.node.as_ref().map(NodeId::as_str);
    assert_eq!(node, Some("act"), "{problem:?}");
    let message = &problem.failure.message;
    assert!(message.contains("a multiple of 4"), "{message}");
}

/// The files of a block are read by the core before the worker gets them: a source nobody took
/// over yet is refused at the node that uses the block.
#[test]
fn a_changed_source_is_refused_at_the_node_that_uses_it() {
    let lab = Lab::new("own-changed");
    create_all(&lab, SourceLanguage::Formula);
    let recipe = own_recipe(&lab);
    let graph =
        Graph::from_json(&fs::read(lab.project.folder.join(&recipe.graph)).unwrap()).unwrap();
    lab.write(&source_file(LAYER, SourceLanguage::Formula), b"relu(x)");
    let error = lab.core.check_graph(&lab.project, &graph).unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-007", "{error}");
    assert_eq!(
        error.node().map(|node| node.as_str()),
        Some("act"),
        "{error}"
    );
}

/// The weights of another run fit only the version of a block of the graph they were trained
/// with: the id and the graph file alone do not say that it is the same model.
#[test]
fn a_run_starts_only_from_weights_trained_with_the_same_version_of_its_blocks() {
    for language in [SourceLanguage::Formula, SourceLanguage::Script] {
        let lab = Lab::new(&format!("own-start-{}", language.extension()));
        create_all(&lab, language);
        let mut recipe = own_recipe(&lab);
        recipe.steps = 2;
        let first = lab.start(&recipe, None);
        let (events, end) = finish(&first);
        assert_eq!(end, JobEnd::Finished, "{events:?}");
        recipe.start = Some(StartWeights::Run {
            run: first.run_id().to_owned(),
            step: None,
        });
        let starts = || {
            lab.core.check(&lab.project, &recipe).unwrap();
            let (events, end) = finish(&lab.start(&recipe, None));
            assert_eq!(end, JobEnd::Finished, "{events:?}");
        };
        starts();

        // No number of the model depends on the loss and the schedule.
        let layer = source_file(LAYER, language);
        let made_with = fs::read(lab.project.folder.join(&layer)).unwrap();
        change_all(&lab, language);
        let changed = fs::read(lab.project.folder.join(&layer)).unwrap();
        let take = |source: &[u8]| {
            lab.write(&layer, source);
            let taken = lab.core.accept_edited_blocks(&lab.project).unwrap();
            assert_eq!(taken, [BlockId::new(LAYER)]);
        };
        take(&made_with);
        starts();

        // The layer decides what the numbers mean.
        take(&changed);
        let runs = || lab.core.runs(&lab.project).unwrap().len();
        let before = runs();
        for error in [
            lab.core.check(&lab.project, &recipe).unwrap_err(),
            lab.core
                .start_run(&lab.project, &recipe, RunOptions::default())
                .unwrap_err(),
        ] {
            assert_eq!(error.code(), "EL-CORE-132", "{error}");
            assert!(error.to_string().contains(LAYER), "{error}");
        }
        assert_eq!(runs(), before);
    }
}

/// The blocks of this project would be found out as broken or as fine if they ran: the list
/// of a user who has not allowed the folder says neither.
#[test]
fn nothing_of_a_project_from_elsewhere_runs_before_the_user_allows_it() {
    let lab = Lab::new("own-foreign");
    create_all(&lab, SourceLanguage::Script);
    create(
        &lab,
        &block(
            "my.broken",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "relu(x",
        ),
    );
    lab.write(
        "blocks/my.double.toml",
        b"schema_version = 1\nid = \"my.double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
          summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    );
    let recipe = own_recipe(&lab);
    let job = lab.start(&recipe, Some(2));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id();

    let other = Core::new(config(&lab.scratch.path("other-settings"), 16_384));
    let project = other.open_project(&lab.project.folder).unwrap();
    assert_eq!(project.effective.profile(), None);
    let own = [LOSS, SCHEDULE, LAYER, "my.broken", "my.double"];
    let blocks = other.blocks(Some(&project)).unwrap();
    for id in own {
        let block = find(&blocks, id);
        assert_eq!(block.verdict, BlockVerdict::NotAllowed, "{id}");
        assert_eq!(
            block.problem.as_ref().unwrap().code,
            "EL-BLOCKS-020",
            "{id}"
        );
    }
    assert_eq!(find(&blocks, "std.linear").verdict, BlockVerdict::BuiltIn);

    let refused = |error: CoreError| assert_eq!(error.code(), "EL-BLOCKS-020", "{error}");
    refused(other.check(&project, &recipe).unwrap_err());
    let graph = Graph::from_json(&fs::read(project.folder.join(&recipe.graph)).unwrap()).unwrap();
    refused(other.check_graph(&project, &graph).unwrap_err());
    refused(
        other
            .evaluate_run(&project, run, &EvaluateOptions::split("validation"))
            .unwrap_err(),
    );
    refused(
        other
            .try_out(&project, run, &TryOutOptions::input("The cat"))
            .unwrap_err(),
    );
    for error in [
        other
            .start_run(&project, &recipe, RunOptions::default())
            .unwrap_err(),
        other
            .resume_run(&project, run, RunOptions::default())
            .unwrap_err(),
        other.accept_edited_blocks(&project).unwrap_err(),
    ] {
        assert_eq!(error.code(), "EL-IR-321", "{error}");
    }

    // Once it is allowed, the same blocks are checked and compute.
    let project = other
        .trust_project(&project.folder, SafetyProfile::Learning)
        .unwrap();
    let blocks = other.blocks(Some(&project)).unwrap();
    for id in [LOSS, SCHEDULE, LAYER, "my.double"] {
        assert_eq!(find(&blocks, id).problem, None, "{id}");
    }
    assert_eq!(
        find(&blocks, "my.broken").problem.as_ref().unwrap().code,
        "EL-BLOCKS-008"
    );
    other.check(&project, &recipe).unwrap();
}
