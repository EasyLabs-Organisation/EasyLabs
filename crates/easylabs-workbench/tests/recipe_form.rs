//! The form of a recipe: checked input, problems at their fields, undo.

mod forms_support;

use easylabs_api::BlockKind;
use easylabs_ir::{
    BlockId, DeviceChoice, Hardware, Limits, ParamValue, PreferenceSpec, SafetyProfile,
    StartWeights,
};
use easylabs_workbench::{Arg, BlockSlot, FieldState, Msg, RecipeField, RecipeForm};
use forms_support::{params, recipe, use_of};

fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

fn fields_of(problems: &[(String, Msg)]) -> Vec<&str> {
    problems.iter().map(|(field, _)| field.as_str()).collect()
}

fn problem<'a>(problems: &'a [(String, Msg)], field: &str) -> &'a Msg {
    &problems
        .iter()
        .find(|(name, _)| name == field)
        .unwrap_or_else(|| panic!("no problem for {field}: {problems:?}"))
        .1
}

#[test]
fn the_form_shows_the_recipe_it_was_made_from() {
    let form = RecipeForm::from(&recipe());
    assert_eq!(form.recipe(), &recipe());
    assert_eq!(form.text(RecipeField::Steps), "200");
    assert_eq!(form.text(RecipeField::Batch), "8");
    assert_eq!(form.text(RecipeField::Seed), "7");
    assert_eq!(form.text(RecipeField::CheckpointEvery), "50");
    assert_eq!(form.text(RecipeField::Graph), "graphs/main.json");
    assert_eq!(form.text(RecipeField::Data), "data/tiny.json");
    assert_eq!(form.state(RecipeField::Steps), &FieldState::Set);
    assert!(form.check(&limits()).is_empty());
    assert!(form.is_ready(&limits()));
}

#[test]
fn the_fields_have_the_names_of_the_recipe() {
    let names: Vec<&str> = RecipeField::ALL.iter().map(|field| field.name()).collect();
    assert_eq!(
        names,
        [
            "graph",
            "data",
            "steps",
            "batch",
            "seed",
            "checkpoint_every"
        ]
    );
    assert_eq!(BlockSlot::Loss.name(), "loss");
    assert_eq!(BlockSlot::Optimizer.name(), "optimizer");
    assert_eq!(BlockSlot::Schedule.name(), "schedule");
    assert_eq!(BlockSlot::Loss.kind(), BlockKind::Loss);
    assert_eq!(BlockSlot::Optimizer.kind(), BlockKind::Optimizer);
    assert_eq!(BlockSlot::Schedule.kind(), BlockKind::Schedule);
}

#[test]
fn a_valid_entry_changes_the_recipe() {
    let mut form = RecipeForm::from(&recipe());
    assert_eq!(form.edit(RecipeField::Steps, " 500 "), Ok(()));
    assert_eq!(form.recipe().steps, 500);
    assert_eq!(form.edit(RecipeField::Batch, "16"), Ok(()));
    assert_eq!(form.recipe().batch, 16);
    assert_eq!(form.edit(RecipeField::Seed, "18446744073709551615"), Ok(()));
    assert_eq!(form.recipe().seed, u64::MAX);
    assert_eq!(form.edit(RecipeField::Graph, "graphs/other.json"), Ok(()));
    assert_eq!(form.recipe().graph, "graphs/other.json");
}

#[test]
fn an_invalid_entry_stays_in_the_field_and_changes_nothing() {
    for text in ["abc", "-3", "2.5", "2,5", "", "1e3", "2 000"] {
        let mut form = RecipeForm::from(&recipe());
        let refused = form.edit(RecipeField::Steps, text);
        let expected = Msg::new("form.recipe.not_a_count").with("text", Arg::Text(text.to_owned()));
        assert_eq!(refused, Err(expected.clone()), "{text:?}");
        assert_eq!(form.text(RecipeField::Steps), text);
        assert_eq!(
            form.state(RecipeField::Steps),
            &FieldState::Invalid(expected)
        );
        assert_eq!(form.recipe(), &recipe(), "{text:?}");
        assert!(!form.can_undo());
    }
}

#[test]
fn a_number_too_large_for_the_field_says_so() {
    let mut form = RecipeForm::from(&recipe());
    let refused = form.edit(RecipeField::Batch, "4294967296").unwrap_err();
    assert_eq!(refused.key(), "form.recipe.too_large");
    let refused = form
        .edit(RecipeField::Steps, "18446744073709551616")
        .unwrap_err();
    assert_eq!(refused.key(), "form.recipe.too_large");
    assert_eq!(form.recipe(), &recipe());
    assert_eq!(form.edit(RecipeField::Batch, "4294967295"), Ok(()));
}

#[test]
fn a_fixed_entry_clears_the_problem() {
    let mut form = RecipeForm::from(&recipe());
    assert!(form.edit(RecipeField::Steps, "x").is_err());
    assert_eq!(form.edit(RecipeField::Steps, "10"), Ok(()));
    assert_eq!(form.state(RecipeField::Steps), &FieldState::Set);
}

#[test]
fn the_device_and_the_blocks_can_be_changed() {
    let mut form = RecipeForm::from(&recipe());
    form.set_device(DeviceChoice::Gpu);
    assert_eq!(form.recipe().device, DeviceChoice::Gpu);
    let mut loss = use_of("std.mse");
    loss.params = params(&[("scale", ParamValue::Float(0.5))]);
    form.set_block(BlockSlot::Loss, loss.clone());
    form.set_block(BlockSlot::Optimizer, use_of("std.adam"));
    form.set_block(BlockSlot::Schedule, use_of("std.cosine"));
    assert_eq!(form.recipe().loss, loss);
    assert_eq!(form.recipe().optimizer.id, BlockId::new("std.adam"));
    assert_eq!(form.recipe().schedule.id, BlockId::new("std.cosine"));
    assert_eq!(form.block(BlockSlot::Loss), &loss);
}

#[test]
fn a_step_count_of_zero_is_a_problem_at_its_field() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Steps, "0").unwrap();
    let problems = form.check(&limits());
    assert_eq!(fields_of(&problems), ["steps"]);
    assert_eq!(
        problem(&problems, "steps"),
        &Msg::new("form.recipe.at_least_one")
    );
    assert!(!form.is_ready(&limits()));
}

#[test]
fn a_count_over_the_limit_names_the_value_and_the_limit() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Steps, "2001").unwrap();
    form.edit(RecipeField::Batch, "65").unwrap();
    let problems = form.check(&limits());
    assert_eq!(fields_of(&problems), ["steps", "batch"]);
    let expected = |value: u64, limit: u64| {
        Msg::new("form.recipe.over_limit")
            .with("value", Arg::Count(value))
            .with("limit", Arg::Count(limit))
    };
    assert_eq!(problem(&problems, "steps"), &expected(2001, 2_000));
    assert_eq!(problem(&problems, "batch"), &expected(65, 64));
}

/// A pair is two rows, so only half as many pairs fit into a step.
#[test]
fn the_limit_named_for_pairs_is_the_number_of_pairs_that_fit() {
    let mut form = RecipeForm::from(&recipe());
    form.adjust(|recipe| {
        recipe.preference = Some(PreferenceSpec { beta: 0.1 });
        recipe.start = Some(StartWeights::Model {
            name: "small".to_owned(),
        });
    });
    form.edit(RecipeField::Batch, "33").unwrap();
    let problems = form.check(&limits());
    let expected = Msg::new("form.recipe.over_limit")
        .with("value", Arg::Count(33))
        .with("limit", Arg::Count(32));
    assert_eq!(problem(&problems, "batch"), &expected);
    form.edit(RecipeField::Batch, "32").unwrap();
    assert!(form.is_ready(&limits()));
}

#[test]
fn every_problem_is_reported_not_only_the_first() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Steps, "0").unwrap();
    form.edit(RecipeField::Batch, "0").unwrap();
    form.edit(RecipeField::CheckpointEvery, "0").unwrap();
    form.edit(RecipeField::Graph, "/etc/graph.json").unwrap();
    form.edit(RecipeField::Data, "..\\data.json").unwrap();
    form.set_block(BlockSlot::Loss, use_of("Not an identifier"));
    form.set_block(BlockSlot::Schedule, use_of("1bad"));
    let problems = form.check(&limits());
    let mut found = fields_of(&problems);
    found.sort_unstable();
    assert_eq!(
        found,
        [
            "batch",
            "checkpoint_every",
            "data",
            "graph",
            "loss.id",
            "schedule.id",
            "steps"
        ]
    );
    assert_eq!(problem(&problems, "graph").key(), "form.recipe.path");
    assert_eq!(problem(&problems, "data").key(), "form.recipe.path");
    assert_eq!(problem(&problems, "loss.id").key(), "form.recipe.block_id");
    assert_eq!(
        problem(&problems, "checkpoint_every").key(),
        "form.recipe.at_least_one"
    );
}

#[test]
fn the_settings_of_a_block_are_checked_too() {
    let mut form = RecipeForm::from(&recipe());
    let mut optimizer = use_of("std.sgd");
    optimizer.params = params(&[("momentum", ParamValue::Text("x".repeat(9_000)))]);
    form.set_block(BlockSlot::Optimizer, optimizer);
    let problems = form.check(&limits());
    assert_eq!(fields_of(&problems), ["optimizer.params.momentum"]);
    assert_eq!(
        problem(&problems, "optimizer.params.momentum").key(),
        "form.recipe.block_params"
    );
}

#[test]
fn a_setting_that_is_not_finite_names_its_field_and_keeps_the_reason() {
    let mut form = RecipeForm::from(&recipe());
    let mut schedule = use_of("std.constant");
    schedule.params = params(&[("rate", ParamValue::Float(f64::NAN))]);
    form.set_block(BlockSlot::Schedule, schedule);
    let problems = form.check(&limits());
    assert_eq!(fields_of(&problems), ["schedule.params.rate"]);
    let msg = problem(&problems, "schedule.params.rate");
    assert_eq!(msg.key(), "form.recipe.block_params");
    assert!(
        msg.args().iter().any(|(name, _)| name == "detail"),
        "the reason of the core stays visible as a detail"
    );
}

#[test]
fn text_that_does_not_parse_is_a_problem_until_it_is_fixed() {
    let mut form = RecipeForm::from(&recipe());
    assert!(form.edit(RecipeField::Steps, "many").is_err());
    let problems = form.check(&limits());
    assert_eq!(fields_of(&problems), ["steps"]);
    assert_eq!(problem(&problems, "steps").key(), "form.recipe.not_a_count");
    assert!(!form.is_ready(&limits()));
    form.edit(RecipeField::Steps, "20").unwrap();
    assert!(form.is_ready(&limits()));
}

#[test]
fn a_looser_profile_accepts_what_a_stricter_one_refuses() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Steps, "5000").unwrap();
    assert_eq!(fields_of(&form.check(&limits())), ["steps"]);
    let standard = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    assert!(form.check(&standard).is_empty());
}

#[test]
fn undo_and_redo_walk_through_the_changes_of_the_recipe() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Steps, "300").unwrap();
    form.finish_edit();
    form.set_device(DeviceChoice::Gpu);
    form.set_block(BlockSlot::Loss, use_of("std.mse"));
    assert!(form.undo());
    assert_eq!(form.recipe().loss.id, BlockId::new("std.cross_entropy"));
    assert_eq!(form.recipe().device, DeviceChoice::Gpu);
    assert!(form.undo());
    assert_eq!(form.recipe().device, DeviceChoice::Cpu);
    assert!(form.redo());
    assert_eq!(form.recipe().device, DeviceChoice::Gpu);
    assert!(form.undo() && form.undo());
    assert_eq!(form.recipe(), &recipe());
    assert_eq!(form.text(RecipeField::Steps), "200");
    assert!(!form.can_undo());
    assert!(form.can_redo());
}

#[test]
fn typing_in_one_field_is_one_step() {
    let mut form = RecipeForm::from(&recipe());
    for text in ["5", "50", "500"] {
        form.edit(RecipeField::Steps, text).unwrap();
    }
    assert!(form.undo());
    assert_eq!(form.recipe(), &recipe());
    assert!(!form.can_undo());
}

#[test]
fn undo_drops_an_entry_that_was_never_valid() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Batch, "9").unwrap();
    form.finish_edit();
    assert!(form.edit(RecipeField::Steps, "oops").is_err());
    assert!(form.undo());
    assert_eq!(form.text(RecipeField::Steps), "200");
    assert_eq!(form.state(RecipeField::Steps), &FieldState::Set);
}

#[test]
fn the_history_keeps_only_as_many_steps_as_allowed() {
    let mut form = RecipeForm::from(&recipe()).with_history_limit(1);
    for text in ["1", "2", "3"] {
        form.edit(RecipeField::Seed, text).unwrap();
        form.finish_edit();
    }
    assert!(form.undo());
    assert!(!form.undo());
    assert_eq!(form.recipe().seed, 2);
}

#[test]
fn a_change_without_a_field_is_one_step_and_shows_in_the_fields_it_touches() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Steps, "many").unwrap_err();
    form.adjust(|recipe| {
        recipe.preference = Some(PreferenceSpec { beta: 0.1 });
        "data/pairs.json".clone_into(&mut recipe.data);
    });
    assert_eq!(form.recipe().preference, Some(PreferenceSpec { beta: 0.1 }));
    assert_eq!(form.text(RecipeField::Data), "data/pairs.json");
    // The text refused in another field stays with its message.
    assert_eq!(form.text(RecipeField::Steps), "many");
    assert!(matches!(
        form.state(RecipeField::Steps),
        FieldState::Invalid(_)
    ));
    assert!(form.undo());
    assert_eq!(form.recipe(), &recipe());
    assert!(!form.can_undo(), "one change took several steps");
}

/// Another recipe takes the place of the whole form: nothing typed for the one before stays.
#[test]
fn another_recipe_is_one_step_and_shows_in_every_field() {
    let mut form = RecipeForm::from(&recipe());
    form.edit(RecipeField::Steps, "many").unwrap_err();
    let mut other = recipe();
    other.seed = 9;
    form.replace(other.clone());
    assert_eq!(form.recipe(), &other);
    assert_eq!(form.text(RecipeField::Seed), "9");
    assert_eq!(form.text(RecipeField::Steps), "200");
    assert_eq!(form.state(RecipeField::Steps), &FieldState::Set);
    form.edit(RecipeField::Seed, "10").unwrap();
    assert!(form.undo());
    assert_eq!(
        form.recipe(),
        &other,
        "what is typed next is a step of its own"
    );
    assert!(form.undo());
    assert_eq!(form.recipe(), &recipe());
    assert!(!form.can_undo());
}

#[test]
fn what_completes_a_step_is_taken_back_with_it() {
    let mut form = RecipeForm::from(&recipe());
    form.adjust(|recipe| recipe.preference = Some(PreferenceSpec { beta: 0.0 }));
    form.complete(|recipe| recipe.preference = Some(PreferenceSpec { beta: 0.1 }));
    form.adjust(|recipe| recipe.batch = 2);
    assert!(form.undo());
    assert_eq!(form.recipe().preference, Some(PreferenceSpec { beta: 0.1 }));
    assert!(form.undo());
    assert_eq!(form.recipe(), &recipe());
    assert!(!form.can_undo());
}

/// The field says what the recipe holds: whoever looks there may not read a value that no longer
/// counts.
#[test]
fn a_field_shows_the_value_that_completed_the_recipe() {
    let mut form = RecipeForm::from(&recipe());
    assert!(form.edit(RecipeField::Steps, "many").is_err());
    form.complete(|recipe| "data/story.json".clone_into(&mut recipe.data));
    assert_eq!(form.recipe().data, "data/story.json");
    assert_eq!(form.text(RecipeField::Data), "data/story.json");
    // The text refused in another field stays with its message.
    assert_eq!(form.text(RecipeField::Steps), "many");
    assert!(matches!(
        form.state(RecipeField::Steps),
        FieldState::Invalid(_)
    ));
    assert!(!form.can_undo(), "it is no step of its own");
}

#[test]
fn the_values_of_a_held_slider_are_one_step() {
    let mut form = RecipeForm::from(&recipe());
    let beta = |form: &mut RecipeForm, beta| {
        form.adjust_on(|recipe| recipe.preference = Some(PreferenceSpec { beta }));
    };
    beta(&mut form, 0.2);
    beta(&mut form, 0.3);
    form.finish_edit();
    beta(&mut form, 0.4);
    form.finish_edit();
    assert!(form.undo());
    assert_eq!(form.recipe().preference, Some(PreferenceSpec { beta: 0.3 }));
    assert!(form.undo());
    assert_eq!(form.recipe().preference, None);
    // A change that changes nothing is no step.
    let mut same = RecipeForm::from(&recipe());
    same.adjust(|_| {});
    assert!(!same.can_undo());
}
