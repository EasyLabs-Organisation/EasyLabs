//! The functions a script can call, as data: for the help of an editor and for messages
//! that name the right way to call a function.

/// One function a script can call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionDoc {
    /// The name the script calls.
    pub name: &'static str,
    /// How to call it, with the kind of every input.
    pub signature: &'static str,
    /// What it does, in one sentence.
    pub summary: &'static str,
}

impl FunctionDoc {
    /// How many values the function takes, if every way to call it takes as many. A name that
    /// the script language gives to a function of its own as well has more ways than are listed
    /// here.
    pub(crate) fn inputs(&self) -> Option<usize> {
        if LANGUAGE_FUNCTIONS.contains(&self.name) {
            return None;
        }
        let mut ways = self.signature.split(self.name).filter_map(|way| {
            let (values, _) = way.strip_prefix('(')?.split_once(')')?;
            Some(match values {
                "" => 0,
                values => values.split(',').count(),
            })
        });
        let inputs = ways.next()?;
        ways.all(|other| other == inputs).then_some(inputs)
    }
}

const fn doc(name: &'static str, signature: &'static str, summary: &'static str) -> FunctionDoc {
    FunctionDoc {
        name,
        signature,
        summary,
    }
}

/// Every function this crate gives scripts, in the order of the documentation. Where a
/// value may be "tensor or number", a number becomes a tensor without axes.
pub const SCRIPT_FUNCTIONS: &[FunctionDoc] = &[
    doc(
        "tensor",
        "tensor(values) or tensor(shape, values)",
        "a tensor of numbers from a list",
    ),
    doc(
        "tensor_int",
        "tensor_int(values) or tensor_int(shape, values)",
        "a tensor of whole numbers, such as token ids",
    ),
    doc(
        "scalar",
        "scalar(number)",
        "a tensor without axes that holds one number",
    ),
    doc(
        "full",
        "full(shape, number)",
        "a tensor in which every value is the number",
    ),
    doc("zeros", "zeros(shape)", "a tensor of zeros"),
    doc("ones", "ones(shape)", "a tensor of ones"),
    doc(
        "zeros_like",
        "zeros_like(tensor)",
        "zeros in the shape of the tensor",
    ),
    doc(
        "ones_like",
        "ones_like(tensor)",
        "ones in the shape of the tensor",
    ),
    doc(
        "random_uniform",
        "random_uniform(shape, low, high)",
        "random numbers between low and high from the seeded generator of the block",
    ),
    doc(
        "random_normal",
        "random_normal(shape, mean, deviation)",
        "normally distributed random numbers from the seeded generator of the block",
    ),
    doc(
        "shape",
        "shape(tensor)",
        "the length of every axis, as a list",
    ),
    doc("rank", "rank(tensor)", "the number of axes"),
    doc(
        "dtype",
        "dtype(tensor)",
        "the element type: \"f32\", \"i64\" or \"bool\"",
    ),
    doc(
        "item",
        "item(tensor)",
        "the single number of a tensor with one value",
    ),
    doc(
        "add",
        "add(tensor or number, tensor or number)",
        "the sum, also written `a + b`",
    ),
    doc(
        "sub",
        "sub(tensor or number, tensor or number)",
        "the difference, also written `a - b`",
    ),
    doc(
        "mul",
        "mul(tensor or number, tensor or number)",
        "the product of matching values, also written `a * b`",
    ),
    doc(
        "div",
        "div(tensor or number, tensor or number)",
        "the quotient of matching values, also written `a / b`",
    ),
    doc(
        "scale",
        "scale(tensor, number)",
        "every value times the number",
    ),
    doc(
        "minimum",
        "minimum(tensor or number, tensor or number)",
        "the smaller of matching values",
    ),
    doc(
        "maximum",
        "maximum(tensor or number, tensor or number)",
        "the larger of matching values",
    ),
    doc(
        "neg",
        "neg(tensor)",
        "every value with the opposite sign, also written `-x`",
    ),
    doc(
        "abs",
        "abs(tensor) or abs(number)",
        "the distance of every value from zero",
    ),
    doc(
        "exp",
        "exp(tensor) or exp(number)",
        "e to the power of every value",
    ),
    doc(
        "log",
        "log(tensor) or log(number)",
        "the natural logarithm of every value; `log10(number)` is the one to base 10",
    ),
    doc(
        "sqrt",
        "sqrt(tensor) or sqrt(number)",
        "the square root of every value",
    ),
    doc("square", "square(tensor)", "every value times itself"),
    doc(
        "tanh",
        "tanh(tensor) or tanh(number)",
        "the hyperbolic tangent of every value",
    ),
    doc(
        "sigmoid",
        "sigmoid(tensor)",
        "1 / (1 + exp(-x)) for every value; below -80, where exp(-x) nears the end of f32, \
         exp(x), which equals exp(x) / (1 + exp(x)) there",
    ),
    doc(
        "relu",
        "relu(tensor)",
        "the larger of x and 0 for every value",
    ),
    doc(
        "gelu",
        "gelu(tensor)",
        "the Gaussian error linear unit of every value",
    ),
    doc(
        "greater",
        "greater(tensor or number, tensor or number)",
        "true where the first value is larger; two numbers are compared exactly",
    ),
    doc(
        "equal",
        "equal(tensor or number, tensor or number)",
        "true where the values are equal; two numbers are compared exactly",
    ),
    doc(
        "choose",
        "choose(condition, when_true, when_false)",
        "the value of when_true where the condition holds, else of when_false",
    ),
    doc(
        "cast",
        "cast(tensor, \"f32\" or \"i64\" or \"bool\")",
        "the values as another element type",
    ),
    doc(
        "matmul",
        "matmul(tensor, tensor)",
        "the matrix product over the last two axes",
    ),
    doc(
        "transpose",
        "transpose(tensor, axis, axis)",
        "the tensor with two axes swapped",
    ),
    doc(
        "reshape",
        "reshape(tensor, shape)",
        "the same values under another shape",
    ),
    doc(
        "slice",
        "slice(tensor, axis, start, length)",
        "a part of the tensor along one axis",
    ),
    doc(
        "select",
        "select(tensor, axis, indices)",
        "whole positions along an axis, as an embedding looks up rows",
    ),
    doc(
        "gather",
        "gather(tensor, axis, indices)",
        "single values along an axis, one per index",
    ),
    doc(
        "sum",
        "sum(tensor) or sum(tensor, axis)",
        "the sum of all values, or along one axis",
    ),
    doc(
        "mean",
        "mean(tensor) or mean(tensor, axis)",
        "the mean of all values, or along one axis",
    ),
    doc(
        "max",
        "max(tensor)",
        "the largest value; `max(a, b)` of two numbers is the larger one",
    ),
    doc(
        "max_axis",
        "max_axis(tensor, axis)",
        "the largest value along one axis, which is kept with length 1",
    ),
    doc(
        "argmax",
        "argmax(tensor, axis)",
        "the position of the largest value along an axis",
    ),
    doc(
        "softmax",
        "softmax(tensor, axis)",
        "scores turned into shares that sum to 1",
    ),
    doc(
        "log_softmax",
        "log_softmax(tensor, axis)",
        "the logarithm of softmax, computed safely",
    ),
    doc(
        "norm",
        "norm(tensor)",
        "the square root of the sum of all squares",
    ),
    doc(
        "layer_norm",
        "layer_norm(tensor, gain, bias, epsilon)",
        "layer normalization over the last axis",
    ),
    doc(
        "rms_norm",
        "rms_norm(tensor, gain, epsilon)",
        "root mean square normalization over the last axis",
    ),
    doc(
        "detach",
        "detach(tensor)",
        "the same values without a gradient flowing back",
    ),
    doc(
        "state",
        "state(key) or state(name, key)",
        "the tensor kept under the key by an earlier step, or () if there is none",
    ),
    doc(
        "set_state",
        "set_state(key, tensor) or set_state(name, key, tensor)",
        "keeps the tensor under the key for later steps",
    ),
    doc(
        "setting",
        "setting(name)",
        "the value of a setting (parameter) of the block",
    ),
    doc(
        "step_number",
        "step_number()",
        "the number of the training step, counted from 0",
    ),
    doc(
        "param_name",
        "param_name()",
        "the name of the trainable tensor `step` changes",
    ),
    doc(
        "param_group",
        "param_group()",
        "what that tensor is used for: \"weight\", \"bias\", \"gain\" or \"embedding\"",
    ),
    doc(
        "training",
        "training()",
        "whether a layer runs as part of a training step",
    ),
    doc(
        "reevaluate",
        "reevaluate(values)",
        "the loss and its gradients at other values of all trainable tensors, inside `step_all`",
    ),
];

/// Names a script may not call, with the reason a message gives. The functions behind them
/// are not part of the script language of EasyLabs.
pub(crate) const FORBIDDEN: &[(&str, &str)] = &[
    ("timestamp", "the clock"),
    ("elapsed", "the clock"),
    ("sleep", "waiting"),
    ("exit", "ending the program"),
    ("eval", "running text as code"),
    ("import", "loading other files"),
    ("export", "loading other files"),
    ("open", "files"),
    ("read_file", "files"),
    ("write_file", "files"),
    ("load", "files"),
    ("save", "files"),
    ("system", "starting programs"),
    ("exec", "starting programs"),
    ("command", "starting programs"),
    ("spawn", "starting programs"),
    ("http", "the network"),
    ("fetch", "the network"),
    ("rand", "random numbers outside the seeded generator"),
    ("random", "random numbers outside the seeded generator"),
];

/// The hint for a forbidden name.
pub(crate) const FORBIDDEN_HINT: &str = "scripts in EasyLabs can only compute: they cannot use \
     files, the network, the clock or other programs; random numbers come from \
     `random_uniform` and `random_normal`, which repeat with the seed of the run";

/// Words that turn a function into a value which can hold other values. The memory such a
/// value holds is not counted by any limit of the script language.
pub(crate) const FUNCTION_VALUE_WORDS: &[&str] = &["Fn", "curry"];

/// The hint for a function that is used as a value which holds other values.
pub(crate) const FUNCTION_VALUE_HINT: &str = "define a function with a name, as in \
     `fn double(x) { x * 2 }`, and call it by that name; `map`, `filter` and `reduce` of a \
     list take the name of a function defined further up, as in `list.map(double)`";

/// Common functions of the script language itself, offered as suggestions for misspelled
/// names.
pub(crate) const LANGUAGE_FUNCTIONS: &[&str] = &[
    "len",
    "push",
    "pop",
    "shift",
    "insert",
    "remove",
    "clear",
    "contains",
    "is_empty",
    "keys",
    "values",
    "to_float",
    "to_int",
    "to_string",
    "floor",
    "ceiling",
    "round",
    "min",
    "max",
    "sin",
    "cos",
    "tan",
    "ln",
    "log10",
    "PI",
    "E",
    "type_of",
    "is_nan",
    "is_finite",
    "reverse",
    "sort",
];

/// The keywords of the script language, offered as suggestions for a misspelled keyword.
pub(crate) const KEYWORDS: &[&str] = &[
    "fn", "let", "const", "if", "else", "while", "loop", "for", "in", "return", "break",
    "continue", "switch", "do", "until", "throw", "try", "catch", "true", "false",
];

/// The documentation of the function called `name`, if this crate gives scripts one.
pub(crate) fn lookup(name: &str) -> Option<&'static FunctionDoc> {
    SCRIPT_FUNCTIONS.iter().find(|entry| entry.name == name)
}

/// The reason `name` is forbidden, if it is.
pub(crate) fn forbidden(name: &str) -> Option<&'static str> {
    FORBIDDEN
        .iter()
        .find(|(forbidden, _)| *forbidden == name)
        .map(|(_, reason)| *reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn names_are_unique_and_none_is_forbidden() {
        let mut seen = BTreeSet::new();
        for entry in SCRIPT_FUNCTIONS {
            assert!(seen.insert(entry.name), "{} is listed twice", entry.name);
            assert!(
                forbidden(entry.name).is_none(),
                "{} is also forbidden",
                entry.name
            );
            assert!(entry.signature.starts_with(entry.name));
        }
        assert_eq!(
            lookup("scale").map(|entry| entry.signature),
            Some("scale(tensor, number)")
        );
        assert_eq!(forbidden("timestamp"), Some("the clock"));
    }

    #[test]
    fn the_number_of_values_is_known_where_every_way_to_call_takes_as_many() {
        for (name, inputs) in [
            ("training", Some(0)),
            ("abs", Some(1)),
            ("add", Some(2)),
            ("cast", Some(2)),
            ("layer_norm", Some(4)),
            ("mean", None),
            ("set_state", None),
            // `max(2, 1)` is a function of the script language.
            ("max", None),
        ] {
            let entry = lookup(name).expect(name);
            assert_eq!(entry.inputs(), inputs, "{}", entry.signature);
        }
    }
}
