//! Cases in which the converter once went wrong, each as it was found: the formula and
//! the script made from it give the same numbers and refuse at the same place. What
//! "the same" means is written in `equivalence/mod.rs`.

mod common;
mod equivalence;

use common::*;
use easylabs_api::BlockKind;
use easylabs_blocks::formula_to_script;
use equivalence::*;

// ---- Cases in which the converter once went wrong. ----

/// `let` became `p_let`, which another parameter may be called.
#[test]
fn two_parameters_never_become_one_variable() {
    compare_schedule("param let = 2\nparam p_let = 3\nlet + p_let");
    compare_schedule("param _x = 2\nparam p__x = 3\n_x + p__x");
    compare_schedule("param p_let = 3\nparam let = 2\nlet - p_let");
    compare_schedule("param p__x = 3\nparam _x = 2\n_x - p__x");
}

/// A part that is not finite, or a divisor too close to zero, in the middle of the
/// formula.
#[test]
fn a_fault_in_a_part_is_refused_at_the_same_place() {
    compare_schedule("min(exp(step), 1)");
    compare_schedule("max(sqrt(step - 1), 2)");
    compare_schedule("min(1 / step, 2)");
    compare_schedule("max(1 / step, 2)");
    compare_schedule("lr / (8 - step)");
}

/// The script host once held step counts above `i64::MAX` to `i64::MAX`. Now formula and
/// script compute with every count up to `SchedulePoint::MAX_COUNT` (`i64::MAX`) that the
/// formula does not read beyond 2^53, refuse alike one it reads beyond 2^53, and
/// both refuse the counts above it.
#[test]
fn a_step_count_the_script_cannot_receive_is_refused_not_misread() {
    compare_schedule("step / total_steps");
    compare_schedule("step");
    compare_schedule("total_steps");
}

/// At the largest step count both give the same rate, or both refuse a count the formula
/// reads beyond 2^53; one more, and both refuse.
#[test]
fn the_largest_step_count_is_the_same_for_formula_and_script() {
    use easylabs_api::{RefOps, Schedule, SchedulePoint};
    let largest = SchedulePoint::MAX_COUNT;
    assert_eq!(largest, i64::MAX as u64);
    for source in ["step / total_steps", "lr", "total_steps - step"] {
        let formula = easylabs_formula::compile(source, BlockKind::Schedule, &limits().formula)
            .unwrap_or_else(|error| panic!("{source}: {error}"));
        let values: Vec<(String, f64)> = formula
            .params()
            .into_iter()
            .map(|param| (param.name, 0.5))
            .collect();
        let params = params_of(&values);
        let mut formula = formula.with_params(&params).unwrap();
        let text = formula_to_script(source, BlockKind::Schedule, &limits()).unwrap();
        let mut script = easylabs_script::compile(&text, BlockKind::Schedule, &script_limits())
            .unwrap_or_else(|error| panic!("{text}\n{}", error.report()))
            .instance(&params)
            .unwrap();
        let mut ops = RefOps::new(7);
        // Up to 2^53, which f64 holds exactly, both compute with every count.
        let exact = SchedulePoint {
            step: 1 << 53,
            total_steps: 1 << 53,
        };
        let by_formula = formula.learning_rate(&mut ops, &exact).unwrap();
        let by_script = script.learning_rate(&mut ops, &exact).unwrap();
        assert_eq!(by_formula.to_bits(), by_script.to_bits(), "{source}");
        // At the largest count both give the same rate if the formula does not read the
        // counts; if it reads them, both refuse a count that f64 does not hold exactly.
        let at = SchedulePoint {
            step: largest,
            total_steps: largest,
        };
        if source == "lr" {
            let by_formula = formula.learning_rate(&mut ops, &at).unwrap();
            let by_script = script.learning_rate(&mut ops, &at).unwrap();
            assert_eq!(by_formula.to_bits(), by_script.to_bits(), "{source}");
        } else {
            let by_formula = formula.learning_rate(&mut ops, &at).unwrap_err();
            assert_eq!(by_formula.code(), "EL-API-104", "{source}: {by_formula}");
            let by_script = script.learning_rate(&mut ops, &at).unwrap_err();
            for message in [by_formula.to_string(), by_script.to_string()] {
                assert!(
                    message.contains("is 9223372036854775807, more than 9007199254740992 (2^53)")
                        && message.contains("the largest step count a formula holds exactly"),
                    "{source}: {message}"
                );
            }
        }
        for at in [
            SchedulePoint {
                step: largest + 1,
                total_steps: largest,
            },
            SchedulePoint {
                step: 0,
                total_steps: largest + 1,
            },
        ] {
            let by_formula = formula.learning_rate(&mut ops, &at).unwrap_err();
            assert_eq!(by_formula.code(), "EL-API-104", "{source}: {by_formula}");
            let message = by_formula.to_string();
            assert!(message.contains(&format!("{}", largest + 1)), "{message}");
            let by_script = script.learning_rate(&mut ops, &at).unwrap_err();
            assert!(
                by_script.to_string().contains("EL-SCRIPT-022"),
                "{source}: {by_script}"
            );
        }
    }
}

/// Rhai compares floating point numbers with a relative tolerance, so a choice by `<`
/// picks the wrong one of two numbers that differ in their last bits.
#[test]
fn min_and_max_choose_exactly() {
    compare_schedule("(max(1.0000000000000002, 1) - 1) * 1000000000 * 1000000000");
    compare_schedule("(min(1, 1.0000000000000002) - 1) * 1000000000 * 1000000000");
    compare_schedule("(relu(0.0000000000000001) - 0) * 1000000000 * 1000000000");
}

/// A `\r` ends a comment of Rhai, so a formula comment must not reach the script with one.
#[test]
fn a_comment_of_the_formula_cannot_become_code_of_the_script() {
    let source = "relu(x) # a note\rthrow \"injected\";\n";
    let text = formula_to_script(source, BlockKind::Layer, &limits())
        .unwrap_or_else(|error| panic!("{} {error}", error.code()));
    assert!(
        !text.chars().any(|c| c.is_control() && c != '\n'),
        "{text:?}"
    );
    compare_tensors(source, BlockKind::Layer);
}
