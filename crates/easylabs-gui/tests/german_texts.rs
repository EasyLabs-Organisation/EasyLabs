//! The German window speaks German: every text the window can draw exists in German, no
//! German text is the English one unless it is on the list of reasoned exceptions below,
//! and the texts of the forms and diagnoses of the workbench are found by the window. In both
//! languages, a name in quotation marks is one the window shows.

use easylabs_graph_model::LOCALE_DE as GRAPH_DE;
use easylabs_gui::UiTexts;
use easylabs_i18n::{Language, Translator, language_tag};
use easylabs_workbench::{Arg, Msg, Place};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The texts of the canvas, read from its files (this crate does not depend on it).
const LOCALE_EN: &str = include_str!("../../easylabs-graph-view/locales/en.toml");
const LOCALE_DE: &str = include_str!("../../easylabs-graph-view/locales/de.toml");

/// Texts that are the same in both languages, each with the reason.
const SAME_IN_BOTH: &[(&str, &str)] = &[
    // Names: the program, the languages in their own words, file formats and units.
    ("app.name", "the name of the program"),
    ("language.en", "a language is named in its own words"),
    ("language.de", "a language is named in its own words"),
    ("shell.version", "only a placeholder and a version number"),
    // German words that are spelled as in English.
    ("pane.graph", "\"Graph\" is the German word as well"),
    ("area.start", "\"Start\" is the German word as well"),
    ("action.pause", "\"Pause\" is the German word as well"),
    (
        "profile.standard",
        "\"Standard\" is the German word as well",
    ),
    // Keys as they are printed on German keyboards.
    (
        "key_label.alt",
        "the key is labelled Alt on German keyboards",
    ),
    (
        "key_label.escape",
        "the key is labelled Esc on German keyboards",
    ),
    (
        "key_label.tab",
        "the key is labelled Tab on German keyboards",
    ),
    // The name of a program.
    (
        "shell.shell_powershell",
        "the name of the program PowerShell",
    ),
    // More German words that are spelled as in English.
    (
        "design.inspector.name",
        "\"Name\" is the German word as well",
    ),
    (
        "compare.curves.scale_linear",
        "\"Linear\" is the German word as well",
    ),
    (
        "compare.diff.param",
        "\"Parameter\" is the German word as well",
    ),
    (
        "compare.diff.section.graph",
        "\"Graph\" is the German word as well",
    ),
    (
        "compare.table.col_graph",
        "\"Graph\" is the German word as well",
    ),
    (
        "compare.diff.section.training",
        "\"Training\" is the German word as well",
    ),
    (
        "shell.training_percent",
        "\"Training\" is the German word as well",
    ),
    (
        "data.detail.format",
        "\"Format\" is the German word as well",
    ),
    // Terms the German texts use throughout, as in the error explanations.
    (
        "export.checkpoint",
        "the German texts say \"Checkpoint\" throughout",
    ),
    (
        "train.words.checkpoint",
        "the German texts say \"Checkpoint\" throughout",
    ),
    (
        "compare.table.col_checkpoint",
        "the German texts say \"Checkpoint\" throughout",
    ),
    (
        "train.words.batch",
        "the German texts say \"Batch\" throughout, as in \"Batchgröße\"",
    ),
    (
        "media.window.videos",
        "\"Videos\" is the German word as well",
    ),
    (
        "update.title",
        "the German texts say \"Updates\" throughout, as in \"Nach Updates suchen\"",
    ),
    (
        "update.section",
        "the German texts say \"Updates\" throughout, as in \"Nach Updates suchen\"",
    ),
    (
        "first_start.updates_name",
        "the German texts say \"Updates\" throughout, as in \"Nach Updates suchen\"",
    ),
    (
        "library_kind.tokenizer",
        "the German texts say \"Tokenizer\" throughout, as in the error explanations",
    ),
    (
        "about.repository",
        "\"Repository\" is the German word as well",
    ),
    // The names of the flat view and the view in space.
    ("design.view.flat", "\"2D\" is written the same in German"),
    ("design.view.space", "\"3D\" is written the same in German"),
    (
        "try_out.percent",
        "only a number and the percent sign, written with a space in both",
    ),
];

/// Every key of `translator` with its text, plural texts in the form for two.
fn all_texts(translator: &Translator<'_>) -> BTreeMap<String, String> {
    let mut texts: BTreeMap<String, String> = translator
        .keys()
        .map(|key| (key.to_owned(), translator.text(key)))
        .collect();
    for key in translator.plural_keys() {
        texts.insert(key.to_owned(), translator.plural(key, 2, &[]));
    }
    texts
}

/// The texts of a flat file of the canvas: `"key" = "text"` on each line.
fn flat(file: &str) -> BTreeMap<String, String> {
    file.lines()
        .filter_map(|line| {
            let (key, text) = line.split_once(" = ")?;
            let key = key.trim().strip_prefix('"')?.strip_suffix('"')?;
            Some((key.to_owned(), text.trim().trim_matches('"').to_owned()))
        })
        .collect()
}

/// Whether a text says nothing that needs translating: no letters outside placeholders.
fn wordless(text: &str) -> bool {
    let mut inside = false;
    !text.chars().any(|c| {
        match c {
            '{' | '[' => inside = true,
            '}' | ']' => inside = false,
            _ => {}
        }
        !inside && c.is_alphabetic()
    })
}

fn compare(
    catalog: &str,
    english: &BTreeMap<String, String>,
    german: &BTreeMap<String, String>,
    found: &mut Vec<String>,
) {
    for (key, text) in english {
        let Some(translated) = german.get(key) else {
            found.push(format!("{catalog}: {key} has no German text"));
            continue;
        };
        let excused = SAME_IN_BOTH.iter().any(|(same, _)| same == key);
        if translated == text && !excused && !wordless(text) && !key.starts_with("error.") {
            found.push(format!("{catalog}: {key} is English in German: {text:?}"));
        }
    }
}

#[test]
fn every_text_of_the_window_is_german_in_the_german_window() {
    let english = UiTexts::new(Language::En).unwrap();
    let german = UiTexts::new(Language::De).unwrap();
    let mut found = Vec::new();
    compare(
        "window",
        &all_texts(english.shell()),
        &all_texts(german.shell()),
        &mut found,
    );
    compare(
        "actions",
        &all_texts(english.actions()),
        &all_texts(german.actions()),
        &mut found,
    );
    compare(
        "general",
        &all_texts(english.general()),
        &all_texts(german.general()),
        &mut found,
    );
    compare("canvas", &flat(LOCALE_EN), &flat(LOCALE_DE), &mut found);
    assert!(
        found.is_empty(),
        "{} texts:\n{}",
        found.len(),
        found.join("\n")
    );
}

#[test]
fn the_texts_of_forms_and_diagnoses_are_found_by_the_window() {
    let german = UiTexts::new(Language::De).unwrap();
    for message in [
        Msg::new("form.param.not_a_number").with("text", Arg::Text("x".to_owned())),
        Msg::new("form.recipe.at_least_one"),
        Msg::new("run_summary.no_steps"),
        Msg::new("diag.place.file"),
        Msg::new("error.EL-WB-001.what"),
    ] {
        let text = german.msg(&message);
        assert!(!text.contains("[missing"), "{}: {text}", message.key());
    }
}

/// The files with code in `folder` and below it.
fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files
}

/// The name of a background task stands in the status bar while the task runs. Without a text the
/// mark of a missing one would stand there.
#[test]
fn every_message_the_window_names_has_a_text() {
    let texts = [Language::En, Language::De].map(|language| UiTexts::new(language).unwrap());
    let mut keys = Vec::new();
    for file in rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
        let code = fs::read_to_string(&file).unwrap();
        let named = code.split("Msg::new(\"").skip(1);
        keys.extend(named.filter_map(|rest| Some(rest.split_once('"')?.0.to_owned())));
    }
    // A key has its table before a dot. The texts of the canvas are looked up elsewhere.
    keys.retain(|key| key.contains('.') && !key.starts_with("graph_view."));
    assert!(keys.len() > 50, "the tasks are found: {keys:?}");
    keys.retain(|key| {
        let message = Msg::new(key.clone());
        let missing = |texts: &UiTexts| texts.msg(&message).contains("[missing text");
        texts.iter().any(missing)
    });
    assert!(keys.is_empty(), "without a text: {keys:?}");
}

#[test]
fn a_place_without_a_part_is_not_called_a_run() {
    let german = UiTexts::new(Language::De).unwrap();
    let general = german.msg(&Place::General.label());
    let job = german.msg(&Place::Job.label());
    assert_ne!(general, job);
    assert!(!general.contains("[missing"), "{general}");
}

#[test]
fn a_stopped_task_does_not_promise_untouched_files() {
    for language in [Language::En, Language::De] {
        let texts = UiTexts::new(language).unwrap();
        let why = texts.msg(&Msg::new("error.EL-WB-001.why"));
        assert!(!why.contains("not changed"), "{why}");
        assert!(!why.contains("nicht verändert"), "{why}");
    }
}

/// Whether `text` addresses the reader with "Sie": a form of "Sie" or "Ihr" written with a
/// capital inside a sentence. At the start of a sentence "Sie" means "she", "it" or "they".
fn polite(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.iter().enumerate().any(|(index, word)| {
        let bare = word.trim_matches(|c: char| !c.is_alphabetic());
        let polite_word = matches!(
            bare,
            "Sie" | "Ihr" | "Ihre" | "Ihren" | "Ihrem" | "Ihrer" | "Ihnen"
        );
        let starts_sentence = index == 0
            || words[index - 1].ends_with(['.', '!', '?', ':', '„', '“'])
            || word.starts_with(['„', '“', '"']);
        polite_word && !starts_sentence
    })
}

#[test]
fn german_texts_say_du() {
    let german = UiTexts::new(Language::De).unwrap();
    let mut found = Vec::new();
    for translator in [german.shell(), german.actions(), german.general()] {
        for (key, text) in all_texts(translator) {
            if polite(&text) {
                found.push(format!("{key}: {text}"));
            }
        }
    }
    for (key, text) in flat(LOCALE_DE) {
        if polite(&text) {
            found.push(format!("{key}: {text}"));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert!(polite("Bitte geben Sie den Pfad ein."));
    assert!(!polite("Leg die Datei beiseite. Sie bleibt liegen."));
}

/// A block has an "Eingang". An "Eingabe" is what a person gives the model to read, and the English
/// word stands nowhere: whoever meets three words looks for three things.
#[test]
fn what_goes_into_a_block_has_one_german_name() {
    let german = UiTexts::new(Language::De).unwrap();
    let mut found = Vec::new();
    let mut look = |key: &str, text: &str, at_a_block: bool| {
        let mut words = text.split(|c: char| !c.is_alphanumeric() && c != '_');
        let wrong = |word: &str| match word {
            "Input" | "Inputs" => true,
            "Eingabe" | "Eingaben" => at_a_block,
            _ => false,
        };
        if words.any(wrong) {
            found.push(format!("{key}: {text}"));
        }
    };
    for (key, text) in flat(LOCALE_DE).into_iter().chain(flat(GRAPH_DE)) {
        look(&key, &text, true);
    }
    for translator in [german.shell(), german.actions(), german.general()] {
        for (key, text) in all_texts(translator) {
            // How much a model reads at once is about what a person gives it.
            let of_the_model = key == "design.param.context";
            look(&key, &text, key.starts_with("design.") && !of_the_model);
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_kinds_of_values_are_words_of_the_language() {
    let german = UiTexts::new(Language::De).unwrap();
    let message = Msg::new("form.param.wrong_kind")
        .with("found", Arg::Word("form.kind.text".into()))
        .with("expected", Arg::Word("form.kind.int".into()));
    let text = german.msg(&message);
    assert!(
        text.contains("„Text“") && text.contains("„ganze Zahl“"),
        "{text}"
    );
}

/// The files with the texts of the window, in English and in German.
const TEXT_FILES: [(&str, &str); 10] = [
    (
        include_str!("../locales/shell.en.toml"),
        include_str!("../locales/shell.de.toml"),
    ),
    (
        include_str!("../locales/library.en.toml"),
        include_str!("../locales/library.de.toml"),
    ),
    (
        include_str!("../locales/old_project.en.toml"),
        include_str!("../locales/old_project.de.toml"),
    ),
    (
        include_str!("../../easylabs-i18n/locales/en.toml"),
        include_str!("../../easylabs-i18n/locales/de.toml"),
    ),
    (
        include_str!("../../easylabs-workbench/locales/actions.en.toml"),
        include_str!("../../easylabs-workbench/locales/actions.de.toml"),
    ),
    (
        include_str!("../../easylabs-workbench/locales/diagnostics.en.toml"),
        include_str!("../../easylabs-workbench/locales/diagnostics.de.toml"),
    ),
    (
        include_str!("../../easylabs-workbench/locales/forms.en.toml"),
        include_str!("../../easylabs-workbench/locales/forms.de.toml"),
    ),
    (LOCALE_EN, LOCALE_DE),
    (
        include_str!("../../easylabs-graph-view/locales/space.en.toml"),
        include_str!("../../easylabs-graph-view/locales/space.de.toml"),
    ),
    (
        include_str!("../../easylabs-graph-model/locales/en.toml"),
        include_str!("../../easylabs-graph-model/locales/de.toml"),
    ),
];

/// Names in quotation marks that are none of the window, each with what they are.
const NOT_OF_THE_WINDOW: &[(&str, &str)] = &[
    ("Controlled folder access", "a setting of Windows"),
    ("Überwachte Ordnerzugriff", "a setting of Windows"),
    ("Extract All...", "an entry of a menu of Windows"),
    ("Alle extrahieren...", "an entry of a menu of Windows"),
    ("Properties", "an entry of a menu of Windows"),
    ("Eigenschaften", "an entry of a menu of Windows"),
    ("Read-only", "a tick in the properties of a file in Windows"),
    (
        "Schreibgeschützt",
        "a tick in the properties of a file in Windows",
    ),
    ("Program Files", "a folder of Windows"),
    ("Programme", "a folder of Windows and of macOS"),
    ("Applications", "a folder of macOS"),
    ("Replace", "an answer in a question of macOS"),
    ("Ersetzen", "an answer in a question of macOS"),
    ("Privacy & Security", "a part of the settings of macOS"),
    (
        "Datenschutz & Sicherheit",
        "a part of the settings of macOS",
    ),
    ("App Management", "a part of the settings of macOS"),
    ("App-Verwaltung", "a part of the settings of macOS"),
    ("Desktop", "a folder of Windows"),
    ("Dokumente", "a folder of Windows"),
    ("Schreibtisch", "a folder of macOS"),
    ("Third-party apps", "a part of a Google account"),
    ("Drittanbieter-Apps", "a part of a Google account"),
    ("UTF-8", "an encoding, as editors name it"),
    ("UTF-8 without BOM", "an encoding, as editors name it"),
    ("UTF-8 ohne BOM", "an encoding, as editors name it"),
    ("Ctrl+Shift+S", "keys as a file writes them"),
    ("LikeReference", "a value as a file writes it"),
    ("Refuse", "a value as a file writes it"),
    ("ReLU", "a value as a graph writes it"),
    ("Infinite", "a word for a number"),
    ("Mittelwert ± x", "a way to write two numbers"),
    ("Direct Preference Optimization", "the name of a method"),
    ("Label", "the usual word for what is called otherwise here"),
    ("Katze", "an example of a folder"),
    ("What is this?", "a question the glossary answers"),
    ("Was ist das?", "a question the glossary answers"),
];

/// Every text of a file of texts with its key. The files hold one text on each line.
fn keyed(file: &str) -> Vec<(String, String)> {
    let mut table = "";
    let mut texts = Vec::new();
    for line in file.lines().filter(|line| !line.starts_with('#')) {
        if let Some(name) = line.strip_prefix('[') {
            table = name.trim_end_matches(']');
        } else if let Some((key, text)) = line.split_once(" = ") {
            let text = text
                .strip_prefix('"')
                .and_then(|text| text.strip_suffix('"'));
            let text = text.unwrap_or_default().replace("\\\"", "\"");
            texts.push((format!("{table}.{key}"), text));
        }
    }
    texts
}

/// The titles of the blocks and of the templates, which stand in files of their own.
fn titles(language: Language) -> Vec<String> {
    let read = |file: &Path| -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap()
    };
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-std");
    let tag = language_tag(language);
    let blocks = read(&folder.join(format!("texts/blocks.{tag}.json")));
    let blocks = blocks["blocks"].as_array().unwrap();
    let mut titles: Vec<String> = blocks
        .iter()
        .map(|block| block["title"].as_str().unwrap().to_owned())
        .collect();
    for template in fs::read_dir(folder.join("templates")).unwrap() {
        let template = read(&template.unwrap().path().join("template.json"));
        titles.push(template["title"][tag].as_str().unwrap().to_owned());
    }
    titles
}

/// The names in quotation marks in `text`, without the dots of a button that asks for more.
/// What is short or begins small is a sign, a word or a value, and what is filled in later
/// cannot be looked up here.
fn named(text: &str, language: Language) -> Vec<&str> {
    let (open, close) = match language {
        Language::En => ('“', '”'),
        Language::De => ('„', '“'),
    };
    text.split(open)
        .skip(1)
        .filter_map(|rest| rest.split_once(close))
        .map(|(name, _)| name.trim_end_matches('…').trim_end())
        .filter(|name| name.starts_with(char::is_uppercase) && name.chars().count() > 3)
        .filter(|name| !name.contains('{'))
        .collect()
}

/// `text` with a `#` for every number and for every value that is filled in: "Repeat with 3
/// seeds" names what "Repeat with {count} seeds" shows.
fn shape(text: &str) -> String {
    let mut shape = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '{' => {
                inside = true;
                shape.push('#');
            }
            '}' => inside = false,
            _ if inside => {}
            '0'..='9' if shape.ends_with('#') => {}
            '0'..='9' => shape.push('#'),
            _ => shape.push(c),
        }
    }
    shape
}

/// Whether `shown` is what `name` names: the whole text, or its beginning up to a sign that
/// sets the rest apart, as in "Kind of training: {kind}".
fn shows(shown: &str, name: &str) -> bool {
    shown.strip_prefix(name).is_some_and(|rest| {
        rest.is_empty()
            || name.ends_with('?')
            || rest.starts_with([':', '.', '…'])
            || rest.starts_with(" …")
            || rest.starts_with(" (")
    })
}

/// A name in quotation marks is a signpost: whoever reads it looks for exactly that. One the
/// window shows under another name leads nowhere.
#[test]
fn a_name_in_quotation_marks_is_one_the_window_shows() {
    let mut elsewhere = BTreeSet::new();
    let mut lost = Vec::new();
    for language in [Language::En, Language::De] {
        let texts: Vec<(String, String)> = TEXT_FILES
            .iter()
            .flat_map(|(english, german)| match language {
                Language::En => keyed(english),
                Language::De => keyed(german),
            })
            .collect();
        let shown: Vec<String> = titles(language)
            .iter()
            .chain(texts.iter().map(|(_, text)| text))
            .map(|text| shape(text))
            .collect();
        let mut found = BTreeSet::new();
        for (key, text) in &texts {
            for name in named(text, language) {
                let looked_for = shape(name);
                if shown.iter().any(|shown| shows(shown, &looked_for)) {
                    found.insert(name);
                } else if NOT_OF_THE_WINDOW.iter().any(|(other, _)| *other == name) {
                    elsewhere.insert(name.to_owned());
                } else {
                    lost.push(format!("{key} ({language:?}): {name}"));
                }
            }
        }
        assert!(found.len() > 50, "the names are found: {found:?}");
    }
    assert!(lost.is_empty(), "not in the window:\n{}", lost.join("\n"));
    let idle: Vec<&str> = NOT_OF_THE_WINDOW
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !elsewhere.contains(*name))
        .collect();
    assert!(idle.is_empty(), "no text names these any more: {idle:?}");
    assert!(shows("Kind of training: #", "Kind of training"));
    assert!(!shows("Kind of training: #", "Kind"));
}

#[test]
fn a_group_is_not_called_a_group_twice() {
    let flat_de = flat(LOCALE_DE);
    let flat_en = flat(LOCALE_EN);
    for (texts, word) in [(&flat_de, "Gruppe"), (&flat_en, "Group")] {
        let title = texts["graph_view.group.default_title"].replace("{number}", "1");
        for key in [
            "graph_view.group.open.other",
            "graph_view.group.collapsed.other",
        ] {
            let label = texts[key].replace("{title}", &title);
            assert!(!label.contains(&format!("{word} {word}")), "{label}");
        }
    }
}
