//! What the window does with recipes, checked with the blocks EasyLabs really has: the
//! engine takes the recipe the window starts with, and the learning rate the window shows
//! and changes is the one of every recipe that ships.

mod common;

use common::{library, limits, registry};
use easylabs_api::{BlockKind, CompileRequest, Engine, GradientCheck, Registry};
use easylabs_engine::BurnEngine;
use easylabs_ir::{BlockId, BlockUse, Graph, Language, ParamValue, Recipe};
use easylabs_std::batch_types;
use easylabs_workbench::{
    Acceptance, BlockInfo, LearningRate, Misfit, TokenInput, learning_rate, starting_recipe,
    with_learning_rate, workbench_texts,
};
use std::collections::BTreeMap;

/// The blocks of `registry` as the core lists them for the window.
fn listed(registry: &Registry) -> Vec<BlockInfo> {
    registry
        .specs()
        .map(|spec| BlockInfo {
            spec: spec.clone(),
            texts: None,
            acceptance: Acceptance::Passed {
                gradient: GradientCheck::NotApplicable,
                values: None,
            },
            file: None,
            refuses_tokens: false,
        })
        .collect()
}

/// Fails unless the engine takes `recipe` for `graph`.
#[track_caller]
fn assert_trainable(graph: &Graph, recipe: &Recipe, registry: &Registry) {
    let limits = limits();
    let batch = batch_types();
    let session = BurnEngine::new().compile(&CompileRequest {
        graph,
        registry,
        limits: &limits,
        batch: &batch,
        loss: &recipe.loss,
        optimizer: &recipe.optimizer,
        schedule: &recipe.schedule,
        total_steps: recipe.steps,
        device: recipe.device,
        seed: recipe.seed,
    });
    if let Err(error) = session {
        panic!(
            "{} with {}: {error}",
            recipe.optimizer.id, recipe.schedule.id
        );
    }
}

#[test]
fn the_recipe_the_window_starts_with_can_be_trained() {
    let library = library();
    let graph = library.template("tiny-mlp").unwrap().graph();
    let registry = registry();
    let blocks = listed(&registry);
    // Also before the blocks of the project are read.
    for known in [&blocks[..], &[]] {
        let recipe = starting_recipe(&[], &limits(), known);
        let rate = learning_rate(&recipe.schedule, &blocks);
        assert_eq!(rate, LearningRate::Stated(0.01));
        assert_trainable(graph, &recipe, &registry);
    }
}

#[test]
fn it_can_be_trained_with_every_optimizer_that_ships() {
    let library = library();
    let graph = library.template("tiny-mlp").unwrap().graph();
    let registry = registry();
    let blocks = listed(&registry);
    let mut recipe = starting_recipe(&[], &limits(), &blocks);
    let mut seen = 0;
    for block in &blocks {
        if block.spec.kind == BlockKind::Optimizer {
            recipe.optimizer = BlockUse {
                id: block.spec.id.clone(),
                params: BTreeMap::new(),
            };
            assert_trainable(graph, &recipe, &registry);
            seen += 1;
        }
    }
    assert!(seen > 0, "no optimizer is listed");
}

#[test]
fn the_rate_of_every_recipe_that_ships_can_be_shown_and_lowered() {
    let library = library();
    let registry = registry();
    let blocks = listed(&registry);
    assert!(!library.templates().is_empty());
    for template in library.templates() {
        let mut recipe = template.recipe().clone();
        let LearningRate::Stated(rate) = learning_rate(&recipe.schedule, &blocks) else {
            panic!("{}: the window finds no learning rate", template.id());
        };
        recipe.schedule = with_learning_rate(&recipe.schedule, rate / 10.0);
        let lowered = learning_rate(&recipe.schedule, &blocks);
        assert_eq!(lowered, LearningRate::Stated(rate / 10.0));
        assert_trainable(template.graph(), &recipe, &registry);
    }
}

/// Why the rate stands at the schedule: no optimizer that ships knows one, so a recipe that
/// states it there cannot be trained.
#[test]
fn a_learning_rate_at_the_optimizer_is_refused() {
    let library = library();
    let graph = library.template("tiny-mlp").unwrap().graph();
    let registry = registry();
    let limits = limits();
    let batch = batch_types();
    let recipe = starting_recipe(&[], &limits, &listed(&registry));
    for optimizer in ["std.sgd", "std.adamw"] {
        let with_rate = BlockUse {
            id: BlockId::new(optimizer),
            params: BTreeMap::from([("lr".to_owned(), ParamValue::Float(0.01))]),
        };
        let compiled = BurnEngine::new().compile(&CompileRequest {
            graph,
            registry: &registry,
            limits: &limits,
            batch: &batch,
            loss: &recipe.loss,
            optimizer: &with_rate,
            schedule: &recipe.schedule,
            total_steps: recipe.steps,
            device: recipe.device,
            seed: recipe.seed,
        });
        assert!(compiled.is_err(), "{optimizer} took a learning rate");
    }
}

/// Whoever wants to train on text of their own is sent to the first template that takes it, by
/// the title it has.
#[test]
fn the_window_names_the_template_for_text_of_your_own() {
    let library = library();
    let mut templates = library.templates().iter();
    let template = templates
        .find(|template| template.takes_own_text())
        .unwrap();
    let texts = workbench_texts().unwrap();
    for language in [Language::En, Language::De] {
        let advice = Misfit::NotForText { vocab: 29 }
            .msg()
            .render(&texts.translator(language));
        let title = template.title(language);
        assert!(advice.contains(title), "{title}: {advice}");
    }
    for template in library.templates() {
        let input = TokenInput::of(template.graph()).expect("one token input");
        assert_eq!(
            input.vocab >= 256,
            template.takes_own_text(),
            "{}",
            template.id()
        );
    }
}
