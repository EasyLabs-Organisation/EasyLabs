//! The parts of `FakeCore` that are set one by one: a part that is not set answers "not
//! available" with a text in both languages, a part that is set shows every state the
//! window has to draw.

mod common;

use common::fake::{fake, graph, new_project, recipe, started, step, template};
use common::{Wakes, finish};
use easylabs_i18n::{LANGUAGES, Translator};
use easylabs_ir::{Event, LossMeasure, StartWeights};
use easylabs_workbench::{
    AdapterMatrix, AgentChange, AgentFileState, AgentProposal, AgentSender, AgreedStart, Clock,
    CopyPlan, Core, CoreFailure, CoreMethod, DamagedDataset, DatasetUse, DetailsCount,
    EvaluationChoice, EvaluationInfo, ExportChoice, ExportInfo, ExportNaming, ExportedFile,
    FakeCore, FakeEvaluate, FakeExport, FakeLora, FakeMachines, FakeMedia, FakePreference,
    FakeSeedGroup, FakeSeedGroups, FakeStart, HeldOut, HoldOut, JobEnd, JobMessage, LeftThere,
    MachineConnection, MachineFacts, ManualClock, MediaChoice, MediaDatasetInfo, MediaDatasets,
    MediaFolder, MediaImportInfo, MediaKind, MediaLabels, MediaStage, Migration, ModelInfo,
    ModelOffer, Msg, NewFolder, OldProject, PreferenceInfo, ProjectInfo, RecipeCheck, RunId,
    RunState, RunUse, SeedGroupId, SpareCheckpoints, StartChoice, StartOrigin, Survey, TaskContext,
    TaskPoll, TaskRunner, TryOutRequest, TryOutSettings, WbError,
};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

/// The fake core with an open project.
fn core() -> (FakeCore, ProjectInfo) {
    core_at(&Arc::new(ManualClock::new(0)))
}

/// The same with the clock `clock`.
fn core_at(clock: &Arc<ManualClock>) -> (FakeCore, ProjectInfo) {
    let core = fake(clock);
    let project = core
        .create_project(&new_project("work/tiny"), &TaskContext::detached())
        .unwrap();
    (core, project)
}

fn offer() -> ModelOffer {
    ModelOffer {
        entry: "model.tiny".to_owned(),
        name: "model.tiny".to_owned(),
        version: "1".to_owned(),
        folder: "components/model.tiny".into(),
    }
}

fn media_choice(name: &str) -> MediaChoice {
    MediaChoice {
        name: name.to_owned(),
        labels: MediaLabels::FirstFolder,
        depth: None,
    }
}

fn try_out_request() -> TryOutRequest {
    TryOutRequest {
        run: RunId::new("run-1"),
        checkpoint: None,
        prompt: "a".to_owned(),
        settings: TryOutSettings::default(),
    }
}

/// A machine as a person enters it.
fn attic() -> MachineConnection {
    MachineConnection {
        name: "Attic".to_owned(),
        host: "lab.example".to_owned(),
        port: MachineConnection::SSH_PORT,
        user: "anna".to_owned(),
        key_file: None,
        folder: MachineConnection::usual_folder("anna"),
    }
}

/// What a check finds on a machine without a graphics card.
fn no_card() -> MachineFacts {
    MachineFacts {
        system: "Linux".to_owned(),
        architecture: "x86_64".to_owned(),
        memory_mib: 32_000,
        cards: Vec::new(),
        silent_driver: false,
    }
}

/// The failure of every method of a part, called once each.
fn failures(core: &dyn Core, project: &ProjectInfo) -> Vec<(CoreMethod, CoreFailure)> {
    let task = &TaskContext::detached();
    let (run, group) = (RunId::new("run-1"), SeedGroupId::new("group-1"));
    let (recipe, folder) = (recipe(), Path::new("out"));
    use CoreMethod as M;
    let old = OldProject {
        folder: "old".into(),
        survey: Survey::default(),
        plan: CopyPlan::default(),
    };
    let asked: Vec<(CoreMethod, Option<CoreFailure>)> = vec![
        (M::StartChoices, core.start_choices(project, task).err()),
        (M::TakeModel, core.take_model(project, &offer(), task).err()),
        (
            M::CheckRecipe,
            core.check_recipe(project, &recipe, task).err(),
        ),
        (
            M::PreferenceDatasets,
            core.preference_datasets(project, task).err(),
        ),
        (
            M::DescribePreferences,
            core.describe_preferences(project, "pairs", task).err(),
        ),
        (
            M::ExportRun,
            core.export_run(project, &run, folder, &ExportChoice::default(), task)
                .err(),
        ),
        (M::ParseSeeds, core.parse_seeds("1,2").err()),
        (
            M::CreateSeedGroup,
            core.create_seed_group(project, &recipe, &[1, 2], task)
                .err(),
        ),
        (
            M::NextSeedGroupRun,
            core.next_seed_group_run(project, &group, false).err(),
        ),
        (M::SeedGroups, core.seed_groups(project, task).err()),
        (M::SeedGroup, core.seed_group(project, &group, task).err()),
        (
            M::EvaluateRun,
            core.evaluate_run(project, &run, &EvaluationChoice::default(), task)
                .err(),
        ),
        (M::MediaDatasets, core.media_datasets(project, task).err()),
        (
            M::InspectMedia,
            core.inspect_media(project, folder, None, task).err(),
        ),
        (
            M::ImportMedia,
            core.import_media(project, folder, &media_choice("cats"), task)
                .err(),
        ),
        (
            M::DescribeMedia,
            core.describe_media(project, "cats", task).err(),
        ),
        (M::CheckMedia, core.check_media(project, "cats", task).err()),
        (
            M::RemoveMedia,
            core.remove_media(project, "cats", task).err(),
        ),
        (
            M::RemoveMediaLeftovers,
            core.remove_media_leftovers(project, "cats", task).err(),
        ),
        (
            M::TryOutModel,
            core.try_out_model(project, &run, task).err(),
        ),
        (M::TryOut, core.try_out(project, &try_out_request()).err()),
        (
            M::LookAtOldProject,
            core.look_at_old_project(folder, task).err(),
        ),
        (M::CheckNewFolder, core.check_new_folder(&old, folder).err()),
        (
            M::TakeOverProject,
            core.take_over_project(&old, folder, "new", task).err(),
        ),
        (M::WhyNoProject, core.why_no_project(folder).err()),
        (M::Machines, core.machines(task).err()),
        (M::AddMachine, core.add_machine(&attic()).err()),
        (M::ChangeMachine, core.change_machine(&attic()).err()),
        (M::RemoveMachine, core.remove_machine("Attic").err()),
        (M::CheckMachine, core.check_machine("Attic", task).err()),
        (
            M::FilesToSend,
            core.files_to_send(project, &recipe, task).err(),
        ),
        (
            M::StartRunOn,
            core.start_run_on(project, &recipe, false, &AgreedStart::default())
                .err(),
        ),
    ];
    asked
        .into_iter()
        .map(|(method, failure)| {
            let failure = failure.unwrap_or_else(|| panic!("{} answered", method.name()));
            (method, failure)
        })
        .collect()
}

#[test]
fn a_part_that_is_not_set_is_not_available_and_says_so_in_both_languages() {
    let (core, project) = core();
    let failures = failures(&core, &project);
    assert_eq!(failures.len(), 32);
    for (method, failure) in &failures {
        assert_eq!(failure.code, "EL-WB-107", "{}", method.name());
        assert!(failure.message.contains(method.name()), "{failure}");
        assert_eq!(core.calls(*method), 1, "{}", method.name());
    }
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        assert!(
            translator.explained_codes().any(|code| code == "EL-WB-107"),
            "{language:?}"
        );
    }
}

#[test]
fn a_part_is_held_back_as_asked_or_as_the_test_set_it() {
    let (core, project) = core();
    let task = &TaskContext::detached();
    let hold_out = HoldOut {
        seed: 3,
        per_mille: 200,
    };
    let story = Path::new("notes/story.txt");
    let added = core
        .import_dataset(&project, story, Some(hold_out), task)
        .unwrap();
    let Some(HeldOut::Parts(parts)) = &added.held_out else {
        panic!("no parts: {added:?}");
    };
    assert_eq!((parts.train.entries, parts.validation.entries), (800, 200));
    let splits = &added.dataset.manifest.splits;
    assert_eq!(splits[1].file, "data/story/validation.txt");
    assert_eq!(splits[1].bytes, parts.validation.bytes);

    // Without a part held back there is only one, and one can be taken from it later.
    let taste = Path::new("notes/taste.jsonl");
    let whole = core.import_dataset(&project, taste, None, task).unwrap();
    assert_eq!(whole.dataset.manifest.splits.len(), 1);
    let made = core
        .hold_out_part(&project, "taste", "taste_parts", hold_out, task)
        .unwrap();
    let splits = &made.dataset.manifest.splits;
    assert_eq!(splits[1].file, "data/taste_parts/validation.jsonl");
    let missing = core.hold_out_part(&project, "nothing", "parts", hold_out, task);
    assert_eq!(missing.unwrap_err().code, "EL-WB-101");

    // A file that cannot be divided, as the test says.
    core.fake_hold_out(|set| set.answer = Some(HeldOut::TooFew { units: 1 }));
    let short = Path::new("notes/short.txt");
    let added = core
        .import_dataset(&project, short, Some(hold_out), task)
        .unwrap();
    assert_eq!(added.held_out, Some(HeldOut::TooFew { units: 1 }));
    assert_eq!(added.dataset.manifest.splits.len(), 1);
    core.fake_hold_out(|asked| {
        assert_eq!(asked.imports.len(), 3);
        assert_eq!(asked.imports[1], (taste.to_owned(), None));
        assert_eq!(asked.parts[0].2, hold_out);
    });
}

#[test]
fn an_old_project_is_taken_over_and_a_stopped_one_goes_on() {
    let (core, _) = core();
    core.fake_old_project(|set| {
        set.found = Some(OldProject {
            folder: "any".into(),
            survey: Survey::default(),
            plan: CopyPlan::default(),
        });
        set.migration = Some(Migration {
            before_sharing: "",
            survey: Survey::default(),
            files: Vec::new(),
            written: Vec::new(),
            left_over: Vec::new(),
        });
    });
    let task = &TaskContext::detached();
    let (folder, new) = (Path::new("old"), Path::new("new"));
    let old = core.look_at_old_project(folder, task).unwrap();
    assert_eq!(old.folder, folder);
    assert_eq!(core.check_new_folder(&old, new), Ok(NewFolder::Free));

    let full = CoreFailure::other("EL-LEGACY-017", "full");
    core.set_failure(CoreMethod::TakeOverProject, Some(full.clone()));
    assert_eq!(
        core.take_over_project(&old, new, "Lab", task).unwrap_err(),
        full
    );
    assert_eq!(core.check_new_folder(&old, new), Ok(NewFolder::Unfinished));
    core.set_failure(CoreMethod::TakeOverProject, None);
    let taken = core.take_over_project(&old, new, "Lab", task).unwrap();
    assert_eq!(taken.project.file.name, "Lab");
    assert_eq!(taken.project.profile.profile(), None, "nobody approved it");
    assert_eq!(core.check_new_folder(&old, new), Ok(NewFolder::Free));
    assert_eq!(core.open_project(new).unwrap(), taken.project);
    core.fake_old_project(|asked| {
        assert_eq!(asked.looked_at, [folder]);
        assert_eq!(asked.taken.len(), 2);
    });
}

#[test]
fn a_failure_set_for_a_method_of_a_part_comes_first() {
    let (core, project) = core();
    for (method, _) in failures(&core, &project) {
        let failure = CoreFailure::other("EL-CORE-012", method.name());
        core.set_failure(method, Some(failure));
    }
    for (method, failure) in failures(&core, &project) {
        assert_eq!(failure.code, "EL-CORE-012", "{}", method.name());
    }
}

#[test]
fn a_held_method_waits_until_it_is_released_or_cancelled() {
    let (core, project) = core();
    core.fake_start(|start| start.choices = Some(Vec::new()));
    core.hold(CoreMethod::StartChoices);
    let core = Arc::new(core);
    let runner = TaskRunner::new(Wakes::new().waker.clone(), 2).unwrap();
    let ask = || {
        let (core, project) = (Arc::clone(&core), project.clone());
        runner.spawn(Msg::new("action.open"), true, move |task| {
            core.start_choices(&project, task)
        })
    };
    let (cancelled, released) = (ask(), ask());
    let deadline = Instant::now() + Duration::from_secs(20);
    while core.calls(CoreMethod::StartChoices) < 2 {
        assert!(Instant::now() < deadline, "the calls did not arrive");
        std::thread::sleep(Duration::from_millis(1));
    }
    cancelled.cancel();
    // A cancelled task reports the cancel, whichever way the runner words it.
    assert!(!matches!(finish(&cancelled), TaskPoll::Done(Ok(_))));
    assert!(
        matches!(released.poll(), TaskPoll::Running(_)),
        "a held call went on"
    );
    core.release(CoreMethod::StartChoices);
    assert!(matches!(finish(&released), TaskPoll::Done(Ok(choices)) if choices.is_empty()));
}

#[test]
fn a_choice_says_what_the_recipe_writes() {
    let origin = |name: &str| StartOrigin::Run {
        run: RunId::new(name),
        created_utc: None,
        graph: None,
        steps: vec![2, 4],
        last_loss: None,
        token_ids: None,
    };
    let start = origin("run-1").weights(Some(2));
    assert_eq!(
        start,
        StartWeights::Run {
            run: "run-1".to_owned(),
            step: Some(2),
        }
    );
    assert!(origin("run-1").is_meant_by(&start));
    assert!(!origin("run-2").is_meant_by(&start));
    // A model may have the name of a run and is still something else.
    let model = StartOrigin::Model(ModelInfo {
        name: "run-1".to_owned(),
        source: "library".to_owned(),
        revision: "1".to_owned(),
        bytes: 10,
    });
    assert!(!model.is_meant_by(&start));
    let start = model.weights(Some(2));
    assert_eq!(
        start,
        StartWeights::Model {
            name: "run-1".to_owned(),
        }
    );
    assert!(model.is_meant_by(&start));
    assert!(!origin("run-1").is_meant_by(&start));
}

/// A proposal of an agent for the graph file `file`.
fn proposal(id: &str, file: &str) -> AgentProposal {
    AgentProposal {
        id: id.to_owned(),
        sender: AgentSender::Agent {
            client: Some("helper".to_owned()),
        },
        change: Ok(AgentChange {
            sha256: format!("sha-{id}"),
            made: "2026-12-20T10:00:00Z".to_owned(),
            summary: "Another width.".to_owned(),
            file: file.to_owned(),
            state: AgentFileState::AsRead,
            lines: Vec::new(),
        }),
    }
}

#[test]
fn a_proposal_is_decided_on_once_and_only_as_it_was_shown() {
    let (core, project) = core();
    let task = &TaskContext::detached();
    let file = "graphs/main.json";
    let mut other = core.load_graph(&project, file).unwrap();
    other.name = "other".to_owned();
    let folder = &project.folder;
    assert!(core.add_agent_proposal(folder, proposal("a", file), Some(other.clone())));
    assert!(core.add_agent_proposal(folder, proposal("b", file), None));
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), None);
    core.open_to_agents(&project, None, &BTreeSet::new(), task)
        .unwrap();
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), Some(2));
    let accept = |id: &str, sha256: &str| core.accept_agent_proposal(&project, id, sha256, task);
    assert_eq!(accept("a", "sha-b").unwrap_err().code, "EL-MCP-406");
    assert_eq!(accept("a", "sha-a").unwrap(), file);
    assert_eq!(core.load_graph(&project, file).unwrap(), other);
    assert_eq!(accept("a", "sha-a").unwrap_err().code, "EL-MCP-404");
    // The other one was made for the graph as it was.
    assert_eq!(accept("b", "sha-b").unwrap_err().code, "EL-MCP-402");
    core.reject_agent_proposal(&project, "b", Some("sha-b"), task)
        .unwrap();
    assert!(core.break_off_agent_change(folder, proposal("c", file), &[file]));
    let info = core.agents(&project, task).unwrap();
    assert_eq!((info.proposals.len(), info.broken_off.len()), (0, 1));
    core.undo_agent_change(&project, "c", "sha-c", task)
        .unwrap();
    let info = core.agents(&project, task).unwrap();
    assert_eq!((info.proposals.len(), info.broken_off.len()), (1, 0));
    core.close_to_agents(&project, task).unwrap();
    assert_eq!(core.agents(&project, task).unwrap().released, None);
}

#[test]
fn a_model_taken_into_the_project_can_be_started_from() {
    let (core, project) = core();
    let task = TaskContext::detached();
    let blocked = StartChoice {
        origin: StartOrigin::Run {
            run: RunId::new("run-1"),
            created_utc: None,
            graph: None,
            steps: Vec::new(),
            last_loss: None,
            token_ids: None,
        },
        blocked: Some(WbError::Cancelled.into()),
    };
    assert!(!blocked.is_open());
    let model = ModelInfo {
        name: "tiny".to_owned(),
        source: "library".to_owned(),
        revision: "1".to_owned(),
        bytes: 10,
    };
    core.fake_start(|start| {
        *start = FakeStart {
            choices: Some(vec![blocked.clone()]),
            taken: Some(model.clone()),
            asked: Vec::new(),
        }
    });
    assert_eq!(core.take_model(&project, &offer(), &task).unwrap(), model);
    core.take_model(&project, &offer(), &task).unwrap();
    let choices = core.start_choices(&project, &task).unwrap();
    assert_eq!(choices.len(), 2, "a model taken twice is one choice");
    assert_eq!(choices[1].origin, StartOrigin::Model(model));
    assert!(choices[1].is_open());
    assert_eq!(core.fake_start(|start| start.asked.len()), 2);
}

#[test]
fn the_check_of_a_recipe_can_follow_the_recipe() {
    let (core, project) = core();
    let task = TaskContext::detached();
    core.fake_lora(|lora| {
        *lora = FakeLora::computed(|recipe| {
            if recipe.seed == 13 {
                return Err(CoreFailure::other("EL-ENGINE-404", "no matrix chosen"));
            }
            Ok(RecipeCheck {
                trainable: recipe.seed,
                frozen: 90,
                adapter_matrices: Vec::new(),
            })
        });
    });
    let mut asked = recipe();
    asked.seed = 10;
    let check = core.check_recipe(&project, &asked, &task).unwrap();
    assert_eq!((check.trainable, check.total()), (10, 100));
    asked.seed = 13;
    let failure = core.check_recipe(&project, &asked, &task).unwrap_err();
    assert_eq!(failure.code, "EL-ENGINE-404");
    assert_eq!(core.fake_lora(|lora| lora.asked.len()), 2);

    core.fake_lora(|lora| *lora = FakeLora::fixed(RecipeCheck::default()));
    assert_eq!(
        core.check_recipe(&project, &asked, &task).unwrap(),
        RecipeCheck::default()
    );
    let matrix = AdapterMatrix {
        parameter: "l1/weight".to_owned(),
        rows: 32,
        cols: 8,
    };
    assert_eq!(matrix.trained_numbers(4), 160);
}

#[test]
fn datasets_of_pairs_are_named_and_described() {
    let (core, project) = core();
    let task = TaskContext::detached();
    let info = |name: &str| PreferenceInfo {
        dataset: name.to_owned(),
        splits: Vec::new(),
    };
    core.fake_preference(|preference| {
        *preference = FakePreference {
            datasets: Some(vec![info("b"), info("a")]),
        }
    });
    assert_eq!(
        core.preference_datasets(&project, &task).unwrap(),
        ["a", "b"]
    );
    let described = core.describe_preferences(&project, "b", &task).unwrap();
    assert_eq!(described.dataset, "b");
    assert!(described.split("train").is_none());
    let failure = core
        .describe_preferences(&project, "text", &task)
        .unwrap_err();
    assert_eq!(failure.code, "EL-WB-101");
}

#[test]
fn an_export_names_the_folder_and_the_step_of_the_call() {
    let (core, project) = core();
    let task = TaskContext::detached();
    let run = RunId::new("run-1");
    core.fake_export(|export| {
        *export = FakeExport {
            answer: Some(ExportInfo {
                folder: "ignored".into(),
                step: 6,
                finished: true,
                naming: ExportNaming::Easylabs,
                files: vec![ExportedFile {
                    name: "model.safetensors".to_owned(),
                    bytes: 128,
                }],
                adapter: None,
            }),
            ..FakeExport::default()
        }
    });
    let folder = Path::new("people/anna/exported");
    let last = core
        .export_run(&project, &run, folder, &ExportChoice::default(), &task)
        .unwrap();
    assert_eq!((last.step, last.folder_name().as_str()), (6, "exported"));
    let choice = ExportChoice {
        step: Some(3),
        record_time: true,
    };
    let earlier = core
        .export_run(&project, &run, folder, &choice, &task)
        .unwrap();
    assert_eq!(earlier.step, 3);
    let asked = core.fake_export(|export| export.asked.clone());
    assert_eq!(asked[1], (run, folder.to_path_buf(), choice));
    assert!(
        !Path::new("people").exists(),
        "the fake core writes nothing"
    );
}

/// While an adapter is merged, an export says how far it is, and a cancel ends it.
#[test]
fn an_export_that_merges_says_how_far_it_is_until_it_is_cancelled() {
    let (core, project) = core();
    core.fake_export(|export| export.progress = Some((1, 4)));
    core.hold(CoreMethod::ExportRun);
    let runner = TaskRunner::new(Wakes::new().waker.clone(), 1).unwrap();
    let task = runner.spawn(Msg::new("action.open"), true, move |task| {
        let (run, choice) = (RunId::new("run-1"), ExportChoice::default());
        core.export_run(&project, &run, Path::new("exported"), &choice, task)
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    let at_a_quarter = || match task.poll() {
        TaskPoll::Running(progress) => progress.and_then(|at| at.fraction()) == Some(0.25),
        _ => panic!("the held export ended"),
    };
    while !at_a_quarter() {
        assert!(Instant::now() < deadline, "it never said how far it is");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(task.cancel());
    assert!(!matches!(finish(&task), TaskPoll::Done(Ok(_))));
}

#[test]
fn the_names_of_exported_weights_are_explained_in_both_languages() {
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        for naming in [ExportNaming::Easylabs, ExportNaming::Transformers] {
            translator.try_format(naming.text_key(), &[]).unwrap();
        }
        for stage in [
            MediaStage::Collecting,
            MediaStage::Copying,
            MediaStage::Checking,
        ] {
            translator.try_format(stage.note().key(), &[]).unwrap();
        }
    }
}

#[test]
fn a_group_computes_its_seeds_one_after_another() {
    let (core, project) = core();
    let task = TaskContext::detached();
    core.fake_seed_groups(|groups| groups.groups = Some(Vec::new()));
    assert!(core.seed_groups(&project, &task).unwrap().is_empty());

    let seeds = core.parse_seeds("1, 4-5").unwrap();
    assert_eq!(seeds, [1, 4, 5]);
    let group = core
        .create_seed_group(&project, &recipe(), &seeds, &task)
        .unwrap();
    assert_eq!(group.graph, "graphs/main.json");
    assert_eq!((group.finished_runs(), group.is_finished()), (0, false));
    assert_eq!(
        core.seed_groups(&project, &task).unwrap(),
        std::slice::from_ref(&group.group)
    );

    // A run that is still computing is not started a second time.
    let first = core
        .next_seed_group_run(&project, &group.group, false)
        .unwrap()
        .unwrap();
    assert_eq!(first.seed, 1);
    let failure = core
        .next_seed_group_run(&project, &group.group, false)
        .unwrap_err();
    assert_eq!(failure.code, "EL-WB-105");
    // A stopped run is continued, not made again.
    core.cancel_job(first.ticket.job).unwrap();
    let again = core
        .next_seed_group_run(&project, &group.group, false)
        .unwrap()
        .unwrap();
    assert_eq!((again.seed, &again.ticket.run), (1, &first.ticket.run));
    core.cancel_job(again.ticket.job).unwrap();

    let info = core.seed_group(&project, &group.group, &task).unwrap();
    assert!(info.members[0].run.is_some() && !info.members[0].finished);
    assert!(info.members[1].run.is_none());
    let detail = core.run_detail(&project, &first.ticket.run).unwrap();
    assert_eq!(detail.recipe.seed, 1);
}

#[test]
fn a_group_ends_when_every_run_is_finished() {
    let clock = Arc::new(ManualClock::new(0));
    let core = FakeCore::builder()
        .clock(clock)
        .template(common::fake::template())
        .graph("graphs/main.json", common::fake::graph())
        .fake_seed_groups(FakeSeedGroups {
            groups: Some(vec![FakeSeedGroup::new("mine", recipe(), &[7, 8])]),
        })
        .build();
    let project = core
        .create_project(&new_project("work/tiny"), &TaskContext::detached())
        .unwrap();
    let group = SeedGroupId::new("mine");
    let mut computed = Vec::new();
    while let Some(next) = core.next_seed_group_run(&project, &group, false).unwrap() {
        computed.push(next.seed);
        core.pump();
        assert!(computed.len() <= 2, "a finished run was computed again");
    }
    assert_eq!(computed, [7, 8]);
    let info = core
        .seed_group(&project, &group, &TaskContext::detached())
        .unwrap();
    assert!(info.is_finished());
}

#[test]
fn seeds_nobody_can_use_are_refused_with_the_codes_of_the_core() {
    let (core, project) = core();
    let task = TaskContext::detached();
    core.fake_seed_groups(|groups| groups.groups = Some(Vec::new()));
    for (text, code) in [
        ("", "EL-CORE-101"),
        ("1-99", "EL-CORE-102"),
        ("0-18446744073709551615", "EL-CORE-102"),
        ("1,1", "EL-CORE-103"),
        ("1,x", "EL-CORE-104"),
        ("1,", "EL-CORE-104"),
        ("5-1", "EL-CORE-104"),
    ] {
        assert_eq!(core.parse_seeds(text).unwrap_err().code, code, "{text}");
    }
    let failure = core
        .create_seed_group(&project, &recipe(), &[2, 2], &task)
        .unwrap_err();
    assert_eq!(failure.code, "EL-CORE-103");
}

#[test]
fn an_evaluation_carries_the_split_and_the_step_of_the_call() {
    let (core, project) = core();
    let task = TaskContext::detached();
    let result = EvaluationInfo {
        run: RunId::new("run-1"),
        step: 6,
        dataset: "tiny".to_owned(),
        split: "train".to_owned(),
        loss: 1.5,
        correct: Some(3),
        positions: 12,
        sequences: 4,
        trained_on: false,
        other_data: false,
        start_unknown: false,
        pairs: None,
        measure: LossMeasure {
            loss: None,
            loss_sha256: None,
            from_pairs: false,
            data_sha256: "0".repeat(64),
        },
    };
    assert_eq!(result.accuracy(), Some(0.25));
    core.fake_evaluate(|evaluate| {
        *evaluate = FakeEvaluate {
            results: Some(vec![result.clone()]),
            asked: Vec::new(),
        }
    });
    let choice = EvaluationChoice::default();
    let found = core
        .evaluate_run(&project, &result.run, &choice, &task)
        .unwrap();
    assert_eq!((found.step, found.split.as_str()), (6, "validation"));
    let unknown = core
        .evaluate_run(&project, &RunId::new("run-2"), &choice, &task)
        .unwrap_err();
    assert_eq!(unknown.code, "EL-WB-101");
    assert_eq!(core.fake_evaluate(|evaluate| evaluate.asked.len()), 2);
}

#[test]
fn media_are_taken_in_listed_and_removed() {
    let (core, project) = core();
    let task = TaskContext::detached();
    let dataset = MediaDatasetInfo {
        name: "ignored".to_owned(),
        files: 2,
        bytes: 200,
        kinds: vec![(MediaKind::Image, 2)],
        problem: None,
        beyond: None,
    };
    core.fake_media(|media| {
        *media = FakeMedia {
            list: Some(MediaDatasets {
                datasets: Vec::new(),
                unfinished: vec!["dogs".to_owned()],
            }),
            import: Some(MediaImportInfo {
                dataset,
                skipped: Vec::new(),
                skipped_count: 0,
                mismatched: Vec::new(),
                mismatched_count: 0,
                photo_details: DetailsCount::default(),
                unlabeled: 0,
            }),
            ..FakeMedia::default()
        }
    });
    let folder = MediaFolder {
        files: 2,
        entries: 3,
        more: false,
        most: Some(3),
    };
    core.fake_media(|media| media.folder = Some(folder));
    assert_eq!(
        core.inspect_media(&project, Path::new("photos"), None, &task)
            .unwrap(),
        folder
    );
    let choice = media_choice("cats");
    let made = core
        .import_media(&project, Path::new("photos"), &choice, &task)
        .unwrap();
    assert_eq!(made.dataset.name, "cats");
    let twice = core
        .import_media(&project, Path::new("photos"), &choice, &task)
        .unwrap_err();
    assert_eq!(twice.code, "EL-WB-102");
    assert_eq!(core.check_media(&project, "cats", &task).unwrap().files, 2);
    let undescribed = core.describe_media(&project, "cats", &task).unwrap_err();
    assert_eq!(undescribed.code, "EL-WB-107");

    assert_eq!(
        core.remove_media_leftovers(&project, "dogs", &task)
            .unwrap(),
        1
    );
    assert_eq!(core.remove_media(&project, "cats", &task).unwrap(), 3);
    assert_eq!(
        core.media_datasets(&project, &task).unwrap(),
        MediaDatasets::default()
    );
}

/// A machine is entered, checked, computes a run, is let go of and connected to again.
#[test]
fn a_run_on_another_machine_is_let_go_of_and_found_again() {
    let clock = Arc::new(ManualClock::new(0));
    let (core, project) = core_at(&clock);
    let task = TaskContext::detached();
    core.fake_machines(|set| {
        *set = FakeMachines {
            machines: Some(Vec::new()),
            facts: Some(no_card()),
            ..FakeMachines::default()
        }
    });
    core.add_machine(&attic()).unwrap();
    let twice = core.add_machine(&attic()).unwrap_err();
    assert_eq!(twice.code, "EL-REMOTE-113");
    let agreed = AgreedStart {
        machine: "Attic".to_owned(),
        connection: core.machines(&task).unwrap()[0].id.clone(),
        files: Vec::new(),
    };
    let start = || core.start_run_on(&project, &recipe(), false, &agreed);
    assert_eq!(start().unwrap_err().code, "EL-REMOTE-115");
    assert!(core.check_machine("Attic", &task).unwrap().facts.is_some());
    let other_way = AgreedStart {
        connection: "another".to_owned(),
        ..agreed.clone()
    };
    let refused = core.start_run_on(&project, &recipe(), false, &other_way);
    assert_eq!(refused.unwrap_err().code, "EL-CORE-188");
    let ticket = start().unwrap();
    let jobs = core.active_jobs();
    assert_eq!(jobs[0].machine.as_deref(), Some("Attic"));
    assert!(core.leave_job(ticket.job).unwrap());
    let messages = ticket.feed.poll();
    assert!(
        matches!(&messages[..], [JobMessage::Ended(JobEnd::Failed(failure))]
            if failure.code == "EL-CORE-181"),
        "{messages:?}"
    );
    let summary = core.runs(&project).unwrap().remove(0);
    assert_eq!(summary.state, RunState::Interrupted);
    assert!(!summary.resumable, "it may still compute there");
    let place = summary.place.unwrap();
    assert_eq!(place.machine.as_deref(), Some("Attic"));
    assert_eq!(place.left, LeftThere::Run);
    assert!(core.resume_run(&project, &summary.run, false).is_err());
    // The machine may never come back; the run then goes on here.
    let lost = start().unwrap();
    assert!(core.leave_job(lost.job).unwrap());
    core.give_up_run(&project, &lost.run).unwrap();
    let runs = core.runs(&project).unwrap();
    let given_up = runs.iter().find(|entry| entry.run == lost.run).unwrap();
    assert!(given_up.place.is_none() && given_up.resumable);
    let twice = core.give_up_run(&project, &lost.run).unwrap_err();
    assert_eq!(twice.code, "EL-CORE-183");
    let again = core.reconnect_run(&project, &summary.run, false).unwrap();
    // Later than the last step of the run.
    clock.advance(1_000);
    core.pump();
    assert_eq!(
        again.feed.poll().last(),
        Some(&JobMessage::Ended(JobEnd::Finished))
    );
    let runs = core.runs(&project).unwrap();
    let after = runs.into_iter().find(|entry| entry.run == summary.run);
    assert_eq!(after.unwrap().place.unwrap().left, LeftThere::Nothing);
    // A run on this computer is not let go of.
    let here = core.start_run(&project, &recipe(), false).unwrap();
    assert!(!core.leave_job(here.job).unwrap());
    core.remove_machine("Attic").unwrap();
    assert!(core.machines(&task).unwrap().is_empty());
}

/// The machine has another address now than when the run was sent there. Whether it is still the
/// same machine only the user can say, and it is asked once.
#[test]
fn a_run_is_found_over_another_connection_once_the_user_confirmed_the_machine() {
    let (core, project) = core();
    let task = TaskContext::detached();
    core.fake_machines(|set| {
        set.machines = Some(Vec::new());
        set.facts = Some(no_card());
    });
    core.add_machine(&attic()).unwrap();
    let agreed = AgreedStart {
        machine: "Attic".to_owned(),
        connection: core.check_machine("Attic", &task).unwrap().id,
        files: Vec::new(),
    };
    let sent = core
        .start_run_on(&project, &recipe(), false, &agreed)
        .unwrap();
    assert!(core.leave_job(sent.job).unwrap());
    core.change_machine(&MachineConnection {
        host: "other.example".to_owned(),
        ..attic()
    })
    .unwrap();
    let refused = core.reconnect_run(&project, &sent.run, false).unwrap_err();
    assert_eq!(refused.code, "EL-CORE-185");
    let again = core.reconnect_run(&project, &sent.run, true).unwrap();
    assert!(core.leave_job(again.job).unwrap());
    assert!(core.reconnect_run(&project, &sent.run, false).is_ok());
}

#[test]
fn a_folder_fits_as_long_as_everything_was_counted_and_the_profile_allows_it() {
    let folder = |entries, more, most| MediaFolder {
        files: entries,
        entries,
        more,
        most,
    };
    assert!(folder(2_000, false, Some(2_000)).fits());
    assert!(!folder(2_001, false, Some(2_000)).fits());
    assert!(!folder(2_000, true, Some(2_000)).fits());
    assert!(folder(1_000_000, true, None).fits());
}

#[test]
fn a_dataset_that_cannot_be_used_holds_its_name_until_it_is_removed() {
    let (core, project) = core();
    let task = &TaskContext::detached();
    let none = core.unusable_datasets(&project, task).unwrap();
    assert!(none.is_empty(), "{none:?}");
    let damaged = DamagedDataset {
        name: "words".to_owned(),
        problem: CoreFailure::other("EL-DATA-021", "the description names another dataset"),
        removable: true,
    };
    core.fake_unusable(|set| {
        set.damaged = vec![damaged.clone()];
        set.unfinished = vec!["my_story".to_owned()];
    });
    let found = core.unusable_datasets(&project, task).unwrap();
    assert_eq!(found.damaged, std::slice::from_ref(&damaged));
    assert_eq!(found.unfinished, ["my_story"]);

    let story = Path::new("notes/My Story.txt");
    let import = |file: &Path| core.import_dataset(&project, file, None, task);
    assert_eq!(import(story).unwrap_err().code, "EL-DATA-019");
    let taste = import(Path::new("notes/taste.txt")).unwrap();
    let taste = &taste.dataset.manifest.name;
    let split = core.hold_out_part(&project, taste, "my_story", HoldOut::default(), task);
    assert_eq!(split.unwrap_err().code, "EL-DATA-019");
    let words = import(Path::new("notes/words.txt"));
    assert_eq!(words.unwrap_err().code, "EL-WB-102");

    // The damaged one can be asked about and goes; the name is free again then.
    let used = core.dataset_use(&project, "words", task).unwrap();
    assert_eq!(used, DatasetUse::default());
    assert_eq!(core.remove_dataset(&project, "words", task).unwrap(), 1);
    assert!(import(Path::new("notes/words.txt")).is_ok());

    let removed = core.remove_media_leftovers(&project, "my_story", task);
    assert_eq!(removed.unwrap(), 1);
    // The dataset is named after its file, as the core names it.
    let added = import(story).unwrap();
    assert_eq!(added.dataset.manifest.name, "my_story");
}

#[test]
fn a_dataset_of_text_goes_unless_a_run_is_said_to_compute_with_it() {
    let (core, project) = core();
    let task = &TaskContext::detached();
    let file = Path::new("notes/story.txt");
    core.import_dataset(&project, file, None, task).unwrap();
    let used = core.dataset_use(&project, "story", task).unwrap();
    assert_eq!(used, DatasetUse::default());
    core.fake_dataset_use(|used| used.running.push("run-1".to_owned()));
    let refused = core.remove_dataset(&project, "story", task).unwrap_err();
    assert_eq!(refused.code, "EL-CORE-030", "{refused:?}");

    core.fake_dataset_use(|used| used.running.clear());
    // Its file and its description.
    assert_eq!(core.remove_dataset(&project, "story", task).unwrap(), 2);
    let left = core.datasets(&project, task).unwrap();
    assert!(left.iter().all(|dataset| dataset.manifest.name != "story"));
    assert_eq!(core.remove_dataset(&project, "story", task).unwrap(), 0);
    assert!(core.dataset_use(&project, "story", task).is_err());
}

#[test]
fn a_run_goes_unless_it_computes_here_or_elsewhere() {
    let clock = Arc::new(ManualClock::new(0));
    let (core, project) = core_at(&clock);
    let task = &TaskContext::detached();
    core.fake_machines(|set| {
        set.machines = Some(Vec::new());
        set.facts = Some(no_card());
    });
    core.add_machine(&attic()).unwrap();
    let agreed = AgreedStart {
        machine: "Attic".to_owned(),
        connection: core.check_machine("Attic", task).unwrap().id,
        files: Vec::new(),
    };
    let sent = core
        .start_run_on(&project, &recipe(), false, &agreed)
        .unwrap();
    assert!(core.leave_job(sent.job).unwrap());
    let here = core.start_run(&project, &recipe(), false).unwrap().run;
    for (run, code) in [
        (&here, "EL-CORE-005"),
        (&sent.run, "EL-CORE-196"),
        (&RunId::new("run-99"), "EL-WB-101"),
    ] {
        let asked = core.run_use(&project, std::slice::from_ref(run), task);
        assert_eq!(asked.unwrap_err().code, code);
        let refused = core.remove_run(&project, run, task).unwrap_err();
        assert_eq!(refused.code, code, "{refused:?}");
    }
    assert_eq!(core.runs(&project).unwrap().len(), 2);

    // Later than the last step of the run.
    clock.advance(1_000);
    core.pump();
    core.give_up_run(&project, &sent.run).unwrap();
    let both = [here.clone(), sent.run.clone()];
    assert_eq!(
        core.run_use(&project, &both, task).unwrap(),
        RunUse::default()
    );
    core.fake_run_removal(|set| {
        set.used.bytes = 7;
        set.used.recipes = vec!["recipes/train.json".to_owned()];
        set.left = vec!["runs/.removed-1-run-1/events.jsonl".to_owned()];
    });
    let used = core.run_use(&project, &both, task).unwrap();
    assert_eq!((used.bytes, used.recipes.len()), (14, 1));
    let removal = core.remove_run(&project, &here, task).unwrap();
    assert_eq!((removal.bytes, removal.left.len()), (7, 1));
    let left = core.runs(&project).unwrap();
    assert!(left.iter().all(|entry| entry.run == sent.run) && left.len() == 1);
    assert!(core.remove_run(&project, &here, task).is_err());
    assert!(core.run_detail(&project, &here).is_err());
}

/// As in the core: all but the last checkpoint and those something begins with, and only of a run
/// that is finished. The run goes on telling its curve, without the checkpoints that are gone.
#[test]
fn the_spare_checkpoints_of_a_finished_run_go() {
    let checkpoint = |step: u64| {
        JobMessage::Event(Event::Checkpoint {
            step,
            file: format!("checkpoints/part1/step{step}.safetensors"),
            sha256: "0".repeat(64),
        })
    };
    let done = Event::Finished { step: 3, loss: 1.0 };
    let mut messages = vec![started(0)];
    for at in 1..=3 {
        messages.extend([step(at, 1.0), checkpoint(at)]);
    }
    messages.extend([JobMessage::Event(done), JobMessage::Ended(JobEnd::Finished)]);
    let clock = Arc::new(ManualClock::new(0));
    let core = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .template(template())
        .graph("graphs/main.json", graph())
        .run_script(messages.into_iter().map(|message| (100, message)).collect())
        .build();
    let task = &TaskContext::detached();
    let project = core.create_project(&new_project("p"), task).unwrap();
    let run = core.start_run(&project, &recipe(), false).unwrap().run;
    let spare = || core.spare_checkpoints(&project, &run, None, task).unwrap();
    let files = |steps: &[u64]| -> Vec<String> {
        let file = |step| format!("runs/{run}/checkpoints/part1/step{step}.safetensors");
        steps.iter().map(file).collect()
    };
    let remove = |steps: &[u64]| core.remove_spare_checkpoints(&project, &run, &files(steps), task);
    let steps = || {
        let mut steps = Vec::new();
        let mut take = |event: &Event| {
            if let Event::Checkpoint { step, .. } = event {
                steps.push(*step);
            }
        };
        core.run_events(&project, &run, task, &mut take).unwrap();
        steps
    };
    assert_eq!(spare(), SpareCheckpoints::default(), "it computes");
    assert_eq!(remove(&[1]).unwrap_err().code, "EL-CORE-005");
    clock.advance(1_000);
    core.pump();
    assert_eq!(steps(), [1, 2, 3]);

    core.fake_run_removal(|set| set.checkpoint_bytes = 7);
    let expected = SpareCheckpoints {
        bytes: 14,
        files: files(&[1, 2]),
        all: 3,
        begun_with: Vec::new(),
    };
    assert_eq!(spare(), expected);
    let begins_with_one = SpareCheckpoints {
        bytes: 7,
        files: files(&[2]),
        all: 3,
        begun_with: vec![1],
    };
    let needed = core.spare_checkpoints(&project, &run, Some(1), task);
    assert_eq!(needed.unwrap(), begins_with_one);
    core.fake_run_removal(|set| set.begun_with = vec![1]);
    assert_eq!(spare(), begins_with_one);
    assert_eq!(remove(&[1, 2]).unwrap().bytes, 7);
    assert_eq!(steps(), [1, 3]);
    core.fake_run_removal(|set| set.begun_with.clear());
    assert_eq!(remove(&[2]).unwrap().bytes, 0, "nobody agreed to the other");
    assert_eq!(steps(), [1, 3]);
    assert_eq!(remove(&[1]).unwrap().bytes, 7);
    assert_eq!(steps(), [3]);
    assert_eq!(core.runs(&project).unwrap()[0].state, RunState::Finished);
    let unknown = core.spare_checkpoints(&project, &RunId::new("run-99"), None, task);
    assert_eq!(unknown.unwrap_err().code, "EL-WB-101");
}

/// As in the core: the seed of a removed run counts as one that was not computed yet, and the
/// last run of a group takes the group with it.
#[test]
fn a_group_forgets_a_run_that_was_removed() {
    let clock = Arc::new(ManualClock::new(0));
    let (core, project) = core_at(&clock);
    let task = &TaskContext::detached();
    core.fake_seed_groups(|groups| groups.groups = Some(Vec::new()));
    let group = core
        .create_seed_group(&project, &recipe(), &[7, 8], task)
        .unwrap()
        .group;
    let next = || {
        let next = core.next_seed_group_run(&project, &group, false).unwrap();
        clock.advance(1_000);
        core.pump();
        next.map(|next| (next.seed, next.ticket.run))
    };
    let (_, first) = next().unwrap();
    let (_, second) = next().unwrap();
    core.remove_run(&project, &first, task).unwrap();
    let info = core.seed_group(&project, &group, task).unwrap();
    assert!(info.members[0].run.is_none() && info.members[1].finished);
    let (seed, again) = next().unwrap();
    assert_eq!(seed, 7);
    core.remove_run(&project, &second, task).unwrap();
    assert_eq!(
        core.seed_groups(&project, task).unwrap(),
        std::slice::from_ref(&group)
    );
    core.remove_run(&project, &again, task).unwrap();
    assert!(core.seed_groups(&project, task).unwrap().is_empty());
}
