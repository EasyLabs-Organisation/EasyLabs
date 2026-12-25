//! A tensor holds many values, so it has no single truth value: comparing it by an
//! operator is refused, not answered with something that looks like a decision. A number
//! on its way into a tensor becomes an `f32`; where that would change it by more than
//! rounding, it is refused.

mod common;

use common::*;

#[test]
fn a_tensor_compared_by_an_operator_is_refused() {
    // Before, the first two gave 0, a valid looking answer, and `x == x` named no way out.
    for body in [
        "if scalar(1) > 0 { scalar(1) } else { scalar(0) }",
        "if scalar(1) == 1 { scalar(1) } else { scalar(0) }",
        "if 0 < scalar(1) { scalar(1) } else { scalar(0) }",
        "if x == x { scalar(1) } else { scalar(0) }",
        "if x != 1.5 { scalar(1) } else { scalar(0) }",
        "if x >= x { scalar(1) } else { scalar(0) }",
        "if 2 <= x { scalar(1) } else { scalar(0) }",
        "if [x].contains(1) { scalar(1) } else { scalar(0) }",
    ] {
        let error = loss_failure(body);
        assert_eq!(error.code(), "EL-SCRIPT-023", "{body}: {}", error.report());
        let hint = &error.report().hint;
        for way in ["item(", "greater(", "equal(", "choose("] {
            assert!(hint.contains(way), "{body}: the hint names {way}: {hint}");
        }
        assert_eq!(error.report().line, Some(2), "{body}: {}", error.report());
    }
}

#[test]
fn a_tensor_can_still_be_checked_for_nothing() {
    let missing =
        "let kept = state(\"velocity\");\n    if kept == () { scalar(1) } else { scalar(0) }";
    assert_eq!(loss_values(missing), [1.0]);
    assert_eq!(
        loss_values("if x == () { scalar(1) } else { scalar(0) }"),
        [0.0]
    );
    assert_eq!(
        loss_values("if () == x { scalar(1) } else { scalar(0) }"),
        [0.0]
    );
    assert_eq!(
        loss_values("if x != () { scalar(1) } else { scalar(0) }"),
        [1.0]
    );
    assert_eq!(
        loss_values("if () != x { scalar(1) } else { scalar(0) }"),
        [1.0]
    );
    assert_eq!(
        loss_failure("if x < () { x } else { x }").code(),
        "EL-SCRIPT-023"
    );
}

#[test]
fn a_single_value_is_compared_through_item_and_a_mask_through_greater() {
    assert_eq!(
        loss_values("if item(scalar(1)) > 0.0 { scalar(1) } else { scalar(0) }"),
        [1.0]
    );
    assert_eq!(
        loss_values("choose(greater(x, 2), x, 0)"),
        [0.0, 0.0, 3.0, 4.0]
    );
}

#[test]
fn numbers_an_f32_cannot_hold_are_refused_on_the_way_into_a_tensor() {
    // f32 has 24 significant bits (IEEE 754 binary32): 16777217 = 2^24 + 1 is the first
    // whole number it cannot hold and would become 16777216, so `equal` said true. Its
    // largest value is about 3.4028235e38, so 1e40 would become infinite; its smallest is
    // 2^-149, about 1.4e-45, so 1e-50 would become 0, and 1e-40 lies where it keeps fewer
    // than 24 bits and would change in the fifth digit.
    for body in [
        "equal(16777216, 16777217)",
        "minimum(scalar(1e40), 2)",
        "scalar(1e-50)",
        "scalar(1e-40)",
        "tensor([1.0, 9007199254740993])",
        "x * 1e39",
        "full([2], 16777217)",
        "layer_norm(x, ones([2]), zeros([2]), 1e-50)",
    ] {
        let error = loss_failure(body);
        assert_eq!(error.code(), "EL-SCRIPT-022", "{body}: {}", error.report());
        assert!(
            error.report().hint.contains("tensor_int"),
            "{body}: {}",
            error.report()
        );
    }
}

#[test]
fn numbers_an_f32_holds_or_rounds_pass_unchanged_in_meaning() {
    assert_eq!(loss_values("equal(16777216, 16777216.0)"), [1.0]);
    assert_eq!(loss_values("equal(16777216, 16777215)"), [0.0]);
    // 0.1 has no exact binary form; the nearest f32 is the usual rounding.
    assert_eq!(loss_values("tensor([0.1, -2.5])"), [0.1_f32, -2.5]);
    // An infinity stays an infinity; it is not a number that changed.
    assert_eq!(loss_values("scalar(-1.0 / 0.0)"), [f32::NEG_INFINITY]);
    // 2^-140 lies below the normal range but is held exactly.
    assert_eq!(
        loss_values("scalar(7.174648137343064e-43)"),
        [2.0_f32.powi(-140)]
    );
    assert_eq!(loss_values("scalar(1073741824)"), [1_073_741_824.0]);
}
