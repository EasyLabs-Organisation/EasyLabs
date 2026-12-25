//! The tensor budget of a call is checked before an operation runs: a refused operation
//! makes no tensor, and the intermediate results of a composite operation count.

mod common;

use common::*;
use easylabs_script::ScriptLimits;

/// `loss(x, x)` with this body under a budget of `limit` tensor values, and no limit on
/// the work, so that the values are what is counted.
fn under(limit: u64, body: &str) -> Outcome {
    let limits = ScriptLimits {
        max_tensor_values: limit,
        max_tensor_work: u64::MAX,
        ..limits()
    };
    loss_outcome(body, &limits)
}

/// The outcome has to be a refusal for the budget.
fn assert_over_budget(outcome: &Outcome, body: &str) {
    match &outcome.result {
        Ok(values) => panic!("{body} gave {values:?}, but is over the budget"),
        Err(error) => assert_eq!(error.code(), "EL-SCRIPT-013", "{body}: {}", error.report()),
    }
}

#[test]
fn a_tensor_beyond_the_budget_is_refused_before_it_is_made() {
    // `x` is at place 0. Before, `zeros` made the tensor at place 1 and was refused
    // afterwards, so the next tensor got place 2.
    let body = "zeros([10000])";
    let outcome = under(1, body);
    assert_over_budget(&outcome, body);
    assert_eq!(outcome.next, 1);
}

#[test]
fn the_intermediate_results_of_norm_count() {
    // The norm of 4 values scales them first, so that their squares stay inside f32: the
    // sizes (4 values) and the largest (1), ten values that make the scale, the values
    // divided by it (4), their squares (4), the sum (1), the root (1) and the root times the
    // scale (1): 26 values in 17 tensors. Before, only the root counted and a budget of 1
    // gave √30.
    let body = "norm(x)";
    let outcome = under(25, body);
    assert_over_budget(&outcome, body);
    assert_eq!(outcome.next, 1);
    let outcome = under(26, body);
    assert_eq!(outcome.result.ok(), Some(vec![30.0_f32.sqrt()]));
    assert_eq!(outcome.next, 18);
}

#[test]
fn a_broadcast_beyond_the_budget_is_refused_before_it_allocates() {
    // [4096, 1] + [1, 4096] has 4096 * 4096 = 16777216 values (64 MiB) from 8192.
    let body = "let a = zeros([4096, 1]);\n    let b = zeros([1, 4096]);\n    sum(a + b)";
    let outcome = under(10_000, body);
    assert_over_budget(&outcome, body);
    assert_eq!(outcome.next, 3);
}

#[test]
fn a_matrix_product_counts_its_result_before_it_is_computed() {
    let outer = "let a = ones([4096, 1]);\n    let b = ones([1, 4096]);\n    sum(matmul(a, b))";
    let outcome = under(10_000, outer);
    assert_over_budget(&outcome, outer);
    assert_eq!(outcome.next, 3);
    let inner = "let a = ones([1, 4096]);\n    let b = ones([4096, 1]);\n    sum(matmul(a, b))";
    assert_eq!(under(10_000, inner).result.ok(), Some(vec![4096.0]));
}

#[test]
fn layer_norm_and_rms_norm_count_their_intermediate_results() {
    // For `x` of shape [2, 2], 4 values in 2 rows, layer normalization as the tensor
    // operations compose it first takes the smallest number of each row away and divides
    // the rows by what is left, so that its squares stay inside f32. It makes eleven
    // tensors of the size of `x` (44 values), eighteen of one value per row (36), seven
    // single numbers (7) and the product with the gain (4): 91 values along the way, and
    // the result (4). Gain and bias are 2 + 2 more, so the call needs 99.
    let layer = "layer_norm(x, ones([2]), zeros([2]), 0.0)";
    let outcome = under(99, layer);
    assert_eq!(outcome.result.ok(), Some(vec![-1.0, 1.0, -1.0, 1.0]));
    let outcome = under(98, layer);
    assert_over_budget(&outcome, layer);
    assert_eq!(outcome.next, 3);
    // Root mean square normalization first scales every row, so that its squares stay inside
    // f32: the sizes (4), the largest size of each row (2), sixteen values that make the
    // scale of each row, the rows divided by it (4), epsilon as a tensor (1), and epsilon
    // divided twice by the scale (2 + 2): 31 values. Then the squares (4), their row means
    // (2), plus epsilon (2), the roots (2), 0 and 1 (2), whether a root is above 0 (2), the
    // root or 1 (2), the quotients (4), times the gain (4): 55 values, and 2 for the gain.
    let rms = "rms_norm(x, ones([2]), 0.0)";
    assert!(under(57, rms).result.is_ok());
    let outcome = under(56, rms);
    assert_over_budget(&outcome, rms);
    assert_eq!(outcome.next, 2);
}

#[test]
fn a_huge_broadcast_is_refused_without_trying_to_allocate() {
    // 65536 * 65536 = 2^32 values would take 16 GiB for the result alone.
    let body = "let a = zeros([65536, 1]);\n    let b = zeros([1, 65536]);\n    sum(a * b)";
    let outcome = under(140_000, body);
    assert_over_budget(&outcome, body);
    assert_eq!(outcome.next, 3);
}

#[test]
fn the_work_of_a_huge_broadcast_is_refused_as_well_before_it_runs() {
    // Under the usual limits the walk over 2^32 positions is refused for its work first.
    let body = "let a = zeros([65536, 1]);\n    let b = zeros([1, 65536]);\n    sum(a * b)";
    let outcome = loss_outcome(body, &limits());
    match &outcome.result {
        Ok(values) => panic!("{body} gave {values:?}, but is over the work limit"),
        Err(error) => assert_eq!(error.code(), "EL-SCRIPT-024", "{}", error.report()),
    }
    assert_eq!(outcome.next, 3);
}
