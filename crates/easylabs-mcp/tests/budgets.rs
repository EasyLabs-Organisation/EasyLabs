//! Totals the caller sets: what the proposal folder may hold over every session, how a
//! listing goes through it, and how many entries the audit log keeps.

mod support;

use easylabs_mcp::Server;
use serde_json::json;
use std::{
    fs,
    sync::{Arc, atomic::AtomicUsize},
};
use support::*;

fn rename(id: u64, new_name: &str) -> String {
    call(
        id,
        "propose_rename_node",
        json!({"graph": "graphs/main.json", "node": "dense", "new_name": new_name}),
    )
}

#[test]
fn the_proposal_folder_holds_no_more_than_its_budget_over_sessions() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_stored_proposals = 3;
    let (mut first, root) = server_with("budget_count", registry(&reached), settings.clone());
    start(&mut first);
    for (id, name) in ["a1", "a2"].iter().enumerate() {
        tool_result(&send(&mut first, &rename(id as u64, name)).unwrap());
    }
    // A second session over the same folder shares the budget.
    let second = Server::new(
        registry(&reached),
        &root,
        settings,
        Box::new(|| TIME.to_owned()),
    );
    let mut second = second.unwrap();
    start(&mut second);
    tool_result(&send(&mut second, &rename(3, "a3")).unwrap());
    let full = send(&mut second, &rename(4, "a4")).unwrap();
    assert_eq!(tool_error_code(&full), "EL-MCP-407");
    assert_eq!(fs::read_dir(root.join("proposals")).unwrap().count(), 3);
    assert_eq!(second.audit().last().unwrap().stored, None);
    // A proposal that is stored already is still stored.
    tool_result(&send(&mut second, &rename(5, "a1")).unwrap());
}

#[test]
fn the_proposal_folder_holds_no_more_bytes_than_its_budget() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut probe, probe_root) = server("budget_bytes_probe", &reached);
    start(&mut probe);
    tool_result(&send(&mut probe, &rename(1, "b1")).unwrap());
    let one = fs::read_dir(probe_root.join("proposals"))
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum::<u64>();

    let mut settings = settings();
    settings.limits.max_stored_proposal_bytes = one + one / 2;
    let (mut server, root) = server_with("budget_bytes", registry(&reached), settings);
    start(&mut server);
    tool_result(&send(&mut server, &rename(1, "b1")).unwrap());
    let full = send(&mut server, &rename(2, "b2")).unwrap();
    assert_eq!(tool_error_code(&full), "EL-MCP-407");
    assert_eq!(fs::read_dir(root.join("proposals")).unwrap().count(), 1);
}

#[test]
fn a_listing_pages_through_every_proposal() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_proposals_listed = 3;
    let (mut server, _root) = server_with("budget_pages", registry(&reached), settings);
    start(&mut server);
    let mut stored = Vec::new();
    for index in 0..10 {
        let answer = send(&mut server, &rename(index, &format!("n{index}"))).unwrap();
        stored.push(
            tool_result(&answer)["proposal"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    stored.sort();

    let mut seen = Vec::new();
    let mut after: Option<String> = None;
    for _page in 0..10 {
        let listing = listed(&server, after.as_deref());
        assert!(listing.complete);
        assert!(listing.entries.len() <= 3);
        assert_eq!(listing.more, listing.next.is_some());
        for entry in &listing.entries {
            assert!(entry.proposal.is_ok());
            seen.push(entry.id.clone());
        }
        after = listing.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(seen, stored, "every proposal once, in order");
}

#[test]
fn a_listing_looks_at_no_more_entries_than_the_budget() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_stored_proposals = 3;
    let (server, root) = server_with("budget_scan", registry(&reached), settings);
    let folder = root.join("proposals");
    fs::create_dir_all(&folder).unwrap();
    for index in 0..6 {
        fs::write(folder.join(format!("{index:032x}.json")), "{}").unwrap();
    }
    let listing = listed(&server, None);
    assert!(!listing.complete);
    assert!(listing.entries.len() <= 3);
}

/// Files of other programs beside the proposals, whose names come before every proposal.
#[test]
fn other_files_in_the_folder_hide_no_proposal_and_take_no_room() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_stored_proposals = 3;
    settings.limits.max_stored_proposal_bytes = 100_000;
    let (mut server, root) = server_with("budget_others", registry(&reached), settings);
    let folder = root.join("proposals");
    fs::create_dir_all(&folder).unwrap();
    for index in 0..20 {
        fs::write(
            folder.join(format!(" note {index}.txt")),
            vec![b'x'; 10_000],
        )
        .unwrap();
        fs::write(folder.join(format!(".{index}.json")), "{}").unwrap();
    }
    start(&mut server);
    for (id, name) in ["a1", "a2", "a3"].iter().enumerate() {
        tool_result(&send(&mut server, &rename(id as u64, name)).unwrap());
    }
    let listing = listed(&server, None);
    assert!(listing.complete);
    assert_eq!(listing.entries.len(), 3);
    // The proposals themselves keep to their limit.
    let full = send(&mut server, &rename(4, "a4")).unwrap();
    assert_eq!(tool_error_code(&full), "EL-MCP-407");
}

#[test]
fn the_audit_log_keeps_no_more_entries_than_its_limit() {
    // After the call limit, refused calls once still grew the audit log up to the message
    // limit.
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_tool_calls = 1;
    settings.limits.max_audit_entries = 3;
    let (mut server, _root) = server_with("budget_audit", registry(&reached), settings);
    start(&mut server);
    for id in 0..10 {
        let answer = send(&mut server, &call(id, "list_runs", json!({}))).unwrap();
        if id >= 3 {
            assert_eq!(error_codes(&answer), (-32000, "EL-MCP-115".to_owned()));
        }
    }
    assert_eq!(server.audit().len(), 3);
    assert_eq!(server.unrecorded_calls(), 7);

    let taken = server.take_audit();
    assert_eq!(taken.len(), 3);
    assert!(server.audit().is_empty());
    send(&mut server, &call(10, "list_runs", json!({}))).unwrap();
    assert_eq!(server.audit().len(), 1);
}
