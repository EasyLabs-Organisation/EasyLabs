//! What `FakeCore` refuses as the core does: every call that writes files of a project, or
//! runs something of it, while the project is open for reading only; and the removal of a
//! block that is no variant or that something still uses.

mod common;

use common::fake::{block, fake, graph, new_project, recipe};
use easylabs_api::BlockKind;
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    BlockId, DeviceChoice, Language, LoraSpec, LoraTarget, Recipe, SafetyProfile, StartWeights,
};
use easylabs_workbench::{
    AgreedStart, Core, CoreFailure, CoreMethod, EvaluationChoice, ExportChoice, FakeCore,
    FakeSeedGroup, FakeSeedGroups, GraphBase, HoldOut, ManualClock, MediaChoice, MediaLabels,
    ModelOffer, NewBlock, ProjectInfo, RunId, SeedGroupId, TaskContext, TryOutRequest,
    TryOutSettings,
};
use std::{collections::BTreeSet, path::Path, sync::Arc};

/// The code of the refusal in a project that is open for reading only.
const READ_ONLY: &str = "EL-IR-321";

/// The fake core with an open project the user approved.
fn core() -> (FakeCore, ProjectInfo) {
    let core = fake(&Arc::new(ManualClock::new(0)));
    let project = core
        .create_project(&new_project("work/tiny"), &TaskContext::detached())
        .unwrap();
    (core, project)
}

/// Calls `method` if it writes files of `project` or runs something of it, and gives its
/// failure. None for a method that only reads, or that is about no project, so that a new
/// method has to be put in one of the two groups.
fn failure_of_writing(
    method: CoreMethod,
    core: &FakeCore,
    project: &ProjectInfo,
) -> Option<CoreFailure> {
    use CoreMethod as M;
    let task = &TaskContext::detached();
    let (run, group) = (RunId::new("run-1"), SeedGroupId::new("group-1"));
    let file = Path::new("notes/story.txt");
    let hold_out = HoldOut::default();
    let failure = match method {
        M::SaveGraph => core.save_graph(project, "graphs/new.json", &graph()).err(),
        M::SaveGraphWithLayout => {
            let (path, layout) = ("graphs/new.json", GraphLayout::empty());
            core.save_graph_with_layout(project, path, &graph(), &layout, &GraphBase::New)
                .err()
        }
        M::SaveRecipe => core
            .save_recipe(project, "recipes/new.json", &recipe(), &GraphBase::New)
            .err(),
        M::ImportDataset => core.import_dataset(project, file, None, task).err(),
        M::HoldOutPart => core
            .hold_out_part(project, "story", "parts", hold_out, task)
            .err(),
        M::StartRun => core.start_run(project, &recipe(), false).err(),
        M::ResumeRun => core.resume_run(project, &run, false).err(),
        M::StartRunOn => core
            .start_run_on(project, &recipe(), false, &AgreedStart::default())
            .err(),
        M::ReconnectRun => core.reconnect_run(project, &run, false).err(),
        M::GiveUpRun => core.give_up_run(project, &run).err(),
        M::CreateVariant => core.create_variant(project, &BlockId::new("std.mse")).err(),
        M::CreateBlock => {
            let block = NewBlock {
                name: "Mine".to_owned(),
                kind: BlockKind::Loss,
                language: Language::En,
            };
            core.create_block(project, &block).err()
        }
        M::DiscardVariant => core
            .discard_variant(project, &BlockId::new("my.loss"))
            .err(),
        M::AcceptEditedBlocks => core.accept_edited_blocks(project, task).err(),
        M::TakeModel => {
            let offer = ModelOffer {
                entry: "model.tiny".to_owned(),
                name: "model.tiny".to_owned(),
                version: "1".to_owned(),
                folder: "components/model.tiny".into(),
            };
            core.take_model(project, &offer, task).err()
        }
        M::CreateSeedGroup => core
            .create_seed_group(project, &recipe(), &[1, 2], task)
            .err(),
        M::NextSeedGroupRun => core.next_seed_group_run(project, &group, false).err(),
        M::InspectMedia => core.inspect_media(project, file, None, task).err(),
        M::ImportMedia => {
            let choice = MediaChoice {
                name: "pets".to_owned(),
                labels: MediaLabels::None,
                depth: None,
            };
            core.import_media(project, file, &choice, task).err()
        }
        M::RemoveDataset => core.remove_dataset(project, "taste", task).err(),
        M::RemoveRun => core.remove_run(project, &run, task).err(),
        M::RemoveSpareCheckpoints => core
            .remove_spare_checkpoints(project, &run, &[], task)
            .err(),
        M::RemoveMedia => core.remove_media(project, "pets", task).err(),
        M::RemoveMediaLeftovers => core.remove_media_leftovers(project, "pets", task).err(),
        // Deciding about agents changes files, and an agent sees nothing of such a project.
        M::Agents => core.agents(project, task).err(),
        M::OpenToAgents => core
            .open_to_agents(project, None, &BTreeSet::new(), task)
            .err(),
        M::AcceptAgentProposal => core.accept_agent_proposal(project, "a", "b", task).err(),
        M::RejectAgentProposal => core.reject_agent_proposal(project, "a", None, task).err(),
        M::UndoAgentChange => core.undo_agent_change(project, "a", "b", task).err(),
        M::Templates
        | M::CreateProject
        | M::OpenProject
        | M::TrustProject
        | M::Blocks
        | M::LoadGraph
        | M::LoadRecipe
        | M::CheckGraph
        | M::Datasets
        | M::PreviewDataset
        | M::Devices
        | M::Runs
        | M::RunDetail
        | M::RunEvents
        | M::CancelJob
        | M::TryOut
        | M::StartChoices
        | M::CheckRecipe
        | M::PreferenceDatasets
        | M::DescribePreferences
        | M::ExportRun
        | M::ParseSeeds
        | M::SeedGroups
        | M::SeedGroup
        | M::EvaluateRun
        | M::MediaDatasets
        | M::DescribeMedia
        | M::CheckMedia
        | M::TryOutModel
        | M::LoadGraphWithLayout
        | M::RunGraph
        | M::ChangedSinceRun
        | M::BlocksMark
        | M::RunMarks
        | M::VariantChanges
        | M::WaitingAgentProposals
        | M::BrokenOffAgentChanges
        | M::CloseToAgents
        | M::UnusableDatasets
        | M::DatasetUse
        | M::RunUse
        | M::SpareCheckpoints
        | M::Machines
        | M::AddMachine
        | M::ChangeMachine
        | M::RemoveMachine
        | M::CheckMachine
        | M::FilesToSend
        | M::LeaveJob
        | M::LookAtOldProject
        | M::CheckNewFolder
        | M::TakeOverProject
        | M::WhyNoProject => return None,
    };
    Some(failure.unwrap_or_else(|| panic!("{} answered", method.name())))
}

#[test]
fn a_project_open_for_reading_only_is_not_written() {
    let (core, project) = core();
    let task = &TaskContext::detached();
    let story = Path::new("notes/taste.txt");
    core.import_dataset(&project, story, None, task).unwrap();
    core.start_run(&project, &recipe(), false).unwrap();
    core.fake_seed_groups(|groups| {
        *groups = FakeSeedGroups {
            groups: Some(vec![FakeSeedGroup::new("group-1", recipe(), &[1, 2])]),
        }
    });
    let mut own = block("my.loss");
    own.spec.origin = Some(BlockId::new("std.mse"));
    assert!(core.add_own_block(&project.folder, own));

    assert!(core.withdraw_approval(&project.folder));
    let shown = core.open_project(&project.folder).unwrap();
    assert_eq!(
        shown.limits,
        SafetyProfile::Learning.limits(&FakeCore::HARDWARE),
        "nothing freer than in the strictest profile"
    );
    let before = (
        core.datasets(&shown, task).unwrap(),
        core.blocks(&shown, task).unwrap(),
        core.runs(&shown).unwrap(),
    );
    for method in CoreMethod::ALL {
        if let Some(failure) = failure_of_writing(method, &core, &shown) {
            assert_eq!(failure.code, READ_ONLY, "{}: {failure}", method.name());
        }
    }
    let after = (
        core.datasets(&shown, task).unwrap(),
        core.blocks(&shown, task).unwrap(),
        core.runs(&shown).unwrap(),
    );
    assert_eq!(after, before);
    assert_eq!(core.open_project(&project.folder).unwrap(), shown);

    // Approved again, it is written as before.
    let project = core
        .trust_project(&project.folder, SafetyProfile::Learning)
        .unwrap();
    core.save_graph(&project, "graphs/new.json", &graph())
        .unwrap();
    core.discard_variant(&project, &BlockId::new("my.loss"))
        .unwrap();
}

/// A recipe for the graphics card, whose driver starts only in an approved project.
fn on_the_graphics_card() -> Recipe {
    Recipe {
        device: DeviceChoice::Gpu,
        ..recipe()
    }
}

#[test]
fn a_project_open_for_reading_only_starts_no_graphics_card_and_merges_no_adapter() {
    let (core, project) = core();
    let task = &TaskContext::detached();
    let plain = core.start_run(&project, &recipe(), false).unwrap().run;
    let card = core
        .start_run(&project, &on_the_graphics_card(), false)
        .unwrap()
        .run;
    let mut with_adapter = recipe();
    with_adapter.start = Some(StartWeights::Run {
        run: plain.as_str().to_owned(),
        step: None,
    });
    with_adapter.adapter = Some(LoraSpec {
        rank: 4,
        alpha: 8.0,
        targets: vec![LoraTarget {
            tensor: "linear_1/weight".to_owned(),
            block: None,
        }],
    });
    let adapter = core.start_run(&project, &with_adapter, false).unwrap().run;
    assert!(core.withdraw_approval(&project.folder));

    let evaluate = |run: &RunId| {
        let choice = EvaluationChoice::default();
        let answer = core.evaluate_run(&project, run, &choice, task);
        answer.unwrap_err().code
    };
    let try_out = |run: &RunId| {
        let request = TryOutRequest {
            run: run.clone(),
            checkpoint: None,
            prompt: "a".to_owned(),
            settings: TryOutSettings::default(),
        };
        core.try_out(&project, &request).unwrap_err().code
    };
    let check = |recipe: &Recipe| {
        let answer = core.check_recipe(&project, recipe, task);
        answer.unwrap_err().code
    };
    let export = |run: &RunId| {
        let (folder, choice) = (Path::new("out"), ExportChoice::default());
        let answer = core.export_run(&project, run, folder, &choice, task);
        answer.unwrap_err().code
    };
    for code in [
        evaluate(&card),
        try_out(&card),
        check(&on_the_graphics_card()),
        export(&adapter),
    ] {
        assert_eq!(code, READ_ONLY);
    }
    // On the processor these only read: the fake core has no answer to give here.
    for code in [
        evaluate(&plain),
        try_out(&plain),
        check(&recipe()),
        export(&plain),
    ] {
        assert_eq!(code, "EL-WB-107");
    }
}

#[test]
fn only_a_variant_that_nothing_uses_is_discarded() {
    let (core, project) = core();
    let task = &TaskContext::detached();
    assert!(core.add_own_block(&project.folder, block("my.loss")));
    let own = core.discard_variant(&project, &BlockId::new("my.loss"));
    assert_eq!(own.unwrap_err().code, "EL-WB-104");

    let variant = core
        .create_variant(&project, &BlockId::new("my.loss"))
        .unwrap()
        .block;
    let mut using = graph();
    using.nodes[1].block = variant.clone();
    core.save_graph(&project, "graphs/second.json", &using)
        .unwrap();
    let used = core.discard_variant(&project, &variant).unwrap_err();
    assert_eq!(used.code, "EL-CORE-022");
    assert!(used.message.contains("graphs/second.json"), "{used}");
    let count = core.blocks(&project, task).unwrap().len();

    core.save_graph(&project, "graphs/second.json", &graph())
        .unwrap();
    core.discard_variant(&project, &variant).unwrap();
    assert_eq!(core.blocks(&project, task).unwrap().len(), count - 1);
}
