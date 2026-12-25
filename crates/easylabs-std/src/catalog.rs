//! The files built into the program: the templates and the texts of the blocks.
//!
//! They lie in the folders `templates/` and `texts/` of this crate and are compiled in, so
//! that the app has them without a download.

use crate::TemplateFile;
use easylabs_ir::Language;

/// The path of the graph inside a project made from a template.
pub(crate) const GRAPH_FILE: &str = "graphs/main.json";

/// The path of the recipe inside a project made from a template.
pub(crate) const RECIPE_FILE: &str = "recipes/default.json";

/// The files of one template folder, each with its path inside a project: the graph and
/// the recipe go to the folders a project has for them, the data keeps its path.
macro_rules! template_files {
    ($id:literal, $dataset:literal, $train:literal, $validation:literal) => {
        (
            concat!("templates/", $id),
            vec![
                template_file!($id, "template.json"),
                template_file!($id, "graph.json", GRAPH_FILE),
                template_file!($id, "recipe.json", RECIPE_FILE),
                template_file!($id, concat!("data/", $dataset, ".json")),
                template_file!($id, $train),
                template_file!($id, $validation),
            ],
        )
    };
}

/// One file of a template folder, by its path in that folder and, where it differs, its
/// path inside a project.
macro_rules! template_file {
    ($id:literal, $path:expr) => {
        template_file!($id, $path, $path)
    };
    ($id:literal, $source:expr, $path:expr) => {
        TemplateFile {
            path: $path,
            bytes: include_bytes!(concat!("../templates/", $id, "/", $source)),
        }
    };
}

/// A template whose data is a file of examples per split.
macro_rules! example_template {
    ($id:literal, $dataset:literal) => {
        template_files!($id, $dataset, "data/train.jsonl", "data/validation.jsonl")
    };
}

/// A template whose data is a text of its own for every language: the one for `$language` lies
/// in the folder `data/$language`, with its description. In a project the files are called the
/// same in every language.
macro_rules! text_template {
    ($id:literal, $dataset:literal, $language:literal) => {
        (
            concat!("templates/", $id),
            vec![
                template_file!($id, "template.json"),
                template_file!($id, "graph.json", GRAPH_FILE),
                template_file!($id, "recipe.json", RECIPE_FILE),
                template_file!(
                    $id,
                    concat!("data/", $language, "/", $dataset, ".json"),
                    concat!("data/", $dataset, ".json")
                ),
                template_file!(
                    $id,
                    concat!("data/", $language, "/train.txt"),
                    concat!("data/", $dataset, "/train.txt")
                ),
                template_file!(
                    $id,
                    concat!("data/", $language, "/validation.txt"),
                    concat!("data/", $dataset, "/validation.txt")
                ),
            ],
        )
    };
}

/// The folder of every template and its files for a project in `language`, in the order a list
/// shows them.
pub(crate) fn templates(language: Language) -> Vec<(&'static str, Vec<TemplateFile>)> {
    vec![
        match language {
            Language::En => text_template!("simple-sentences", "sentences", "en"),
            Language::De => text_template!("simple-sentences", "sentences", "de"),
        },
        template_files!(
            "tiny-bytes",
            "tiny",
            "data/tiny/train.txt",
            "data/tiny/validation.txt"
        ),
        example_template!("tiny-mlp", "letters-16"),
        example_template!("tiny-transformer", "patterns"),
        example_template!("char-lm", "sentences-32"),
        example_template!("signal-classifier", "signals"),
        example_template!("moe-experts", "two-contexts"),
    ]
}

/// The texts of the blocks in English: path and content.
pub(crate) const BLOCK_TEXTS_EN: (&str, &[u8]) = (
    "texts/blocks.en.json",
    include_bytes!("../texts/blocks.en.json"),
);

/// The texts of the blocks in German: path and content.
pub(crate) const BLOCK_TEXTS_DE: (&str, &[u8]) = (
    "texts/blocks.de.json",
    include_bytes!("../texts/blocks.de.json"),
);
