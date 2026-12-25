//! The texts the forms and run views ask for exist in both languages and say what they must.

mod forms_support;

use easylabs_i18n::Language;
use easylabs_ir::{Event, Hardware, ParamValue, SafetyProfile};
use easylabs_workbench::{
    Arg, BlockSlot, FieldEdit, FieldState, Msg, ParamForm, RecipeField, RecipeForm, RunView,
    VariantOffer, run_summary_text,
};
use forms_support::{checkpoint, linear, params, recipe, render, started, step, texts, use_of};
use std::{collections::BTreeSet, fs, path::Path};

const PREFIXES: [&str; 3] = ["form.param.", "form.variant.", "form.recipe."];

fn is_ours(key: &str) -> bool {
    PREFIXES.iter().any(|prefix| key.starts_with(prefix))
        || key.starts_with("run_summary.")
        || key == "run_finished"
}

/// Every string literal in the sources of this crate that looks like one of our keys.
fn keys_in_sources() -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![folder];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = fs::read_to_string(&path).unwrap();
                for (index, piece) in source.split('"').enumerate() {
                    if index % 2 == 1 && is_ours(piece) && !piece.contains(' ') {
                        found.insert(piece.to_owned());
                    }
                }
            }
        }
    }
    found
}

fn keys_in_texts() -> BTreeSet<String> {
    let texts = texts();
    let translator = texts.translator(Language::En);
    translator
        .keys()
        .chain(translator.plural_keys())
        .filter(|key| is_ours(key))
        .map(str::to_owned)
        .collect()
}

#[test]
fn both_languages_have_the_same_entries_and_placeholders() {
    // `Texts::from_sources` refuses a pair of files that differ.
    let texts = texts();
    let english: BTreeSet<&str> = texts.translator(Language::En).keys().collect();
    let german: BTreeSet<&str> = texts.translator(Language::De).keys().collect();
    assert_eq!(english, german);
}

#[test]
fn every_key_the_code_uses_has_a_text_and_every_text_is_used() {
    let in_sources = keys_in_sources();
    let in_texts = keys_in_texts();
    assert!(!in_sources.is_empty(), "the scan found no key at all");
    let unwritten: Vec<_> = in_sources.difference(&in_texts).collect();
    let unused: Vec<_> = in_texts.difference(&in_sources).collect();
    assert!(unwritten.is_empty(), "used but not written: {unwritten:?}");
    assert!(unused.is_empty(), "written but not used: {unused:?}");
}

fn assert_renders(texts: &easylabs_i18n::Texts, msg: &Msg) {
    assert!(is_ours(msg.key()), "{}", msg.key());
    for language in [Language::En, Language::De] {
        let written = render(texts, language, msg);
        assert!(!written.is_empty(), "{} in {language:?}", msg.key());
        assert!(!written.contains("[missing"), "{written}");
        assert!(
            !written.contains('{') && !written.contains('}'),
            "{written}"
        );
    }
}

fn invalid_of(state: &FieldState) -> Option<&Msg> {
    match state {
        FieldState::Invalid(msg) => Some(msg),
        _ => None,
    }
}

#[test]
fn every_message_of_a_parameter_form_renders_in_both_languages() {
    let texts = texts();
    let mut form = ParamForm::new(&linear(), &params(&[]), Language::En);
    let mut messages: Vec<Msg> = Vec::new();
    messages.extend(invalid_of(&form.main[0].state).cloned());
    for (name, input) in [
        ("dim", "abc"),
        ("dim", "1.5"),
        ("dim", "99999999999999999999"),
        ("init_scale", "x"),
        ("init_scale", "1e999"),
        ("bias", "maybe"),
        ("nope", "1"),
    ] {
        match form.edit(name, input) {
            FieldEdit::Invalid(msg) => messages.push(msg),
            other => panic!("{name} {input}: {other:?}"),
        }
    }
    let mut required = form.clone();
    messages.extend(match required.reset("dim") {
        FieldEdit::Invalid(msg) => Some(msg),
        _ => None,
    });
    let limits = SafetyProfile::Learning
        .limits(&Hardware { memory_mib: 4_096 })
        .graph;
    let mut limited = ParamForm::new(&linear(), &params(&[]), Language::De).with_limits(&limits);
    if let FieldEdit::Invalid(msg) = limited.edit("note", &"x".repeat(limits.max_text_bytes + 1)) {
        messages.push(msg);
    }
    let wrong = params(&[("dim", ParamValue::Text("many".to_owned()))]);
    let wrong_kind = ParamForm::new(&linear(), &wrong, Language::En);
    messages.extend(invalid_of(&wrong_kind.main[0].state).cloned());
    let VariantOffer::NotPossible(why) =
        ParamForm::new(&linear(), &params(&[]), Language::En).variant
    else {
        panic!("a native block offers a variant");
    };
    messages.push(why);
    assert!(messages.len() >= 10, "{}", messages.len());
    let keys: BTreeSet<&str> = messages.iter().map(Msg::key).collect();
    for key in [
        "form.param.not_a_number",
        "form.param.not_whole",
        "form.param.not_a_switch",
        "form.param.too_large",
        "form.param.too_long",
        "form.param.empty_required",
        "form.param.no_default",
        "form.param.unknown",
        "form.param.wrong_kind",
        "form.variant.native",
    ] {
        assert!(keys.contains(key), "no message of {key}: {keys:?}");
    }
    for msg in &messages {
        assert_renders(&texts, msg);
    }
}

#[test]
fn the_typed_text_comes_back_in_the_message() {
    let texts = texts();
    let mut form = ParamForm::new(&linear(), &params(&[]), Language::En);
    let FieldEdit::Invalid(msg) = form.edit("dim", "twelve") else {
        panic!("accepted");
    };
    assert!(render(&texts, Language::En, &msg).contains("twelve"));
    assert!(render(&texts, Language::De, &msg).contains("twelve"));
}

#[test]
fn every_message_of_a_recipe_form_renders_in_both_languages() {
    let texts = texts();
    let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 4_096 });
    let mut form = RecipeForm::from(&recipe());
    for (field, input) in [
        (RecipeField::Steps, "x"),
        (RecipeField::Batch, "4294967296"),
        (RecipeField::Seed, "-1"),
    ] {
        assert!(form.edit(field, input).is_err());
    }
    let mut messages: Vec<Msg> = form
        .check(&limits)
        .into_iter()
        .map(|(_, msg)| msg)
        .collect();
    let mut broken = RecipeForm::from(&recipe());
    broken.edit(RecipeField::Steps, "0").unwrap();
    broken.edit(RecipeField::Batch, "5000").unwrap();
    broken.edit(RecipeField::Graph, "/abs").unwrap();
    broken.set_block(BlockSlot::Loss, use_of("bad id"));
    let mut optimizer = use_of("std.sgd");
    optimizer.params = params(&[("lr", ParamValue::Text("x".repeat(9_000)))]);
    broken.set_block(BlockSlot::Optimizer, optimizer);
    messages.extend(broken.check(&limits).into_iter().map(|(_, msg)| msg));
    // The message for a field the form does not know: no recipe of today reaches it.
    messages.push(Msg::new("form.recipe.invalid").with("detail", Arg::Text("why".to_owned())));
    let keys: BTreeSet<&str> = messages.iter().map(Msg::key).collect();
    for key in [
        "form.recipe.not_a_count",
        "form.recipe.too_large",
        "form.recipe.at_least_one",
        "form.recipe.over_limit",
        "form.recipe.path",
        "form.recipe.block_id",
        "form.recipe.block_params",
        "form.recipe.invalid",
    ] {
        assert!(keys.contains(key), "no message of {key}: {keys:?}");
    }
    for msg in &messages {
        assert_renders(&texts, msg);
    }
}

#[test]
fn every_summary_of_a_run_renders_in_both_languages() {
    let texts = texts();
    let events = [
        started(0),
        step(1, 2.0),
        step(2, 1.0),
        checkpoint(2),
        Event::Finished { step: 2, loss: 1.0 },
    ];
    let mut views = vec![RunView::default()];
    let mut view = RunView::default();
    for event in &events {
        view.apply(event);
        views.push(view.clone());
        views.push(view.clone().with_total_steps(10));
    }
    let mut failed = RunView::default();
    failed.apply(&started(0));
    failed.apply(&Event::Failed {
        step: 0,
        code: "EL-ENG-401".to_owned(),
        message: "m".to_owned(),
    });
    views.push(failed);
    let mut cancelled = RunView::default();
    cancelled.apply(&started(0));
    cancelled.apply(&Event::Cancelled { step: 0 });
    views.push(cancelled.clone());
    // Going again with the same start, which the view holds back.
    let mut again = cancelled;
    again.apply(&started(0));
    views.push(again.clone());
    views.push(again.with_total_steps(10));
    for (losses, total) in [
        (&[1.0, 2.0][..], None),
        (&[1.0, 2.0][..], Some(5)),
        (&[2.0, 1.0][..], None),
        (&[2.0, 1.0][..], Some(5)),
        (&[1.0, 1.0][..], None),
        (&[1.0, 1.0][..], Some(5)),
    ] {
        let mut view = RunView::default();
        view.apply(&started(0));
        for (index, loss) in losses.iter().enumerate() {
            view.apply(&step(index as u64 + 1, *loss));
        }
        views.push(match total {
            Some(total) => view.with_total_steps(total),
            None => view,
        });
    }
    let mut keys = BTreeSet::new();
    for view in &views {
        let msg = run_summary_text(view);
        keys.insert(msg.key().to_owned());
        assert_renders(&texts, &msg);
    }
    let all: BTreeSet<String> = keys_in_texts()
        .into_iter()
        .filter(|key| key.starts_with("run_summary.") || key == "run_finished")
        .collect();
    assert_eq!(keys, all, "every text of the summary is reached");
}

#[test]
fn the_summary_reads_as_the_plan_says() {
    let texts = texts();
    let mut view = RunView::default().with_total_steps(2_000);
    view.apply(&started(0));
    for number in 1..=120_u64 {
        view.apply(&step(number, 0.9 - number as f64 * 0.004));
    }
    let msg = run_summary_text(&view);
    assert_eq!(
        render(&texts, Language::En, &msg),
        "Step 120 of 2000, loss 0.420, falling."
    );
    assert_eq!(
        render(&texts, Language::De, &msg),
        "Schritt 120 von 2000, Verlust 0,420, sinkt."
    );
    let finished = {
        let mut view = RunView::default();
        view.apply(&started(0));
        view.apply(&step(1, 0.5));
        view.apply(&Event::Finished { step: 1, loss: 0.5 });
        view
    };
    assert_eq!(
        render(&texts, Language::En, &run_summary_text(&finished)),
        "Finished after 1 step, last loss 0.500."
    );
    assert_eq!(
        render(&texts, Language::De, &run_summary_text(&finished)),
        "Nach 1 Schritt fertig, letzter Verlust 0,500."
    );
}
