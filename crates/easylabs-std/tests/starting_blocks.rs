//! What a new block of a project starts as: every formula passes its acceptance check on the
//! engine, in both languages, and computes the same in both. The script is checked with the
//! worker, which has the host for scripts.

mod common;

use common::limits;
use easylabs_api::{
    Block, BlockKind, CheckSettings, GradientCheck, Ops, OpsError, PARAMETER, Registry, Source,
    check_block,
};
use easylabs_engine::BurnEngine;
use easylabs_ir::{BlockUse, DType, DeviceChoice, Dim, Language, TensorType};
use easylabs_std::{STARTING_KINDS, StartingBlock, starting_block};

const LANGUAGES: [Language; 2] = [Language::En, Language::De];

fn cpu_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed)
}

fn start(kind: BlockKind, language: Language) -> StartingBlock {
    starting_block(kind, language).unwrap_or_else(|| panic!("nothing to start a {kind} from"))
}

/// The formula a block of `kind` starts as; none for a script.
fn formula(kind: BlockKind, language: Language) -> Option<Block> {
    let start = start(kind, language);
    let Source::Formula(source) = &start.source else {
        return None;
    };
    let formula = easylabs_formula::compile(source, kind, &limits().formula)
        .unwrap_or_else(|error| panic!("{kind} in {language:?}: {error}"));
    Some(formula.into_block("started", "Started", &start.summary))
}

/// The lines of `source` that compute something, without the comments beside them.
fn code(source: &Source) -> Vec<String> {
    let (text, comment) = match source {
        Source::Formula(text) => (text, "#"),
        Source::Script(text) => (text, "//"),
        Source::Native => panic!("a new block has a source"),
    };
    text.lines()
        .map(|line| line.split(comment).next().unwrap_or_default().trim_end())
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_new_block_can_be_what_a_graph_or_a_recipe_uses() {
    for language in LANGUAGES {
        for kind in STARTING_KINDS {
            assert_eq!(start(kind, language).kind, kind);
        }
        for kind in [BlockKind::Sampler, BlockKind::Metric, BlockKind::DataStep] {
            assert_eq!(starting_block(kind, language), None, "{kind}");
        }
    }
}

#[test]
fn every_formula_passes_its_acceptance_check() {
    let mut formulas = Vec::new();
    for kind in STARTING_KINDS {
        for language in LANGUAGES {
            let Some(block) = formula(kind, language) else {
                continue;
            };
            let report = check_block(&block, &mut cpu_ops, &CheckSettings::default())
                .unwrap_or_else(|error| panic!("{kind} in {language:?}: {error}"));
            assert!(report.is_acceptance(), "{kind} in {language:?}");
            let derived = matches!(report.gradient, GradientCheck::Passed { .. });
            assert_eq!(derived, kind != BlockKind::Schedule, "{kind}");
            formulas.push(kind);
        }
    }
    formulas.dedup();
    assert_eq!(
        formulas,
        [BlockKind::Loss, BlockKind::Layer, BlockKind::Schedule],
        "whatever a formula can say is one"
    );
}

/// The right answers of every dataset are numbers of tokens, for every position of a text.
#[test]
fn the_loss_takes_the_right_answers_of_a_dataset() {
    let mut registry = Registry::new();
    registry
        .register(formula(BlockKind::Loss, Language::En).unwrap())
        .unwrap();
    let loss = registry
        .loss(&BlockUse {
            id: "started".into(),
            params: Default::default(),
        })
        .unwrap();
    let places = || {
        ["batch", "seq"]
            .map(|name| Dim::Symbol(name.to_owned()))
            .to_vec()
    };
    let mut scores = places();
    scores.push(Dim::Fixed(256));
    let scores = TensorType {
        dtype: DType::F32,
        shape: scores,
    };
    let answers = TensorType {
        dtype: DType::I64,
        shape: places(),
    };
    loss.accepts(&scores, &answers).unwrap();
}

/// A script needs an example for its check, and its settings are described beside it.
#[test]
fn the_optimizer_is_a_script_with_all_it_needs() {
    for language in LANGUAGES {
        let start = start(BlockKind::Optimizer, language);
        let Source::Script(source) = &start.source else {
            panic!("no formula describes an optimizer");
        };
        let example = start.example.expect("a script states its example");
        assert!(example.inputs.contains_key(PARAMETER));
        assert!(example.steps > 1, "what is kept matters from the second on");
        for param in &start.params {
            let setting = format!("setting(\"{}\")", param.name);
            assert!(source.contains(&setting), "{setting}: {source}");
            assert!(param.default.is_some(), "it can be used as it is");
        }
    }
}

/// The words are in the language of the person, the names and numbers are the same.
#[test]
fn both_languages_compute_the_same() {
    for kind in STARTING_KINDS {
        let [english, german] = LANGUAGES.map(|language| start(kind, language));
        assert_eq!(code(&english.source), code(&german.source), "{kind}");
        assert_ne!(english.source, german.source, "{kind}: the comments");
        assert_ne!(english.summary, german.summary, "{kind}");
        let names = |start: &StartingBlock| {
            let params = start.params.iter().map(|param| param.name.clone());
            let inputs = start.inputs.iter().map(|input| input.name.clone());
            let outputs = start.outputs.iter().map(|output| output.name.clone());
            params.chain(inputs).chain(outputs).collect::<Vec<_>>()
        };
        assert_eq!(names(&english), names(&german), "{kind}");
        assert_eq!(english.example, german.example, "{kind}");
    }
}

/// Short enough to be understood at once: a comment that says what the names mean, and few
/// lines that compute.
#[test]
fn every_source_is_short_and_begins_with_what_it_does() {
    for kind in STARTING_KINDS {
        for language in LANGUAGES {
            let start = start(kind, language);
            let (text, comment) = match &start.source {
                Source::Formula(text) => (text, "# "),
                Source::Script(text) => (text, "// "),
                Source::Native => panic!("a new block has a source"),
            };
            assert!(text.starts_with(comment), "{text}");
            assert!(text.ends_with('\n') && !text.ends_with("\n\n"), "{text}");
            assert!(code(&start.source).len() <= 10, "{text}");
            for line in text.lines() {
                assert!(line.chars().count() <= 100, "{line}");
            }
        }
    }
}
