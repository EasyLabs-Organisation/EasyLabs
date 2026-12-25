//! The check takes a layer through the same course a plan does: shape check, declaration
//! of its trainable tensors, then the computation, on the same instance; it runs it for
//! evaluation as well as for training; and it holds it to the rules a plan holds it to.

mod common;

use common::{deriving_ops, function_block, reference_ops};
use easylabs_api::{
    Block, BlockError, BlockFactory, CheckSettings, Forward, GradientCheck, Init, Layer, Ops,
    ParamDecl, ParamGroup, PortTypes, Tensors, check_block, port_type,
};
use std::cell::Cell;

/// Notes the width of its input in its shape check and uses it in the computation, as
/// the documented course allows.
struct Remembers {
    width: Cell<Option<usize>>,
}

impl Layer for Remembers {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let x = port_type(inputs, "x")?;
        let width = match x.shape.last() {
            Some(easylabs_ir::Dim::Fixed(width)) => *width,
            _ => {
                return Err(BlockError::Invalid {
                    reason: "the last axis needs a fixed length".to_owned(),
                });
            }
        };
        self.width.set(Some(width));
        Ok(PortTypes::from([("out".to_owned(), x.clone())]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let width = self.width.get().ok_or_else(|| BlockError::Invalid {
            reason: "forward was called before the shape check".to_owned(),
        })?;
        let x = call.inputs.get("x")?;
        Ok(Tensors::one("out", ops.mul_scalar(x, width as f32)?))
    }
}

/// `x`, but not a number when it is evaluated rather than trained.
struct BrokenInEvaluation;

impl Layer for BrokenInEvaluation {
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
        let x = call.inputs.get("x")?;
        let out = if call.training {
            ops.mul_scalar(x, 1.0)?
        } else {
            let zeros = ops.zeros_like(x)?;
            ops.div(zeros, zeros)?
        };
        Ok(Tensors::one("out", out))
    }
}

/// Declares the trainable tensor `w` twice.
struct Twice;

impl Layer for Twice {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let w = ParamDecl {
            name: "w".to_owned(),
            shape: vec![4],
            init: Init::Normal { deviation: 0.1 },
            group: ParamGroup::Weight,
        };
        Ok(vec![w.clone(), w])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let x = call.inputs.get("x")?;
        let w = call.params.get("w")?;
        Ok(Tensors::one("out", ops.mul(x, w)?))
    }
}

fn layer_block(make: fn() -> Box<dyn Layer>) -> Block {
    Block {
        factory: BlockFactory::layer(move |_| Ok(make())),
        ..function_block("test.lifecycle", |_, x| Ok(x))
    }
}

#[test]
fn a_layer_that_keeps_what_its_shape_check_found_passes() {
    let block = layer_block(|| {
        Box::new(Remembers {
            width: Cell::new(None),
        })
    });
    let report = check_block(&block, &mut deriving_ops, &CheckSettings::default())
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(report.gradient, GradientCheck::Passed { points: 3 });
}

#[test]
fn a_layer_that_fails_only_when_evaluated_is_refused() {
    let block = layer_block(|| Box::new(BrokenInEvaluation));
    let error = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap_err();
    assert_eq!(error.code(), "EL-API-304", "{error}");
    assert!(error.to_string().contains("evaluat"), "{error}");
}

#[test]
fn a_layer_that_declares_a_trainable_tensor_twice_is_refused() {
    let block = layer_block(|| Box::new(Twice));
    let error = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap_err();
    assert_eq!(error.code(), "EL-API-307", "{error}");
    assert!(error.to_string().contains("\"w\""), "{error}");
}
