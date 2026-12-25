//! What a run can start from, through the gateway of the window, with the real core and its
//! worker: every run and model is offered, with the reason where it cannot be chosen, and a
//! run starts from what was chosen.

mod common;

use common::{Scratch, follow, live, new_project_from};
use easylabs_components::{
    Arch, CancelSignal, Catalog, CatalogLimits, Components, FreeSpace, HardwareProfile,
    InstallOptions, LocalFolderSource, Os,
};
use easylabs_core::RunOptions;
use easylabs_ir::{
    LoraSpec, LoraTarget, ParamValue, PreferenceSpec, Recipe, SafetyProfile, StartWeights,
    fingerprint,
};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    AdapterChoice, Core, JobEnd, ModelOffer, ProjectInfo, RunId, StartChoice, StartOrigin,
    TaskContext, WbError, usual_adapter,
};
use std::{fs, path::Path};

/// Computes `recipe` up to `stop_after` steps, or to its end; returns the run.
fn compute(
    core: &LiveCore,
    project: &ProjectInfo,
    recipe: &Recipe,
    stop_after: Option<u64>,
) -> RunId {
    let options = RunOptions {
        stop_after,
        ..RunOptions::default()
    };
    let ticket = core.start_run_with(project, recipe, options).unwrap();
    let (events, end) = follow(&ticket.feed, |_| {});
    let wanted = if stop_after.is_some() {
        JobEnd::Cancelled
    } else {
        JobEnd::Finished
    };
    assert_eq!(end, wanted, "{events:?}");
    core.runs(project).unwrap().pop().unwrap().run
}

/// The choice that means the run `run`.
fn choice_of<'a>(choices: &'a [StartChoice], run: &RunId) -> &'a StartChoice {
    let wanted = StartWeights::Run {
        run: run.as_str().to_owned(),
        step: None,
    };
    choices
        .iter()
        .find(|choice| choice.origin.is_meant_by(&wanted))
        .unwrap()
}

#[test]
fn every_run_is_offered_and_the_chosen_one_starts_the_next() {
    let scratch = Scratch::new("start-runs");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    assert!(core.start_choices(&project, &task).unwrap().is_empty());

    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.steps = 4;
    recipe.checkpoint_every = 2;
    let whole = compute(&core, &project, &recipe, None);
    let empty = compute(&core, &project, &recipe, Some(0));
    let choices = core.start_choices(&project, &task).unwrap();
    assert_eq!(choices.len(), 2);
    let chosen = choice_of(&choices, &whole);
    assert!(chosen.is_open(), "{chosen:?}");
    let StartOrigin::Run {
        created_utc,
        graph,
        steps,
        last_loss,
        token_ids,
        ..
    } = &chosen.origin
    else {
        panic!("{chosen:?}");
    };
    assert!(created_utc.is_some() && last_loss.is_some(), "{chosen:?}");
    assert_eq!(graph.as_deref(), Some(recipe.graph.as_str()));
    assert_eq!(steps, &[2, 4]);
    // The dataset of the template holds ready token ids; the window says what that means.
    let learned = token_ids.as_ref().expect("the run learned token ids");
    assert_eq!(learned.run, whole);
    assert!(!learned.dataset.is_empty());
    let blocked = choice_of(&choices, &empty).blocked.as_ref().unwrap();
    assert_eq!(blocked.code, "EL-CORE-130", "{blocked}");

    // What the window writes into the recipe starts the next run, from any of the steps.
    for step in [None, Some(2)] {
        let mut next = recipe.clone();
        next.start = Some(chosen.origin.weights(step));
        let run = compute(&core, &project, &next, None);
        let detail = core.run_detail(&project, &run).unwrap();
        assert_eq!(
            detail.manifest.start.unwrap().source,
            chosen.origin.weights(Some(step.unwrap_or(4)))
        );
    }
    // A run of such a run learned the numbers itself, so it is the nearest.
    let choices = core.start_choices(&project, &task).unwrap();
    for choice in choices.iter().filter(|choice| choice.is_open()) {
        let StartOrigin::Run { run, token_ids, .. } = &choice.origin else {
            panic!("{choice:?}");
        };
        assert_eq!(token_ids.as_ref().map(|learned| &learned.run), Some(run));
    }
    // A blocked one is refused with the reason the choice gave.
    let mut refused = recipe.clone();
    refused.start = Some(choice_of(&choices, &empty).origin.weights(None));
    let failure = core.start_run(&project, &refused, false).map(|_| ());
    assert_eq!(failure.unwrap_err().code, blocked.code);

    // A damaged run is offered with its reason, and the others stay open.
    let path = project.folder.join("runs").join(empty.as_str());
    fs::write(path.join("recipe.json"), b"{ changed").unwrap();
    let choices = core.start_choices(&project, &task).unwrap();
    let damaged = choice_of(&choices, &empty);
    assert_ne!(damaged.blocked.as_ref().unwrap().code, "EL-CORE-130");
    assert!(choice_of(&choices, &whole).is_open());

    let cancelled = TaskContext::detached();
    cancelled.cancel();
    let failure = core.start_choices(&project, &cancelled).unwrap_err();
    assert!(failure.is_cancelled(), "{failure}");
    assert_eq!(failure.code, WbError::Cancelled.code());
}

#[test]
fn a_check_of_a_recipe_says_what_its_adapter_trains() {
    let scratch = Scratch::new("check-recipe");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.steps = 2;
    recipe.checkpoint_every = 1;
    let whole = core.check_recipe(&project, &recipe, &task).unwrap();
    assert!(whole.trainable > 0);
    assert_eq!((whole.frozen, whole.adapter_matrices.len()), (0, 0));

    let run = compute(&core, &project, &recipe, None);
    let choices = core.start_choices(&project, &task).unwrap();
    recipe.start = Some(choice_of(&choices, &run).origin.weights(None));
    recipe.adapter = Some(LoraSpec {
        rank: 2,
        alpha: 4.0,
        targets: vec![LoraTarget {
            tensor: "*".to_owned(),
            block: Some("std.linear".into()),
        }],
    });
    // The layers have bias vectors, which no adapter can be added to.
    let failure = core.check_recipe(&project, &recipe, &task).unwrap_err();
    assert!(failure.to_string().contains("EL-ENGINE-406"), "{failure}");
    if let Some(adapter) = &mut recipe.adapter {
        adapter.targets[0].tensor = "*/weight".to_owned();
    }
    let checked = core.check_recipe(&project, &recipe, &task).unwrap();
    assert_eq!(checked.frozen, whole.trainable);
    assert!(!checked.adapter_matrices.is_empty(), "{checked:?}");
    let numbers: u64 = checked
        .adapter_matrices
        .iter()
        .map(|matrix| matrix.trained_numbers(2))
        .sum();
    assert_eq!(checked.trainable, numbers);
    compute(&core, &project, &recipe, None);

    // The run it starts from learned token ids: pairs of text would mean nothing to it, and
    // the check says so before anything is started.
    let file = scratch.path("answers.jsonl");
    let pair = "{\"prompt\":\"a\",\"chosen\":\"b\",\"rejected\":\"c\"}\n";
    fs::write(&file, pair).unwrap();
    let mut on_pairs = recipe.clone();
    let added = core.import_dataset(&project, &file, None, &task).unwrap();
    on_pairs.data = added.dataset.file;
    on_pairs.preference = Some(PreferenceSpec { beta: 0.1 });
    let failure = core.check_recipe(&project, &on_pairs, &task).unwrap_err();
    assert_eq!(failure.code, "EL-CORE-155", "{failure}");

    let cancelled = TaskContext::detached();
    cancelled.cancel();
    let failure = core.check_recipe(&project, &recipe, &cancelled);
    assert!(failure.unwrap_err().is_cancelled());
}

/// What the window offers to adapt is made from the graph; the engine knows the names of the
/// matrices. Both have to agree for every template, with the rank the window begins with.
#[test]
fn every_choice_of_an_adapter_fits_every_template() {
    let scratch = Scratch::new("adapter-choices");
    let core = live(&scratch.path("home"));
    let task = TaskContext::detached();
    for (template, attends) in [
        ("simple-sentences", true),
        ("tiny-bytes", false),
        ("tiny-mlp", false),
        ("tiny-transformer", true),
        ("char-lm", true),
        ("signal-classifier", true),
        ("moe-experts", true),
    ] {
        let project = new_project_from(&core, &scratch.path(template), template);
        let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
        recipe.steps = 1;
        recipe.checkpoint_every = 1;
        // Some templates raise the learning rate over more steps than this run has.
        if let Some(raised_over) = recipe.schedule.params.get_mut("warmup") {
            *raised_over = ParamValue::Int(0);
        }
        let run = compute(&core, &project, &recipe, None);
        recipe.start = Some(StartWeights::Run {
            run: run.as_str().to_owned(),
            step: None,
        });
        let graph = core.load_graph(&project, &recipe.graph).unwrap();
        let usual = if attends {
            AdapterChoice::QueryValue
        } else {
            AdapterChoice::AllLinear
        };
        assert_eq!(AdapterChoice::usual(&graph), usual, "{template}");
        let mut fewer = 0;
        for choice in AdapterChoice::ALL {
            let targets = choice.targets(&graph);
            let needs_attention = choice != AdapterChoice::AllLinear;
            assert_eq!(
                targets.is_empty(),
                needs_attention && !attends,
                "{template}"
            );
            if targets.is_empty() {
                continue;
            }
            let limit = SafetyProfile::Learning.beginner_bounds().max_adapter_rank;
            recipe.adapter = Some(LoraSpec {
                targets,
                ..usual_adapter(limit)
            });
            let checked = core.check_recipe(&project, &recipe, &task);
            let checked = checked.unwrap_or_else(|error| panic!("{template}, {choice:?}: {error}"));
            assert!(checked.frozen > 0, "{template}, {choice:?}");
            let matrices = checked.adapter_matrices.len();
            // The signal classifier has no other layers than those of its attention.
            let same = template == "signal-classifier" && choice == AdapterChoice::AllLinear;
            assert_eq!(
                matrices == fewer,
                same,
                "{template}, {choice:?}: {matrices}"
            );
            assert!(matrices >= fewer, "{template}, {choice:?}: {matrices}");
            fewer = matrices;
        }
    }
}

/// A disk with room for every test.
struct Plenty;

impl FreeSpace for Plenty {
    fn available_bytes(&self, _folder: &Path) -> std::io::Result<u64> {
        Ok(1 << 40)
    }
}

/// Installs an entry `model.tiny` with a configuration and a weight file below `folder`, and
/// returns it as the library of the window offers it.
fn installed(folder: &Path) -> ModelOffer {
    let limits = CatalogLimits {
        max_catalog_bytes: 64 * 1024,
        max_entries: 8,
        max_files_per_entry: 8,
        max_file_bytes: 1024 * 1024,
        max_dependencies: 8,
        max_name_bytes: 64,
        max_path_bytes: 200,
        max_text_bytes: 1_000,
    };
    let source = LocalFolderSource::new(folder.join("published"));
    let mut files = Vec::new();
    for (path, content) in [
        ("config.json", "{ \"model_type\": \"llama\" }"),
        ("model.safetensors", "the numbers of a model"),
    ] {
        let file = source.file_path("model.tiny", "rev7", path).unwrap();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
        files.push(format!(
            r#"{{ "path": "{path}", "bytes": {}, "sha256": "{}" }}"#,
            content.len(),
            fingerprint(content.as_bytes())
        ));
    }
    let catalog = format!(
        r#"{{ "schema_version": 1, "revision": 1, "entries": [{{
            "id": "model.tiny", "category": "models",
            "title": {{ "en": "Tiny", "de": "Winzig" }},
            "purpose": {{ "en": "For tests.", "de": "Für Tests." }},
            "version": "rev7", "license": "MIT", "source": "https://example.org/tiny",
            "availability": "published", "files": [{}],
            "requirements": {{
                "os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0
            }},
            "depends_on": []
        }}] }}"#,
        files.join(", ")
    );
    let components = Components::open(
        folder.join("components"),
        Catalog::from_json(catalog.as_bytes(), &limits).unwrap(),
        limits,
    )
    .unwrap();
    let options = InstallOptions {
        profile: HardwareProfile {
            os: Os::Windows,
            arch: Arch::X86_64,
            gpu_vendors: Vec::new(),
            memory_mib: 16_384,
            gpu_memory_mib: None,
            free_disk_mib: None,
        },
        allow_unsuitable: false,
    };
    components
        .install_with_space(
            &components.offer("model.tiny").unwrap(),
            &source,
            &options,
            &Plenty,
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    ModelOffer {
        entry: "model.tiny".to_owned(),
        name: "model.tiny".to_owned(),
        version: "rev7".to_owned(),
        folder: components.files_folder("model.tiny").unwrap(),
    }
}

#[test]
fn a_model_of_the_library_is_taken_and_offered_as_the_profile_allows() {
    let scratch = Scratch::new("start-models");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    let offer = installed(&scratch.path("library"));

    let missing = ModelOffer {
        folder: scratch.path("elsewhere"),
        ..offer.clone()
    };
    let failure = core.take_model(&project, &missing, &task).unwrap_err();
    assert_eq!(failure.code, "EL-COMP-601", "{failure}");
    let root = scratch.path("").display().to_string();
    assert!(!failure.message.contains(&root), "{failure}");
    let cancelled = TaskContext::detached();
    cancelled.cancel();
    let failure = core.take_model(&project, &offer, &cancelled).unwrap_err();
    assert!(failure.is_cancelled(), "{failure}");
    assert!(core.start_choices(&project, &task).unwrap().is_empty());

    let model = core.take_model(&project, &offer, &task).unwrap();
    assert_eq!(model.name, "model.tiny");
    assert_eq!(model.source, "https://example.org/tiny");
    assert_eq!(model.revision, "rev7");
    assert!(model.bytes > 0);
    // The learning profile offers it with the reason why it cannot be chosen.
    let choices = core.start_choices(&project, &task).unwrap();
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].origin, StartOrigin::Model(model));
    let blocked = choices[0].blocked.as_ref().unwrap();
    assert_eq!(blocked.code, "EL-CORE-139", "{blocked}");
    // Where another model has the name of the entry, it goes by the name it is offered under.
    let renamed = ModelOffer {
        name: "model.tiny_2".to_owned(),
        ..offer
    };
    let second = core.take_model(&project, &renamed, &task).unwrap();
    assert_eq!(second.name, "model.tiny_2");
    assert_eq!(core.start_choices(&project, &task).unwrap().len(), 2);
}
