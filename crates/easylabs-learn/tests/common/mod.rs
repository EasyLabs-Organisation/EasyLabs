//! Helpers shared by the tests: limits, small lesson files, temporary folders and a stand-in
//! for the app.

#![allow(dead_code)]

use easylabs_ir::Graph;
use easylabs_learn::{AppState, AskedChecks, LearnLimits};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// Limits that are generous for the tests but still finite.
pub fn limits() -> LearnLimits {
    LearnLimits {
        max_file_bytes: 200_000,
        max_files: 16,
        max_steps: 64,
        max_answers: 8,
        max_list_entries: 32,
        max_text_bytes: 16_000,
        max_identifier_bytes: 64,
    }
}

/// A lesson file with one step of every kind. `id` names the lesson, `requires` its
/// prerequisites written as a TOML list.
pub fn lesson(id: &str, requires: &str) -> String {
    format!(
        r#"schema_version = 1
id = "{id}"
requires = {requires}

[title]
en = "Title of {id}"
de = "Titel von {id}"

[goal]
en = "Goal."
de = "Ziel."

[needs]
en = "Nothing."
de = "Nichts."

[[outcomes]]
en = "do something"
de = "etwas tun"

[[steps]]
id = "read"
kind = "explain"
place = "design"

[steps.text]
en = "Look at the graph."
de = "Sieh dir den Graphen an."

[[steps]]
id = "words"
kind = "terms"
terms = ["tensor", "shape"]

[[steps]]
id = "train"
kind = "task"
place = "train"

[steps.text]
en = "Start a run and let it finish."
de = "Starte einen Lauf und lass ihn zu Ende laufen."

[steps.condition]
kind = "runs_finished"
at_least = 1

[[steps]]
id = "quiz"
kind = "question"
correct_answers = 1

[steps.text]
en = "Which is right?"
de = "Was stimmt?"

[[steps.answers]]
correct = true

[steps.answers.text]
en = "This one."
de = "Diese."

[steps.answers.reason]
en = "Because."
de = "Weil."

[[steps.answers]]
correct = false

[steps.answers.text]
en = "That one."
de = "Jene."

[steps.answers.reason]
en = "Because not."
de = "Weil nicht."
"#
    )
}

/// A temporary folder that is removed when the value is dropped.
pub struct TempFolder(PathBuf);

impl TempFolder {
    pub fn new(label: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "easylabs-learn-{label}-{}-{number}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create the temporary folder");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.join(name);
        std::fs::write(&path, text).expect("write a test file");
        path
    }

    /// The names of the files in the folder, sorted.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .expect("list the folder")
            .map(|entry| {
                entry
                    .expect("read an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A stand-in for the app, with every answer set by the test.
#[derive(Debug, Clone, Default)]
pub struct FakeApp {
    pub graph: Option<Graph>,
    /// The outcome of the last check of any kind, also one the program started by itself.
    pub check: Option<bool>,
    /// The checks the user asked for.
    pub asked: Option<AskedChecks>,
    pub finished: Option<u64>,
    pub commands: Vec<String>,
}

impl AppState for FakeApp {
    fn current_graph(&self) -> Option<&Graph> {
        self.graph.as_ref()
    }
    fn graph_check(&self) -> Option<bool> {
        self.check
    }
    fn checks_asked(&self) -> Option<AskedChecks> {
        self.asked
    }
    fn finished_runs(&self) -> Option<u64> {
        self.finished
    }
    fn recent_commands(&self) -> Vec<String> {
        self.commands.clone()
    }
}

/// A graph whose nodes run the given blocks, in a row.
pub fn graph_of(blocks: &[&str]) -> Graph {
    let mut nodes = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        let inputs = if index == 0 {
            String::new()
        } else {
            format!(
                r#", "inputs": {{"x": {{"node": "n{}", "port": "y"}}}}"#,
                index - 1
            )
        };
        nodes.push(format!(
            r#"{{"id": "n{index}", "block": "{block}"{inputs}}}"#
        ));
    }
    let last = blocks.len().saturating_sub(1);
    let json = format!(
        r#"{{"schema_version": 1, "name": "test", "nodes": [{}], "outputs": [{{"node": "n{last}", "port": "y"}}]}}"#,
        nodes.join(", ")
    );
    Graph::from_json(json.as_bytes()).expect("a valid test graph")
}

/// Every text of the catalog with the place it stands at, such as
/// `lesson loss-curve, step guessing` or `glossary cross-entropy, detail`.
pub fn all_texts(catalog: &easylabs_learn::Catalog) -> Vec<(String, &easylabs_learn::Text)> {
    use easylabs_learn::StepKind;
    let mut texts = Vec::new();
    for lesson in catalog.lessons() {
        let at = |part: &str| format!("lesson {}, {part}", lesson.id);
        texts.push((at("title"), &lesson.title));
        texts.push((at("goal"), &lesson.goal));
        texts.push((at("needs"), &lesson.needs));
        for (index, outcome) in lesson.outcomes.iter().enumerate() {
            texts.push((at(&format!("outcome {index}")), outcome));
        }
        for step in &lesson.steps {
            let place = at(&format!("step {}", step.id));
            match &step.kind {
                StepKind::Explain { text } | StepKind::Task { text, .. } => {
                    texts.push((place, text));
                }
                StepKind::Terms { text, .. } => {
                    if let Some(text) = text {
                        texts.push((place, text));
                    }
                }
                StepKind::Question(question) => {
                    texts.push((place.clone(), &question.text));
                    for (index, answer) in question.answers.iter().enumerate() {
                        texts.push((format!("{place}, answer {index}"), &answer.text));
                        texts.push((format!("{place}, reason {index}"), &answer.reason));
                    }
                }
            }
        }
    }
    for group in &catalog.glossary().groups {
        texts.push((format!("glossary group {}", group.id), &group.title));
    }
    for entry in &catalog.glossary().entries {
        let at = |part: &str| format!("glossary {}, {part}", entry.id);
        texts.push((at("term"), &entry.term));
        texts.push((at("summary"), &entry.summary));
        texts.push((at("detail"), &entry.detail));
    }
    texts
}

/// The text of a step of a built-in lesson, in `language`.
pub fn step_text<'a>(
    catalog: &'a easylabs_learn::Catalog,
    lesson: &str,
    step: &str,
    language: easylabs_learn::Language,
) -> &'a str {
    use easylabs_learn::StepKind;
    let step = catalog
        .lesson(lesson)
        .and_then(|found| found.step(step))
        .unwrap_or_else(|| panic!("lesson {lesson} has no step {step}"));
    match &step.kind {
        StepKind::Explain { text } | StepKind::Task { text, .. } => text.get(language),
        StepKind::Terms { text, .. } => text.as_ref().map_or("", |text| text.get(language)),
        StepKind::Question(question) => question.text.get(language),
    }
}

/// The detail of a glossary entry, in `language`.
pub fn detail<'a>(
    catalog: &'a easylabs_learn::Catalog,
    entry: &str,
    language: easylabs_learn::Language,
) -> &'a str {
    catalog
        .glossary()
        .entry(entry)
        .unwrap_or_else(|| panic!("no glossary entry {entry}"))
        .detail
        .get(language)
}

/// The facts a task of `content/upcoming` may ask for and the app cannot tell yet, each with
/// whether a finished run is what makes it true.
pub const UPCOMING_FACTS: [(&str, bool); 5] = [
    ("started_from_a_run", true),
    ("trained_with_adapter", true),
    ("exported_a_run", false),
    ("ran_a_seed_group", true),
    ("evaluated_a_run", false),
];

/// The text of a file of `content`.
pub fn content(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("content")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// `text` with every condition that asks for a fact of [`UPCOMING_FACTS`] written as a
/// command of that name. A command counts by the same rule as the fact will: only what
/// happens after the step was opened.
fn facts_as_commands(text: &str) -> String {
    let mut text = text.to_owned();
    for (fact, _) in UPCOMING_FACTS {
        text = text.replace(
            &format!("[steps.condition]\nkind = \"{fact}\"\n"),
            &format!("[steps.condition]\nkind = \"command_ran\"\ncommand = \"{fact}\"\n"),
        );
    }
    text
}

/// `text` with `new` in place of `old`, which has to stand there exactly once.
fn replace_once(text: &str, old: &str, new: &str) -> String {
    assert_eq!(text.matches(old).count(), 1, "stands there once: {old}");
    text.replacen(old, new, 1)
}

/// The glossary that ships and the lessons as they will ship once the content of
/// `content/upcoming` has moved to its place: everything that ships now, and what waits. The
/// rules for the texts are checked on this catalog, so that a waiting text is held to them
/// like any other.
pub fn catalog_with_upcoming() -> easylabs_learn::Catalog {
    const LESSON_3: &str = "03-compare-runs.toml";
    const BEHIND: &str = "[[steps]]\nid = \"what-happened\"\n";
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("content")
        .join("lessons");
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .expect("the lessons")
        .map(|entry| {
            let name = entry.expect("a lesson").file_name();
            name.to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    let mut lessons: Vec<(String, String)> = names
        .into_iter()
        .map(|name| {
            let mut text = content(&format!("lessons/{name}"));
            if name == LESSON_3 {
                let steps = facts_as_commands(&content("upcoming/03-compare-runs.steps.toml"));
                text = replace_once(&text, BEHIND, &format!("{steps}{BEHIND}"));
            }
            (name, text)
        })
        .collect();
    let name = "07-adapt-a-model.toml";
    let text = facts_as_commands(&content(&format!("upcoming/{name}")));
    lessons.push((name.to_owned(), text));
    let lessons: Vec<(&str, &str)> = lessons
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    easylabs_learn::Catalog::from_sources(easylabs_learn::builtin_glossary_source(), &lessons)
        .unwrap_or_else(|error| panic!("{error}"))
}
