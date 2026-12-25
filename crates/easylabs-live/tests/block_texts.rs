//! The texts of the blocks as the window gets them, for the blocks the real worker lists.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, live, new_project};
use easylabs_workbench::{Core, LocalizedText, TaskContext};
use std::{collections::BTreeSet, fs};

/// A layer of a project, written as a formula: a leaky rectifier.
const LEAKY: &str = r#"schema_version = 1
id = "my.leaky"
kind = "layer"
title = "Leaky rectifier"
summary = "Lets a small part of negative values through."
source = """
param slope = 0.2  # How much of a negative value passes.
relu(x) - slope * relu(-x)
"""
"#;

/// Whether `text` says something in both languages.
fn filled(text: &LocalizedText) -> bool {
    !text.en.trim().is_empty() && !text.de.trim().is_empty()
}

#[test]
fn every_built_in_block_has_texts_in_both_languages() {
    let scratch = Scratch::new("block-texts");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let blocks = core.blocks(&project, &TaskContext::detached()).unwrap();
    assert!(blocks.len() >= 23, "only {} blocks", blocks.len());

    let mut missing = Vec::new();
    for block in &blocks {
        let id = &block.spec.id;
        assert_eq!(block.file, None, "{id} is a block of the project");
        let Some(texts) = &block.texts else {
            missing.push(format!("{id}: no texts"));
            continue;
        };
        if !filled(&texts.title) {
            missing.push(format!("{id}: title"));
        }
        // The short names of some blocks are the same in both languages; a sentence is not.
        if !filled(&texts.summary) || texts.summary.en == texts.summary.de {
            missing.push(format!("{id}: summary"));
        }
        for param in &block.spec.params {
            if !texts.params.get(&param.name).is_some_and(filled) {
                missing.push(format!("{id}: parameter {}", param.name));
            }
        }
        for (name, input) in &texts.inputs {
            if !filled(input) {
                missing.push(format!("{id}: input {name}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "these texts of built-in blocks are missing in easylabs-std: {missing:#?}"
    );
    let ids: BTreeSet<&str> = blocks.iter().map(|block| block.spec.id.as_str()).collect();
    assert_eq!(ids.len(), blocks.len(), "a block is listed twice");
}

#[test]
fn a_block_of_the_project_shows_the_texts_of_its_file() {
    let scratch = Scratch::new("block-texts-project");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    fs::create_dir_all(folder.join("blocks")).unwrap();
    fs::write(folder.join("blocks").join("my.leaky.toml"), LEAKY).unwrap();
    let blocks = core.blocks(&project, &TaskContext::detached()).unwrap();
    let leaky = blocks
        .iter()
        .find(|block| block.spec.id.as_str() == "my.leaky")
        .unwrap();
    assert!(leaky.file.is_some());
    assert_eq!(leaky.texts, None);
    assert_eq!(leaky.spec.title, "Leaky rectifier");
}
