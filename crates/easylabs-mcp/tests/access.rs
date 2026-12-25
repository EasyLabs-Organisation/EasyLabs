//! What a tool may learn about files it may not read: nothing. Not their content, not
//! their size and not whether they exist, also not through another name of the same file
//! or through an error message.

mod support;

use easylabs_mcp::{Disclosure, Server};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    sync::{Arc, atomic::AtomicUsize},
};
use support::*;

/// Text in every file a tool may not read.
const CLOSED_MARKER: &str = "CLOSED-MARKER-e4a9";

/// A graph whose node ids carry the closed marker.
fn closed_graph() -> String {
    json!({"nodes": [{"id": CLOSED_MARKER}]}).to_string()
}

/// Sets the Windows attribute "hidden" on `path`.
#[cfg(windows)]
fn hide(path: &Path) {
    let status = std::process::Command::new("attrib")
        .arg("+h")
        .arg(path)
        .output()
        .unwrap();
    assert!(status.status.success(), "attrib +h failed: {status:?}");
}

/// The closed content of the project `root`, which `pair` sets up in one of two projects
/// only: hidden files and folders, files in the area of dataset samples and, on Windows,
/// files with the attribute "hidden".
fn add_closed_content(root: &Path) {
    fs::write(root.join(".hidden-graph.json"), closed_graph()).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/config"), closed_graph()).unwrap();
    fs::write(root.join("data/extra.json"), closed_graph()).unwrap();
    fs::write(root.join("data/train.jsonl"), CLOSED_MARKER).unwrap();
    #[cfg(windows)]
    {
        fs::write(root.join("secret.json"), closed_graph()).unwrap();
        hide(&root.join("secret.json"));
        fs::create_dir_all(root.join("runs/r3")).unwrap();
        fs::write(root.join("runs/r3/graph.json"), closed_graph()).unwrap();
        hide(&root.join("runs/r3"));
    }
}

/// The calls of the pair test: every path an agent might try to reach closed content
/// with, through every offered tool that takes a path.
fn probing_calls() -> Vec<String> {
    let paths = [
        "graphs/main.json",
        "Graphs/main.json",
        "GRAPHS/MAIN.JSON",
        "graphs/MAIN~1.JSO",
        "HIDDEN~1.JSO",
        "ENV~1",
        "GIT~1/config",
        ".env",
        ".git/config",
        "secret.json",
        "SECRET.JSON",
        "SECRET~1.JSO",
        "data/train.jsonl",
        "data/extra.json",
        "DATA/extra.json",
        "Data/EXTRA~1.JSO",
        "runs",
        "runs/r3/graph.json",
        "runs/R3/graph.json",
        "runs/r1/summary.json",
        "nothing.json",
        "graphs/main.json/below",
    ];
    let mut calls = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let id = index as u64 * 2;
        calls.push(call(id, "read_graph", json!({"graph": path})));
        calls.push(call(
            id + 1,
            "propose_rename_node",
            json!({"graph": path, "node": "dense", "new_name": "n"}),
        ));
    }
    calls.push(call(1_000, "list_runs", json!({})));
    calls
}

/// Runs the probing calls on a fresh server over `root` and returns the answers.
fn answers(root: &Path, settings: easylabs_mcp::Settings) -> Vec<Value> {
    let reached = Arc::new(AtomicUsize::new(0));
    let server = Server::new(
        registry(&reached),
        root,
        settings,
        Box::new(|| TIME.to_owned()),
    );
    let mut server = server.unwrap();
    start(&mut server);
    probing_calls()
        .iter()
        .map(|line| send(&mut server, line).unwrap())
        .collect()
}

#[test]
fn closed_content_changes_no_answer() {
    let with = project("pair_with_closed");
    add_closed_content(&with);
    let without = project("pair_without_closed");
    fs::remove_file(without.join(".env")).unwrap();
    fs::write(without.join("data/train.jsonl"), "{}\n").unwrap();

    let mut released = settings();
    // Released, but no offered tool declares it: the area stays closed to them.
    released.released.insert(Disclosure::DatasetSamples);
    for settings in [settings(), released] {
        let seen = answers(&with, settings.clone());
        let expected = answers(&without, settings);
        for (line, (seen, expected)) in probing_calls().iter().zip(seen.iter().zip(&expected)) {
            assert_eq!(seen, expected, "{line}");
            let text = seen.to_string();
            assert!(!text.contains(CLOSED_MARKER), "{line}: {text}");
            assert!(!text.contains(SECRET_MARKER), "{line}: {text}");
        }
    }
}

#[test]
fn another_name_of_a_hidden_file_is_not_found() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("alias_hidden", &reached);
    fs::write(root.join(".hidden-graph.json"), closed_graph()).unwrap();
    start(&mut server);
    let missing = send(
        &mut server,
        &call(1, "read_graph", json!({"graph": "nothing.json"})),
    );
    assert_eq!(tool_error_code(&missing.unwrap()), "EL-MCP-503");
    // A short 8.3 name is refused for its form, before any file is looked at: a name of
    // that form that names no file gets the same answer, so the answer tells nothing
    // about the hidden file.
    let free = send(
        &mut server,
        &call(1, "read_graph", json!({"graph": "NOWHER~1.JSO"})),
    );
    let free_code = tool_error_code(&free.unwrap());
    assert_eq!(free_code, "EL-IR-301");
    for alias in ["HIDDEN~1.JSO", "ENV~1"] {
        let answer = send(&mut server, &call(2, "read_graph", json!({"graph": alias})));
        let answer = answer.unwrap();
        assert_eq!(tool_error_code(&answer), free_code, "{alias}");
        let text = answer.to_string();
        assert!(
            !text.contains(CLOSED_MARKER) && !text.contains(SECRET_MARKER),
            "{text}"
        );
    }
}

#[test]
fn a_path_is_found_only_under_its_own_name() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, _root) = server("alias_case", &reached);
    start(&mut server);
    tool_result(
        &send(
            &mut server,
            &call(1, "read_graph", json!({"graph": "graphs/main.json"})),
        )
        .unwrap(),
    );
    let missing = send(
        &mut server,
        &call(2, "read_graph", json!({"graph": "nothing.json"})),
    );
    let missing_code = tool_error_code(&missing.unwrap());
    for alias in ["Graphs/main.json", "graphs/MAIN.JSON"] {
        let answer = send(&mut server, &call(3, "read_graph", json!({"graph": alias})));
        assert_eq!(tool_error_code(&answer.unwrap()), missing_code, "{alias}");
    }
}

#[test]
fn a_tool_reads_an_area_only_if_it_declares_the_kind() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.released.insert(Disclosure::DatasetSamples);
    let (mut server, root) =
        server_with("area_undeclared", registry_with_samples(&reached), settings);
    fs::write(root.join("data/extra.json"), closed_graph()).unwrap();
    start(&mut server);
    // The tool that declares the kind reads in the area.
    let samples = send(&mut server, &call(1, "show_samples", json!({}))).unwrap();
    assert!(
        project_data(&samples)["sample"]
            .as_str()
            .unwrap()
            .contains(RAW_ROW_MARKER)
    );
    // A tool that does not declare it finds nothing there, under any spelling.
    for (id, path) in ["data/extra.json", "DATA/extra.json", "data"]
        .iter()
        .enumerate()
    {
        let answer = send(
            &mut server,
            &call(id as u64 + 2, "read_graph", json!({"graph": path})),
        );
        let answer = answer.unwrap();
        assert_eq!(tool_error_code(&answer), "EL-MCP-502", "{path}");
        assert!(!answer.to_string().contains(CLOSED_MARKER));
    }
    let proposal = send(
        &mut server,
        &call(
            9,
            "propose_rename_node",
            json!({"graph": "data/extra.json", "node": "dense", "new_name": "n"}),
        ),
    );
    assert_eq!(tool_error_code(&proposal.unwrap()), "EL-MCP-502");
    assert!(!root.join("proposals").exists());
}

#[cfg(windows)]
#[test]
fn a_file_with_the_attribute_hidden_is_not_found() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("attribute_hidden", &reached);
    fs::write(root.join("secret.json"), closed_graph()).unwrap();
    hide(&root.join("secret.json"));
    fs::create_dir_all(root.join("runs/r3")).unwrap();
    hide(&root.join("runs/r3"));
    start(&mut server);
    let missing = send(
        &mut server,
        &call(1, "read_graph", json!({"graph": "nothing.json"})),
    );
    let missing_code = tool_error_code(&missing.unwrap());
    let answer = send(
        &mut server,
        &call(2, "read_graph", json!({"graph": "secret.json"})),
    );
    let answer = answer.unwrap();
    assert_eq!(tool_error_code(&answer), missing_code);
    assert!(!answer.to_string().contains(CLOSED_MARKER));
    let runs = send(&mut server, &call(3, "list_runs", json!({}))).unwrap();
    assert_eq!(project_data(&runs)["runs"], json!(["r1", "r2"]));

    // Released, hidden files are found like every other file.
    let mut settings = settings();
    settings.released.insert(Disclosure::HiddenPaths);
    let server = Server::new(
        registry(&reached),
        &root,
        settings,
        Box::new(|| TIME.to_owned()),
    );
    let mut server = server.unwrap();
    start(&mut server);
    let answer = send(
        &mut server,
        &call(4, "read_graph", json!({"graph": "secret.json"})),
    );
    assert_eq!(
        project_data(&answer.unwrap())["node_ids"],
        json!([CLOSED_MARKER])
    );
}

#[test]
fn a_proposal_for_another_name_of_a_file_cannot_be_accepted() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("alias_confirm", &reached);
    fs::write(root.join(".hidden-graph.json"), closed_graph()).unwrap();
    start(&mut server);
    // A short 8.3 name is refused for its form, as any name of that form is, so no
    // proposal for it exists that could be accepted.
    for (id, alias) in ["HIDDEN~1.JSO", "NOWHER~1.JSO"].iter().enumerate() {
        let answer = send(
            &mut server,
            &call(
                id as u64 + 10,
                "propose_rename_node",
                json!({"graph": alias, "node": "dense", "new_name": "n"}),
            ),
        );
        let answer = answer.unwrap();
        assert_eq!(tool_error_code(&answer), "EL-IR-301", "{alias}");
        assert!(!answer.to_string().contains(CLOSED_MARKER), "{alias}");
    }
    // Another spelling of a file that exists leads nowhere for the agent, and the person's
    // program refuses to accept it.
    let alias = "Graphs/main.json";
    let answer = send(
        &mut server,
        &call(
            0,
            "propose_rename_node",
            json!({"graph": alias, "node": "dense", "new_name": "n"}),
        ),
    );
    // To the agent the name leads nowhere, as any free name would.
    let answer = answer.unwrap();
    assert_eq!(project_data(&answer)["base"][0]["sha256"], Value::Null);
    let id = tool_result(&answer)["proposal"].as_str().unwrap();
    let shown = easylabs_mcp::read_proposal(server.project(), server.settings(), id);
    let sha256 = shown.unwrap().sha256().to_owned();
    let refusal = || {
        easylabs_mcp::confirm_proposal(server.project(), server.settings(), id, &sha256)
            .err()
            .map(|error| error.code())
    };
    if !root.join(alias).exists() {
        // This file system tells the case apart, as on Linux: the name is another one and
        // free, and the proposal is for a new file, until something has that name.
        assert_eq!(refusal(), None, "{alias}");
        fs::create_dir(root.join("Graphs")).unwrap();
        fs::write(root.join(alias), closed_graph()).unwrap();
    }
    // The person's program sees that the name reaches a file on disk.
    assert_eq!(refusal(), Some("EL-MCP-402"), "{alias}");
}

#[test]
fn a_folder_listing_is_bounded_and_ordered() {
    let reached = Arc::new(AtomicUsize::new(0));
    let mut settings = settings();
    settings.limits.max_folder_entries = 1;
    let (server, root) = server_with("listing_bound", registry(&reached), settings);
    fs::create_dir_all(root.join("runs/r0")).unwrap();
    let listing = server.project().list("runs").unwrap();
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.entries[0].name, "r0");
    assert_eq!(listing.entries[0].kind, easylabs_mcp::EntryKind::Folder);
    assert!(listing.more);
    let file = server.project().list("graphs/main.json");
    assert_eq!(file.err().map(|error| error.code()), Some("EL-MCP-505"));
}

/// The short 8.3 name Windows gave the file `long` of the folder `folder`, if the volume
/// makes short names: found by trying the names Windows hands out and checking that the
/// one found reaches the very file (same bytes, and no other file of that name).
#[cfg(windows)]
fn real_short_name(folder: &Path, long: &str, stem: &str, extension: &str) -> Option<String> {
    let bytes = fs::read(folder.join(long)).ok()?;
    (1..=9)
        .map(|number| format!("{stem}~{number}.{extension}"))
        .find(|short| {
            fs::read(folder.join(short)).is_ok_and(|found| found == bytes)
                && !fs::read_dir(folder)
                    .unwrap()
                    .any(|entry| entry.unwrap().file_name() == short.as_str())
        })
}

/// A short name that really reaches a file, hidden or in a closed area, reaches nothing:
/// not through a tool, not through the view of the program, not in a proposal. Where the
/// volume makes no short names, the test says so and checks the refusal of the form only.
#[cfg(windows)]
#[test]
fn a_short_name_that_exists_reaches_nothing() {
    let reached = Arc::new(AtomicUsize::new(0));
    let (mut server, root) = server("alias_real_short", &reached);
    fs::write(root.join(".hidden-graph.json"), closed_graph()).unwrap();
    fs::write(root.join("data/a-rather-long-name.json"), closed_graph()).unwrap();
    start(&mut server);
    let aliases = [
        real_short_name(&root, ".hidden-graph.json", "HIDDEN", "JSO"),
        real_short_name(
            &root.join("data"),
            "a-rather-long-name.json",
            "A-RATH",
            "JSO",
        )
        .map(|short| format!("data/{short}")),
    ];
    if aliases.iter().any(Option::is_none) {
        eprintln!("the volume of the test folder makes no short names: {aliases:?}");
    } else {
        eprintln!("short names that exist: {aliases:?}");
    }
    let tried: Vec<String> = aliases
        .iter()
        .flatten()
        .cloned()
        .chain(["HIDDEN~1.JSO".to_owned(), "data/A-RATH~1.JSO".to_owned()])
        .collect();
    for (number, alias) in tried.iter().enumerate() {
        for (name, arguments) in [
            ("read_graph", json!({"graph": alias})),
            (
                "propose_rename_node",
                json!({"graph": alias, "node": "dense", "new_name": "n"}),
            ),
        ] {
            let answer = send(&mut server, &call(number as u64, name, arguments)).unwrap();
            assert_eq!(tool_error_code(&answer), "EL-IR-301", "{name} {alias}");
            assert!(
                !answer.to_string().contains(CLOSED_MARKER),
                "{name} {alias}"
            );
        }
        let program = server.project().read(alias);
        assert_eq!(program.unwrap_err().code(), "EL-IR-301", "{alias}");
    }
    assert!(
        !fs::read_dir(root.join("proposals"))
            .map(|entries| entries.count() > 0)
            .unwrap_or(false),
        "no proposal was stored"
    );
}

/// A file inside the project that has another name too (a hard link to a file outside the
/// project) is read by no one: not by a tool, not as the base of a proposal, and not by the
/// program. Nothing of the other file reaches an answer.
#[test]
fn a_file_with_another_name_is_read_by_no_one() {
    let (mut server, root) = server("access_hard_link", &Arc::new(AtomicUsize::new(0)));
    start(&mut server);
    let outside = root.parent().unwrap().join("outside.txt");
    std::fs::hard_link(&outside, root.join("graphs/linked.json")).unwrap();
    let read = send(
        &mut server,
        &call(1, "read_graph", json!({"graph": "graphs/linked.json"})),
    )
    .unwrap();
    assert_eq!(tool_error_code(&read), "EL-IR-303", "{read}");
    let proposed = send(
        &mut server,
        &call(
            2,
            "propose_rename_node",
            json!({"graph": "graphs/linked.json", "node": "dense", "new_name": "x"}),
        ),
    )
    .unwrap();
    assert_eq!(tool_error_code(&proposed), "EL-IR-303", "{proposed}");
    for answer in [&read, &proposed] {
        assert!(!answer.to_string().contains(OUTSIDE_MARKER), "{answer}");
    }
    let program = server.project().read("graphs/linked.json");
    assert_eq!(program.unwrap_err().code(), "EL-IR-303");
    // The same file under its one name is read as before.
    let plain = send(
        &mut server,
        &call(3, "read_graph", json!({"graph": "graphs/main.json"})),
    )
    .unwrap();
    assert_eq!(project_data(&plain)["nodes"], json!(3));
}
