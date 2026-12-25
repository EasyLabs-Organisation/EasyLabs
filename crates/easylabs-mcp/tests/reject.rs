//! A person rejects a proposal: exactly the one they were shown is removed, and nothing of
//! the project changes.

mod support;

use easylabs_mcp::{Proposal, Server, accept_proposal, read_proposal, reject_proposal};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, atomic::AtomicUsize},
};
use support::*;

fn started(name: &str) -> (Server<Fixture>, PathBuf) {
    let (mut server, root) = server(name, &Arc::new(AtomicUsize::new(0)));
    start(&mut server);
    (server, root)
}

/// Proposes to rename the node `dense` to `name`.
fn propose(server: &mut Server<Fixture>, number: u64, name: &str) -> Proposal {
    let line = call(
        number,
        "propose_rename_node",
        json!({"graph": "graphs/main.json", "node": "dense", "new_name": name}),
    );
    let answer = send(server, &line).unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();
    read_proposal(server.project(), server.settings(), &id).unwrap()
}

#[test]
fn only_the_proposal_that_was_shown_is_removed_and_nothing_else() {
    let (mut server, root) = started("reject_shown");
    let left = propose(&mut server, 1, "left");
    let right = propose(&mut server, 2, "right");
    let before = snapshot(&root);
    let (project, settings) = (server.project().clone(), server.settings().clone());
    let reject = |id: &str, shown: Option<&str>| reject_proposal(&project, &settings, id, shown);

    // Another one than was shown, and one that was shown as broken but is not, stay.
    for shown in [Some(right.sha256()), Some(""), None] {
        let refused = reject(left.id(), shown).unwrap_err();
        assert_eq!(refused.code(), "EL-MCP-406", "{shown:?}");
    }
    for id in ["", "../graphs/main", ".lock", &left.id().to_uppercase()] {
        let refused = reject(id, Some(left.sha256())).unwrap_err();
        assert_eq!(refused.code(), "EL-MCP-404", "{id}");
    }
    assert_eq!(listed(&server, None).entries.len(), 2);

    assert_eq!(reject(left.id(), Some(left.sha256())), Ok(()));
    let entries = listed(&server, None).entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, right.id());
    assert_eq!(snapshot(&root), before);

    // What was rejected is gone: it is neither rejected again nor accepted.
    let again = reject(left.id(), Some(left.sha256())).unwrap_err();
    assert_eq!(again.code(), "EL-MCP-404");
    let accepted = accept_proposal(
        &project,
        &settings,
        left.id(),
        left.sha256(),
        |_, _| -> Result<(), easylabs_mcp::ProposalError> { panic!("it was rejected") },
    );
    assert_eq!(accepted.unwrap_err().code(), "EL-MCP-404");
}

#[test]
fn a_file_that_is_no_valid_proposal_can_be_removed_as_what_it_is() {
    let (mut server, root) = started("reject_broken");
    let proposal = propose(&mut server, 1, "left");
    let file = root.join(format!("proposals/{}.json", proposal.id()));
    fs::write(&file, b"{}").unwrap();
    let (project, settings) = (server.project().clone(), server.settings().clone());
    // It was shown whole, and is broken now.
    let refused = reject_proposal(&project, &settings, proposal.id(), Some(proposal.sha256()));
    assert_eq!(refused.unwrap_err().code(), "EL-MCP-406");
    assert!(file.exists());
    assert_eq!(
        reject_proposal(&project, &settings, proposal.id(), None),
        Ok(())
    );
    assert!(!file.exists());
}

#[test]
fn a_project_without_a_proposal_folder_has_nothing_to_reject() {
    let (server, _root) = started("reject_none");
    let refused = reject_proposal(server.project(), server.settings(), &"0".repeat(32), None);
    assert_eq!(refused.unwrap_err().code(), "EL-MCP-404");
}
