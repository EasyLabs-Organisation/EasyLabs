//! The templates: what the catalogue holds, that every template is complete in both
//! languages, and that the checker of `easylabs-api` accepts each of them as it is.

mod common;

use common::{
    examples, generators, graph_number, in_each_language, library, limits, registry, split_bytes,
};
use easylabs_api::plan_graph;
use easylabs_ir::{DatasetFormat, JsonFile, Language, check_identifier};
use easylabs_std::{Level, Library, TemplateFile, batch_types};
use std::collections::BTreeSet;

#[test]
fn the_catalogue_holds_the_templates_of_the_plan_and_more() {
    let library = library();
    let ids: Vec<&str> = library.templates().iter().map(|t| t.id()).collect();
    for wanted in [
        "simple-sentences",
        "tiny-bytes",
        "tiny-mlp",
        "tiny-transformer",
        "moe-experts",
    ] {
        assert!(ids.contains(&wanted), "{wanted} is missing from {ids:?}");
    }
    assert!(ids.len() >= 7, "{ids:?}");
    let unique: BTreeSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "an id is used twice: {ids:?}");
    for id in &ids {
        check_identifier(id, 64).unwrap();
        assert_eq!(library.template(id).unwrap().id(), *id);
    }
}

#[test]
fn no_template_asks_to_watch_a_curve_the_window_does_not_draw() {
    // A run records the training loss only. The loss on held-out data is measured after the
    // run, and the window "Try it" shows the answers of a model, also only then.
    let library = library();
    for (language, wrong, after) in [
        (
            Language::En,
            ["both curves", "side by side", "the answers to the"],
            "after the run",
        ),
        (
            Language::De,
            ["beide Kurven", "nebeneinander", "die Antworten auf die"],
            "nach dem Lauf",
        ),
    ] {
        for template in library.templates() {
            let all = format!(
                "{} {} {}",
                template.description(language),
                template.learn(language).join(" "),
                template.next_steps(language).join(" ")
            );
            for words in wrong {
                assert!(!all.contains(words), "{} {words}: {all}", template.id());
            }
        }
        for id in ["char-lm", "moe-experts"] {
            let text = library
                .template(id)
                .unwrap()
                .description(language)
                .to_owned();
            assert!(text.contains(after), "{id}: {text}");
        }
    }
}

#[test]
fn templates_can_be_listed_by_level() {
    let library = library();
    let mut seen = 0;
    for level in [Level::Beginner, Level::Intermediate, Level::Advanced] {
        let listed = library.templates_at(level);
        assert!(!listed.is_empty(), "no template at {level:?}");
        assert!(listed.iter().all(|template| template.level() == level));
        seen += listed.len();
    }
    assert_eq!(seen, library.templates().len());
    assert_eq!(
        library.template("tiny-mlp").unwrap().level(),
        Level::Beginner
    );
}

#[test]
fn an_unknown_template_is_an_error_with_a_code() {
    let error = library().template("no-such-template").err().unwrap();
    assert_eq!(error.code(), "EL-STD-001");
    assert!(error.to_string().contains("no-such-template"), "{error}");
}

#[test]
fn every_template_speaks_english_and_german() {
    for template in library().templates() {
        let id = template.id();
        for language in [Language::En, Language::De] {
            assert!(!template.title(language).trim().is_empty(), "{id}");
            assert!(!template.description(language).trim().is_empty(), "{id}");
            assert!(!template.data_origin(language).trim().is_empty(), "{id}");
            assert!(!template.learn(language).is_empty(), "{id}: what is learnt");
            assert!(
                !template.next_steps(language).is_empty(),
                "{id}: what is next"
            );
            for text in template
                .learn(language)
                .iter()
                .chain(&template.next_steps(language))
            {
                assert!(!text.trim().is_empty(), "{id}");
            }
        }
        assert_ne!(
            template.title(Language::En),
            template.title(Language::De),
            "{id}"
        );
        assert_ne!(
            template.description(Language::En),
            template.description(Language::De),
            "{id}"
        );
    }
}

#[test]
fn every_template_says_in_one_sentence_what_it_learns_and_from_what() {
    for template in library().templates() {
        let id = template.id();
        for (language, word) in [(Language::En, "Learns "), (Language::De, "Lernt ")] {
            let summary = template.summary(language);
            assert!(summary.starts_with(word), "{id}: {summary}");
            assert!(summary.ends_with('.'), "{id}: {summary}");
            assert!(!summary.contains(". "), "{id}: one sentence: {summary}");
            assert!(summary.chars().count() <= 160, "{id}: too long: {summary}");
        }
    }
}

#[test]
fn only_the_models_that_read_bytes_take_any_text() {
    let library = library();
    let own_text: Vec<&str> = library
        .templates()
        .iter()
        .filter(|template| template.takes_own_text())
        .map(|template| template.id())
        .collect();
    assert_eq!(own_text, ["simple-sentences", "tiny-bytes"]);
}

#[test]
fn the_checker_accepts_every_template_as_it_is() {
    let registry = registry();
    let limits = limits();
    for (template, language) in in_each_language(&library()) {
        let id = template.id();
        let recipe = template.recipe();
        recipe
            .check(&limits)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        let dataset = template.dataset(language);
        dataset
            .check(&limits)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        let plan = plan_graph(template.graph(), &registry, &limits, &batch_types())
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(plan.parameter_count > 0, "{id}");
        registry
            .loss(&recipe.loss)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        registry
            .optimizer(&recipe.optimizer)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        registry
            .schedule(&recipe.schedule)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(recipe.graph, "graphs/main.json", "{id}");
        assert_eq!(recipe.data, format!("data/{}.json", dataset.name), "{id}");
    }
}

#[test]
fn the_sample_data_fits_the_model_of_its_template() {
    for (template, language) in in_each_language(&library()) {
        let id = template.id();
        let dataset = template.dataset(language);
        let vocabulary = graph_number(template, "std.input_ids", "vocab");
        let context = graph_number(template, "std.input_ids", "context");
        let scores = graph_number(template, "std.head", "vocab");
        match dataset.format {
            DatasetFormat::JsonLines => {
                assert_eq!(template.vocabulary().len() as i64, vocabulary, "{id}");
                // A project gets the description of the data, not that of the template.
                assert_eq!(dataset.vocabulary, template.vocabulary(), "{id}");
            }
            DatasetFormat::Text => {
                assert!(
                    template.vocabulary().is_empty(),
                    "{id}: its tokens are bytes"
                );
                assert_eq!(vocabulary, 256, "{id}: every byte is a token");
            }
        }
        if template.classes().is_empty() {
            assert_eq!(scores, vocabulary, "{id}: the targets are tokens");
        } else {
            assert_eq!(template.classes().len() as i64, scores, "{id}");
        }
        assert_eq!(dataset.classes.len(), template.classes().len());
        dataset
            .check(&limits())
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        for split in ["train", "validation"] {
            let data = examples(template, language, split);
            assert!(data.len() >= 16, "{id}/{split}: {} examples", data.len());
            assert!(data.positions() as i64 <= context, "{id}/{split}");
            assert!(data.largest_id() < vocabulary, "{id}/{split}");
            assert!(data.largest_target() < scores, "{id}/{split}");
        }
        let train = examples(template, language, "train");
        assert!(
            train.len() >= template.recipe().batch as usize,
            "{id}: fewer examples than a batch"
        );
        let error = template.sample_data("no-such-split").err().unwrap();
        assert_eq!(error.code(), "EL-STD-002", "{id}");
    }
}

#[test]
fn every_file_a_manifest_lists_is_built_in_with_its_size_and_checksum() {
    for (template, language) in in_each_language(&library()) {
        let id = template.id();
        for split in &template.dataset(language).splits {
            let bytes = split_bytes(template, language, &split.name);
            let place = format!("{id} ({language:?}): {}", split.file);
            assert_eq!(bytes.len() as u64, split.bytes, "{place}");
            assert_eq!(generators::sha256(bytes), split.sha256, "{place}");
        }
        let paths = paths(template.files(language));
        assert!(paths.contains(&"graphs/main.json"), "{paths:?}");
        assert!(paths.contains(&"recipes/default.json"), "{paths:?}");
    }
}

/// The paths of `files` inside a project.
fn paths(files: &[TemplateFile]) -> Vec<&'static str> {
    files.iter().map(|file| file.path).collect()
}

/// The recipe, the lessons and the guides name files of a project, whatever its language is.
#[test]
fn a_project_has_the_same_files_in_every_language_and_differs_in_its_data_only() {
    for template in library().templates() {
        let id = template.id();
        let (english, german) = (template.files(Language::En), template.files(Language::De));
        assert_eq!(paths(english), paths(german), "{id}");
        for (one, other) in english.iter().zip(german) {
            let data = one.path.starts_with("data/");
            assert!(data || one.bytes == other.bytes, "{id}: {}", one.path);
        }
        // Examples are token ids, which have no language, and `sample_data` asks for none.
        assert!(template.takes_own_text() || english == german, "{id}");
    }
}

#[test]
fn the_first_template_brings_sentences_in_the_language_of_the_project() {
    let library = library();
    let first = &library.templates()[0];
    assert_eq!(first.id(), "simple-sentences");
    assert_eq!(first.level(), Level::Beginner);
    // Words every text of its language holds, and none of the other one.
    let (english, german) = (["The ", " the "], ["Der ", " einen "]);
    for (language, title, own, other) in [
        (Language::En, "Example sentences", english, german),
        (Language::De, "Beispielsätze", german, english),
    ] {
        assert_eq!(first.dataset(language).title.as_deref(), Some(title));
        assert_eq!(
            paths(first.files(language)),
            [
                "graphs/main.json",
                "recipes/default.json",
                "data/sentences.json",
                "data/sentences/train.txt",
                "data/sentences/validation.txt",
            ]
        );
        for split in ["train", "validation"] {
            let text = std::str::from_utf8(split_bytes(first, language, split)).unwrap();
            assert!(own.iter().all(|word| text.contains(word)), "{split}");
            assert!(!other.iter().any(|word| text.contains(word)), "{split}");
        }
    }
    for template in &library.templates()[1..] {
        let id = template.id();
        assert_eq!(
            template.files(Language::En),
            template.files(Language::De),
            "{id}"
        );
    }
}

#[test]
fn sample_data_is_what_its_generator_makes() {
    let library = library();
    let generated = generators::all();
    let mut made: Vec<&str> = generated.iter().map(|data| data.template).collect();
    let mut wanted: Vec<&str> = library
        .templates()
        .iter()
        .filter(|template| !template.takes_own_text())
        .map(|template| template.id())
        .collect();
    made.sort_unstable();
    wanted.sort_unstable();
    assert_eq!(made, wanted, "every template with examples has a generator");
    // The two of plain text bring their texts as they are.
    assert_eq!(generated.len() + 2, library.templates().len());
    for data in generated {
        let template = library.template(data.template).unwrap();
        let file = |path: &str| {
            template
                .files(Language::En)
                .iter()
                .find(|file| file.path == path)
                .unwrap_or_else(|| panic!("{}: {path} is missing", data.template))
                .bytes
        };
        assert_eq!(
            file("data/train.jsonl"),
            data.train.as_bytes(),
            "{}",
            data.template
        );
        assert_eq!(
            file("data/validation.jsonl"),
            data.validation.as_bytes(),
            "{}",
            data.template
        );
        let manifest = data.manifest().unwrap();
        assert_eq!(
            file(&data.manifest_path()),
            manifest.as_slice(),
            "{}",
            data.template
        );
        let dataset = template.dataset(Language::En);
        assert_eq!(dataset.to_json().unwrap(), manifest);
    }
}

#[test]
fn the_text_of_the_language_models_uses_only_their_tokens() {
    let tokens: Vec<char> = generators::LETTERS.chars().collect();
    assert!(generators::STORY.chars().all(|c| tokens.contains(&c)));
    let template = library().template("tiny-mlp").unwrap().clone();
    let vocabulary: Vec<String> = tokens.iter().map(char::to_string).collect();
    assert_eq!(template.vocabulary(), vocabulary.as_slice());
}

#[test]
fn every_template_holds_the_two_splits_the_tools_ask_for() {
    for (template, language) in in_each_language(&library()) {
        let splits: Vec<&str> = template
            .dataset(language)
            .splits
            .iter()
            .map(|split| split.name.as_str())
            .collect();
        assert_eq!(splits, ["train", "validation"], "{}", template.id());
    }
}

#[test]
fn a_template_of_plain_text_has_no_examples_and_says_so() {
    let library = library();
    let template = library.template("tiny-bytes").unwrap();
    let error = template.sample_data("train").unwrap_err();
    assert_eq!(error.code(), "EL-STD-002");
    assert!(error.to_string().contains("plain text"), "{error}");
}

#[test]
fn a_model_that_works_with_any_text_says_so_and_does_not_call_itself_the_only_one() {
    let library = library();
    for (language, says, alone) in [
        (
            Language::En,
            "any text of your own",
            ["the one", "the only"],
        ),
        (Language::De, "jedem eigenen Text", ["die eine", "einzige"]),
    ] {
        for template in library.templates() {
            let id = template.id();
            let description = template.description(language);
            let takes = template.takes_own_text();
            assert_eq!(description.contains(says), takes, "{id}: {description}");
            for words in alone {
                assert!(!takes || !description.contains(words), "{id}: {words}");
            }
        }
    }
}

#[test]
fn the_readme_says_everything_a_beginner_needs_in_the_language_asked_for() {
    for template in library().templates() {
        let id = template.id();
        for (language, other, heading) in [
            (Language::En, Language::De, "## What to try next"),
            (
                Language::De,
                Language::En,
                "## Was du als Nächstes probieren kannst",
            ),
        ] {
            let readme = template.readme(language);
            let title = format!("# {}\n", template.title(language));
            assert!(readme.starts_with(&title), "{id}: {readme}");
            assert!(readme.contains(heading), "{id}: {readme}");
            let texts = [
                template.description(language),
                template.data_origin(language),
            ];
            for text in texts
                .into_iter()
                .chain(template.learn(language))
                .chain(template.next_steps(language))
            {
                assert!(readme.contains(text), "{id}: \"{text}\" is missing");
            }
            assert!(!readme.contains(template.title(other)), "{id}: {readme}");
        }
    }
}

#[test]
fn the_built_in_library_is_the_one_that_is_loaded() {
    let builtin = Library::builtin().unwrap();
    assert_eq!(builtin, &library());
    assert!(std::ptr::eq(builtin, Library::builtin().unwrap()));
}
