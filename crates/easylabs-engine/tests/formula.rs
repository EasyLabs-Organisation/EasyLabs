//! Formulas in a run: a loss, a schedule and an activation written as formulas train a
//! model, the cross entropy as a formula is the built-in one to the bit, and the acceptance
//! check derives their gradients with the engine.

mod common;

use common::{BATCH, CONTEXT, Setup, Task, VOCAB, block_use, limits, loss_bits, mlp, named, train};
use easylabs_api::{
    Batch, Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, CheckError,
    CheckSettings, ExampleInput, Forward, GradientCheck, HostTensor, InputSpec, Layer, Loss, Ops,
    OpsError, OutputSpec, ParamDecl, PortTypes, TARGET, Tensors, check_block, port_type,
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_formula::compile;
use easylabs_ir::{DType, DeviceChoice, Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

fn cpu_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed)
}

/// The formula as a block with the id `id`.
fn formula(id: &str, source: &str, kind: BlockKind) -> Block {
    compile(source, kind, &limits().formula)
        .unwrap()
        .into_block(id, "Formula", "A formula under test.")
}

fn check(block: &Block) -> Result<GradientCheck, CheckError> {
    check_block(block, &mut cpu_ops, &CheckSettings::default()).map(|report| report.gradient)
}

/// A batch of the task whose targets are not token ids but, per position, a row that is 1
/// at the right token and 0 elsewhere: what a squared-error loss compares scores with.
fn one_hot_batch(task: &mut Task) -> Batch {
    let (ids, targets) = task.next_rows();
    let mut rows = vec![0.0; BATCH * CONTEXT * VOCAB];
    for (position, target) in targets.iter().enumerate() {
        rows[position * VOCAB + *target as usize] = 1.0;
    }
    Batch::from([
        (
            "ids".to_owned(),
            HostTensor::i64(vec![BATCH, CONTEXT], ids).unwrap(),
        ),
        (
            TARGET.to_owned(),
            HostTensor::f32(vec![BATCH, CONTEXT, VOCAB], rows).unwrap(),
        ),
    ])
}

/// The reference graph with squared error as its loss, written as a formula, trained with
/// AdamW: the gradients of a mean over all scores are small, and AdamW does not mind.
fn squared_error_setup() -> Setup {
    let mut setup = Setup::new(mlp()).with_adamw();
    let loss = formula(
        "my.squared_error",
        "mean(square(pred - target))",
        BlockKind::Loss,
    );
    setup.registry.register(loss).unwrap();
    setup.loss = block_use("my.squared_error", &[]);
    setup.batch.insert(
        TARGET.to_owned(),
        TensorType {
            dtype: DType::F32,
            shape: vec![named("batch"), named("seq"), Dim::Fixed(VOCAB)],
        },
    );
    setup
}

#[test]
fn a_model_trains_with_a_loss_written_as_a_formula() {
    let setup = squared_error_setup();
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    let losses: Vec<f32> = (0..40)
        .map(|_| session.train_step(&one_hot_batch(&mut task)).unwrap().loss)
        .collect();
    assert!(losses.iter().all(|loss| loss.is_finite()));
    assert!(
        losses[39] < losses[0] * 0.5,
        "the loss should fall clearly: {} -> {}",
        losses[0],
        losses[39]
    );
    // The formula computes what its text says: at the start the scores are near 0, so the
    // squared error is close to one hit of 1 among the tokens of the vocabulary.
    let loss = session.eval(&one_hot_batch(&mut task)).unwrap().loss;
    assert!(loss.is_some_and(|loss| loss < losses[0]));
}

#[test]
fn a_formula_loss_with_a_parameter_takes_its_value_from_the_recipe() {
    let source =
        "param weight = 1  # How much the loss counts.\nweight * mean(square(pred - target))";
    let first_loss = |weight: Option<f64>| {
        let mut setup = squared_error_setup();
        let block = formula("my.weighted", source, BlockKind::Loss);
        setup.registry.register(block).unwrap();
        let params: Vec<(&str, ParamValue)> = weight
            .map(|weight| ("weight", ParamValue::Float(weight)))
            .into_iter()
            .collect();
        setup.loss = block_use("my.weighted", &params);
        let mut session = setup.cpu();
        let batch = one_hot_batch(&mut Task::new(setup.seed));
        session.train_step(&batch).unwrap().loss
    };
    let plain = first_loss(None);
    let tripled = first_loss(Some(3.0));
    assert!(
        (tripled - 3.0 * plain).abs() < 1e-5 * plain,
        "{plain} and {tripled}"
    );
}

#[test]
fn a_whole_run_can_be_written_in_formulas() {
    let mut setup = squared_error_setup();
    let swish = formula("my.swish", "x * sigmoid(x)", BlockKind::Layer);
    let decay = formula(
        "my.linear_decay",
        "lr * (1 - step / total_steps)",
        BlockKind::Schedule,
    );
    setup.registry.register(swish).unwrap();
    setup.registry.register(decay).unwrap();
    for node in &mut setup.graph.nodes {
        if node.id.as_str() == "act" {
            node.block = "my.swish".into();
        }
    }
    setup.schedule = block_use("my.linear_decay", &[("lr", ParamValue::Float(0.02))]);
    setup.total_steps = 40;

    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    let reports: Vec<_> = (0..40)
        .map(|_| session.train_step(&one_hot_batch(&mut task)).unwrap())
        .collect();
    assert!(
        reports[39].loss < reports[0].loss * 0.5,
        "the loss should fall clearly: {} -> {}",
        reports[0].loss,
        reports[39].loss
    );
    assert_eq!(reports[0].learning_rate, 0.02);
    assert_eq!(reports[20].learning_rate, 0.01);
    assert!(reports[39].learning_rate < 0.001);
}

#[test]
fn a_formula_loss_does_not_fit_token_targets() {
    let mut setup = squared_error_setup();
    setup.batch = common::token_batch_types();
    let error = setup.compile(DeviceChoice::Cpu).err().unwrap();
    assert_eq!(error.code(), "EL-API-216");
    let message = error.to_string();
    assert!(
        message.starts_with("the loss of the recipe cannot be used"),
        "{message}"
    );
    assert!(message.contains("holds i64 values"), "{message}");
}

/// The cross entropy written as a formula: of the logarithms of the shares at every position
/// that of the right token, and the mean over the positions, turned around.
const CROSS_ENTROPY: &str = "-mean(pick(log_softmax(pred), target))";

/// The formula does the operations of `std.cross_entropy` in the same order, so it rounds
/// where the block rounds: the same scores and answers give the same bits.
#[test]
fn the_cross_entropy_as_a_formula_gives_the_bits_of_the_built_in_one() {
    let block = formula("my.cross_entropy", CROSS_ENTROPY, BlockKind::Loss);
    let mut own = block.build_loss(&BTreeMap::new()).unwrap();
    let registry = standard_registry().unwrap();
    let mut built_in = registry.loss(&block_use("std.cross_entropy", &[])).unwrap();
    let mut ops = cpu_ops(0).unwrap();
    let ops = ops.as_mut();
    // Scores far apart, nearly equal, equal, and all far below zero.
    let scores = [
        [3e4, -3e4, 0.0, 1.0],
        [1.0, 1.0 + f32::EPSILON, 1.0, 1.0 - f32::EPSILON],
        [0.0, 0.0, 0.0, 0.0],
        [-80.0, -80.5, -81.0, -1e6],
    ]
    .concat();
    let mut found = Vec::new();
    for targets in [[0, 0, 0, 0], [1, 2, 3, 0], [3, 3, 3, 3]] {
        let mut value = |loss: &mut dyn Loss| {
            let pred = ops.tensor_f32(&[4, 4], &scores).unwrap();
            let target = ops.tensor_i64(&[4], &targets).unwrap();
            let result = loss.loss(ops, pred, target).unwrap();
            assert_eq!(ops.shape(result).unwrap(), Vec::<usize>::new());
            ops.read(result).unwrap()[0]
        };
        let (own, built_in) = (value(own.as_mut()), value(built_in.as_mut()));
        assert!(own.is_finite(), "{targets:?}: {own}");
        assert_eq!(own.to_bits(), built_in.to_bits(), "{targets:?}");
        found.push(own);
    }
    // The first token everywhere: 0, ln 4 and ln 4, and ln(1 + e^-0.5 + e^-1) = 0.6803; a
    // quarter of their sum is 0.8632. The scores of the middle rows differ by 1e-7 at most.
    assert!((found[0] - 0.8632).abs() < 1e-3, "{found:?}");
    // Then 6e4, ln 4, ln 4 and 0.6803, a quarter of the sum is 15000.86; and the last token
    // everywhere: 29999, ln 4, ln 4 and 999920.68, a quarter of the sum is 257480.61.
    assert!((found[1] - 15_000.86).abs() < 0.1, "{found:?}");
    assert!((found[2] - 257_480.6).abs() < 2.0, "{found:?}");
}

/// The gradient comes from the same recorded operations, so whole runs agree as well: after
/// the first step the loss depends on every gradient before it.
#[test]
fn a_run_with_the_cross_entropy_as_a_formula_is_the_run_with_the_built_in_one() {
    let losses = |own: bool| {
        let mut setup = Setup::new(mlp()).with_adamw();
        if own {
            let block = formula("my.cross_entropy", CROSS_ENTROPY, BlockKind::Loss);
            setup.registry.register(block).unwrap();
            setup.loss = block_use("my.cross_entropy", &[]);
        }
        let mut session = setup.cpu();
        let mut task = Task::new(setup.seed);
        let reports = train(session.as_mut(), &mut task, 30);
        assert!(reports[29].loss < reports[0].loss, "own: {own}");
        let measured = session.eval(&task.next_batch()).unwrap().loss;
        (loss_bits(&reports), measured.map(f32::to_bits))
    };
    assert_eq!(losses(true), losses(false));
}

/// Burn does not look at an index on every device; a number that names no answer has to be
/// an error all the same, with its place in the formula, and never the value of another one.
#[test]
fn a_number_that_names_no_answer_is_an_error_and_not_a_value() {
    let block = formula("my.cross_entropy", CROSS_ENTROPY, BlockKind::Loss);
    let mut loss = block.build_loss(&BTreeMap::new()).unwrap();
    let mut ops = cpu_ops(0).unwrap();
    let ops = ops.as_mut();
    for wrong in [4, -1, 1_000_000] {
        let pred = ops.tensor_f32(&[2, 4], &[0.5; 8]).unwrap();
        let target = ops.tensor_i64(&[2], &[3, wrong]).unwrap();
        let error = loss.loss(ops, pred, target).unwrap_err();
        assert_eq!(error.code(), "EL-API-106", "{wrong}: {error}");
        let message = error.to_string();
        let expected = format!("the index {wrong} is outside an axis of length 4");
        assert!(message.contains(&expected), "{message}");
        assert!(message.contains("line 1, column 7"), "{message}");
    }
}

#[test]
fn the_cross_entropy_and_a_formula_loss_run_on_the_same_engine() {
    // The same graph, once with the built-in loss and once with the formula: both learn the
    // task, each on the targets it understands.
    let built_in = Setup::new(mlp());
    let mut session = built_in.cpu();
    let reports = train(session.as_mut(), &mut Task::new(built_in.seed), 30);
    assert!(reports[29].loss < reports[0].loss);

    let with_formula = squared_error_setup();
    let mut session = with_formula.cpu();
    let mut task = Task::new(with_formula.seed);
    let first = session.train_step(&one_hot_batch(&mut task)).unwrap().loss;
    let mut last = first;
    for _ in 0..29 {
        last = session.train_step(&one_hot_batch(&mut task)).unwrap().loss;
    }
    assert!(last < first);
}

#[test]
fn the_engine_derives_the_gradient_of_every_kind_of_formula() {
    let passed = GradientCheck::Passed { points: 3 };
    let derived = [
        ("mean(square(pred - target))", BlockKind::Loss),
        ("mean(abs(pred - target))", BlockKind::Loss),
        ("sum(square(pred - target)) / 12", BlockKind::Loss),
        (
            "mean(log(exp(pred - target) + exp(target - pred)))",
            BlockKind::Loss,
        ),
        ("mean(sqrt(square(pred - target) + 1)) - 1", BlockKind::Loss),
        (
            "mean(max(pred - target, 0.25 * (target - pred)))",
            BlockKind::Loss,
        ),
        // Losses for text, whose target is the number of the right answer: the cross
        // entropy, with a share for every answer, and with less weight on easy positions.
        (CROSS_ENTROPY, BlockKind::Loss),
        (
            "param smooth = 0.1\n\
             -(1 - smooth) * mean(pick(log_softmax(pred), target)) \
             - smooth * mean(log_softmax(pred))",
            BlockKind::Loss,
        ),
        (
            "-mean(square(1 - exp(pick(log_softmax(pred), target))) \
             * pick(log_softmax(pred), target))",
            BlockKind::Loss,
        ),
        ("mean(square(pick(pred, target) - 1))", BlockKind::Loss),
        // The cross entropy with the shares of the right answers as its target.
        ("-mean(target * log_softmax(pred))", BlockKind::Loss),
        ("x * sigmoid(x)", BlockKind::Layer),
        ("tanh(x)", BlockKind::Layer),
        (
            "param slope = 0.2\nrelu(x) - slope * relu(-x)",
            BlockKind::Layer,
        ),
        ("abs(x + 0.6)", BlockKind::Layer),
        ("min(x, 1) * max(x, -1)", BlockKind::Layer),
        ("exp(-square(x))", BlockKind::Layer),
        ("(x + 3) / 2 - x * x * 0.1", BlockKind::Layer),
        // Six short formulas that also stand in the tests of the formula crate.
        ("x", BlockKind::Layer),
        ("x + 0.2 * tanh(x)", BlockKind::Layer),
        ("relu(x)-0.2*relu(-x)", BlockKind::Layer),
        ("x/(2)", BlockKind::Layer),
        ("tanh(x + 0.4 * square(x))", BlockKind::Layer),
        ("x*0+sigmoid(1)", BlockKind::Layer),
        // Formulas with a kink inside the range of the probe values.
        ("relu(x - 0.4)", BlockKind::Layer),
        ("max(x, 1.6)", BlockKind::Layer),
        ("min(x, -1.25) + relu(x + 2.1)", BlockKind::Layer),
    ];
    for (source, kind) in derived {
        let block = formula("test.formula", source, kind);
        let gradient = check(&block).unwrap_or_else(|error| panic!("{source}: {error}"));
        assert_eq!(gradient, passed, "{source}");
    }
    let not_derived = [
        ("mean(abs(pred - target))", BlockKind::Metric),
        (
            "mean(exp(pick(log_softmax(pred), target)))",
            BlockKind::Metric,
        ),
        ("lr * min(1, (step + 1) / 4)", BlockKind::Schedule),
    ];
    for (source, kind) in not_derived {
        let block = formula("test.formula", source, kind);
        assert_eq!(
            check(&block).unwrap(),
            GradientCheck::NotApplicable,
            "{source}"
        );
    }
}

#[test]
fn a_formula_that_is_not_finite_is_refused_by_the_check_not_by_the_training() {
    // The example draws values from -2.5 to 2.5: the logarithm of a negative number is
    // not a number, the square root likewise, and the exponential of an exponential is
    // beyond the range of `f32`.
    let refused = [
        ("mean(log(pred - target))", BlockKind::Loss),
        ("mean(sqrt(pred) - target)", BlockKind::Loss),
        ("log(x)", BlockKind::Layer),
        ("exp(exp(exp(x * x * 9)))", BlockKind::Layer),
        ("sqrt(x)", BlockKind::Layer),
        ("exp(100 * x)", BlockKind::Layer),
        ("x * exp(square(10 * x))", BlockKind::Layer),
        ("mean(log(pred))", BlockKind::Loss),
        ("-mean(target * log(pred))", BlockKind::Loss),
    ];
    for (source, kind) in refused {
        let block = formula("test.formula", source, kind);
        let error = check(&block).expect_err(source);
        assert_eq!(error.code(), "EL-API-304", "{source}: {error}");
    }
}

#[test]
fn a_formula_whose_value_moves_in_steps_is_refused_for_its_gradient() {
    // Rounding makes this formula a staircase: its value does not follow its input within
    // the distance of the probe, so the derived slope of 1 is not what is measured.
    let block = formula(
        "test.formula",
        "(x / 10000 + 100 - 100) * 10000",
        BlockKind::Layer,
    );
    let error = check(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-306", "{error}");
}

/// A layer whose derived gradient is wrong: it computes `x * x`, but takes one factor out
/// of the recording, so the engine derives `x` where the slope is `2 * x`.
struct HalfDerived;

impl Layer for HalfDerived {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get("x")?;
        let constant = ops.detach(input)?;
        Ok(Tensors::one("out", ops.mul(input, constant)?))
    }
}

#[test]
fn a_block_whose_gradient_is_wrong_is_refused_by_the_check() {
    let example = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(3), Dim::Fixed(4)],
        },
        low: 0.5,
        high: 2.0,
    };
    let block = Block {
        spec: BlockSpec {
            inputs: vec![InputSpec::wired("x", "Any features.")],
            outputs: vec![OutputSpec::new("out", "The squares.")],
            ..BlockSpec::native(
                "test.half_derived",
                BlockKind::Layer,
                "Half derived",
                "Squares its input but hides one factor from the derivative.",
            )
        },
        example: CheckCase {
            inputs: BTreeMap::from([("x".to_owned(), example)]),
            ..CheckCase::default()
        },
        factory: BlockFactory::layer(|_| Ok(Box::new(HalfDerived))),
    };
    let error = check(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-306");
    let CheckError::Gradient {
        derived, measured, ..
    } = error
    else {
        panic!("expected a wrong gradient, got {error}");
    };
    assert!(
        (measured / derived - 2.0).abs() < 0.05,
        "the measured slope {measured} should be twice the derived slope {derived}"
    );
}
