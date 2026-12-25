//! Whole numbers keep their exact value: the reference implementation refuses one it
//! cannot hold instead of rounding it, and the acceptance check reads token ids exactly.

mod common;

use common::{
    example, example_input, floats, host_values, named, reference_ops, sampler_example,
    whole_numbers,
};
use easylabs_api::{
    Binary, Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckSettings, Comparison,
    Distribution, Expected, HostTensor, Loss, Ops, OpsError, PREDICTION, Reduction, RefOps,
    Sampler, TARGET, TensorHandle, Unary, check_block,
};
use easylabs_ir::{DType, TensorType};
use std::collections::BTreeMap;

/// 2^24: the first whole number whose `f32` another whole number shares.
const LARGEST: i64 = 1 << 24;

/// 2^24 - 1: the largest whole number the reference implementation keeps.
const KEPT: i64 = LARGEST - 1;

#[test]
fn the_position_of_a_maximum_beyond_two_to_the_24_is_not_rounded() {
    // 2^24 + 2 values with the single 1 in the last place: the maximum lies at 2^24 + 1,
    // which an f32 rounds to 2^24.
    let length = usize::try_from(LARGEST).unwrap() + 2;
    let mut values = vec![0.0f32; length];
    values[length - 1] = 1.0;
    let mut ops = RefOps::new(0);
    let input = ops.tensor_f32(&[length], &values).unwrap();
    drop(values);
    match ops.argmax(input, 0) {
        Ok(best) => {
            let read = ops.read_i64(best);
            assert_eq!(read, Ok(vec![LARGEST + 1]), "argmax gave {read:?}");
            // The position picks the element it names.
            let picked = ops.gather(input, 0, best).unwrap();
            assert_eq!(ops.read(picked).unwrap(), [1.0]);
        }
        Err(error) => assert_eq!(error.code(), "EL-API-007", "{error}"),
    }
}

#[test]
fn a_cast_to_whole_numbers_is_refused_where_the_number_does_not_fit() {
    let mut ops = RefOps::new(0);
    // No i64 holds 10^30.
    let huge = ops.tensor_f32(&[1], &[1.0e30]).unwrap();
    let error = ops.cast(huge, DType::I64).unwrap_err();
    assert_eq!(error.code(), "EL-API-006", "{error}");
    // 2^24 + 2 is a whole number an f32 holds, but beyond what the reference keeps.
    let beyond = ops.tensor_f32(&[1], &[16_777_218.0]).unwrap();
    let error = ops.cast(beyond, DType::I64).unwrap_err();
    assert_eq!(error.code(), "EL-API-007", "{error}");
    // One rule in every operation: 2^24 - 1 is kept and read exactly; 2^24, the value an
    // f32 shares with 2^24 + 1, is refused by the cast as by `tensor_i64` and `read_i64`.
    let edge = ops
        .tensor_f32(&[2], &[16_777_215.0, -16_777_215.0])
        .unwrap();
    let whole = ops.cast(edge, DType::I64).unwrap();
    assert_eq!(ops.read_i64(whole), Ok(vec![KEPT, -KEPT]));
    let beyond = ops
        .tensor_f32(&[2], &[16_777_216.0, -16_777_216.0])
        .unwrap();
    let error = ops.cast(beyond, DType::I64).unwrap_err();
    assert_eq!(error.code(), "EL-API-007", "{error}");
}

/// Tensor operations that keep whole numbers of any size exactly, as an engine may, and
/// give them to [`Ops::read`] rounded, here to at most 2^24 - 1 in size, the most the
/// reference implementation below keeps. Everything else is the reference implementation.
struct ExactWholeNumbers {
    inner: RefOps,
    exact: BTreeMap<TensorHandle, Vec<i64>>,
}

impl Ops for ExactWholeNumbers {
    fn tensor_f32(&mut self, shape: &[usize], values: &[f32]) -> Result<TensorHandle, OpsError> {
        self.inner.tensor_f32(shape, values)
    }
    fn tensor_i64(&mut self, shape: &[usize], values: &[i64]) -> Result<TensorHandle, OpsError> {
        let held: Vec<i64> = values
            .iter()
            .map(|value| value.clamp(&-KEPT, &KEPT))
            .copied()
            .collect();
        let tensor = self.inner.tensor_i64(shape, &held)?;
        self.exact.insert(tensor, values.to_vec());
        Ok(tensor)
    }
    fn shape(&self, tensor: TensorHandle) -> Result<Vec<usize>, OpsError> {
        self.inner.shape(tensor)
    }
    fn dtype(&self, tensor: TensorHandle) -> Result<DType, OpsError> {
        self.inner.dtype(tensor)
    }
    fn read(&mut self, tensor: TensorHandle) -> Result<Vec<f32>, OpsError> {
        match self.exact.get(&tensor) {
            Some(values) => Ok(values.iter().map(|value| *value as f32).collect()),
            None => self.inner.read(tensor),
        }
    }
    fn read_i64(&mut self, tensor: TensorHandle) -> Result<Vec<i64>, OpsError> {
        match self.exact.get(&tensor) {
            Some(values) => Ok(values.clone()),
            None => self.inner.read_i64(tensor),
        }
    }
    fn unary(&mut self, operation: Unary, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.unary(operation, input)
    }
    fn binary(
        &mut self,
        operation: Binary,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.binary(operation, left, right)
    }
    fn compare(
        &mut self,
        comparison: Comparison,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.compare(comparison, left, right)
    }
    fn where_(
        &mut self,
        condition: TensorHandle,
        when_true: TensorHandle,
        when_false: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.where_(condition, when_true, when_false)
    }
    fn cast(&mut self, input: TensorHandle, dtype: DType) -> Result<TensorHandle, OpsError> {
        self.inner.cast(input, dtype)
    }
    fn matmul(
        &mut self,
        left: TensorHandle,
        right: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.matmul(left, right)
    }
    fn transpose(
        &mut self,
        input: TensorHandle,
        first: usize,
        second: usize,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.transpose(input, first, second)
    }
    fn reshape(&mut self, input: TensorHandle, shape: &[usize]) -> Result<TensorHandle, OpsError> {
        self.inner.reshape(input, shape)
    }
    fn slice(
        &mut self,
        input: TensorHandle,
        axis: usize,
        start: usize,
        length: usize,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.slice(input, axis, start, length)
    }
    fn select(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.select(input, axis, indices)
    }
    fn gather(
        &mut self,
        input: TensorHandle,
        axis: usize,
        indices: TensorHandle,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.gather(input, axis, indices)
    }
    fn reduce(
        &mut self,
        reduction: Reduction,
        input: TensorHandle,
        axis: Option<usize>,
    ) -> Result<TensorHandle, OpsError> {
        self.inner.reduce(reduction, input, axis)
    }
    fn argmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.argmax(input, axis)
    }
    fn softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.softmax(input, axis)
    }
    fn log_softmax(&mut self, input: TensorHandle, axis: usize) -> Result<TensorHandle, OpsError> {
        self.inner.log_softmax(input, axis)
    }
    fn random(
        &mut self,
        distribution: Distribution,
        shape: &[usize],
    ) -> Result<TensorHandle, OpsError> {
        self.inner.random(distribution, shape)
    }
    fn detach(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.detach(input)
    }
    fn watch(&mut self, input: TensorHandle) -> Result<TensorHandle, OpsError> {
        self.inner.watch(input)
    }
    fn gradients(
        &mut self,
        of: TensorHandle,
        with_respect_to: &[TensorHandle],
    ) -> Result<Vec<TensorHandle>, OpsError> {
        self.inner.gradients(of, with_respect_to)
    }
    fn state(&mut self, key: &str) -> Result<Option<TensorHandle>, OpsError> {
        self.inner.state(key)
    }
    fn set_state(&mut self, key: &str, value: TensorHandle) -> Result<(), OpsError> {
        self.inner.set_state(key, value)
    }
}

/// Chooses the token 2^24 + 1 for the one row of scores.
struct Beyond;

impl Sampler for Beyond {
    fn sample(
        &mut self,
        ops: &mut dyn Ops,
        _logits: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        Ok(ops.tensor_i64(&[1], &[LARGEST + 1])?)
    }
}

#[test]
fn the_check_reads_token_ids_exactly() {
    // A vocabulary of 2^24 + 1 entries: the token 2^24 + 1 lies outside it, but its
    // nearest f32 is 2^24, which lies inside.
    let mut block = Block {
        spec: BlockSpec::native(
            "test.beyond",
            BlockKind::Sampler,
            "Beyond",
            "Chooses the token after the last one.",
        ),
        example: sampler_example(),
        factory: BlockFactory::sampler(|_| Ok(Box::new(Beyond))),
    };
    let logits = block.example.inputs.get_mut("logits").unwrap();
    logits.tensor_type.shape[1] = easylabs_ir::Dim::Fixed(usize::try_from(LARGEST).unwrap() + 1);
    // The scores are not looked at: a batch of one keeps them small enough.
    block.example.sizes.insert("batch".to_owned(), 1);
    let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, OpsError> {
        Ok(Box::new(ExactWholeNumbers {
            inner: RefOps::new(seed),
            exact: BTreeMap::new(),
        }))
    };
    let settings = CheckSettings {
        points: 1,
        ..CheckSettings::default()
    };

    let error = check_block(&block, &mut make_ops, &settings).unwrap_err();

    assert_eq!(error.code(), "EL-API-303", "{error}");
    assert!(
        error
            .to_string()
            .ends_with("it chose the token 16777217, the vocabulary has 16777217 entries"),
        "{error}"
    );
}

/// The mean of the prediction, by a loss that fails where the target holds one number.
struct FailsFor(i64);

impl Loss for FailsFor {
    fn accepts(&self, _: &TensorType, _: &TensorType) -> Result<(), BlockError> {
        Ok(())
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        if ops.read_i64(target)?.contains(&self.0) {
            return Err(BlockError::Invalid {
                reason: format!("it cannot work with the number {}", self.0),
            });
        }
        Ok(ops.mean(prediction)?)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        _: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        let values = host_values(prediction);
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        Some(Ok(Expected::single(mean, 1.0e-6)))
    }
}

/// [`FailsFor`] with an example of three numbers from 0 up to, but not including, a
/// million: numbers drawn at random hardly ever hit one of them.
fn fails_for(number: i64) -> Block {
    Block {
        spec: BlockSpec::native(
            "test.fails_for",
            BlockKind::Loss,
            "Fails for one number",
            "The mean of the prediction, except for one number.",
        ),
        example: example(&[
            (
                PREDICTION,
                example_input(floats(&[named("batch")]), -1.0, 1.0),
            ),
            (
                TARGET,
                example_input(whole_numbers(&[named("batch")]), 0.0, 1.0e6),
            ),
        ]),
        factory: BlockFactory::loss(move |_| Ok(Box::new(FailsFor(number)))),
    }
}

#[test]
fn the_check_runs_the_first_and_the_last_number_of_the_range() {
    for edge in [0, 999_999] {
        let error = check_block(
            &fails_for(edge),
            &mut reference_ops,
            &CheckSettings::default(),
        )
        .unwrap_err();
        assert_eq!(error.code(), "EL-API-307", "{error}");
        assert!(error.to_string().contains(&edge.to_string()), "{error}");
    }
    // The bound above the range is not part of it, nor is anything below it.
    for outside in [-1, 1_000_000] {
        check_block(
            &fails_for(outside),
            &mut reference_ops,
            &CheckSettings::default(),
        )
        .unwrap();
    }
}
