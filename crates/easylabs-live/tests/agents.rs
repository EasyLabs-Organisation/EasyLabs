//! Agents through the gateway of the window, with the real core: the user lets them in, sees
//! what each proposes, and accepting changes the file, unless it was changed meanwhile.

mod common;

#[path = "../../easylabs-core/tests/common/by_agent.rs"]
mod by_agent;

use by_agent::propose;
use common::{Scratch, easylabs, live, new_project};
use easylabs_ir::{JsonFile, Recipe};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    AgentChange, AgentFileState, AgentProposal, AgentRelease, AgentSender, AgentsInfo, Core,
    ProjectInfo, SourceChange, TaskContext,
};
use std::{collections::BTreeSet, fs, path::Path};

const RECIPE: &str = "recipes/default.json";

fn agents(core: &LiveCore, project: &ProjectInfo) -> AgentsInfo {
    core.agents(project, &TaskContext::detached()).unwrap()
}

fn let_in(core: &LiveCore, project: &ProjectInfo, released: &[AgentRelease]) {
    let released = released.iter().copied().collect();
    let shown = agents(core, project).released;
    core.open_to_agents(project, shown.as_ref(), &released, &TaskContext::detached())
        .unwrap();
}

/// The recipe of the project in `folder` with `steps` steps, as the text of its file.
fn recipe_with(folder: &Path, steps: u64) -> String {
    let mut recipe = Recipe::load(&folder.join(RECIPE)).unwrap();
    recipe.steps = steps;
    String::from_utf8(recipe.to_json().unwrap()).unwrap()
}

fn change_of(proposal: &AgentProposal) -> &AgentChange {
    proposal
        .change
        .as_ref()
        .unwrap_or_else(|failure| panic!("{failure:?}"))
}

#[test]
fn a_proposal_is_shown_accepted_and_in_the_file() {
    let scratch = Scratch::new("agents-accepted");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    let task = TaskContext::detached();
    // Nothing is open before the user says so, and the window has nothing to show.
    assert_eq!(agents(&core, &project).released, None);
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), None);
    let_in(&core, &project, &[AgentRelease::RunLogs]);
    assert_eq!(
        agents(&core, &project).released,
        Some(BTreeSet::from([AgentRelease::RunLogs]))
    );
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), Some(0));

    let content = recipe_with(&folder, 77);
    let id = propose(core.core(), &folder, "helper", RECIPE, &content);
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), Some(1));
    let info = agents(&core, &project);
    let proposal = &info.proposals[0];
    assert_eq!(proposal.id, id);
    let helper = Some("helper".to_owned());
    assert_eq!(
        proposal.sender,
        AgentSender::Agent {
            client: helper.clone()
        }
    );
    let change = change_of(proposal);
    assert_eq!(change.file, RECIPE);
    assert_eq!(change.state, AgentFileState::AsRead);
    let differs: Vec<SourceChange> = change
        .lines
        .iter()
        .map(|line| line.change)
        .filter(|change| *change != SourceChange::Same)
        .collect();
    assert_eq!(differs, [SourceChange::Removed, SourceChange::Added]);
    assert_eq!(info.calls.last().unwrap().client, helper);
    assert_eq!(core.load_recipe(&project, RECIPE).unwrap().steps, 30);

    let file = core
        .accept_agent_proposal(&project, &id, &change.sha256, &task)
        .unwrap();
    assert_eq!(file, RECIPE);
    assert_eq!(core.load_recipe(&project, RECIPE).unwrap().steps, 77);
    assert_eq!(core.waiting_agent_proposals(&project).unwrap(), Some(0));
    core.close_to_agents(&project, &task).unwrap();
    assert_eq!(agents(&core, &project).released, None);
}

#[test]
fn what_was_saved_meanwhile_stays_and_the_window_says_so() {
    let scratch = Scratch::new("agents-stale");
    let core = live(&scratch.path("home"));
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    let task = TaskContext::detached();
    let_in(&core, &project, &[]);
    let content = recipe_with(&folder, 77);
    let id = propose(core.core(), &folder, "helper", RECIPE, &content);
    let mine = recipe_with(&folder, 12);
    fs::write(folder.join(RECIPE), &mine).unwrap();

    let info = agents(&core, &project);
    let change = change_of(&info.proposals[0]);
    assert_eq!(change.state, AgentFileState::ChangedSince);
    let failure = core
        .accept_agent_proposal(&project, &id, &change.sha256, &task)
        .unwrap_err();
    assert_eq!(failure.code, "EL-MCP-402", "{failure:?}");
    let place = scratch.path("").to_string_lossy().into_owned();
    assert!(!failure.message.contains(&place), "{failure:?}");
    assert_eq!(fs::read_to_string(folder.join(RECIPE)).unwrap(), mine);

    core.reject_agent_proposal(&project, &id, Some(&change.sha256), &task)
        .unwrap();
    assert!(agents(&core, &project).proposals.is_empty());
    assert_eq!(fs::read_to_string(folder.join(RECIPE)).unwrap(), mine);
}

#[test]
fn a_folder_the_user_did_not_allow_shows_no_agent_anything() {
    let scratch = Scratch::new("agents-not-allowed");
    let folder = scratch.path("lab");
    let owner = live(&scratch.path("home"));
    let project = new_project(&owner, &folder);
    let_in(&owner, &project, &[]);
    let content = recipe_with(&folder, 77);
    propose(owner.core(), &folder, "helper", RECIPE, &content);
    assert_eq!(owner.broken_off_agent_changes(&project).unwrap(), 0);
    let left = format!("proposals/.{}.accepting", "a".repeat(32));
    fs::write(folder.join(left), "{}").unwrap();
    assert_eq!(owner.broken_off_agent_changes(&project).unwrap(), 1);
    owner
        .close_to_agents(&project, &TaskContext::detached())
        .unwrap();
    assert_eq!(owner.broken_off_agent_changes(&project).unwrap(), 1);

    // The same folder on the computer of somebody else, with a proposal in it.
    let other = live(&scratch.path("other"));
    let project = other.open_project(&folder).unwrap();
    assert_eq!(other.waiting_agent_proposals(&project).unwrap(), None);
    assert_eq!(other.broken_off_agent_changes(&project).unwrap(), 0);
    let task = TaskContext::detached();
    for failure in [
        other.agents(&project, &task).unwrap_err(),
        other
            .open_to_agents(&project, None, &BTreeSet::new(), &task)
            .unwrap_err(),
    ] {
        assert_eq!(failure.code, "EL-IR-321", "{failure:?}");
    }
}

#[test]
fn the_window_and_the_command_line_decide_about_the_same_project() {
    let scratch = Scratch::new("agents-command-line");
    let home = scratch.path("home");
    let core = live(&home);
    let folder = scratch.path("lab");
    let project = new_project(&core, &folder);
    let lab = folder.to_str().unwrap();
    easylabs(&home, &["open-to-agents", "--project", lab, "--samples"]);
    assert_eq!(
        agents(&core, &project).released,
        Some(BTreeSet::from([AgentRelease::DatasetSamples]))
    );
    // Closed on the command line, it stays so for a window that still shows it as open.
    let shown = agents(&core, &project).released;
    easylabs(&home, &["close-to-agents", "--project", lab]);
    let task = TaskContext::detached();
    let failure = core
        .open_to_agents(&project, shown.as_ref(), &BTreeSet::new(), &task)
        .unwrap_err();
    assert_eq!(failure.code, "EL-CORE-164", "{failure:?}");
    assert_eq!(agents(&core, &project).released, None);
    let_in(&core, &project, &[]);
    core.close_to_agents(&project, &task).unwrap();
    let output = easylabs(&home, &["agents", "--project", lab]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("agents see nothing"), "{text}");
}
