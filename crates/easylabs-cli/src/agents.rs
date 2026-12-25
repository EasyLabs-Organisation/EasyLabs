//! The commands for agents: serving one over the standard input and output, letting agents
//! into a project or not, and what they did.
//!
//! A proposal is accepted or rejected in the window only, where a person sees what it would
//! change.

use crate::{
    args::Invocation,
    commands::{opened, project, shown, typed_project},
};
use easylabs_core::{
    AgentCallEnd, AgentFileState, AgentOverview, AgentProposal, AgentRelease, AgentSender,
    AgentSessionEnd, AgentTimes, Core, CoreError, KnownFolders, LineChange, SourceDiff,
    agent_client_entry, clean_text,
};
use std::{
    collections::BTreeSet,
    env,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    process,
    time::Duration,
};

/// How long one step of a session may take. An agent program that ends closes the input,
/// which ends the session at once; these times are for one that hangs. It may stay open over
/// a weekend without a request, and may read slowly.
const TIMES: AgentTimes = AgentTimes {
    waiting: Duration::from_secs(7 * 24 * 60 * 60),
    handling: Duration::from_secs(10 * 60),
    writing: Duration::from_secs(60),
};

/// How many of the last calls of agents are listed.
const LISTED_CALLS: usize = 10;

/// The most bytes of the entry for an agent program that are written: two paths and little
/// more.
const MAX_ENTRY_BYTES: usize = 16_384;

/// Serves the agent program that started this command until it closes the input. The standard
/// output holds the messages of the protocol and nothing else.
pub fn serve(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let folder = invocation.path("project").cloned().unwrap_or_default();
    let input = io::stdin();
    if input.is_terminal() {
        eprintln!(
            "easylabs: an agent program starts this command and talks to it; run by hand it only \
             waits. \"easylabs help mcp\" says how to enter it there. Ctrl+C ends it."
        );
    }
    let session = core.serve_agent(&folder, input.lock(), io::stdout().lock(), TIMES, |error| {
        crate::report(&error, &KnownFolders::default());
        process::exit(1);
    })?;
    if session.end == AgentSessionEnd::MessageLimit {
        eprintln!("easylabs: the session ended, since it sent as many messages as one may");
    }
    if session.unrecorded > 0 {
        eprintln!(
            "easylabs: {} calls of the agent could not be recorded in the settings folder; a \
             proposal one of them made is shown as one of an unknown sender",
            session.unrecorded
        );
    }
    Ok(())
}

/// What the help of the command `mcp` says about entering it in an agent program.
pub fn how_to_enter() -> String {
    format!(
        "An agent program, such as an assistant, starts this command itself. Enter it there\n\
         as an MCP server; many of these programs read this form:\n\
         \n\
         {}\n\
         \n\
         First let agents into the project: easylabs open-to-agents --project <folder>. That\n\
         command also writes this entry with the paths of your computer. With several\n\
         projects, give each entry a name of its own in place of \"easylabs\". If you set\n\
         EASYLABS_HOME, the agent program has to pass it on.\n",
        agent_client_entry(Path::new("easylabs"), Path::new("<project folder>"))
    )
}

/// The switch that releases `kind`, and what agents read with it.
fn release(kind: AgentRelease) -> (&'static str, &'static str) {
    match kind {
        AgentRelease::RunLogs => ("logs", "the event logs of the runs"),
        AgentRelease::DatasetSamples => ("samples", "entries of the datasets"),
    }
}

/// Lets agents into the project, with what the switches release.
pub fn open(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let released: BTreeSet<AgentRelease> = AgentRelease::ALL
        .into_iter()
        .filter(|kind| invocation.switch(release(*kind).0))
        .collect();
    core.open_to_agents(&project, &released)?;
    tell_access(&released);
    println!("what is released from now on is read by sessions that start from now on");
    println!(
        "take it all back with: easylabs close-to-agents --project {}",
        typed_project(invocation)
    );
    println!("enter this in your agent program as an MCP server:");
    let program = env::current_exe().unwrap_or_else(|_| PathBuf::from("easylabs"));
    let entry = agent_client_entry(&program, &project.folder);
    println!("{}", clean_text(&entry, true, MAX_ENTRY_BYTES));
    Ok(())
}

/// Lets agents see nothing of the project any more.
pub fn close(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    core.close_to_agents(&project)?;
    println!(
        "agents see nothing of the project any more, also in sessions that are open; proposals \
         that wait stay until you decide on them"
    );
    Ok(())
}

/// Says what agents may read, with `released` beyond what every open project shows.
fn tell_access(released: &BTreeSet<AgentRelease>) {
    println!(
        "agents may read the graphs, recipes and blocks of the project and the figures of its \
         runs, and propose changes; nothing changes before you accept it in the window"
    );
    for kind in AgentRelease::ALL {
        let (switch, what) = release(kind);
        if released.contains(&kind) {
            println!("  {what}: released");
        } else {
            println!("  {what}: not released (--{switch} releases them)");
        }
    }
}

/// Says what agents may see of the project, which of their proposals wait and what they asked
/// for last.
pub fn list(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = opened(core, invocation)?;
    let overview = core.agent_overview(&project)?;
    match &overview.released {
        Some(released) => tell_access(released),
        None => println!(
            "agents see nothing of the project; let them in with: easylabs open-to-agents \
             --project {}",
            typed_project(invocation)
        ),
    }
    tell_proposals(&overview);
    let calls = &overview.calls;
    if !calls.is_empty() {
        println!("the last requests of agents (each names itself):");
    }
    for call in &calls[calls.len().saturating_sub(LISTED_CALLS)..] {
        let end = match &call.end {
            AgentCallEnd::Answered => "answered".to_owned(),
            AgentCallEnd::Refused(code) => format!("refused ({})", shown(code)),
        };
        println!(
            "  {}  {}  {}  {end}",
            shown(&call.time),
            named(call.client.as_deref()),
            shown(call.tool.as_deref().unwrap_or("an unknown tool"))
        );
    }
    Ok(())
}

/// Says which proposals wait, and which changes were broken off.
fn tell_proposals(overview: &AgentOverview) {
    let count = overview.proposals.len();
    let or_more = if overview.more { " or more" } else { "" };
    match count {
        0 => println!("no proposal waits for you"),
        1 => println!("1 proposal{or_more} waits for you; decide on it in the window"),
        _ => println!("{count} proposals{or_more} wait for you; decide on them in the window"),
    }
    overview.proposals.iter().for_each(tell_proposal);
    for broken in &overview.broken_off {
        let written = if broken.written.is_empty() {
            "no file".to_owned()
        } else {
            shown(&broken.written.join(", "))
        };
        println!(
            "the change of the proposal {} was broken off; {written} may hold part of it. Undo \
             it in the window",
            shown(&broken.id)
        );
    }
}

fn tell_proposal(proposal: &AgentProposal) {
    let sender = match &proposal.sender {
        AgentSender::Agent { client } => format!("from {}", named(client.as_deref())),
        AgentSender::Unknown => {
            "from an unknown sender: it came with the folder, or its record is lost".to_owned()
        }
    };
    let change = match &proposal.change {
        Ok(change) => change,
        Err(failure) => {
            println!(
                "  {}  {sender}: it cannot be carried out, {}: {}",
                shown(&proposal.id),
                shown(&failure.code),
                shown(&failure.message)
            );
            return;
        }
    };
    println!(
        "  {}  {}  {sender}",
        shown(&change.file),
        shown(&change.made)
    );
    println!("    it says: {}", shown(&change.summary));
    let (removed, added) = counts(&change.difference);
    println!("    lines removed: {removed}, lines added: {added}");
    match change.state {
        AgentFileState::AsRead => {}
        AgentFileState::New => println!("    the file does not exist yet"),
        AgentFileState::ChangedSince => println!(
            "    the file was changed after the agent read it, so the proposal cannot be accepted"
        ),
    }
}

/// How many lines `difference` removes and adds.
fn counts(difference: &SourceDiff) -> (usize, usize) {
    let of = |change: LineChange| {
        difference
            .lines
            .iter()
            .filter(|line| line.change == change)
            .count()
    };
    (of(LineChange::Removed), of(LineChange::Added))
}

/// What the program of an agent calls itself, in quotes.
fn named(client: Option<&str>) -> String {
    client.map_or_else(
        || "an agent without a name".to_owned(),
        |client| format!("\"{}\"", shown(client)),
    )
}
