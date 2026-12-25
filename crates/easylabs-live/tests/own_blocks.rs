//! The blocks a project describes itself through the gateway of the window, with the real
//! core and the real worker: they are listed with their state, texts and ports, train, stay
//! as recorded in a run, give variants, and run nowhere before the user allows the project.
//! A new one is made through the gateway as well.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

#[path = "../../easylabs-blocks/tests/common/by_hand.rs"]
mod by_hand;

use by_hand::write_blocks;
use common::{Scratch, follow, live, new_project};
use easylabs_api::{BlockKind, GradientCheck, Source, ValueCheck};
use easylabs_core::{RunOptions, STARTING_KINDS};
use easylabs_ir::{BlockId, BlockUse, Event, JsonFile, Language, Recipe, SafetyProfile};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    Acceptance, BlockInfo, ChangedInput, ComparedWith, Core, EvaluationChoice, JobEnd, JobTicket,
    NewBlock, ProjectInfo, SourceChange, TaskContext,
};
use std::{collections::BTreeMap, fs, path::Path};

fn listed(core: &LiveCore, project: &ProjectInfo, id: &str) -> BlockInfo {
    core.blocks(project, &TaskContext::detached())
        .unwrap()
        .into_iter()
        .find(|block| block.spec.id.as_str() == id)
        .unwrap_or_else(|| panic!("{id} is not listed"))
}

fn take_over(core: &LiveCore, project: &ProjectInfo) -> Vec<BlockId> {
    core.accept_edited_blocks(project, &TaskContext::detached())
        .unwrap()
}

/// Lets the graph and the recipe of the template use the loss, the schedule and the layer of
/// the project.
fn use_own_blocks(folder: &Path) -> Recipe {
    let graph = folder.join("graphs/main.json");
    let text = fs::read_to_string(&graph).unwrap();
    assert!(text.contains("\"std.gelu\""));
    fs::write(&graph, text.replace("\"std.gelu\"", "\"my.layer\"")).unwrap();
    let path = folder.join("recipes/default.json");
    let mut recipe = Recipe::load(&path).unwrap();
    let own = |id: &str| BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    };
    recipe.loss = own("my.loss");
    recipe.schedule = own("my.schedule");
    fs::write(&path, recipe.to_json().unwrap()).unwrap();
    recipe
}

/// The numbers of the steps of `events`: the loss and the learning rate, to the bit.
fn numbers(events: &[Event]) -> Vec<(u64, u64, u64)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Step {
                step,
                loss,
                learning_rate,
            } => Some((*step, loss.to_bits(), learning_rate.to_bits())),
            _ => None,
        })
        .collect()
}

#[test]
fn own_blocks_train_through_the_gateway_and_stay_as_recorded() {
    for (language, layer) in [("formula", "my.layer.formula"), ("script", "my.layer.rhai")] {
        let scratch = Scratch::new(&format!("own-blocks-{language}"));
        let core = live(&scratch.path("home"));
        let folder = scratch.path("lab");
        let project = new_project(&core, &folder);
        write_blocks(&folder, language);
        let mut taken = take_over(&core, &project);
        taken.sort();
        assert_eq!(
            taken,
            ["my.layer", "my.loss", "my.schedule"].map(BlockId::new)
        );
        let recipe = use_own_blocks(&folder);

        let whole = core.start_run(&project, &recipe, false).unwrap();
        let (whole_events, end) = follow(&whole.feed, |_| {});
        assert_eq!(end, JobEnd::Finished, "{language}");
        let options = RunOptions {
            stop_after: Some(10),
            ..RunOptions::default()
        };
        let parts = core.start_run_with(&project, &recipe, options).unwrap();
        let (first, end) = follow(&parts.feed, |_| {});
        assert_eq!(end, JobEnd::Cancelled, "{language}");

        let changed_since = || {
            core.changed_since_run(&project, &whole.run, &TaskContext::detached())
                .unwrap()
        };
        assert_eq!(changed_since(), None, "{language}");

        // The layer becomes another one before the run goes on.
        let source = folder.join("blocks").join(layer);
        let text = fs::read_to_string(&source).unwrap();
        let changed = match language {
            "formula" => text.replace("0.2", "0.7"),
            _ => text.replace("tanh(", "sigmoid("),
        };
        assert_ne!(changed, text);
        fs::write(&source, changed).unwrap();
        assert_eq!(take_over(&core, &project), [BlockId::new("my.layer")]);
        assert_eq!(changed_since(), Some(ChangedInput::Block), "{language}");

        let resumed = core.resume_run(&project, &parts.run, false).unwrap();
        let (second, end) = follow(&resumed.feed, |_| {});
        assert_eq!(end, JobEnd::Finished, "{language}");
        let mut pieced = numbers(&first);
        pieced.extend(numbers(&second));
        assert_eq!(pieced, numbers(&whole_events), "{language}");
    }
}

/// Writes the loss `id` with the formula `source` into a file of its own, as a person does by
/// hand.
fn write_loss(folder: &Path, id: &str, source: &str) {
    let text = format!(
        "schema_version = 1\nid = \"{id}\"\nkind = \"loss\"\ntitle = \"A loss\"\n\
         summary = \"A loss of the project.\"\nsource = \"{source}\"\n"
    );
    fs::create_dir_all(folder.join("blocks")).unwrap();
    fs::write(folder.join(format!("blocks/{id}.toml")), text).unwrap();
}

/// Follows a run until its step number `last` and cancels it there, as the window does.
fn cancelled_after(core: &LiveCore, ticket: &JobTicket, last: usize) -> Vec<Event> {
    let mut done = 0;
    let (events, end) = follow(&ticket.feed, |event| {
        if matches!(event, Event::Step { .. }) {
            done += 1;
            if done == last {
                core.cancel_job(ticket.job).unwrap();
            }
        }
    });
    assert_eq!(end, JobEnd::Cancelled);
    events
}

/// The whole way of an own loss for text through the gateway of the window: it is listed as
/// one that suits text, trains, is cancelled, goes on and is measured, and its steps are
/// those of the built-in loss to the bit. One that computes with the target is listed as one
/// that does not suit.
#[test]
fn a_formula_loss_that_picks_trains_stops_goes_on_and_is_measured() {
    let scratch = Scratch::new("own-blocks-picking");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    write_loss(&folder, "my_squares", "mean(square(pred - target))");
    write_loss(
        &folder,
        "my_text_loss",
        "-mean(pick(log_softmax(pred), target))",
    );
    for (id, refuses) in [
        ("my_squares", true),
        ("my_text_loss", false),
        ("std.cross_entropy", false),
    ] {
        let found = listed(&core, &project, id);
        assert!(
            matches!(found.acceptance, Acceptance::Passed { .. }),
            "{id}: {:?}",
            found.acceptance
        );
        assert_eq!(found.refuses_tokens, refuses, "{id}");
    }

    let mut recipe = Recipe::load(&folder.join("recipes/default.json")).unwrap();
    // As long as the learning profile allows, so that the run is still going when the
    // request to stop arrives.
    recipe.steps = 2_000;
    recipe.checkpoint_every = 2_000;
    let mut trained = |loss: &str| {
        recipe.loss.id = BlockId::new(loss);
        let ticket = core.start_run(&project, &recipe, false).unwrap();
        let mut found = numbers(&cancelled_after(&core, &ticket, 3));
        let resumed = core.resume_run(&project, &ticket.run, false).unwrap();
        found.extend(numbers(&cancelled_after(&core, &resumed, 3)));
        (ticket.run, found)
    };
    let (own, own_steps) = trained("my_text_loss");
    let (_, built_in_steps) = trained("std.cross_entropy");
    // When a request to stop arrives is a matter of time, so the lengths differ.
    let both = own_steps.len().min(built_in_steps.len());
    assert!(both >= 6, "{both}");
    assert_eq!(own_steps[..both], built_in_steps[..both]);

    let measured = core
        .evaluate_run(
            &project,
            &own,
            &EvaluationChoice::default(),
            &TaskContext::detached(),
        )
        .unwrap();
    assert_eq!(Some(measured.step), own_steps.last().map(|step| step.0));
    assert!(!measured.trained_on);
    assert!(measured.loss.is_finite() && measured.loss > 0.0);
    assert!(measured.correct.is_some());
}

#[test]
fn the_window_gets_the_state_the_source_and_the_ports_of_every_block() {
    let scratch = Scratch::new("own-blocks-listed");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    write_blocks(&folder, "formula");

    // Nobody took the sources over yet.
    let Acceptance::Failed { code, message, .. } = listed(&core, &project, "my.layer").acceptance
    else {
        panic!("a source without its checksum is refused");
    };
    assert_eq!(code, "EL-BLOCKS-007");
    assert!(message.contains("my.layer"), "{message}");
    assert!(
        !message.contains(&*scratch.path("").to_string_lossy()),
        "{message}"
    );

    let mark = core.blocks_mark(&project).unwrap();
    assert_eq!(take_over(&core, &project).len(), 3);
    assert_ne!(core.blocks_mark(&project).unwrap(), mark);
    let layer = listed(&core, &project, "my.layer");
    let Acceptance::Passed { gradient, values } = &layer.acceptance else {
        panic!("{:?}", layer.acceptance);
    };
    assert!(matches!(gradient, GradientCheck::Passed { .. }));
    assert_eq!(*values, Some(ValueCheck::Recomputed));
    assert_eq!(layer.spec.inputs[0].name, "x");
    assert_eq!(layer.spec.outputs[0].name, "out");
    assert!(
        matches!(&layer.spec.source, Source::Formula(text) if text.contains("relu(x)")),
        "{:?}",
        layer.spec.source
    );
    // The ports of the blocks of the engine come over as well.
    let linear = listed(&core, &project, "std.linear");
    assert!(!linear.spec.inputs.is_empty() && !linear.spec.outputs.is_empty());
    assert_eq!(linear.spec.source, Source::Native);

    // A fault an editor makes is shown at its place.
    fs::write(folder.join("blocks/my.layer.formula"), "relu(x) +\nrelu(").unwrap();
    take_over(&core, &project);
    let refused = || match listed(&core, &project, "my.layer").acceptance {
        Acceptance::Failed {
            code, place, fault, ..
        } => (code, place.unwrap(), fault.unwrap()),
        other => panic!("a formula with a fault is refused: {other:?}"),
    };
    let (code, place, fault) = refused();
    assert_eq!(code, "EL-BLOCKS-008");
    assert_eq!(place.file, "blocks/my.layer.formula");
    assert_eq!(place.line, Some(2));
    assert_eq!(fault.code, "EL-FORMULA-007");
    // What is wrong comes over as data, for the language of the window.
    fs::write(folder.join("blocks/my.layer.formula"), "relu(x) +\n  slop").unwrap();
    take_over(&core, &project);
    let (_, place, fault) = refused();
    assert_eq!((place.line, place.column), (Some(2), Some(3)));
    assert_eq!(fault.code, "EL-FORMULA-008");
    assert_eq!(fault.values["name"], "slop");
}

/// What the window offers is what the core can make, and each of them is checked and can be
/// used at once.
#[test]
fn a_new_block_of_every_kind_is_made_checked_and_listed() {
    assert_eq!(NewBlock::KINDS, STARTING_KINDS);
    let scratch = Scratch::new("own-blocks-new");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    for (kind, name, id) in [
        (BlockKind::Loss, "Mein Verlust", "mein_verlust"),
        (BlockKind::Layer, "Meine Schicht", "meine_schicht"),
        (BlockKind::Schedule, "Größe", "groesse"),
        // The name of the loss once more.
        (BlockKind::Optimizer, "Mein Verlust", "mein_verlust_2"),
    ] {
        let block = NewBlock {
            name: name.to_owned(),
            kind,
            language: Language::De,
        };
        let made = core.create_block(&project, &block).unwrap();
        assert_eq!(made.block.as_str(), id);
        let source = fs::read_to_string(folder.join(&made.file)).unwrap();
        let found = listed(&core, &project, id);
        assert_eq!((found.spec.kind, found.spec.title.as_str()), (kind, name));
        assert!(
            matches!(found.acceptance, Acceptance::Passed { .. }),
            "{id}: {:?}",
            found.acceptance
        );
        assert!(!found.refuses_tokens, "{id}");
        assert_eq!(
            match &found.spec.source {
                Source::Script(text) | Source::Formula(text) => text,
                Source::Native => panic!("{id} has no source"),
            },
            &source
        );
    }

    let nameless = NewBlock {
        name: "  ".to_owned(),
        kind: BlockKind::Loss,
        language: Language::En,
    };
    let error = core.create_block(&project, &nameless).unwrap_err();
    assert_eq!(error.code, "EL-CORE-022");
}

#[test]
fn a_variant_is_compared_with_its_original_and_discarded() {
    let scratch = Scratch::new("own-blocks-variant");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    write_blocks(&folder, "script");
    take_over(&core, &project);
    let original = BlockId::new("my.layer");
    let made = core.create_variant(&project, &original).unwrap();
    assert_eq!(made.origin, original);
    let same = core.variant_changes(&project, &made.block).unwrap();
    assert!(same.same);
    assert_eq!(same.with, ComparedWith::Original);

    let source = folder.join(&made.file);
    let text = fs::read_to_string(&source).unwrap();
    fs::write(&source, text.replace("tanh(", "gelu(")).unwrap();
    assert_eq!(
        take_over(&core, &project),
        std::slice::from_ref(&made.block)
    );
    let info = listed(&core, &project, made.block.as_str());
    assert_eq!(info.spec.origin, Some(original.clone()));
    assert!(matches!(info.acceptance, Acceptance::Passed { .. }));
    let changes = core.variant_changes(&project, &made.block).unwrap();
    let changed: Vec<(SourceChange, bool, bool)> = changes
        .lines
        .iter()
        .filter(|line| line.change != SourceChange::Same)
        .map(|line| {
            (
                line.change,
                line.text.contains("tanh("),
                line.text.contains("gelu("),
            )
        })
        .collect();
    assert_eq!(
        changed,
        [
            (SourceChange::Removed, true, false),
            (SourceChange::Added, false, true),
        ]
    );

    core.discard_variant(&project, &made.block).unwrap();
    assert!(!source.exists());
    let error = core.create_variant(&project, &BlockId::new("std.linear"));
    assert_eq!(error.unwrap_err().code, "EL-CORE-022");
}

#[test]
fn a_project_from_elsewhere_runs_nothing_until_it_is_allowed() {
    let scratch = Scratch::new("own-blocks-foreign");
    let maker = live(&scratch.path("maker"));
    let folder = scratch.path("lab");
    let made = new_project(&maker, &folder);
    write_blocks(&folder, "script");
    take_over(&maker, &made);
    let recipe = use_own_blocks(&folder);

    let core = live(&scratch.path("home"));
    let project = core.open_project(&folder).unwrap();
    assert_eq!(project.profile.profile(), None);
    let layer = listed(&core, &project, "my.layer");
    assert_eq!(layer.acceptance, Acceptance::NotChecked);
    // It can be read before it is allowed.
    assert!(matches!(&layer.spec.source, Source::Script(text) if text.contains("tanh")));
    let task = TaskContext::detached();
    let error = core.accept_edited_blocks(&project, &task).unwrap_err();
    assert_eq!(error.code, "EL-IR-321");
    let error = core.start_run(&project, &recipe, false).unwrap_err();
    assert_eq!(error.code, "EL-IR-321");
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    // A check says so with the problems it found, or fails with it.
    let codes: Vec<String> = match core.check_graph(&project, &graph, None, &task) {
        Ok(check) => check.problems.into_iter().map(|found| found.code).collect(),
        Err(failure) => vec![failure.code],
    };
    assert_eq!(codes, ["EL-BLOCKS-020"]);

    let project = core
        .trust_project(&folder, SafetyProfile::Learning)
        .unwrap();
    assert!(matches!(
        listed(&core, &project, "my.layer").acceptance,
        Acceptance::Passed { .. }
    ));
}
