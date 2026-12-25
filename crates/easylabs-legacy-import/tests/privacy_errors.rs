//! No place of this machine reaches a file the migration writes, whatever goes wrong with
//! an old file: the old and the new folder carry a conspicuous word in their names, every
//! kind of old file is broken in every way that makes an error or a damage quote it, and
//! the word must not appear in any file of the new folder but the unchanged copies.

mod common;

use common::{folder_link, limits, put, scratch};
use easylabs_legacy_import::{MigrationOptions, migrate};
use serde_json::json;
use std::{fs, path::Path};

/// The word in the names of the folders.
const WORD: &str = "quxolotlword";

/// A safetensors file with the header `header` and `data` bytes after it.
fn safetensors(header: &str, data: usize) -> Vec<u8> {
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend(std::iter::repeat_n(0_u8, data));
    bytes
}

/// Old files, each broken in a way that makes the import quote `place`: name and content.
fn broken_files(place: &str) -> Vec<(String, Vec<u8>)> {
    let text = serde_json::to_string(place).expect("json");
    let slash = serde_json::to_string(&place.replace('\\', "/")).expect("json");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |name: &str, bytes: Vec<u8>| files.push((name.to_owned(), bytes));
    // JSON that is cut off, has a key twice, names an unknown format, or has fields of
    // the wrong kind; as a graph, a job, settings, a recipe, a notebook.
    add(
        "cut.json",
        format!("{{\"name\": {text}, \"nodes\": [").into_bytes(),
    );
    add(
        "twice.json",
        format!("{{{text}: 1, {text}: 2}}").into_bytes(),
    );
    add(
        "twice-slash.json",
        format!("{{{slash}: 1, {slash}: 2}}").into_bytes(),
    );
    add(
        "schema.json",
        json!({"schema": place}).to_string().into_bytes(),
    );
    add(
        "classic.json",
        json!({"name": place, "nodes": place, "edges": []})
            .to_string()
            .into_bytes(),
    );
    add(
        "classic-node.json",
        json!({"name": "g", "nodes": [{"id": place, "kind": place}], "edges": [{"from": place}]})
            .to_string()
            .into_bytes(),
    );
    add(
        "recipe.json",
        json!({"schema": "easylabs-graph-sgd-recipe-v1", "seed": place, "learning_rate": place})
            .to_string()
            .into_bytes(),
    );
    add(
        "manifest.json",
        json!({"schema": "easylabs-preference-dataset-v1", "files": [{"name": place, "bytes": place}]})
            .to_string()
            .into_bytes(),
    );
    add(
        "notebook.ipynb",
        format!("{{\"cells\": [{{\"source\": {text}}}], ").into_bytes(),
    );
    add(
        "number.json",
        format!("{{\"x\": 1e999, \"y\": {text}}}").into_bytes(),
    );
    add("after.json", format!("{{}} {text}").into_bytes());
    // JSON lines whose first line is no object, or is cut.
    add("lines.jsonl", format!("{text}\n").into_bytes());
    add("cut-lines.jsonl", format!("{{{text}: \n").into_bytes());
    // Safetensors with a key twice in the header (named by the place), with an unknown
    // type, with offsets past the data, with a header that is no JSON or too long.
    add(
        "twice.safetensors",
        safetensors(
            &format!(
                "{{{text}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 4]}}, {text}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 4]}}}}"
            ),
            4,
        ),
    );
    add(
        "type.safetensors",
        safetensors(
            &format!("{{\"t\": {{\"dtype\": {text}, \"shape\": [1], \"data_offsets\": [0, 4]}}}}"),
            4,
        ),
    );
    add(
        "offsets.safetensors",
        safetensors(
            &format!(
                "{{{text}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 400]}}}}"
            ),
            4,
        ),
    );
    add("header.safetensors", safetensors(&format!("{{{text}: "), 4));
    add(
        "meta.safetensors",
        safetensors(
            &format!("{{\"__metadata__\": {{\"x\": {text}, \"y\": 5}}}}"),
            0,
        ),
    );
    // A database that is none, and a file of no known kind.
    add(
        "data.sqlite",
        format!("not a database {place}").into_bytes(),
    );
    add("unknown.bin", place.as_bytes().to_vec());
    files
}

/// Every form `place` may take in a text, in lower case.
fn forms(place: &str) -> Vec<String> {
    let plain = place.strip_prefix(r"\\?\").unwrap_or(place).to_owned();
    vec![
        plain.to_lowercase(),
        plain.replace('\\', "/").to_lowercase(),
        plain.replace('\\', "\\\\").to_lowercase(),
    ]
}

/// The files below `folder`, with `/`, but the unchanged copies of the old files.
fn written(folder: &Path, relative: &str, found: &mut Vec<(String, Vec<u8>)>) {
    for entry in fs::read_dir(folder.join(relative)).expect("folder") {
        let entry = entry.expect("entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if path == "legacy-import/original" {
            continue;
        }
        if entry.file_type().expect("kind").is_dir() {
            written(folder, &path, found);
        } else {
            found.push((path.clone(), fs::read(folder.join(&path)).expect("file")));
        }
    }
}

#[test]
fn no_place_reaches_a_written_file_whatever_breaks_in_an_old_file() {
    let old = scratch(&format!("old-{WORD}"));
    let root = fs::canonicalize(&old).expect("root");
    let place = root
        .join("in")
        .join("the")
        .join("folder")
        .display()
        .to_string();
    let files = broken_files(&place);
    for (name, bytes) in &files {
        put(&old, name, bytes);
    }
    // A link that leads out of the old folder, to a folder that carries the word too.
    let away = scratch(&format!("away-{WORD}"));
    put(&away, "secret.json", b"{}");
    // Never skipped: making the link needs no special right.
    folder_link(&old.join("link"), &away).expect(
        "a folder link needs no special right: a junction on Windows, a symbolic link elsewhere",
    );
    let new = scratch(&format!("new-{WORD}"));
    let mut limits = limits();
    // Small bounds, so that cut texts and left out entries are reached too.
    limits.max_summary_bytes = 2_048;
    let options = MigrationOptions {
        name: "Privacy".to_owned(),
        logical_processors: Some(4),
    };
    let migration = migrate(&old, &new, &options, &limits).expect("migration");
    assert_eq!(migration.survey.files.len(), files.len());
    let mut found = Vec::new();
    written(&new, "", &mut found);
    let mut needles = vec![WORD.to_owned()];
    needles.extend(forms(&place));
    // The home folder and the name of its user, which the old folder lies in here.
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .expect("a home folder");
    needles.extend(forms(&home.display().to_string()));
    if let Some(user) = home.file_name() {
        needles.push(user.to_string_lossy().to_lowercase());
    }
    let mut leaks = Vec::new();
    for (path, bytes) in &found {
        let text = String::from_utf8_lossy(bytes).to_lowercase();
        for needle in &needles {
            if text.contains(needle.as_str()) {
                leaks.push(format!("{path} holds {needle}"));
            }
        }
    }
    // The texts the caller gets back go through the same redaction.
    let returned = serde_json::to_string(&migration)
        .expect("json")
        .to_lowercase();
    if returned.contains(WORD) {
        leaks.push("the returned migration names the word".to_owned());
    }
    eprintln!(
        "{} broken files of {} kinds, a link; {} files written and read",
        files.len(),
        files.len(),
        found.len()
    );
    assert!(leaks.is_empty(), "{}", leaks.join("\n"));
}
