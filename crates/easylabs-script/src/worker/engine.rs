//! The interpreter a script runs in, with its sandbox and its limits.

use super::bindings;
use super::link::Link;
use super::{lists, numbers};
use crate::catalog;
use crate::protocol::too_many_operations;
use crate::value::ScriptTensor;
use rhai::packages::{
    ArithmeticPackage, BasicArrayPackage, BasicFnPackage, BasicIteratorPackage, BasicMapPackage,
    BasicMathPackage, BasicStringPackage, BitFieldPackage, LogicPackage, MoreStringPackage,
    Package,
};
use rhai::{Dynamic, Engine, OptimizationLevel};
use std::rc::Rc;

/// How many operations pass between two looks at the clock.
const OPERATIONS_PER_TIME_CHECK: u64 = 256;

/// An interpreter that can only compute.
///
/// It starts from Rhai's raw engine: no module resolver, so `import` finds no file, and no
/// output. Of the standard packages it takes the ones that compute; it leaves out the core
/// language package (`sleep`, `exit`, `parse_json`), the time package (the clock) and the
/// package for byte arrays. `eval`, `import` and `export` are disabled. Variables have to
/// be defined before use, and reading a field a map does not have is an error instead of
/// `()`. `log` of a number is the natural logarithm, as for a tensor; `log10` is the one to
/// base 10.
///
/// `Fn`, `curry` and functions without a name are disabled as well: they make a function
/// value that holds other values, and Rhai counts none of what it holds towards the limits
/// of lists, maps and texts. A value that holds copies of itself doubles with every step.
/// What remains is the plain name of a function (`list.map(double)`), which holds nothing.
///
/// Nothing of a script is worked out while it is compiled; see the optimization level below.
pub(crate) fn build(link: &Rc<Link>) -> Engine {
    let limits = *link.limits();
    let mut engine = Engine::new_raw();
    for package in [
        ArithmeticPackage::new().as_shared_module(),
        LogicPackage::new().as_shared_module(),
        BasicMathPackage::new().as_shared_module(),
        BitFieldPackage::new().as_shared_module(),
        BasicStringPackage::new().as_shared_module(),
        MoreStringPackage::new().as_shared_module(),
        BasicIteratorPackage::new().as_shared_module(),
        BasicFnPackage::new().as_shared_module(),
        BasicArrayPackage::new().as_shared_module(),
        BasicMapPackage::new().as_shared_module(),
    ] {
        engine.register_global_module(package);
    }
    // Exact comparisons, `log` as the natural logarithm and the rules for mixing whole
    // numbers with numbers with a point;
    // see the module. With fast operators, which Rhai turns on by default, an operator on
    // two numbers goes straight to Rhai's built-in version and never sees these.
    engine.set_fast_operators(false);
    numbers::register(&mut engine, link);
    lists::register(&mut engine);
    // By default Rhai works out constants while it compiles: it puts the value of a constant
    // wherever its name stands and evaluates what consists of constants only. None of its
    // limits holds there, neither for the size of a value nor for time and operations, so a
    // list made of the constant before it, twice over, doubles with every line of the source.
    // Without it everything is worked out while the script runs, under all limits.
    engine.set_optimization_level(OptimizationLevel::None);
    for symbol in ["eval", "import", "export"] {
        engine.disable_symbol(symbol);
    }
    for word in catalog::FUNCTION_VALUE_WORDS {
        engine.disable_symbol(*word);
    }
    engine.set_allow_anonymous_fn(false);
    engine.set_strict_variables(true);
    engine.set_fail_on_invalid_map_property(true);
    engine.set_max_operations(limits.max_operations);
    engine.set_max_call_levels(limits.max_call_depth);
    engine.set_max_expr_depths(limits.max_expression_depth, limits.max_expression_depth);
    engine.set_max_string_size(limits.max_string_bytes);
    engine.set_max_array_size(limits.max_array_length);
    engine.set_max_map_size(limits.max_map_entries);
    engine.set_max_variables(limits.max_variables);
    engine.set_max_functions(limits.max_functions);
    engine.set_max_modules(0);
    let clock = Rc::clone(link);
    // Rhai calls this once per operation. The operations of every function one call of a
    // block method runs count against the same limit. Rhai's own count, which it passes on
    // here, does not serve for that: it starts anew with every function the host calls, and
    // it forgets what ran inside a function that a function of the language called, such as
    // `double` in `list.map(double)`.
    engine.on_progress(move |_| {
        let operations = clock.count_operation();
        if operations > limits.max_operations {
            return Some(Dynamic::from(too_many_operations(limits.max_operations)));
        }
        if !operations.is_multiple_of(OPERATIONS_PER_TIME_CHECK) || !clock.time_is_up() {
            return None;
        }
        Some(Dynamic::from(clock.out_of_time()))
    });
    engine.register_type_with_name::<ScriptTensor>("Tensor");
    bindings::register(&mut engine, link);
    engine
}
