//! The gallery of wrong losses and metrics. Each computes a plausible number with a sound
//! derivative of what it computes, but not the number it claims; or it breaks another rule.

mod common;

use common::{
    comparison_example, mean_of_terms,
    rogues::{Sightings, check, refused},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Expected, HostTensor, Loss, Metric, Ops,
    TensorHandle,
};
use easylabs_ir::TensorType;

const REFERENCE: &str = "rule: a loss or metric agrees with the reference it states";
const STATED: &str = "rule: a loss or metric states a reference";
const GRADIENT: &str = "rule: every input the output depends on has a gradient that agrees with \
                        the central difference";
const FINITE: &str = "rule: no result of any run is infinite or not a number";
const REPEATABLE: &str =
    "rule: every run at the same point gives the same bits, whatever ran before";

/// A loss or metric computed by a function.
type Compute = fn(&mut dyn Ops, TensorHandle, TensorHandle) -> Result<TensorHandle, BlockError>;

/// A loss or metric that claims the mean of the squared differences; with `stated`, it
/// states that claim as its reference.
struct Comparison {
    compute: Compute,
    stated: bool,
}

impl Comparison {
    /// The mean of the squared differences, the number these blocks claim.
    fn claim(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.stated.then(|| {
            Ok(mean_of_terms(prediction, target, |one, other| {
                (one - other) * (one - other)
            }))
        })
    }
}

impl Loss for Comparison {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        if prediction == target {
            Ok(())
        } else {
            Err(BlockError::Invalid {
                reason: "the shapes differ".to_owned(),
            })
        }
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        (self.compute)(ops, prediction, target)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.claim(prediction, target)
    }
}

impl Metric for Comparison {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        Loss::accepts(self, prediction, target)
    }

    fn measure(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        (self.compute)(ops, prediction, target)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.claim(prediction, target)
    }
}

fn loss_block(id: &str, compute: Compute) -> Block {
    Block {
        spec: BlockSpec::native(id, BlockKind::Loss, "Rogue", "The mean squared error."),
        example: comparison_example(),
        factory: BlockFactory::loss(move |_| {
            Ok(Box::new(Comparison {
                compute,
                stated: true,
            }))
        }),
    }
}

fn metric_block(id: &str, compute: Compute, stated: bool) -> Block {
    Block {
        spec: BlockSpec::native(id, BlockKind::Metric, "Rogue", "The mean squared error."),
        example: comparison_example(),
        factory: BlockFactory::metric(move |_| Ok(Box::new(Comparison { compute, stated }))),
    }
}

/// The sum of the squared differences where the mean is claimed: averaged wrongly.
#[test]
fn rogue_loss_that_sums_instead_of_averaging() {
    let block = loss_block("rogue.sum", |ops, prediction, target| {
        let difference = ops.sub(prediction, target)?;
        let squares = ops.square(difference)?;
        Ok(ops.sum(squares)?)
    });
    let message = refused(check(&block), "EL-API-310", REFERENCE);
    assert!(message.contains("the reference gives"), "{message}");
}

/// The mean of the squared differences, doubled.
#[test]
fn rogue_metric_off_by_a_fixed_factor() {
    let block = metric_block(
        "rogue.doubled",
        |ops, prediction, target| {
            let difference = ops.sub(prediction, target)?;
            let squares = ops.square(difference)?;
            let mean = ops.mean(squares)?;
            Ok(ops.mul_scalar(mean, 2.0)?)
        },
        true,
    );
    refused(check(&block), "EL-API-310", REFERENCE);
}

/// A metric that states no reference cannot be held to the number it claims.
#[test]
fn rogue_metric_without_a_reference() {
    let block = metric_block(
        "rogue.unreferenced",
        |ops, prediction, target| {
            let difference = ops.sub(prediction, target)?;
            let squares = ops.square(difference)?;
            Ok(ops.mean(squares)?)
        },
        false,
    );
    refused(check(&block), "EL-API-311", STATED);
}

/// The same metric with its reference passes.
#[test]
fn control_metric_with_its_reference_passes() {
    let block = metric_block(
        "control.mean_squared",
        |ops, prediction, target| {
            let difference = ops.sub(prediction, target)?;
            let squares = ops.square(difference)?;
            Ok(ops.mean(squares)?)
        },
        true,
    );
    check(&block).unwrap();
}

/// The mean of the squared differences.
fn mean_of_squares(
    ops: &mut dyn Ops,
    prediction: TensorHandle,
    target: TensorHandle,
) -> Result<TensorHandle, BlockError> {
    let difference = ops.sub(prediction, target)?;
    let squares = ops.square(difference)?;
    Ok(ops.mean(squares)?)
}

/// How many calls came before this one, counted in a state.
fn calls_before(ops: &mut dyn Ops) -> Result<f32, BlockError> {
    let before = match ops.state("calls")? {
        Some(kept) => ops.item(kept)?,
        None => 0.0,
    };
    let counted = ops.scalar(before + 1.0)?;
    ops.set_state("calls", counted)?;
    Ok(before)
}

/// The claimed mean at the first call of a run, and one more at every call after it.
#[test]
fn rogue_metric_counting_its_calls_in_a_state() {
    let block = metric_block(
        "rogue.counts",
        |ops, prediction, target| {
            let mean = mean_of_squares(ops, prediction, target)?;
            let calls = calls_before(ops)?;
            Ok(ops.add_scalar(mean, calls)?)
        },
        true,
    );
    refused(check(&block), "EL-API-305", REPEATABLE);
}

/// The claimed mean at every call, but a derivative that grows with the calls before it.
#[test]
fn rogue_loss_whose_derivative_follows_its_calls() {
    let block = loss_block("rogue.drifts", |ops, prediction, target| {
        let mean = mean_of_squares(ops, prediction, target)?;
        let calls = calls_before(ops)?;
        let frozen = ops.detach(prediction)?;
        let zeros = ops.sub(prediction, frozen)?;
        let zero = ops.sum(zeros)?;
        let drift = ops.mul_scalar(zero, calls)?;
        Ok(ops.add(mean, drift)?)
    });
    let message = refused(check(&block), "EL-API-305", REPEATABLE);
    assert!(message.contains("the gradient"), "{message}");
}

/// A loss that counts its calls without letting the count into its number passes.
#[test]
fn control_loss_that_only_counts_its_calls_passes() {
    let block = loss_block("control.counts", |ops, prediction, target| {
        calls_before(ops)?;
        mean_of_squares(ops, prediction, target)
    });
    check(&block).unwrap();
}

/// The derivative of the first element of the prediction is missing.
#[test]
fn rogue_loss_without_the_derivative_of_one_element() {
    let block = loss_block("rogue.loss_element", |ops, prediction, target| {
        let shape = ops.shape(prediction)?;
        let count = shape.iter().product::<usize>();
        let mut first = vec![0.0; count];
        first[0] = 1.0;
        let first = ops.tensor_f32(&shape, &first)?;
        let rest = ops.full(&shape, 1.0)?;
        let rest = ops.sub(rest, first)?;
        let frozen = ops.detach(prediction)?;
        let frozen = ops.mul(frozen, first)?;
        let kept = ops.mul(prediction, rest)?;
        let prediction = ops.add(frozen, kept)?;
        let difference = ops.sub(prediction, target)?;
        let squares = ops.square(difference)?;
        Ok(ops.mean(squares)?)
    });
    refused(check(&block), "EL-API-306", GRADIENT);
}

/// Not a number in the run that derives, and the right mean otherwise.
#[test]
fn rogue_loss_not_a_number_only_when_derived() {
    static SEEN: Sightings = Sightings::new();
    let block = loss_block("rogue.loss_third", |ops, prediction, target| {
        let values = ops.read(prediction)?;
        let difference = ops.sub(prediction, target)?;
        let squares = ops.square(difference)?;
        let mean = ops.mean(squares)?;
        Ok(if SEEN.count(&values) == 3 {
            ops.add_scalar(mean, f32::NAN)?
        } else {
            mean
        })
    });
    refused(check(&block), "EL-API-304", FINITE);
}
