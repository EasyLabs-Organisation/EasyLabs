//! The families of tensor operations that differ only in the function they apply.

use std::ops::Not;

/// A function applied to every element of one tensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unary {
    /// `-x`
    Neg,
    /// The distance from zero.
    Abs,
    /// `e` to the power of `x`.
    Exp,
    /// The natural logarithm. Not finite for `x <= 0`.
    Log,
    /// The square root. Not finite for `x < 0`.
    Sqrt,
    /// The hyperbolic tangent.
    Tanh,
    /// `1 / (1 + exp(-x))`
    Sigmoid,
    /// `max(x, 0)`
    Relu,
    /// `x * P(X <= x)` for a standard normal `X`, the exact form with the error function.
    Gelu,
}

impl Unary {
    /// The name of the function, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Neg => "neg",
            Self::Abs => "abs",
            Self::Exp => "exp",
            Self::Log => "log",
            Self::Sqrt => "sqrt",
            Self::Tanh => "tanh",
            Self::Sigmoid => "sigmoid",
            Self::Relu => "relu",
            Self::Gelu => "gelu",
        }
    }
}

/// A function applied to matching elements of two tensors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Binary {
    /// `left + right`
    Add,
    /// `left - right`
    Subtract,
    /// `left * right`
    Multiply,
    /// `left / right`
    Divide,
    /// The smaller of the two.
    Minimum,
    /// The larger of the two.
    Maximum,
}

impl Binary {
    /// The name of the function, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Subtract => "sub",
            Self::Multiply => "mul",
            Self::Divide => "div",
            Self::Minimum => "minimum",
            Self::Maximum => "maximum",
        }
    }
}

/// A test applied to matching elements of two tensors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Comparison {
    /// `left > right`
    Greater,
    /// `left == right`
    Equal,
}

impl Comparison {
    /// The name of the test, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Greater => "greater",
            Self::Equal => "equal",
        }
    }
}

/// A way to fold many elements into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reduction {
    /// The sum of the elements.
    Sum,
    /// The sum divided by the number of elements.
    Mean,
    /// The largest element.
    Max,
}

impl Reduction {
    /// The name of the reduction, for messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sum => "sum",
            Self::Mean => "mean",
            Self::Max => "max",
        }
    }
}

/// The distribution random numbers are drawn from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Distribution {
    /// Every number in `[low, high)` is equally likely.
    Uniform {
        /// The smallest number that can be drawn.
        low: f32,
        /// The bound above every number that can be drawn.
        high: f32,
    },
    /// The normal distribution.
    Normal {
        /// The mean.
        mean: f32,
        /// The standard deviation, not negative.
        deviation: f32,
    },
}

impl Distribution {
    /// Why no number can be drawn from the distribution, or `None` if one can: a uniform
    /// range needs finite bounds with `low < high`, a normal distribution a finite mean and
    /// a finite deviation that is not negative.
    pub(crate) fn fault(self) -> Option<String> {
        match self {
            Self::Uniform { low, high } => (low.is_finite() && high.is_finite() && low < high)
                .not()
                .then(|| format!("the range from {low} to {high} holds no number")),
            Self::Normal { mean, deviation } => {
                (mean.is_finite() && deviation.is_finite() && deviation >= 0.0)
                    .not()
                    .then(|| {
                        format!(
                            "a mean of {mean} with a deviation of {deviation} is no normal \
                             distribution"
                        )
                    })
            }
        }
    }
}
