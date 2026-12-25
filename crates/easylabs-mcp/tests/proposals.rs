//! A proposal is stored as a file and changes nothing else; a changed base makes it stale.

mod support;

use easylabs_ir::fingerprint;
use easylabs_mcp::{ProposalStatus, proposal_status, read_proposal};
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, atomic::AtomicUsize},
};
use support::*;

fn rename(id: u64, extra: Value) -> String {
    let mut arguments =
        json!({"graph": "graphs/main.json", "node": "dense", "new_name": "hidden1"});
    if let (Some(arguments), Value::Object(extra)) = (arguments.as_object_mut(), extra) {
        arguments.extend(extra);
    }
    call(id, "propose_rename_node", arguments)
}

#[test]
fn a_proposal_is_stored_and_changes_nothing_else() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("proposal_stored", &reached);
    start(&mut server);
    let before = snapshot(&root);
    let graph_sha = fingerprint(&fs::read(root.join("graphs/main.json")).unwrap());

    let answer = send(&mut server, &rename(1, json!({}))).unwrap();
    let result = tool_result(&answer);
    let id = result["proposal"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 32);
    assert!(id.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(
        project_data(&answer)["base"],
        json!([{"path": "graphs/main.json", "sha256": graph_sha}])
    );

    assert_eq!(
        snapshot(&root),
        before,
        "only the proposal folder may change"
    );
    let file = root.join("proposals").join(format!("{id}.json"));
    assert!(file.is_file());

    let proposal = read_proposal(server.project(), server.settings(), &id).unwrap();
    assert_eq!(proposal.id(), id);
    assert_eq!(proposal.tool(), "propose_rename_node");
    assert_eq!(proposal.created_at(), TIME);
    assert_eq!(proposal.summary(), "Rename the node dense to hidden1.");
    assert_eq!(
        *proposal.change(),
        json!({"op": "rename_node", "node": "dense", "new_name": "hidden1"})
    );
    assert_eq!(proposal.base().len(), 1);
    assert_eq!(
        proposal.base()[0].sha256.as_deref(),
        Some(graph_sha.as_str())
    );
    assert_eq!(
        proposal_status(server.project(), &proposal).unwrap(),
        ProposalStatus::Current
    );

    let listing = listed(&server, None);
    assert!(!listing.more);
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].id, id);
    assert_eq!(listing.entries[0].proposal.as_ref().unwrap(), &proposal);

    // The same proposal again gets the same id and leaves one file.
    let again = send(&mut server, &rename(2, json!({}))).unwrap();
    assert_eq!(tool_result(&again)["proposal"], json!(id));
    assert_eq!(fs::read_dir(root.join("proposals")).unwrap().count(), 1);

    // A proposal with an expected state that matches is stored, too.
    let matching = send(
        &mut server,
        &rename(3, json!({"expected_sha256": graph_sha, "new_name": "h2"})),
    );
    tool_result(&matching.unwrap());
    assert_eq!(listed(&server, None).entries.len(), 2);
    assert_eq!(snapshot(&root), before);
}

#[test]
fn a_proposal_becomes_stale_when_its_base_changes() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("proposal_stale", &reached);
    start(&mut server);
    let answer = send(&mut server, &rename(1, json!({}))).unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();

    fs::write(
        root.join("graphs/main.json"),
        r#"{"nodes":[{"id":"input"}]}"#,
    )
    .unwrap();
    let proposal = read_proposal(server.project(), server.settings(), &id).unwrap();
    assert_eq!(
        proposal_status(server.project(), &proposal).unwrap(),
        ProposalStatus::Stale {
            changed: vec!["graphs/main.json".to_owned()]
        }
    );
    fs::remove_file(root.join("graphs/main.json")).unwrap();
    assert!(matches!(
        proposal_status(server.project(), &proposal).unwrap(),
        ProposalStatus::Stale { .. }
    ));
}

#[test]
fn a_proposal_on_an_outdated_state_is_refused() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("proposal_outdated", &reached);
    start(&mut server);
    let before = snapshot(&root);
    let answer = send(
        &mut server,
        &rename(1, json!({"expected_sha256": "0".repeat(64)})),
    )
    .unwrap();
    assert_eq!(tool_error_code(&answer), "EL-MCP-402");
    let bad = send(
        &mut server,
        &rename(2, json!({"expected_sha256": "not a sha"})),
    )
    .unwrap();
    assert_eq!(tool_error_code(&bad), "EL-MCP-401");
    assert!(!root.join("proposals").exists(), "nothing is stored");
    assert_eq!(snapshot(&root), before);
}

#[test]
fn a_changed_proposal_file_is_detected() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("proposal_tampered", &reached);
    start(&mut server);
    let answer = send(&mut server, &rename(1, json!({}))).unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = root.join("proposals").join(format!("{id}.json"));
    let text = fs::read_to_string(&file)
        .unwrap()
        .replace("hidden1", "evil");
    fs::write(&file, text).unwrap();

    let error = read_proposal(server.project(), server.settings(), &id).unwrap_err();
    assert_eq!(error.code(), "EL-MCP-401");
    let listing = listed(&server, None);
    assert_eq!(listing.entries.len(), 1);
    assert!(listing.entries[0].proposal.is_err());

    fs::write(&file, r#"{"format":1,"unexpected":true}"#).unwrap();
    assert_eq!(
        read_proposal(server.project(), server.settings(), &id)
            .unwrap_err()
            .code(),
        "EL-MCP-401"
    );
    fs::write(&file, "not json").unwrap();
    assert_eq!(
        read_proposal(server.project(), server.settings(), &id)
            .unwrap_err()
            .code(),
        "EL-IR-003"
    );
}

#[test]
fn proposals_are_read_only_by_their_id() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (server, root) = server("proposal_ids", &reached);
    assert!(listed(&server, None).entries.is_empty());
    for id in [
        "../graphs/main",
        "graphs/main",
        "",
        "ABCDEF0123456789ABCDEF0123456789",
        &"a".repeat(32),
    ] {
        let error = read_proposal(server.project(), server.settings(), id).unwrap_err();
        assert_eq!(error.code(), "EL-MCP-404", "{id}");
    }
    fs::create_dir_all(root.join("proposals")).unwrap();
    fs::write(root.join("proposals/readme.txt"), "not a proposal").unwrap();
    fs::write(root.join("proposals/notes.json"), "{}").unwrap();
    assert!(listed(&server, None).entries.is_empty());
}

#[test]
fn a_listing_stops_at_its_limit() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_proposals_listed = 2;
    let (mut server, _root) = server_with("proposal_listing", registry(&reached), settings);
    start(&mut server);
    for (id, name) in ["a1", "a2", "a3"].iter().enumerate() {
        let answer = send(&mut server, &rename(id as u64, json!({"new_name": name}))).unwrap();
        tool_result(&answer);
    }
    let listing = listed(&server, None);
    assert_eq!(listing.entries.len(), 2);
    assert!(listing.more);
}

#[test]
fn a_proposal_whose_receipt_does_not_fit_is_not_stored() {
    // With room for the greeting, but not for a receipt that holds a long name twice, the
    // client gets EL-MCP-113, so nothing may be stored.
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_response_bytes = 700;
    let (mut server, root) = server_with("proposal_receipt", registry(&reached), settings);
    start(&mut server);
    let before = snapshot(&root);
    let long = json!({"new_name": "h".repeat(400)});
    let answer = send(&mut server, &rename(1, long)).unwrap();
    assert_eq!(error_codes(&answer), (-32603, "EL-MCP-113".to_owned()));
    assert!(!root.join("proposals").exists(), "nothing is stored");
    assert_eq!(snapshot(&root), before);
    let entry = server.audit().last().unwrap();
    assert_eq!(
        entry.outcome,
        easylabs_mcp::AuditOutcome::Failed { code: "EL-MCP-113" }
    );
    assert_eq!(entry.stored, None);
}

#[test]
fn a_proposal_with_characters_that_deceive_the_display_is_refused() {
    // U+202E turns the text around, U+200B and U+2060 are invisible, U+00A0 looks like a
    // space, U+2066 opens an isolate, U+0085 and U+2028 break lines, U+E000 is private.
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("proposal_deceptive", &reached);
    start(&mut server);
    let before = snapshot(&root);
    for (id, name) in [
        "hidden\u{202e}1nedd",
        "hid\u{200b}den1",
        "hidden\u{2060}1",
        "hidden\u{a0}1",
        "\u{2066}hidden1",
        "hidden\u{85}1",
        "hidden\u{2028}1",
        "hidden\u{e000}1",
        "hidden\u{feff}1",
        "hidden\u{e0041}1",
    ]
    .iter()
    .enumerate()
    {
        let answer = send(&mut server, &rename(id as u64, json!({"new_name": name}))).unwrap();
        assert_eq!(tool_error_code(&answer), "EL-MCP-401", "{name:?}");
    }
    assert!(!root.join("proposals").exists(), "nothing is stored");
    assert_eq!(snapshot(&root), before);
}

#[test]
fn what_is_shown_is_what_would_be_accepted() {
    use easylabs_ir::{canonical_bytes, parse};
    use easylabs_mcp::{Server, confirm_proposal};
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("proposal_shown", &reached);
    start(&mut server);
    let answer = send(
        &mut server,
        &rename(1, json!({"new_name": "Zwischenschicht ä"})),
    )
    .unwrap();
    let id = tool_result(&answer)["proposal"]
        .as_str()
        .unwrap()
        .to_owned();
    let file = root.join("proposals").join(format!("{id}.json"));

    let shown = read_proposal(server.project(), server.settings(), &id).unwrap();
    let display = shown.display();
    // The display is the file, byte for byte, and reads back to the same value and sum.
    assert_eq!(display.as_bytes(), fs::read(&file).unwrap().as_slice());
    assert_eq!(display.as_bytes(), shown.canonical());
    let value = parse(display.as_bytes()).unwrap();
    assert_eq!(canonical_bytes(&value), shown.canonical());
    assert_eq!(fingerprint(shown.canonical()), shown.sha256());
    assert_eq!(
        canonical_bytes(&value["change"]),
        canonical_bytes(shown.change())
    );

    // Accepting hands out the proposal that was shown, and its change.
    let accepted = confirm_proposal(server.project(), server.settings(), &id, shown.sha256());
    let accepted = accepted.unwrap();
    assert_eq!(accepted, shown);
    assert_eq!(
        canonical_bytes(accepted.change()),
        canonical_bytes(&value["change"])
    );
    let other = "0".repeat(64);
    let refused = confirm_proposal(server.project(), server.settings(), &id, &other);
    assert_eq!(refused.unwrap_err().code(), "EL-MCP-406");

    // A file with the same id but another time is valid, and not the proposal shown.
    let forged = fs::read_to_string(&file)
        .unwrap()
        .replace(TIME, "2030-01-01T00:00:00Z");
    fs::write(&file, &forged).unwrap();
    let read = read_proposal(server.project(), server.settings(), &id).unwrap();
    assert_eq!(read.id(), id);
    let refused = confirm_proposal(server.project(), server.settings(), &id, shown.sha256());
    assert_eq!(refused.unwrap_err().code(), "EL-MCP-406");

    // The same content written another way is not a proposal file.
    let pretty = serde_json::to_vec_pretty(&parse(forged.as_bytes()).unwrap()).unwrap();
    fs::write(&file, pretty).unwrap();
    let refused = read_proposal(server.project(), server.settings(), &id);
    assert_eq!(refused.unwrap_err().code(), "EL-MCP-401");

    // A changed base makes the confirmation fail as stale.
    fs::write(&file, shown.canonical()).unwrap();
    fs::write(root.join("graphs/main.json"), r#"{"nodes":[]}"#).unwrap();
    let refused = confirm_proposal(server.project(), server.settings(), &id, shown.sha256());
    assert_eq!(refused.unwrap_err().code(), "EL-MCP-402");

    // The same proposal made later has the same id and keeps its first time.
    let (mut first, first_root) = server_with("proposal_again", registry(&reached), settings());
    start(&mut first);
    let one = send(&mut first, &rename(1, json!({}))).unwrap();
    let later = Server::new(
        registry(&reached),
        &first_root,
        settings(),
        Box::new(|| "2027-01-01T00:00:00Z".to_owned()),
    );
    let mut later = later.unwrap();
    start(&mut later);
    let two = send(&mut later, &rename(2, json!({}))).unwrap();
    assert_eq!(tool_result(&one), tool_result(&two));
    let id = tool_result(&two)["proposal"].as_str().unwrap();
    let kept = read_proposal(later.project(), later.settings(), id).unwrap();
    assert_eq!(kept.created_at(), TIME);
    assert_eq!(
        fs::read_dir(first_root.join("proposals")).unwrap().count(),
        1
    );
}
