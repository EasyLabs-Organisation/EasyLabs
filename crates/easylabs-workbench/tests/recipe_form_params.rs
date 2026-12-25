//! Every setting of a block that breaks a rule is reported, not only the first one.

mod forms_support;

use easylabs_ir::{Hardware, Limits, ParamValue, SafetyProfile};
use easylabs_workbench::{BlockSlot, RecipeForm};
use forms_support::{params, recipe, use_of};

fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

#[test]
fn two_bad_settings_of_one_block_are_both_reported() {
    let mut form = RecipeForm::from(&recipe());
    let mut optimizer = use_of("std.sgd");
    optimizer.params = params(&[
        ("bad_a", ParamValue::Float(f64::NAN)),
        ("bad_b", ParamValue::Float(f64::INFINITY)),
        ("good", ParamValue::Float(0.5)),
    ]);
    form.set_block(BlockSlot::Optimizer, optimizer);
    let problems = form.check(&limits());
    let fields: Vec<&str> = problems.iter().map(|(field, _)| field.as_str()).collect();
    assert_eq!(
        fields,
        ["optimizer.params.bad_a", "optimizer.params.bad_b"],
        "{problems:?}"
    );
}
