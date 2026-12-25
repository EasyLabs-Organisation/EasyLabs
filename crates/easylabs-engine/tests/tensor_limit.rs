//! The limit a caller sets for a single tensor holds on every path that makes one: the
//! operations, the starting values of a session, the numbers of a batch, weights loaded
//! from outside and the tensors of a checkpoint. A tensor over the limit is refused before
//! anything is reserved for it, and the session stays as it was.

mod common;

use common::{Scratch, Setup, Task, block_use, checked, mlp, parameters_of, train};
use easylabs_api::{
    Batch, Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, EngineError,
    ExampleInput, HostTensor, Ops, Optimizer, PARAMETER, ParamStep, Session, StepInfo, TARGET,
    TensorHandle, WeightBinding, WeightLayout, WeightMap, WeightPlan,
};
use easylabs_engine::BurnEngine;
use easylabs_ir::{DType, DeviceChoice, Dim, TensorType};
use serde_json::json;
use std::collections::BTreeMap;

/// The words of every refusal by the limit.
const OVER: &str = "bytes a tensor may take";

/// The numbers an optimizer of the tests keeps besides its steps: more than a tensor may
/// take under [`ROOMY`].
const HOARD: usize = 300_000;

/// A limit every tensor of a step of the model of the tests fits, but not the hoard.
const ROOMY: u64 = 1 << 20;

/// Plain gradient descent that keeps a large tensor of its own, as an optimizer from
/// outside the standard blocks may: the engine knows nothing of the shape of its state.
struct Hoarder;

impl Optimizer for Hoarder {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        if ops.state("hoard")?.is_none() {
            let hoard = ops.full(&[HOARD], 0.5)?;
            ops.set_state("hoard", hoard)?;
        }
        let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
        Ok(ops.sub(param.value, change)?)
    }
}

fn hoarder() -> Block {
    let parameter = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(2), Dim::Fixed(2)],
        },
        low: -1.0,
        high: 1.0,
    };
    Block {
        spec: BlockSpec::native(
            "test.hoarder",
            BlockKind::Optimizer,
            "Hoarder",
            "Gradient descent that keeps a large tensor of its own.",
        ),
        example: CheckCase {
            inputs: BTreeMap::from([(PARAMETER.to_owned(), parameter)]),
            steps: 2,
            learning_rate: 0.1,
            ..CheckCase::default()
        },
        factory: BlockFactory::optimizer(|_| Ok(Box::new(Hoarder))),
    }
}

/// The rows of the tensor of numbers whose positions an optimizer of the tests keeps.
const RANKED: usize = 140_000;

/// Plain gradient descent that keeps the positions of the largest elements of a tensor of
/// its own: whole numbers, twice as wide as the numbers they come from.
struct Ranker;

impl Optimizer for Ranker {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        if ops.state("ranks")?.is_none() {
            let numbers = ops.full(&[RANKED, 1], 0.5)?;
            let ranks = ops.argmax(numbers, 1)?;
            ops.set_state("ranks", ranks)?;
        }
        let change = ops.mul_scalar(param.gradient, info.learning_rate)?;
        Ok(ops.sub(param.value, change)?)
    }
}

/// The setup of the tests with the optimizer that keeps positions, and the engine `engine`.
fn ranking(engine: BurnEngine) -> Setup {
    let mut setup = hoarding(engine);
    let mut block = hoarder();
    block.spec = BlockSpec::native(
        "test.ranker",
        BlockKind::Optimizer,
        "Ranker",
        "Gradient descent that keeps the positions of the largest elements of a tensor.",
    );
    block.factory = BlockFactory::optimizer(|_| Ok(Box::new(Ranker)));
    setup.registry.register(block).unwrap();
    setup.optimizer = block_use("test.ranker", &[]);
    setup
}

/// The setup of the tests with the hoarding optimizer and the engine `engine`.
fn hoarding(engine: BurnEngine) -> Setup {
    let mut setup = Setup::new(mlp());
    setup.registry.register(hoarder()).unwrap();
    setup.optimizer = block_use("test.hoarder", &[]);
    setup.engine = engine;
    setup
}

/// The bytes of the largest trainable tensor of `session`.
fn largest_parameter(session: &dyn Session) -> u64 {
    parameters_of(session)
        .values()
        .map(|(_, values)| values.len() as u64 * 4)
        .max()
        .unwrap()
}

/// The trainable tensors of `session` as a source, and the plan that puts them back.
fn exported(session: &dyn Session) -> (WeightMap, WeightPlan) {
    let mut map = WeightMap::new();
    let mut plan = WeightPlan::default();
    for (name, (shape, values)) in parameters_of(session) {
        map.insert_f32(&name, &shape, &values).unwrap();
        plan.bindings
            .push(WeightBinding::new(&name, &name, WeightLayout::Model));
    }
    (map, plan)
}

/// Requires `error` to be a refusal by the limit of `limit` bytes.
fn over_the_limit(error: &EngineError, limit: u64) {
    let message = error.to_string();
    assert!(message.contains(OVER), "{message}");
    assert!(message.contains(&format!("{limit} bytes")), "{message}");
}

/// A batch of `rows` sequences of the task.
fn rows_of_the_task(rows: usize) -> Batch {
    let (ids, targets) = Task::new(3).next_rows();
    let per_row = ids.len() / 8;
    let repeat = |values: &[i64]| -> Vec<i64> {
        values[..per_row]
            .iter()
            .copied()
            .cycle()
            .take(rows * per_row)
            .collect()
    };
    Batch::from([
        (
            "ids".to_owned(),
            HostTensor::i64(vec![rows, per_row], repeat(&ids)).unwrap(),
        ),
        (
            TARGET.to_owned(),
            HostTensor::i64(vec![rows, per_row], repeat(&targets)).unwrap(),
        ),
    ])
}

#[test]
fn no_path_makes_a_tensor_over_the_limit_of_the_caller() {
    let scratch = Scratch::new("tensor-limit");
    let free = hoarding(BurnEngine::new()).cpu();
    let largest = largest_parameter(free.as_ref());
    let (mut source, plan) = exported(free.as_ref());

    // The starting values: a trainable tensor one byte over the limit is not made.
    for limit in [largest - 1, largest / 2, 64, 1] {
        let setup = hoarding(BurnEngine::new().with_tensor_limit(limit));
        let error = setup.compile(DeviceChoice::Cpu).err().unwrap();
        over_the_limit(&error, limit);
    }

    // At exactly the largest trainable tensor the session is made, and the weights from
    // outside, as large, are taken.
    let mut tight = hoarding(BurnEngine::new().with_tensor_limit(largest)).cpu();
    tight.load_weights(&mut source, &plan).unwrap();
    assert_eq!(parameters_of(tight.as_ref()), parameters_of(free.as_ref()));

    // The numbers of a batch: a batch over the limit is refused, the session unchanged.
    let mut roomy = hoarding(BurnEngine::new().with_tensor_limit(ROOMY)).cpu();
    let before = parameters_of(roomy.as_ref());
    let rows = (ROOMY / (16 * 8)) as usize + 1;
    let error = roomy.train_step(&rows_of_the_task(rows)).unwrap_err();
    over_the_limit(&error, ROOMY);
    let error = roomy.eval(&rows_of_the_task(rows)).unwrap_err();
    over_the_limit(&error, ROOMY);
    assert_eq!(parameters_of(roomy.as_ref()), before);
    assert_eq!(roomy.steps_done(), 0);

    // The operations of a step: the optimizer's hoard is refused under this limit.
    let error = roomy.train_step(&rows_of_the_task(8)).unwrap_err();
    over_the_limit(&error, ROOMY);
    assert_eq!(parameters_of(roomy.as_ref()), before);
    assert_eq!(roomy.steps_done(), 0);

    // The tensors of a checkpoint: a session without the limit writes the hoard, a
    // session under it does not take it back.
    let mut writer = hoarding(BurnEngine::new()).cpu();
    train(writer.as_mut(), &mut Task::new(5), 1);
    let path = scratch.file("hoard");
    writer.save(&path).unwrap();
    let error = roomy.load(checked(&path)).unwrap_err();
    over_the_limit(&error, ROOMY);
    assert_eq!(parameters_of(roomy.as_ref()), before);
    assert_eq!(roomy.steps_done(), 0);
    // With room for the hoard the same checkpoint is taken.
    let mut ample = hoarding(BurnEngine::new().with_tensor_limit(HOARD as u64 * 4)).cpu();
    ample.load(checked(&path)).unwrap();
    assert_eq!(ample.steps_done(), 1);
    assert_eq!(
        parameters_of(ample.as_ref()),
        parameters_of(writer.as_ref())
    );

    // The trainable tensors of a checkpoint as well: under the limit of the largest of
    // them, the checkpoint of the same model with the standard optimizer is taken.
    let plain = Setup::new(mlp());
    let mut plain_writer = plain.cpu();
    train(plain_writer.as_mut(), &mut Task::new(5), 1);
    let plain_path = scratch.file("plain");
    plain_writer.save(&plain_path).unwrap();
    let mut plain_tight = Setup {
        engine: BurnEngine::new().with_tensor_limit(largest),
        ..Setup::new(mlp())
    }
    .cpu();
    plain_tight.load(checked(&plain_path)).unwrap();
    assert_eq!(
        parameters_of(plain_tight.as_ref()),
        parameters_of(plain_writer.as_ref())
    );
}

#[test]
fn a_state_over_the_limit_is_refused_when_it_is_made_and_one_at_the_limit_is_read_again() {
    // The optimizer keeps the positions of [140000, 1] numbers: 560000 bytes of numbers
    // give 1120000 bytes of positions. Under a limit of 1 MiB the numbers fit, the
    // positions do not: the step that would keep them is refused, and the session stays
    // as it was. Nothing over the limit is kept, so nothing over it is written.
    let scratch = Scratch::new("ranked-state");
    let positions = RANKED as u64 * 8;
    assert!(RANKED as u64 * 4 <= ROOMY && positions > ROOMY);
    let mut refused = ranking(BurnEngine::new().with_tensor_limit(ROOMY)).cpu();
    let before = parameters_of(refused.as_ref());
    let error = refused.train_step(&rows_of_the_task(8)).unwrap_err();
    over_the_limit(&error, ROOMY);
    assert_eq!(parameters_of(refused.as_ref()), before);
    assert_eq!(refused.steps_done(), 0);

    // Exactly at the size of the positions the step is taken, and the checkpoint written
    // under that limit is read again under the same limit.
    let mut writer = ranking(BurnEngine::new().with_tensor_limit(positions)).cpu();
    train(writer.as_mut(), &mut Task::new(5), 1);
    let path = scratch.file("ranked");
    writer.save(&path).unwrap();
    let mut reader = ranking(BurnEngine::new().with_tensor_limit(positions)).cpu();
    reader.load(checked(&path)).unwrap();
    assert_eq!(reader.steps_done(), 1);
    assert_eq!(
        parameters_of(reader.as_ref()),
        parameters_of(writer.as_ref())
    );
    // One byte below, the same checkpoint is refused: its state is over that limit.
    let mut tight = ranking(BurnEngine::new().with_tensor_limit(positions - 1)).cpu();
    let error = tight.load(checked(&path)).unwrap_err();
    over_the_limit(&error, positions - 1);
    assert_eq!(tight.steps_done(), 0);
}

#[test]
fn a_tensor_over_the_limit_is_refused_from_the_header_before_its_values_are_decoded() {
    // The hoard of the optimizer, described in the header as truth values: the same
    // bytes, four times as many elements, and bytes that no truth value has. Decoded,
    // they would be refused as damaged; under a limit of 1 MiB the description alone is
    // refused, before a single value is copied out of the file.
    let scratch = Scratch::new("described-state");
    let mut writer = hoarding(BurnEngine::new()).cpu();
    train(writer.as_mut(), &mut Task::new(5), 1);
    let bytes = common::saved_bytes(writer.as_ref(), &scratch, "hoard");
    let edited = common::with_edited_header(&bytes, |header, _| {
        let tensors = header.as_object_mut().unwrap();
        let (_, hoard) = tensors
            .iter_mut()
            .find(|(name, info)| name.starts_with("state:") && info["shape"] == json!([HOARD]))
            .unwrap();
        hoard["dtype"] = json!("BOOL");
        hoard["shape"] = json!([HOARD * 4]);
    });
    let path = scratch.file("hoard-as-truth-values");
    std::fs::write(&path, edited).unwrap();

    let mut roomy = hoarding(BurnEngine::new().with_tensor_limit(ROOMY)).cpu();
    let before = parameters_of(roomy.as_ref());
    let error = roomy.load(checked(&path)).unwrap_err();
    over_the_limit(&error, ROOMY);
    assert_eq!(parameters_of(roomy.as_ref()), before);
    assert_eq!(roomy.steps_done(), 0);

    // With room for the bytes, the values are decoded and refused as damaged.
    let mut ample = hoarding(BurnEngine::new().with_tensor_limit(HOARD as u64 * 4)).cpu();
    let error = ample.load(checked(&path)).unwrap_err();
    assert!(error.to_string().contains("neither 0 nor 1"), "{error}");
    assert_eq!(ample.steps_done(), 0);
}
