//! Reading lesson files: what is accepted and what is refused, with which code.

mod common;

use common::{lesson, limits};
use easylabs_learn::{
    Catalog, Condition, Language, LearnError, Origin, Place, SCHEMA_VERSION, StepKind,
};

const GLOSSARY: &str = r#"schema_version = 1

[[groups]]
id = "basics"

[groups.title]
en = "Basics"
de = "Grundlagen"

[[entries]]
id = "tensor"
group = "basics"
see_also = ["shape"]
blocks = ["std.input_ids"]
codes = ["EL-API-121"]

[entries.term]
en = "Tensor"
de = "Tensor"

[entries.summary]
en = "A block of numbers."
de = "Ein Block aus Zahlen."

[entries.detail]
en = "More about tensors."
de = "Mehr über Tensoren."

[[entries]]
id = "shape"
group = "basics"
see_also = ["tensor"]

[entries.term]
en = "Shape"
de = "Form"

[entries.summary]
en = "How long a tensor is."
de = "Wie lang ein Tensor ist."

[entries.detail]
en = "More about shapes."
de = "Mehr über Formen."
"#;

/// Reads one lesson together with the small glossary above.
fn read(text: &str) -> Result<Catalog, LearnError> {
    Catalog::from_sources(GLOSSARY, &[("test.toml", text)])
}

fn code(result: Result<Catalog, LearnError>) -> &'static str {
    match result {
        Ok(_) => "accepted",
        Err(error) => error.code(),
    }
}

#[test]
fn a_lesson_with_every_kind_of_step_is_read() {
    let catalog = read(&lesson("first", "[]")).expect("the lesson is valid");
    let first = catalog.lesson("first").expect("the lesson is there");
    assert_eq!(first.origin, Origin::BuiltIn);
    assert_eq!(first.title.get(Language::En), "Title of first");
    assert_eq!(first.title.get(Language::De), "Titel von first");
    assert_eq!(first.steps.len(), 4);
    assert_eq!(first.steps[0].place, Some(Place::Design));
    assert!(matches!(first.steps[0].kind, StepKind::Explain { .. }));
    match &first.steps[1].kind {
        StepKind::Terms { terms, text } => {
            assert_eq!(terms, &["tensor", "shape"]);
            assert!(text.is_none());
        }
        other => panic!("expected terms, found {other:?}"),
    }
    match &first.steps[2].kind {
        StepKind::Task { condition, .. } => {
            assert_eq!(condition, &Condition::RunsFinished { at_least: 1 });
        }
        other => panic!("expected a task, found {other:?}"),
    }
    match &first.steps[3].kind {
        StepKind::Question(question) => {
            assert_eq!(question.correct_answers, 1);
            assert_eq!(question.answers.len(), 2);
            assert_eq!(question.answers[1].reason.get(Language::De), "Weil nicht.");
        }
        other => panic!("expected a question, found {other:?}"),
    }
    assert_eq!(SCHEMA_VERSION, 1);
}

#[test]
fn a_missing_language_is_a_load_error_that_names_the_place() {
    let text = lesson("first", "[]").replace("de = \"Sieh dir den Graphen an.\"\n", "");
    let error = read(&text).expect_err("German is missing");
    assert_eq!(error.code(), "EL-LEARN-004");
    let message = error.to_string();
    assert!(message.contains("steps[0].text"), "{message}");
    assert!(message.contains("de"), "{message}");
}

#[test]
fn an_empty_text_or_a_control_character_is_refused() {
    let empty = lesson("first", "[]").replace("en = \"Goal.\"", "en = \"  \"");
    assert_eq!(code(read(&empty)), "EL-LEARN-005");
    let control = lesson("first", "[]").replace("en = \"Goal.\"", "en = \"Go\\u0007al.\"");
    assert_eq!(code(read(&control)), "EL-LEARN-005");
    let bidi = lesson("first", "[]").replace("en = \"Goal.\"", "en = \"Go\\u202Eal.\"");
    assert_eq!(code(read(&bidi)), "EL-LEARN-005");
}

#[test]
fn a_line_break_and_a_tab_are_allowed_in_a_text() {
    let text = lesson("first", "[]").replace("en = \"Goal.\"", "en = \"One.\\n\\n\\tTwo.\"");
    assert_eq!(code(read(&text)), "accepted");
}

#[test]
fn unknown_fields_are_refused_everywhere() {
    let base = lesson("first", "[]");
    let places = [
        ("id = \"first\"", "id = \"first\"\nauthor = \"someone\""),
        ("[title]\n", "[title]\nfr = \"Titre\"\n"),
        ("id = \"read\"", "id = \"read\"\nextra = 1"),
        ("at_least = 1", "at_least = 1\nwithin = 3"),
        ("correct = true", "correct = true\nweight = 2"),
    ];
    for (find, replace) in places {
        let text = base.replacen(find, replace, 1);
        assert_ne!(text, base, "{find}");
        assert_eq!(code(read(&text)), "EL-LEARN-002", "{replace}");
    }
}

#[test]
fn an_unknown_kind_of_step_or_condition_is_refused() {
    let step = lesson("first", "[]").replace("kind = \"explain\"", "kind = \"video\"");
    assert_eq!(code(read(&step)), "EL-LEARN-002");
    let condition = lesson("first", "[]").replace("kind = \"runs_finished\"", "kind = \"script\"");
    assert_eq!(code(read(&condition)), "EL-LEARN-002");
}

#[test]
fn a_text_written_as_a_list_is_refused() {
    // Read by position this would silently become English "Goal." and German "Ziel.".
    let text = lesson("first", "[]").replace(
        "[goal]\nen = \"Goal.\"\nde = \"Ziel.\"\n",
        "goal = [\"Goal.\", \"Ziel.\"]\n",
    );
    assert_eq!(code(read(&text)), "EL-LEARN-002");
}

#[test]
fn the_schema_version_is_checked_before_anything_else() {
    let newer =
        lesson("first", "[]").replace("schema_version = 1", "schema_version = 2\nnew_field = 1");
    let error = read(&newer).expect_err("newer");
    assert_eq!(error.code(), "EL-LEARN-003");
    assert!(error.to_string().contains('2'));
    let missing = lesson("first", "[]").replace("schema_version = 1\n", "");
    assert_eq!(code(read(&missing)), "EL-LEARN-002");
    let text = lesson("first", "[]").replace("schema_version = 1", "schema_version = \"1\"");
    assert_eq!(code(read(&text)), "EL-LEARN-002");
}

#[test]
fn a_file_that_is_not_toml_or_has_a_key_twice_is_a_syntax_error() {
    assert_eq!(code(read("this is = not = toml")), "EL-LEARN-001");
    let twice = lesson("first", "[]").replace("id = \"first\"", "id = \"first\"\nid = \"again\"");
    assert_eq!(code(read(&twice)), "EL-LEARN-001");
}

#[test]
fn identifiers_follow_the_rule_of_the_project_files() {
    for bad in ["1first", "first lesson", "", "ä"] {
        let text = lesson("first", "[]").replace("id = \"first\"", &format!("id = \"{bad}\""));
        assert_eq!(code(read(&text)), "EL-LEARN-006", "{bad:?}");
    }
    let step = lesson("first", "[]").replace("id = \"read\"", "id = \"re ad\"");
    assert_eq!(code(read(&step)), "EL-LEARN-006");
}

#[test]
fn a_condition_with_a_zero_count_or_a_bad_name_is_refused() {
    let zero = lesson("first", "[]").replace("at_least = 1", "at_least = 0");
    assert_eq!(code(read(&zero)), "EL-LEARN-016");
    let command = lesson("first", "[]").replace(
        "kind = \"runs_finished\"\nat_least = 1",
        "kind = \"command_ran\"\ncommand = \"rm -rf\"",
    );
    assert_eq!(code(read(&command)), "EL-LEARN-006");
    let block = lesson("first", "[]").replace(
        "kind = \"runs_finished\"\nat_least = 1",
        "kind = \"graph_has_block\"\nblock = \"std linear\"\nat_least = 1",
    );
    assert_eq!(code(read(&block)), "EL-LEARN-006");
}

#[test]
fn the_glossary_reads_groups_entries_and_links() {
    let catalog = read(&lesson("first", "[]")).expect("valid");
    let glossary = catalog.glossary();
    assert_eq!(glossary.groups.len(), 1);
    assert_eq!(glossary.entries.len(), 2);
    let tensor = glossary.entry("tensor").expect("tensor");
    assert_eq!(tensor.blocks[0].as_str(), "std.input_ids");
    assert_eq!(tensor.codes, ["EL-API-121"]);
    assert_eq!(
        glossary
            .entry("shape")
            .expect("shape")
            .term
            .get(Language::De),
        "Form"
    );
}

#[test]
fn a_glossary_link_to_an_error_code_must_look_like_one() {
    let glossary = GLOSSARY.replace("codes = [\"EL-API-121\"]", "codes = [\"API-121\"]");
    let result = Catalog::from_sources(&glossary, &[("test.toml", &lesson("first", "[]"))]);
    assert_eq!(code(result), "EL-LEARN-006");
}

#[test]
fn limits_bound_what_an_own_file_may_hold() {
    let mut small = limits();
    small.max_steps = 3;
    let error = easylabs_learn::read_lesson("own.toml", &lesson("first", "[]"), &small)
        .expect_err("four steps are too many");
    assert_eq!(error.code(), "EL-LEARN-011");
    let mut small = limits();
    small.max_text_bytes = 5;
    let error = easylabs_learn::read_lesson("own.toml", &lesson("first", "[]"), &small)
        .expect_err("texts are too long");
    assert_eq!(error.code(), "EL-LEARN-011");
    let mut small = limits();
    small.max_file_bytes = 100;
    let error = easylabs_learn::read_lesson("own.toml", &lesson("first", "[]"), &small)
        .expect_err("the file is too large");
    assert_eq!(error.code(), "EL-LEARN-011");
    let lesson = easylabs_learn::read_lesson("own.toml", &lesson("first", "[]"), &limits())
        .expect("within the limits");
    assert_eq!(lesson.origin, Origin::Own);
}

#[test]
fn every_error_code_is_unique_and_well_formed() {
    let codes = easylabs_learn::LearnError::all_codes();
    let mut seen = std::collections::BTreeSet::new();
    for code in codes {
        assert!(code.starts_with("EL-LEARN-") && code.len() == 12, "{code}");
        assert!(seen.insert(*code), "{code} twice");
    }
}
