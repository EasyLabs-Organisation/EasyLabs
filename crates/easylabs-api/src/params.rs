//! The parameter values a block is built with.

use crate::{BlockError, BlockKind, BlockSpec, ParamKind, ParamSpec};
use easylabs_ir::{BlockId, ParamValue};
use std::collections::BTreeMap;

/// Why a block cannot be used the way a graph or recipe asks. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UseError {
    /// No block with this id is registered.
    #[error("the block \"{block}\" is not known")]
    UnknownBlock {
        /// The id that was asked for.
        block: BlockId,
    },
    /// The block is of another kind than the place it is used in.
    #[error(
        "the block \"{block}\" is of the kind \"{found}\", but the kind \"{expected}\" is needed here"
    )]
    WrongKind {
        /// The block.
        block: BlockId,
        /// The kind the place needs.
        expected: BlockKind,
        /// The kind of the block.
        found: BlockKind,
    },
    /// A stated parameter is not one of the block.
    #[error("the block \"{block}\" has no parameter \"{param}\"")]
    UnknownParam {
        /// The block.
        block: BlockId,
        /// The stated name.
        param: String,
    },
    /// A parameter without a default was not stated.
    #[error("the block \"{block}\" needs the parameter \"{param}\"")]
    MissingParam {
        /// The block.
        block: BlockId,
        /// The name of the parameter.
        param: String,
    },
    /// A parameter was stated with a value of the wrong kind.
    #[error(
        "the parameter \"{param}\" of the block \"{block}\" holds a value of the kind \"{found}\", \
         but the kind \"{expected}\" is needed"
    )]
    ParamType {
        /// The block.
        block: BlockId,
        /// The name of the parameter.
        param: String,
        /// The kind the block declares.
        expected: ParamKind,
        /// The kind that was stated: `int`, `float`, `bool` or `text`.
        found: &'static str,
    },
    /// The values are of the right kind, but the block cannot be built with them.
    #[error("the block \"{block}\" cannot be built: {source}")]
    Rejected {
        /// The block.
        block: BlockId,
        /// What the block reported.
        source: BlockError,
    },
}

impl UseError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownBlock { .. } => "EL-API-211",
            Self::WrongKind { .. } => "EL-API-212",
            Self::UnknownParam { .. } => "EL-API-213",
            Self::MissingParam { .. } => "EL-API-214",
            Self::ParamType { .. } => "EL-API-215",
            Self::Rejected { .. } => "EL-API-216",
        }
    }
}

/// The parameter values of one use of a block: every declared parameter is present, with
/// its default where the use states none, and has the declared kind.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Params {
    values: BTreeMap<String, ParamValue>,
}

impl Params {
    /// The value of a parameter, if the block declares it.
    pub fn get(&self, name: &str) -> Option<&ParamValue> {
        self.values.get(name)
    }

    /// Every parameter with its value, ordered by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ParamValue)> {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }

    /// The value of a whole-number parameter.
    pub fn int(&self, name: &str) -> Result<i64, BlockError> {
        self.typed(name, ParamKind::Int, ParamValue::as_int)
    }

    /// The value of a parameter with a fraction.
    pub fn float(&self, name: &str) -> Result<f64, BlockError> {
        self.typed(name, ParamKind::Float, ParamValue::as_float)
    }

    /// The value of a switch.
    pub fn bool(&self, name: &str) -> Result<bool, BlockError> {
        self.typed(name, ParamKind::Bool, ParamValue::as_bool)
    }

    /// The value of a text parameter.
    pub fn text(&self, name: &str) -> Result<&str, BlockError> {
        self.typed(name, ParamKind::Text, ParamValue::as_text)
    }

    /// The value of a whole-number parameter that states a size: at least 1.
    pub fn size(&self, name: &str) -> Result<usize, BlockError> {
        let value = self.int(name)?;
        match usize::try_from(value) {
            Ok(size) if size > 0 => Ok(size),
            _ => Err(BlockError::Param {
                param: name.to_owned(),
                reason: format!("is {value}, a whole number of at least 1 is needed"),
            }),
        }
    }

    fn typed<'a, T>(
        &'a self,
        name: &str,
        kind: ParamKind,
        read: impl Fn(&'a ParamValue) -> Option<T>,
    ) -> Result<T, BlockError> {
        let not_declared = || BlockError::Param {
            param: name.to_owned(),
            reason: format!("is not declared as a parameter of the kind \"{kind}\" of this block"),
        };
        self.values
            .get(name)
            .and_then(read)
            .ok_or_else(not_declared)
    }
}

impl BlockSpec {
    /// Checks the parameters a use of this block states and fills in the defaults.
    ///
    /// Refused are a name the block does not declare, a missing parameter without default
    /// and a value of the wrong kind, with [`UseError::Rejected`] also a number with a
    /// fraction that is not finite. Whether the values make sense together is known to
    /// the block and checked when it is built.
    pub fn resolve_params(&self, given: &BTreeMap<String, ParamValue>) -> Result<Params, UseError> {
        if let Some(unknown) = self.unknown_params(given).next() {
            return Err(unknown);
        }
        let mut values = BTreeMap::new();
        for param in &self.params {
            values.insert(param.name.clone(), self.resolve_param(param, given)?);
        }
        Ok(Params { values })
    }

    /// Everything [`BlockSpec::resolve_params`] refuses in `given`, in the order it looks at it;
    /// it stops at the first.
    pub fn param_faults(&self, given: &BTreeMap<String, ParamValue>) -> Vec<UseError> {
        let params = self.params.iter();
        let refused = params.filter_map(|param| self.resolve_param(param, given).err());
        self.unknown_params(given).chain(refused).collect()
    }

    /// An error for every name in `given` that the block does not declare.
    fn unknown_params<'a>(
        &'a self,
        given: &'a BTreeMap<String, ParamValue>,
    ) -> impl Iterator<Item = UseError> + 'a {
        let unknown = given.keys().filter(move |name| self.param(name).is_none());
        unknown.map(move |unknown| UseError::UnknownParam {
            block: self.id.clone(),
            param: unknown.clone(),
        })
    }

    /// The value `given` states for `param`, or its default.
    fn resolve_param(
        &self,
        param: &ParamSpec,
        given: &BTreeMap<String, ParamValue>,
    ) -> Result<ParamValue, UseError> {
        let stated = given.get(&param.name).or(param.default.as_ref());
        let Some(stated) = stated else {
            return Err(UseError::MissingParam {
                block: self.id.clone(),
                param: param.name.clone(),
            });
        };
        let Some(value) = param.kind.convert(stated) else {
            return Err(UseError::ParamType {
                block: self.id.clone(),
                param: param.name.clone(),
                expected: param.kind,
                found: stated.kind(),
            });
        };
        if let ParamValue::Float(float) = value
            && !float.is_finite()
        {
            return Err(UseError::Rejected {
                block: self.id.clone(),
                source: BlockError::Param {
                    param: param.name.clone(),
                    reason: format!("is {float}, a finite number is needed"),
                },
            });
        }
        Ok(value)
    }
}
