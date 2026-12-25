//! A script as a layer: `infer`, `params` and `forward`.

use super::{ScriptInstance, with_tensors};
use crate::contract::{FORWARD, INFER, PARAMS};
use crate::protocol::Context;
use crate::types;
use easylabs_api::{
    BlockError, BlockKind, Expected, Forward, HostTensor, Layer, Ops, ParamDecl, PortTypes, Tensors,
};
use std::collections::BTreeMap;

impl Layer for ScriptInstance {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        self.require_kind(BlockKind::Layer)?;
        let value = self.describe(&INFER, vec![types::types_value(inputs)])?;
        self.checked(types::types_from(value, INFER.name))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        self.require_kind(BlockKind::Layer)?;
        if !self.defined.params {
            return Ok(Vec::new());
        }
        let value = self.describe(&PARAMS, vec![types::types_value(inputs)])?;
        let decls = self.checked(types::decls_from(value))?;
        let declared = decls
            .iter()
            .map(|decl| (decl.name.as_str(), decl.shape.as_slice()));
        self.checked(self.host.check_declared(declared))?;
        Ok(decls)
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        self.require_kind(BlockKind::Layer)?;
        let context = Context {
            training: Some(call.training),
            ..with_tensors()
        };
        let args = vec![
            types::tensors_value(call.inputs),
            types::tensors_value(call.params),
        ];
        let mut allowance = self.host.allowance();
        let value = self.run(
            Some(&mut *ops),
            None,
            &FORWARD,
            args,
            (context, &mut allowance),
        )?;
        let tensors = self.checked(types::tensors_from(value, FORWARD.name))?;
        self.keep(ops, allowance)?;
        Ok(tensors)
    }

    /// `forward` computed again in `f64` with bounds for its rounding.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        self.forward_again(inputs, params)
    }
}
