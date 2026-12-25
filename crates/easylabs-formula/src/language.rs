//! The vocabulary of the formula language: the kinds of block a formula can be, its
//! inputs, its functions and its words.

use easylabs_api::{Binary, BlockKind, Reduction};

/// The word that starts the declaration of a parameter.
pub(crate) const PARAM_KEYWORD: &str = "param";

/// The name of the base learning rate in a schedule. It is not computed by anything: the
/// recipe states it as a parameter of the block.
pub(crate) const LEARNING_RATE: &str = "lr";

/// The names of the functions of every kind of formula, in the order of the documentation.
pub(crate) const FUNCTION_NAMES: &str =
    "relu, tanh, sigmoid, abs, square, exp, log, sqrt, min, max, mean, sum";

/// The names of all functions of a loss or metric: those of [`FUNCTION_NAMES`] and the ones
/// only a loss or metric has.
const COMPARISON_NAMES: &str =
    "relu, tanh, sigmoid, abs, square, exp, log, sqrt, min, max, mean, sum, log_softmax, pick";

/// The kinds of block a formula can describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormulaKind {
    /// An activation: one tensor in, one tensor of the same shape out.
    Layer,
    /// One number that training makes small.
    Loss,
    /// One number that describes a model.
    Metric,
    /// The learning rate of a step.
    Schedule,
}

impl FormulaKind {
    /// The kind of formula for a kind of block, if formulas can describe it.
    pub fn of(kind: BlockKind) -> Option<Self> {
        match kind {
            BlockKind::Layer => Some(Self::Layer),
            BlockKind::Loss => Some(Self::Loss),
            BlockKind::Metric => Some(Self::Metric),
            BlockKind::Schedule => Some(Self::Schedule),
            BlockKind::Optimizer | BlockKind::Sampler | BlockKind::DataStep => None,
        }
    }

    /// The kind of block.
    pub fn block_kind(self) -> BlockKind {
        match self {
            Self::Layer => BlockKind::Layer,
            Self::Loss => BlockKind::Loss,
            Self::Metric => BlockKind::Metric,
            Self::Schedule => BlockKind::Schedule,
        }
    }

    /// The inputs a formula of this kind can name.
    pub fn inputs(self) -> &'static [Input] {
        match self {
            Self::Layer => &[Input::X],
            Self::Loss | Self::Metric => &[Input::Prediction, Input::Target],
            Self::Schedule => &[Input::Step, Input::TotalSteps],
        }
    }

    /// The input every formula of this kind has to use, because the block would not
    /// depend on what it is given otherwise.
    pub fn required_input(self) -> Option<Input> {
        match self {
            Self::Layer => Some(Input::X),
            Self::Loss | Self::Metric => Some(Input::Prediction),
            Self::Schedule => None,
        }
    }

    /// Whether the result has to be a single number.
    pub fn gives_one_number(self) -> bool {
        !matches!(self, Self::Layer)
    }

    /// Whether a formula of this kind compares a prediction with a target. Only such a
    /// formula has the functions of [`Function::of_comparison`].
    pub fn compares(self) -> bool {
        matches!(self, Self::Loss | Self::Metric)
    }

    /// The names of the functions a formula of this kind can call, separated by commas.
    pub fn functions(self) -> &'static str {
        if self.compares() {
            COMPARISON_NAMES
        } else {
            FUNCTION_NAMES
        }
    }
}

/// A value a formula is given by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    /// The input tensor of a layer.
    X,
    /// What the model produced, in a loss or metric.
    Prediction,
    /// What the model should have produced, in a loss or metric.
    Target,
    /// The number of the step, counted from 0, in a schedule.
    Step,
    /// The number of steps of the whole run, in a schedule.
    TotalSteps,
}

impl Input {
    const ALL: [Self; 5] = [
        Self::X,
        Self::Prediction,
        Self::Target,
        Self::Step,
        Self::TotalSteps,
    ];

    /// The name of the input in a formula.
    pub fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Prediction => "pred",
            Self::Target => "target",
            Self::Step => "step",
            Self::TotalSteps => "total_steps",
        }
    }

    /// The input with this name, in whatever kind of formula it belongs to.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|input| input.name() == name)
    }

    /// Whether the input is a tensor; the others are plain numbers.
    pub fn is_tensor(self) -> bool {
        matches!(self, Self::X | Self::Prediction | Self::Target)
    }
}

/// A function applied to every element of its argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Elementwise {
    /// `-x`, written as a sign.
    Negate,
    /// `max(x, 0)`
    Relu,
    /// The hyperbolic tangent.
    Tanh,
    /// `1 / (1 + exp(-x))`
    Sigmoid,
    /// The distance from zero.
    Abs,
    /// `x * x`
    Square,
    /// `e` to the power of `x`.
    Exp,
    /// The natural logarithm.
    Log,
    /// The square root.
    Sqrt,
}

/// A function of the language, by the shape of its call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Function {
    /// One argument, applied element by element.
    Elementwise(Elementwise),
    /// Two arguments, applied to matching elements: `min` and `max`.
    Pair(Binary),
    /// One argument, folded into a single number: `mean` and `sum`.
    Fold(Reduction),
    /// One argument: at every position the logarithm of the share each score has among the
    /// scores of that position.
    LogSoftmax,
    /// Two arguments, values and `target`: at every position the one value the target names.
    Pick,
}

/// Every function with its name, in the order of [`FUNCTION_NAMES`].
const FUNCTIONS: [(&str, Function); 12] = [
    ("relu", Function::Elementwise(Elementwise::Relu)),
    ("tanh", Function::Elementwise(Elementwise::Tanh)),
    ("sigmoid", Function::Elementwise(Elementwise::Sigmoid)),
    ("abs", Function::Elementwise(Elementwise::Abs)),
    ("square", Function::Elementwise(Elementwise::Square)),
    ("exp", Function::Elementwise(Elementwise::Exp)),
    ("log", Function::Elementwise(Elementwise::Log)),
    ("sqrt", Function::Elementwise(Elementwise::Sqrt)),
    ("min", Function::Pair(Binary::Minimum)),
    ("max", Function::Pair(Binary::Maximum)),
    ("mean", Function::Fold(Reduction::Mean)),
    ("sum", Function::Fold(Reduction::Sum)),
];

/// The functions only a loss or metric has, in the order of [`COMPARISON_NAMES`].
const COMPARISON_FUNCTIONS: [(&str, Function); 2] = [
    ("log_softmax", Function::LogSoftmax),
    ("pick", Function::Pick),
];

impl Function {
    /// The function of every kind of formula called `name`, with its name as a constant.
    pub fn from_name(name: &str) -> Option<(&'static str, Self)> {
        FUNCTIONS.into_iter().find(|(known, _)| *known == name)
    }

    /// The function called `name` that only a loss or metric has, with its name as a
    /// constant.
    pub fn of_comparison(name: &str) -> Option<(&'static str, Self)> {
        COMPARISON_FUNCTIONS
            .into_iter()
            .find(|(known, _)| *known == name)
    }

    /// The number of arguments a call has to give.
    pub fn arity(self) -> usize {
        match self {
            Self::Elementwise(_) | Self::Fold(_) | Self::LogSoftmax => 1,
            Self::Pair(_) | Self::Pick => 2,
        }
    }
}

/// Whether a parameter cannot have this name because the language uses it.
///
/// The functions of [`Function::of_comparison`] are not among these names: they came later,
/// and a formula that called a number `pick` before them keeps its meaning.
pub(crate) fn is_reserved(name: &str) -> bool {
    name == PARAM_KEYWORD
        || name == LEARNING_RATE
        || Input::from_name(name).is_some()
        || Function::from_name(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_documented_function_is_known_and_reserved() {
        for name in FUNCTION_NAMES.split(", ") {
            assert_eq!(
                Function::from_name(name).map(|(known, _)| known),
                Some(name)
            );
            assert!(is_reserved(name), "{name}");
        }
        assert_eq!(Function::from_name("gelu"), None);
        let listed: Vec<&str> = FUNCTIONS.iter().map(|(name, _)| *name).collect();
        assert_eq!(listed.join(", "), FUNCTION_NAMES);
        let arity = |name| Function::from_name(name).map(|(_, function)| function.arity());
        assert_eq!(arity("min"), Some(2));
        assert_eq!(arity("mean"), Some(1));
    }

    #[test]
    fn a_loss_has_every_function_and_two_of_its_own() {
        let own: Vec<&str> = COMPARISON_FUNCTIONS.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            format!("{FUNCTION_NAMES}, {}", own.join(", ")),
            COMPARISON_NAMES
        );
        for name in own {
            assert_eq!(Function::from_name(name), None);
            assert_eq!(
                Function::of_comparison(name).map(|(known, _)| known),
                Some(name)
            );
            // The name of a parameter in a formula written before the function came.
            assert!(!is_reserved(name), "{name}");
        }
        assert_eq!(FormulaKind::Loss.functions(), COMPARISON_NAMES);
        assert_eq!(FormulaKind::Metric.functions(), COMPARISON_NAMES);
        assert_eq!(FormulaKind::Layer.functions(), FUNCTION_NAMES);
        assert_eq!(FormulaKind::Schedule.functions(), FUNCTION_NAMES);
        let arity = |name| Function::of_comparison(name).map(|(_, function)| function.arity());
        assert_eq!(arity("log_softmax"), Some(1));
        assert_eq!(arity("pick"), Some(2));
    }

    #[test]
    fn every_input_belongs_to_exactly_one_group_of_kinds() {
        let kinds = [FormulaKind::Layer, FormulaKind::Loss, FormulaKind::Schedule];
        for input in Input::ALL {
            let users = kinds
                .iter()
                .filter(|kind| kind.inputs().contains(&input))
                .count();
            assert_eq!(users, 1, "{}", input.name());
            assert_eq!(Input::from_name(input.name()), Some(input));
            assert!(is_reserved(input.name()));
        }
        assert_eq!(FormulaKind::Metric.inputs(), FormulaKind::Loss.inputs());
        assert!(!is_reserved("slope"));
    }
}
