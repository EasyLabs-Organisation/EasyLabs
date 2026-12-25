//! The formulas the lessons and the glossary quote.
//!
//! Every formula in a text is read with the formula language of EasyLabs: a formula the
//! text offers as valid has to be accepted, a formula the text shows as a mistake has to
//! be refused for the reason the text gives, and a value the text states has to be what
//! the formula computes.

mod common;

use common::{all_texts, detail, step_text};
use easylabs_api::{BlockKind, CheckSettings, Ops, RefOps, SchedulePoint, check_block};
use easylabs_formula::compile;
use easylabs_ir::{FormulaLimits, Hardware, Language, ParamValue, SafetyProfile};
use std::collections::BTreeMap;

/// The loss for text of lesson 5: the cross-entropy.
const TEXT_LOSS: &str = "-mean(pick(log_softmax(pred), target))";

/// The loss for text that lesson 5 suggests to try: all tokens count a little in it.
const MILDER_TEXT_LOSS: &str =
    "-0.9 * mean(pick(log_softmax(pred), target)) - 0.1 * mean(log_softmax(pred))";

/// What a text says about a formula it quotes.
#[derive(Debug, Clone, Copy)]
enum Claim {
    /// It is a valid formula of this kind.
    Valid(BlockKind),
    /// It is refused for this kind, with this code.
    Refused(BlockKind, &'static str),
    /// It is written in formula notation but is not offered as a formula, such as `x + f(x)`
    /// for a residual connection.
    Notation,
}

/// Every formula quoted in a text, and what the text says about it.
const QUOTED: &[(&str, Claim)] = &[
    ("mean(square(pred - target))", Claim::Valid(BlockKind::Loss)),
    ("mean(abs(pred - target))", Claim::Valid(BlockKind::Loss)),
    (
        "sqrt(mean(square(pred - target)))",
        Claim::Valid(BlockKind::Loss),
    ),
    (
        "square(pred - target)",
        Claim::Refused(BlockKind::Loss, "EL-FORMULA-016"),
    ),
    (
        "mean(square(pred - target)",
        Claim::Refused(BlockKind::Loss, "EL-FORMULA-024"),
    ),
    ("mean(log(pred - target))", Claim::Valid(BlockKind::Loss)),
    (TEXT_LOSS, Claim::Valid(BlockKind::Loss)),
    (MILDER_TEXT_LOSS, Claim::Valid(BlockKind::Loss)),
    ("max(0, x)", Claim::Valid(BlockKind::Layer)),
    ("x + f(x)", Claim::Notation),
    ("f(x)", Claim::Notation),
    ("lr / total_steps", Claim::Valid(BlockKind::Schedule)),
    (
        "lr * (1 - step / total_steps)",
        Claim::Valid(BlockKind::Schedule),
    ),
    (
        "lr * (1 - 0.5 * step / total_steps)",
        Claim::Valid(BlockKind::Schedule),
    ),
    (
        "mean(pred / target)",
        Claim::Refused(BlockKind::Loss, "EL-FORMULA-012"),
    ),
    (
        "mean(pred / 0.0000001)",
        Claim::Refused(BlockKind::Loss, "EL-FORMULA-013"),
    ),
];

/// Names that make a piece of code look like a formula.
const INPUTS: [&str; 6] = ["pred", "target", "x", "step", "total_steps", "lr"];

/// Whether `code` contains one of the inputs as a whole word and some calculation.
fn looks_like_a_formula(code: &str) -> bool {
    let words: Vec<&str> = code
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .collect();
    let calculates = code.contains(['(', '+', '-', '*', '/']);
    calculates && words.iter().any(|word| INPUTS.contains(word))
}

/// The pieces of `` `code` `` in `text`.
fn code_spans(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// The limits of the profile a new project uses, on a machine with 8 GiB.
fn learning_limits() -> FormulaLimits {
    SafetyProfile::Learning
        .limits(&Hardware { memory_mib: 8_192 })
        .formula
}

/// The value of a loss formula for `pred` and `target`, computed by the formula block.
fn loss_value(source: &str, pred: &[f32], target: &[f32]) -> f32 {
    let block = compile(source, BlockKind::Loss, &learning_limits())
        .expect("a valid loss")
        .into_block("test.loss", "Loss", "A loss under test.");
    let mut ops = RefOps::new(0);
    let pred = ops.tensor_f32(&[pred.len()], pred).expect("pred");
    let target = ops.tensor_f32(&[target.len()], target).expect("target");
    let mut loss = block.build_loss(&BTreeMap::new()).expect("built");
    let result = loss.loss(&mut ops, pred, target).expect("computed");
    ops.read(result).expect("read")[0]
}

/// The value of a loss formula with `pick`: `scores` holds the scores of one position after
/// another, and `right` the number of the right token at each position.
fn text_loss_value(source: &str, scores: &[f32], right: &[i64]) -> f32 {
    let block = compile(source, BlockKind::Loss, &learning_limits())
        .expect("a valid loss")
        .into_block("test.loss", "Loss", "A loss under test.");
    let mut ops = RefOps::new(0);
    let shape = [right.len(), scores.len() / right.len()];
    let pred = ops.tensor_f32(&shape, scores).expect("pred");
    let target = ops.tensor_i64(&[right.len()], right).expect("target");
    let mut loss = block.build_loss(&BTreeMap::new()).expect("built");
    let result = loss.loss(&mut ops, pred, target).expect("computed");
    ops.read(result).expect("read")[0]
}

/// The rate of a schedule formula at `step` of `total_steps`, with the base rate `lr`.
fn schedule_rate(source: &str, lr: f64, step: u64, total_steps: u64) -> f32 {
    let block = compile(source, BlockKind::Schedule, &learning_limits())
        .expect("a valid schedule")
        .into_block("test.schedule", "Schedule", "A schedule under test.");
    let params = BTreeMap::from([("lr".to_owned(), ParamValue::Float(lr))]);
    let mut schedule = block.build_schedule(&params).expect("built");
    let mut ops = RefOps::new(0);
    schedule
        .learning_rate(&mut ops, &SchedulePoint { step, total_steps })
        .expect("a rate")
}

#[test]
fn every_formula_in_a_text_is_checked_here() {
    let catalog = common::catalog_with_upcoming();
    let mut unknown = Vec::new();
    for (place, text) in all_texts(&catalog) {
        for language in [Language::En, Language::De] {
            for code in code_spans(text.get(language)) {
                if looks_like_a_formula(code) && !QUOTED.iter().any(|(quoted, _)| *quoted == code) {
                    unknown.push(format!("{place}: `{code}`"));
                }
            }
        }
    }
    unknown.dedup();
    assert!(unknown.is_empty(), "{}", unknown.join("\n"));
}

#[test]
fn every_quoted_formula_is_accepted_or_refused_as_the_text_says() {
    let limits = learning_limits();
    for (source, claim) in QUOTED {
        match *claim {
            Claim::Valid(kind) => {
                if let Err(error) = compile(source, kind, &limits) {
                    panic!("`{source}` is refused: {} {error}", error.code());
                }
            }
            Claim::Refused(kind, code) => {
                let error = compile(source, kind, &limits)
                    .err()
                    .unwrap_or_else(|| panic!("`{source}` is accepted"));
                assert_eq!(error.code(), code, "`{source}`: {error}");
            }
            Claim::Notation => {}
        }
    }
}

#[test]
fn the_losses_on_paper_have_the_values_the_lesson_states() {
    let (pred, target) = ([1.0, 2.0, 3.0], [1.0, 1.0, 5.0]);
    let close = |found: f32, expected: f64| (f64::from(found) - expected).abs() < 1e-6;
    assert!(close(
        loss_value("mean(square(pred - target))", &pred, &target),
        5.0 / 3.0
    ));
    assert!(close(
        loss_value("mean(abs(pred - target))", &pred, &target),
        1.0
    ));
    assert!(close(
        loss_value("sqrt(mean(square(pred - target)))", &pred, &target),
        (5.0_f64 / 3.0).sqrt()
    ));
}

#[test]
fn the_loss_for_text_has_the_value_on_paper() {
    // The logarithms of probabilities that add up to 1 are scores that give them back.
    let probabilities = [0.5_f32, 0.25, 0.25, 0.25, 0.25, 0.5];
    let scores = probabilities.map(f32::ln);
    // The right tokens have the numbers 0 and 1, so the probabilities 0.5 and 0.25.
    let expected = (2.0_f64.ln() + 4.0_f64.ln()) / 2.0;
    let found = f64::from(text_loss_value(TEXT_LOSS, &scores, &[0, 1]));
    assert!((found - expected).abs() < 1e-6, "{found}");
    let catalog = common::catalog_with_upcoming();
    for language in [Language::En, Language::De] {
        for (step, formula) in [
            ("text-loss", TEXT_LOSS),
            ("try-it-yourself", MILDER_TEXT_LOSS),
        ] {
            let text = step_text(&catalog, "own-loss", step, language);
            assert!(text.contains(&format!("`{formula}`")), "{step}: {text}");
        }
    }
}

#[test]
fn the_milder_loss_for_text_starts_like_the_other_one_and_stays_away_from_zero() {
    let tokens = 64;
    let right = [0, 63];
    // Scores that favour the right token of both positions by `lead`.
    let scores = |lead: f32| {
        let mut scores = vec![0.0; 2 * tokens];
        scores[0] = lead;
        scores[tokens + 63] = lead;
        scores
    };
    // A model that has learned nothing gives all tokens about the same score. Every token
    // then has the probability 1/64, and both losses are ln 64.
    let guessing = 64.0_f64.ln();
    for source in [TEXT_LOSS, MILDER_TEXT_LOSS] {
        let found = f64::from(text_loss_value(source, &scores(0.0), &right));
        assert!((found - guessing).abs() < 1e-5, "{source}: {found}");
    }
    // The mean of the logarithms of 64 probabilities is at most the logarithm of their mean,
    // which is 1/64. So the second part of the milder loss is never below 0.1 · ln 64.
    for lead in [1.0, 3.0, 10.0, 20.0] {
        let found = f64::from(text_loss_value(MILDER_TEXT_LOSS, &scores(lead), &right));
        assert!(found > 0.1 * guessing, "{lead}: {found}");
    }
    // The other loss does come close to 0: ln(1 + 63 · e⁻²⁰) is about 1.3e-7.
    let sure = text_loss_value(TEXT_LOSS, &scores(20.0), &right);
    assert!(sure.abs() < 1e-5, "{sure}");
}

#[test]
fn the_logarithm_of_a_difference_fails_the_acceptance_check_as_not_finite() {
    let block = compile(
        "mean(log(pred - target))",
        BlockKind::Loss,
        &learning_limits(),
    )
    .expect("the rules cannot know the sign")
    .into_block("test.log", "Log", "The mistake of the lesson.");
    let mut make = |seed: u64| -> Result<Box<dyn Ops>, easylabs_api::OpsError> {
        Ok(Box::new(RefOps::new(seed)))
    };
    let error = check_block(&block, &mut make, &CheckSettings::default())
        .expect_err("the example numbers give a logarithm of a number below zero");
    assert_eq!(error.code(), "EL-API-304", "{error}");
}

#[test]
fn the_rule_for_dividing_shows_what_is_allowed_and_what_is_not() {
    let catalog = common::catalog_with_upcoming();
    for language in [Language::En, Language::De] {
        for (place, text) in [
            (
                "lesson own-loss, formula-language",
                step_text(&catalog, "own-loss", "formula-language", language),
            ),
            ("glossary formula", detail(&catalog, "formula", language)),
        ] {
            // A divisor may be a parameter or, in a schedule, the length of the run ...
            assert!(text.contains("`lr / total_steps`"), "{place} {language:?}");
            // ... but never something that depends on a tensor ...
            assert!(
                text.contains("`mean(pred / target)`"),
                "{place} {language:?}"
            );
            // ... and a number has to keep its distance from zero.
            assert!(
                text.contains("`mean(pred / 0.0000001)`"),
                "{place} {language:?}"
            );
        }
    }
    assert!((schedule_rate("lr / total_steps", 0.5, 3, 100) - 0.005).abs() < 1e-7);
}

#[test]
fn how_close_to_zero_a_divisor_may_be_depends_on_the_profile_and_the_text_says_so() {
    // The smallest distance of a divisor from zero is the reciprocal of the largest
    // constant of the profile: 0.000001 in Learning, which a new project uses. Standard and
    // Free allow divisors closer to zero, so the same formula passes there. The limits of a
    // profile for formulas do not depend on the machine.
    let tiny = "mean(pred / 0.0000001)";
    for memory_mib in [1_024, 8_192, 262_144] {
        let hardware = Hardware { memory_mib };
        for (profile, accepted) in [
            (SafetyProfile::Learning, false),
            (SafetyProfile::Standard, true),
            (SafetyProfile::Free, true),
        ] {
            let limits = profile.limits(&hardware).formula;
            match compile(tiny, BlockKind::Loss, &limits) {
                Ok(_) => assert!(accepted, "{profile:?} accepts `{tiny}`"),
                Err(error) => {
                    assert!(!accepted, "{profile:?} refuses `{tiny}`: {error}");
                    assert_eq!(error.code(), "EL-FORMULA-013", "{error}");
                }
            }
        }
        let learning = SafetyProfile::Learning.limits(&hardware).formula;
        assert!((1.0 / f64::from(learning.max_constant) - 0.000_001).abs() < 1e-18);
        // The bound itself is allowed, a little less is not.
        let at = compile("mean(pred / 0.000001)", BlockKind::Loss, &learning);
        assert!(at.is_ok(), "{:?}", at.err());
        let below = compile("mean(pred / 0.00000099)", BlockKind::Loss, &learning);
        assert_eq!(
            below.err().map(|error| error.code()),
            Some("EL-FORMULA-013")
        );
    }

    let catalog = common::catalog_with_upcoming();
    for (language, words) in [
        (
            Language::En,
            ["*Learning*", "0.000001", "*Standard*", "*Free*"],
        ),
        (
            Language::De,
            ["*Lernen*", "0,000001", "*Standard*", "*Frei*"],
        ),
    ] {
        for (place, text) in [
            (
                "lesson own-loss, formula-language",
                step_text(&catalog, "own-loss", "formula-language", language),
            ),
            ("glossary formula", detail(&catalog, "formula", language)),
        ] {
            let sentence = text
                .split(". ")
                .find(|sentence| sentence.contains("`mean(pred / 0.0000001)`"))
                .unwrap_or_else(|| panic!("{place} {language:?}: no example of a small divisor"));
            for word in words {
                assert!(
                    sentence.contains(word),
                    "{place} {language:?}: {word}: {sentence}"
                );
            }
        }
    }
}

/// The formula a new block of a project starts as: the last line of the source `name` of
/// `easylabs-std`, which this crate does not depend on.
fn starts_as(name: &str) -> &'static str {
    let std = include_str!("../../easylabs-std/src/starting_block.rs");
    let (_, after) = std
        .split_once(&format!("const {name}: &str"))
        .unwrap_or_else(|| panic!("no source {name}"));
    let (source, _) = after.split_once("\n\";").expect("the end of the source");
    source.lines().next_back().expect("a formula")
}

#[test]
fn a_block_of_a_lesson_is_made_in_the_window_and_starts_as_the_lesson_says() {
    // Nobody makes a file by hand: a new block is made with a name and a click, and brings the
    // formula with it.
    let catalog = common::catalog_with_upcoming();
    for (language, sources) in [
        (Language::En, ["LOSS_EN", "SCHEDULE_EN"]),
        (Language::De, ["LOSS_DE", "SCHEDULE_DE"]),
    ] {
        let [loss, schedule] = sources.map(starts_as);
        for (lesson, step, formula) in [
            ("own-loss", "create", "mean(square(pred - target))"),
            ("own-loss", "text-loss", loss),
            ("your-own-block", "own-formula", schedule),
        ] {
            let text = step_text(&catalog, lesson, step, language);
            assert!(text.contains(&format!("`{formula}`")), "{formula}: {text}");
            for by_hand in [".toml", "schema_version", "`blocks`"] {
                assert!(!text.contains(by_hand), "{lesson} {step}: {by_hand}");
            }
        }
        assert_eq!(loss, TEXT_LOSS);
    }
}

/// The page on the file formats shows the short form of a block in one file, for whoever writes
/// one by hand.
#[test]
fn the_block_file_the_guide_shows_has_the_format_of_the_core() {
    // `easylabs-core`, `project_blocks::BlockFile`: every field is needed, no other is
    // allowed, the version is the one this build reads, and the file is named after the id.
    let core = include_str!("../../easylabs-core/src/project_blocks.rs");
    let fields = core
        .split_once("pub struct BlockFile {")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .expect("the block file of the core")
        .0;
    let mut expected: Vec<&str> = fields
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub ")?.split_once(':'))
        .map(|(name, _)| name)
        .collect();
    expected.sort_unstable();
    let guide = include_str!("../../../docs/file-formats.md");
    let file: toml::Table = guide
        .split_once("```toml\n")
        .and_then(|(_, rest)| rest.split_once("```"))
        .map(|(file, _)| toml::from_str(file).expect("the example is TOML"))
        .expect("the example of the guide");
    let mut found: Vec<&str> = file.keys().map(String::as_str).collect();
    found.sort_unstable();
    assert_eq!(found, expected);
    assert_eq!(
        file["schema_version"].as_integer(),
        Some(i64::from(easylabs_ir::SCHEMA_VERSION))
    );
    assert_eq!(file["kind"].as_str(), Some("loss"));
    assert_eq!(file["source"].as_str(), Some(TEXT_LOSS));
    let id = file["id"].as_str().expect("an id");
    assert!(easylabs_ir::check_identifier(id, 64).is_ok(), "{id}");
}

#[test]
fn the_steps_on_checking_and_varying_a_block_use_the_buttons_of_the_library() {
    // The area Library makes the blocks of the open project and shows them with their state, makes
    // and discards variants and compares them, so these steps, and no others, are done there.
    // Every word they send a person to is the one that stands on the window.
    let catalog = common::catalog_with_upcoming();
    let done_there: &[(&str, &str, &[&str])] = &[
        ("own-loss", "create", &["open_editor"]),
        ("own-loss", "acceptance", &["state_title", "checked_how"]),
        ("own-loss", "mistakes", &[]),
        ("own-loss", "text-loss", &["source", "use_in_training"]),
        (
            "your-own-block",
            "own-formula",
            &["state_title", "source", "use_in_training"],
        ),
        ("your-own-block", "variant", &["make_variant"]),
        ("your-own-block", "change", &[]),
        ("your-own-block", "difference", &["difference"]),
        ("your-own-block", "discard", &["discard"]),
    ];
    for lesson in catalog.lessons() {
        for step in &lesson.steps {
            let expected = done_there
                .iter()
                .any(|(id, at, _)| lesson.id.as_str() == *id && step.id.as_str() == *at);
            assert_eq!(
                step.place == Some(easylabs_learn::Place::Library),
                expected,
                "{} {}",
                lesson.id,
                step.id
            );
        }
    }
    let read = |text: &str| toml::from_str::<toml::Table>(text).expect("texts of the window");
    for (language, texts) in [
        (
            Language::En,
            read(include_str!("../../easylabs-gui/locales/library.en.toml")),
        ),
        (
            Language::De,
            read(include_str!("../../easylabs-gui/locales/library.de.toml")),
        ),
    ] {
        let section = texts["section"]["blocks"].as_str().expect("a label");
        for (lesson, step, labels) in done_there {
            let text = step_text(&catalog, lesson, step, language);
            for label in *labels {
                let label = texts["blocks"][*label].as_str().expect("a label");
                assert!(
                    text.contains(&format!("*{label}*")),
                    "{lesson} {step} {language:?}: {label}: {text}"
                );
                assert!(
                    text.contains(&format!("*{section}*")),
                    "{lesson} {step} {language:?}: {section}: {text}"
                );
            }
        }
    }
}

#[test]
fn lesson_6_starts_from_a_formula_of_its_own_because_none_ships() {
    // Every block that ships is native: there is no formula or script that comes with
    // EasyLabs to copy. The lesson makes a schedule first and varies that one.
    let catalog = common::catalog_with_upcoming();
    let lesson = catalog.lesson("your-own-block").expect("lesson 6");
    let ids: Vec<&str> = lesson.steps.iter().map(|step| step.id.as_str()).collect();
    let at = |id: &str| ids.iter().position(|step| *step == id).expect(id);
    assert!(at("own-formula") < at("baseline") && at("baseline") < at("variant"));
    for language in [Language::En, Language::De] {
        let own = step_text(&catalog, "your-own-block", "own-formula", language);
        assert!(own.contains("`lr * (1 - step / total_steps)`"), "{own}");
        let change = step_text(&catalog, "your-own-block", "change", language);
        assert!(
            change.contains("`lr * (1 - 0.5 * step / total_steps)`"),
            "{change}"
        );
        let create = step_text(&catalog, "own-loss", "create", language);
        assert!(!create.contains("example formula loss"), "{create}");
        assert!(!create.contains("Beispiel-Formelverlust"), "{create}");
    }
    let further = step_text(&catalog, "your-own-block", "try-it-yourself", Language::En);
    assert!(
        !further.contains("page about the built-in blocks"),
        "{further}"
    );

    // The variant falls to about half of the base rate, the original towards zero.
    let last = |source: &str| f64::from(schedule_rate(source, 1.0, 99, 100));
    assert!((last("lr * (1 - step / total_steps)") - 0.01).abs() < 1e-6);
    assert!((last("lr * (1 - 0.5 * step / total_steps)") - 0.505).abs() < 1e-6);
    assert!(
        (f64::from(schedule_rate("lr * (1 - step / total_steps)", 0.3, 0, 100)) - 0.3).abs() < 1e-6
    );
}
