//! The lessons use the words that stand in the window.

mod common;

use common::{all_texts, catalog_with_upcoming, detail, step_text};
use easylabs_learn::{Catalog, Language};
use std::{fs, path::Path};

/// The inspector of the area Design calls the folded part "More settings" / "Weitere
/// Einstellungen", so no lesson sends the reader to "Advanced" / "Erweitert".
#[test]
fn the_folded_settings_are_called_what_the_window_calls_them() {
    let catalog = Catalog::builtin().unwrap();
    let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-gui/locales");
    let mut wrong = Vec::new();
    for (language, file, quoted) in [
        (Language::En, "shell.en.toml", "\"Advanced\""),
        (Language::De, "shell.de.toml", "„Erweitert“"),
    ] {
        let texts: toml::Table = fs::read_to_string(locales.join(file))
            .unwrap()
            .parse()
            .unwrap();
        let label = texts["design"]["inspector"]["step_advanced"]
            .as_str()
            .unwrap();
        for (place, text) in all_texts(&catalog) {
            if text.get(language).contains(quoted) && !quoted.contains(label) {
                wrong.push(format!("{place}: {quoted}, the window says \"{label}\""));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Where a person chooses what a run starts from is named as the window names it.
#[test]
fn the_choice_of_the_start_is_called_what_the_window_calls_it() {
    let catalog = Catalog::builtin().unwrap();
    let entry = catalog.glossary().entry("start-weights").unwrap();
    for language in [Language::En, Language::De] {
        let question = WindowTexts::read(language).name("areas:start_weights.now");
        assert!(entry.detail.get(language).contains(&question), "{question}");
    }
}

/// The project of a template brings a README that says what to try next. It sends the reader to
/// buttons and settings of the window, so it calls them what the window calls them.
#[test]
fn the_tips_of_the_templates_name_what_the_window_shows() {
    let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-std/templates");
    let own_text = &["areas:train_data.title", "areas:train_data.add"][..];
    let router = &[
        "shell:design.param.top_k",
        "shell:design.param.renormalize",
        "shell:design.inspector.step_advanced",
        "shell:design.param.ratio",
    ];
    for (template, names) in [
        ("simple-sentences", own_text),
        ("tiny-bytes", own_text),
        ("tiny-transformer", &["shell:design.param.heads"]),
        ("moe-experts", router),
    ] {
        let file = templates.join(template).join("template.json");
        let texts: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        for (language, tag) in [(Language::En, "en"), (Language::De, "de")] {
            let tips = texts["next"].as_array().unwrap();
            let tips: Vec<&str> = tips.iter().map(|tip| tip[tag].as_str().unwrap()).collect();
            let window = WindowTexts::read(language);
            for key in names {
                let name = match language {
                    Language::En => format!("\"{}\"", window.name(key)),
                    Language::De => format!("„{}“", window.name(key)),
                };
                let named = tips.iter().any(|tip| tip.contains(&name));
                assert!(named, "{template}: {key}: {name}: {tips:?}");
            }
        }
    }
}

/// The title of the built-in block `id`, as the lists of the recipe show it.
fn block_title(id: &str, language: Language) -> String {
    let file = match language {
        Language::En => "blocks.en.json",
        Language::De => "blocks.de.json",
    };
    let texts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-std/texts");
    let texts: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(texts.join(file)).unwrap()).unwrap();
    let mut blocks = texts["blocks"].as_array().unwrap().iter();
    let block = blocks.find(|block| block["id"] == id).unwrap();
    block["title"].as_str().unwrap().to_owned()
}

/// The recipe lists its blocks by their titles. A step that sends the reader to one of them calls
/// it so: the loss that comes with EasyLabs, the blocks the reader makes in the lesson, and the
/// variant of one, which has the title of the original with a word behind it.
#[test]
fn the_steps_call_the_blocks_of_the_recipe_by_their_titles() {
    let catalog = catalog_with_upcoming();
    for language in [Language::En, Language::De] {
        // The step says what to call the block that is made in it.
        let call = match language {
            Language::En => "the block `",
            Language::De => "den Baustein `",
        };
        let called = |lesson: &str, step: &str| {
            let text = step_text(&catalog, lesson, step, language);
            let (_, name) = text.split_once(call).unwrap();
            name.split_once('`').unwrap().0.to_owned()
        };
        let built_in = block_title("std.cross_entropy", language);
        let own_loss = called("own-loss", "text-loss");
        let own_schedule = called("your-own-block", "own-formula");
        let variant = format!("{own_schedule} (variant)");
        for (lesson, step, title) in [
            ("own-loss", "cross-entropy", &built_in),
            ("own-loss", "use-it", &built_in),
            ("own-loss", "text-run", &built_in),
            ("own-loss", "text-run", &own_loss),
            ("your-own-block", "baseline", &own_schedule),
            ("your-own-block", "run", &variant),
        ] {
            let text = step_text(&catalog, lesson, step, language);
            assert!(text.contains(&format!("*{title}*")), "{title}: {text}");
        }
    }
}

/// So does the tip of a template that has the reader choose other blocks.
#[test]
fn the_tip_to_choose_other_blocks_calls_them_by_their_titles() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../easylabs-std/templates/signal-classifier/template.json");
    let texts: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let tips = texts["next"].as_array().unwrap();
    for id in ["std.sgd", "std.constant"] {
        let english = format!("\"{}\"", block_title(id, Language::En));
        let german = format!("„{}“", block_title(id, Language::De));
        for (tag, name) in [("en", english), ("de", german)] {
            let named = tips
                .iter()
                .any(|tip| tip[tag].as_str().unwrap().contains(&name));
            assert!(named, "{name}: {tips:?}");
        }
    }
}

/// The step that tries the first own loss in a recipe names the folded part, the list and the
/// mark of a loss that does not suit the data as the area Train shows them.
#[test]
fn the_step_that_tries_a_loss_uses_the_words_of_the_recipe() {
    let catalog = catalog_with_upcoming();
    let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-i18n/locales");
    for (language, file) in [(Language::En, "en.toml"), (Language::De, "de.toml")] {
        let texts: toml::Table = fs::read_to_string(locales.join(file))
            .unwrap()
            .parse()
            .unwrap();
        let folded = texts["train"]["recipe"]["advanced"].as_str().unwrap();
        let list = texts["train"]["block"]["loss"].as_str().unwrap();
        // "{block} (does not suit the data)": the words in the brackets are the mark.
        let mark = texts["train_loss"]["in_list"].as_str().unwrap();
        let (_, mark) = mark.split_once('(').unwrap();
        let mark = mark.strip_suffix(')').unwrap().to_owned();
        let step = step_text(&catalog, "own-loss", "use-it", language);
        for words in [format!("*{folded}*"), format!("*{list}*"), mark] {
            assert!(step.contains(&words), "{language:?}: {words}: {step}");
        }
    }
}

/// The step that adds a text names the button that adds it, and the parts the text gets.
#[test]
fn the_step_that_adds_a_text_names_the_button_and_the_parts() {
    let catalog = catalog_with_upcoming();
    let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-i18n/locales");
    for (language, file) in [(Language::En, "en.toml"), (Language::De, "de.toml")] {
        let texts: toml::Table = fs::read_to_string(locales.join(file))
            .unwrap()
            .parse()
            .unwrap();
        let button = texts["data"]["list"]["add_file"].as_str().unwrap();
        let part = |name: &str| format!("*{}*", texts["data"]["part"][name].as_str().unwrap());
        let step = step_text(&catalog, "compare-runs", "unseen-text", language);
        for word in [button, &part("learn"), &part("check")] {
            assert!(step.contains(word), "{language:?}: {word}: {step}");
        }
    }
}

/// The first lesson names the buttons that make a model, take a project that is there and start a
/// run. The second sends the reader to the unseen data, and three lessons send them to the table
/// of the runs: each names what the window shows there.
#[test]
fn the_steps_name_the_buttons_and_the_table_they_send_to() {
    let catalog = Catalog::builtin().unwrap();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let texts = |file: &str| -> toml::Table {
        fs::read_to_string(crates.join(file))
            .unwrap()
            .parse()
            .unwrap()
    };
    for (language, tag) in [(Language::En, "en"), (Language::De, "de")] {
        let shell = texts(&format!("easylabs-gui/locales/shell.{tag}.toml"));
        let areas = texts(&format!("easylabs-i18n/locales/{tag}.toml"));
        let make_model = shell["lesson"]["make_model"].as_str().unwrap();
        let take_project = shell["lesson"]["take_project"].as_str().unwrap();
        let start_run = areas["train"]["recipe"]["start"].as_str().unwrap();
        for (id, button) in [
            ("start", make_model),
            ("start", take_project),
            ("train", start_run),
        ] {
            let step = step_text(&catalog, "first-model", id, language);
            assert!(step.contains(&format!("**{button}**")), "{id}: {step}");
        }
        let hold_out = areas["data"]["hold_out"]["start"].as_str().unwrap();
        let step = step_text(&catalog, "loss-curve", "splits", language);
        assert!(step.contains(&format!("**{hold_out}**")), "{step}");
        let table = shell["pane"]["run_table"].as_str().unwrap();
        for (lesson, id) in [
            ("compare-runs", "compare"),
            ("insert-a-node", "compare-baseline"),
            ("your-own-block", "compare"),
        ] {
            let step = step_text(&catalog, lesson, id, language);
            assert!(step.contains(&format!("*{table}*")), "{lesson}: {step}");
        }
    }
}

/// The texts of the window in one language, by the name of their file in [`NAMED`].
struct WindowTexts([(&'static str, toml::Table); 3]);

impl WindowTexts {
    fn read(language: Language) -> Self {
        let tag = match language {
            Language::En => "en",
            Language::De => "de",
        };
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let read = |file: String| -> toml::Table {
            fs::read_to_string(crates.join(file))
                .unwrap()
                .parse()
                .unwrap()
        };
        Self([
            (
                "shell",
                read(format!("easylabs-gui/locales/shell.{tag}.toml")),
            ),
            ("areas", read(format!("easylabs-i18n/locales/{tag}.toml"))),
            (
                "library",
                read(format!("easylabs-gui/locales/library.{tag}.toml")),
            ),
        ])
    }

    /// The name behind `key`, a file and the path in it, as a text quotes it: a number of seeds
    /// is three, and a line that ends in what is chosen now is called by what stands before that,
    /// a question by the question alone.
    fn name(&self, key: &str) -> String {
        let (file, path) = key.split_once(':').unwrap();
        let (_, texts) = self.0.iter().find(|(name, _)| *name == file).unwrap();
        let mut path = path.split('.');
        let first = &texts[path.next().unwrap()];
        let text = path.fold(first, |found, part| &found[part]);
        let text = text
            .as_str()
            .unwrap_or_else(|| panic!("{key} is no text"))
            .replace("{count}", "3");
        let name = text.split(": {").next().unwrap();
        match name.split_once('?') {
            Some((question, _)) => format!("{question}?"),
            None => name.to_owned(),
        }
    }
}

/// The lesson, its step, and the names on the window to which that step sends its reader.
const NAMED: &[(&str, &str, &[&str])] = &[
    ("first-model", "start", &["shell:templates.train_now"]),
    (
        "first-model",
        "train",
        &["areas:train.run.pause", "areas:train.run.resume"],
    ),
    (
        "first-model",
        "try-out",
        &[
            "areas:window.try_out",
            "shell:try_out.ask",
            "shell:try_out.input.label",
        ],
    ),
    (
        "first-model",
        "try-it-yourself",
        &["areas:train.recipe.more", "areas:train.recipe.advanced"],
    ),
    ("loss-curve", "whole-curve", &["shell:pane.job_list"]),
    ("loss-curve", "vocabulary", &["shell:design.param.vocab"]),
    (
        "loss-curve",
        "validation-line",
        &["areas:train.run.evaluate", "areas:train.run.try_out"],
    ),
    (
        "loss-curve",
        "splits",
        &[
            "areas:data.hold_out.title",
            "areas:data.part.learn",
            "areas:data.part.check",
        ],
    ),
    (
        "compare-runs",
        "recipe",
        &[
            "areas:train.recipe.basics",
            "areas:train.recipe.more",
            "areas:train.recipe.advanced",
        ],
    ),
    (
        "compare-runs",
        "compare",
        &["areas:compare.result.open", "areas:compare.diff.title"],
    ),
    (
        "compare-runs",
        "several-seeds",
        &[
            "areas:train.recipe.more",
            "areas:seed_group.window.title",
            "areas:seed_group.window.repeat",
            "areas:seed_group.window.count",
        ],
    ),
    (
        "compare-runs",
        "evaluate",
        &[
            "areas:compare.table.more",
            "areas:evaluate.open",
            "areas:evaluate.of_groups",
        ],
    ),
    (
        "compare-runs",
        "what-happened",
        &["areas:train.recipe.more", "areas:seed_group.window.repeat"],
    ),
    (
        "insert-a-node",
        "shapes",
        &["shell:design.inspector.details"],
    ),
    (
        "insert-a-node",
        "insert",
        &["shell:design.inspector.inputs"],
    ),
    (
        "insert-a-node",
        "settings",
        &[
            "shell:design.param.width",
            "shell:design.inspector.step_advanced",
            "shell:design.param.bias",
        ],
    ),
    (
        "insert-a-node",
        "short-run",
        &["areas:train.recipe.save_and_start"],
    ),
    (
        "insert-a-node",
        "break-it",
        &[
            "shell:design.inspector.inputs",
            "shell:design.param.width",
            "shell:design.toolbar.show_problem",
            "areas:error_part.details",
        ],
    ),
    (
        "insert-a-node",
        "activation",
        &["shell:design.inspector.inputs"],
    ),
    (
        "insert-a-node",
        "what-happened",
        &[
            "shell:design.param.width",
            "shell:design.param.vocab",
            "shell:design.param.heads",
        ],
    ),
    (
        "insert-a-node",
        "try-it-yourself",
        &["shell:design.param.width"],
    ),
    (
        "own-loss",
        "cross-entropy",
        &[
            "areas:train.recipe.more",
            "areas:train.recipe.advanced",
            "areas:train.block.loss",
        ],
    ),
    (
        "own-loss",
        "create",
        &[
            "library:new_block.button",
            "library:new_block.loss.title",
            "shell:naming.make",
        ],
    ),
    ("own-loss", "mistakes", &["library:blocks.open_editor"]),
    (
        "own-loss",
        "text-loss",
        &["library:new_block.button", "shell:naming.make"],
    ),
    ("own-loss", "text-run", &["areas:train.block.loss"]),
    (
        "your-own-block",
        "find",
        &[
            "shell:design.blocks.filter_all",
            "shell:design.tag.rust",
            "shell:design.tag.formula",
            "shell:design.tag.script",
            "shell:design.blocks.group_own",
        ],
    ),
    (
        "your-own-block",
        "own-formula",
        &[
            "library:new_block.button",
            "library:new_block.schedule.title",
            "shell:naming.make",
        ],
    ),
    (
        "your-own-block",
        "baseline",
        &[
            "areas:train.recipe.more",
            "areas:train.recipe.advanced",
            "areas:train.block.schedule",
        ],
    ),
    (
        "your-own-block",
        "variant",
        &["shell:design.inspector.step_source"],
    ),
    ("your-own-block", "change", &["library:blocks.open_editor"]),
    ("your-own-block", "run", &["areas:train.block.schedule"]),
    ("your-own-block", "compare", &["areas:compare.diff.title"]),
    (
        "your-own-block",
        "try-it-yourself",
        &["shell:pane.job_list"],
    ),
    (
        "adapt-a-model",
        "whole-model",
        &[
            "areas:train.recipe.more",
            "areas:start_weights.now",
            "areas:start_weights.run",
            "areas:train_kind.now",
            "areas:train_kind.plain",
        ],
    ),
    (
        "adapt-a-model",
        "with-lora",
        &[
            "areas:start_weights.now",
            "areas:train_kind.now",
            "areas:train_kind.lora",
            "areas:lora.all_linear",
        ],
    ),
    ("adapt-a-model", "export", &["areas:export.window.start"]),
];

/// A step that sends its reader to a button, a field or a part of the window calls it what the
/// window calls it.
#[test]
fn the_steps_call_the_window_by_its_names() {
    let catalog = catalog_with_upcoming();
    let mut wrong = Vec::new();
    for language in [Language::En, Language::De] {
        let window = WindowTexts::read(language);
        for (lesson, step, keys) in NAMED {
            let text = step_text(&catalog, lesson, step, language);
            for key in *keys {
                let name = window.name(key);
                if !text.contains(&format!("*{name}*")) {
                    wrong.push(format!("{lesson} {step} {language:?}: {name}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The list of blocks in the area Design holds the layers alone, and the line that filters it comes
/// with the first layer of the project. A loss or a schedule brings none, so the step that names
/// the filters promises them to layers.
#[test]
fn the_filters_of_the_list_of_blocks_are_promised_to_layers() {
    let catalog = Catalog::builtin().unwrap();
    for (language, layers) in [
        (Language::En, "layers of its own"),
        (Language::De, "eigene Schichten"),
    ] {
        let filter = WindowTexts::read(language).name("shell:design.tag.formula");
        let step = step_text(&catalog, "your-own-block", "find", language);
        let promise = step
            .split(". ")
            .find(|sentence| sentence.contains(&format!("*{filter}*")))
            .unwrap();
        assert!(promise.contains(layers), "{language:?}: {promise}");
    }
}

/// So do the way to the project of the lesson on inserting a node, and the glossary.
#[test]
fn a_way_to_a_project_and_the_glossary_call_the_window_by_its_names() {
    let catalog = Catalog::builtin().unwrap();
    let lesson = catalog.lesson("insert-a-node").unwrap();
    for language in [Language::En, Language::De] {
        let window = WindowTexts::read(language);
        let needs = lesson.needs.get(language);
        for key in ["shell:templates.title", "shell:naming.make"] {
            let name = window.name(key);
            assert!(needs.contains(&format!("**{name}**")), "{name}: {needs}");
        }
        for (entry, key) in [
            ("output-head", "shell:design.param.vocab"),
            ("split", "areas:train.run.evaluate"),
            ("validation", "shell:setting.arrangement_expert"),
            ("start-weights", "areas:start_weights.now"),
            ("export", "areas:export.window.start"),
            ("block", "library:new_block.button"),
            ("block", "library:blocks.open_editor"),
        ] {
            let text = detail(&catalog, entry, language);
            let name = window.name(key);
            let quoted = match language {
                Language::En => format!("“{name}”"),
                Language::De => format!("„{name}“"),
            };
            assert!(text.contains(&quoted), "{entry}: {quoted}: {text}");
        }
    }
}

/// The choice of the layout is folded away in the menu "View". Whatever sends the reader to it, in
/// the window and in the glossary, names the line that opens it.
#[test]
fn whatever_sends_to_the_free_layout_names_the_line_it_is_folded_under() {
    let glossary = Catalog::builtin().unwrap();
    let locales = Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-i18n/locales");
    for (language, file) in [(Language::En, "en.toml"), (Language::De, "de.toml")] {
        let window = WindowTexts::read(language);
        let [layout, line] =
            ["shell:setting.arrangement_expert", "shell:view.more"].map(|key| window.name(key));
        let texts = fs::read_to_string(locales.join(file)).unwrap();
        let entry = detail(&glossary, "validation", language);
        let sent: Vec<&str> = texts
            .lines()
            .chain([entry])
            .filter(|text| text.contains(&layout))
            .collect();
        assert!(sent.len() > 1, "{layout}: {sent:?}");
        for text in sent {
            assert!(text.contains(&line), "{line}: {text}");
        }
    }
}
