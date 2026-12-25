//! Statements about LoRA, DPO, start weights, exports, seed groups and media, each held
//! against a calculation or against the part of EasyLabs it speaks of. Parts this crate does
//! not depend on are read as source text.

mod common;

use common::{catalog_with_upcoming, detail, step_text};
use easylabs_api::{Ops, RefOps};
use easylabs_ir::{BlockId, FileKind, Graph, JsonFile, LoraTarget, PreferenceSpec, Recipe};
use easylabs_learn::{Catalog, Language};
use std::path::Path;

/// The source text of a file of another crate.
fn source(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Checks that a text holds the words of its language.
fn holds(place: &str, text: impl Fn(Language) -> String, en: &[&str], de: &[&str]) {
    for (language, words) in [(Language::En, en), (Language::De, de)] {
        let text = text(language);
        for word in words {
            assert!(text.contains(word), "{place} {language:?}: {word}: {text}");
        }
    }
}

/// The model computes with `W + A * B`. `A` begins with random numbers and `B` with zeros.
#[test]
fn a_new_adapter_adds_exactly_nothing_and_training_it_leaves_the_matrix_alone() {
    let mut ops = RefOps::new(0);
    let own = [0.3_f32, -1.5, 2.0, 0.25, -0.75, 4.0];
    let matrix = ops.tensor_f32(&[2, 3], &own).expect("W");
    let narrow = ops.tensor_f32(&[2, 1], &[0.6, -0.4]).expect("A");
    let zeros = ops.tensor_f32(&[1, 3], &[0.0; 3]).expect("B");
    let product = ops.matmul(narrow, zeros).expect("A * B");
    let sum = ops.add(matrix, product).expect("W + A * B");
    assert_eq!(ops.read(sum).expect("read"), own);
    // Once `B` is trained, the sum differs; `W` is still what it was.
    let trained = ops.tensor_f32(&[1, 3], &[0.1, 0.0, -0.2]).expect("B");
    let product = ops.matmul(narrow, trained).expect("A * B");
    let sum = ops.add(matrix, product).expect("W + A * B");
    assert_ne!(ops.read(sum).expect("read"), own);
    assert_eq!(ops.read(matrix).expect("read"), own);

    let catalog = catalog_with_upcoming();
    holds(
        "adapter",
        |language| detail(&catalog, "adapter", language).to_owned(),
        &["holds only zeros, so a new adapter changes nothing"],
        &["nur Nullen, deshalb ändert eine neue Ergänzung nichts"],
    );
    holds(
        "what-happened",
        |language| step_text(&catalog, "adapt-a-model", "what-happened", language).to_owned(),
        &["the other with zeros only", "answered exactly as before"],
        &[
            "die andere nur mit Nullen",
            "genau so geantwortet wie vorher",
        ],
    );
}

/// The project of lesson 1 comes from the first template, `simple-sentences`: a model with
/// attention and with linear layers behind it. `tiny-bytes` is a network without attention.
#[test]
fn the_lesson_names_matrices_the_model_of_the_first_lesson_has() {
    let graph = |template: &str| {
        let graph = source(&format!("easylabs-std/templates/{template}/graph.json"));
        Graph::from_json(graph.as_bytes()).expect("a graph")
    };
    let matrices = |template: &str, block: &str, matrix: &str| {
        let target = LoraTarget {
            tensor: format!("*/{matrix}"),
            block: Some(BlockId::new(block)),
        };
        graph(template)
            .nodes
            .iter()
            .filter(|node| target.chooses(&format!("{}/{matrix}", node.id), &node.block))
            .count()
    };
    assert!(matrices("simple-sentences", "std.attention", "query") > 0);
    assert!(matrices("simple-sentences", "std.ffn", "expand_weight") > 0);
    assert!(matrices("tiny-bytes", "std.linear", "weight") > 0);
    assert!(
        !graph("tiny-bytes")
            .nodes
            .iter()
            .any(|node| node.block.as_str().contains("attention"))
    );

    let catalog = catalog_with_upcoming();
    holds(
        "with-lora",
        |language| step_text(&catalog, "adapt-a-model", "with-lora", language).to_owned(),
        &[
            "Choose the linear layers",
            "The model from Lesson 1 has attention",
            "In a network without attention",
        ],
        &[
            "Wähle die linearen Schichten",
            "Das Modell aus Lektion 1 hat Attention",
            "In einem Netz ohne Attention",
        ],
    );
    // The text says that AdamW remembers something about every number; the template uses it.
    let recipe = source("easylabs-std/templates/simple-sentences/recipe.json");
    let recipe = Recipe::from_json(recipe.as_bytes()).expect("a recipe");
    assert_eq!(recipe.optimizer.id.as_str(), "std.adamw");
}

/// The DPO loss of a pair on which the model has moved by `moved` towards the preferred
/// answer: `-ln(sigmoid(beta * moved))`.
fn preference_loss(beta: f64, moved: f64) -> f64 {
    (1.0 + (-beta * moved).exp()).ln()
}

#[test]
fn a_larger_beta_is_content_with_a_smaller_move() {
    // How far the model has to move until the loss of a pair has fallen to 0.1.
    let needed = |beta: f64| -(0.1_f64.exp() - 1.0).ln() / beta;
    for (small, large) in [(0.1, 0.5), (0.5, 2.0)] {
        assert!((preference_loss(small, needed(small)) - 0.1).abs() < 1e-12);
        assert!((preference_loss(large, needed(large)) - 0.1).abs() < 1e-12);
        assert!(needed(large) < needed(small));
    }
    // `β` has to be larger than 0.
    let check = |beta: f64| PreferenceSpec { beta }.check(FileKind::Recipe, "preference");
    assert!(check(0.0).is_err());
    assert!(check(-1.0).is_err());
    assert!(check(0.001).is_ok());

    let catalog = Catalog::builtin().expect("built in");
    holds(
        "beta",
        |language| detail(&catalog, "beta", language).to_owned(),
        &["With a small β the model may move far", "larger than 0"],
        &[
            "Mit einem kleinen β darf sich das Modell weit",
            "größer als 0",
        ],
    );
}

#[test]
fn a_range_needs_the_runs_the_texts_say() {
    let seeds = source("easylabs-compare/src/seeds.rs");
    assert!(seeds.contains("pub const MIN_RUNS_FOR_INTERVAL: usize = 3;"));
    let groups = source("easylabs-cli/src/groups.rs");
    assert!(groups.contains("const CONFIDENCE: f64 = 0.95;"));
    let catalog = catalog_with_upcoming();
    holds(
        "seed-group",
        |language| detail(&catalog, "seed-group", language).to_owned(),
        &["From three finished and measured runs on"],
        &["Ab drei fertigen und gemessenen Läufen"],
    );
    holds(
        "mean-and-range",
        |language| step_text(&catalog, "compare-runs", "mean-and-range", language).to_owned(),
        &["fewer than three runs", "95% confidence", "next single run"],
        &[
            "weniger als drei Läufen",
            "95 % Vertrauen",
            "nächste einzelne Lauf",
        ],
    );
}

/// What the texts say about an export and about media is what those parts do.
#[test]
fn exports_and_media_are_described_as_they_are_built() {
    let commands = source("easylabs-core/src/commands.rs");
    assert!(commands.contains("\"export\""));
    let media = source("easylabs-data/src/media/manifest.rs");
    assert!(media.contains("NotPossibleYet"));
    let catalog = Catalog::builtin().expect("built in");
    holds(
        "export",
        |language| detail(&catalog, "export", language).to_owned(),
        &["never replaces anything", "`easylabs export`"],
        &["ersetzt nie etwas", "`easylabs export`"],
    );
    holds(
        "media-dataset",
        |language| detail(&catalog, "media-dataset", language).to_owned(),
        &["Training on media is not possible"],
        &["Mit Medien trainieren kann EasyLabs noch nicht"],
    );
}
