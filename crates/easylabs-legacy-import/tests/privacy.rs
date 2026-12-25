//! No place on this machine reaches the report or the summaries of a migration, also when
//! an old file holds it as text.

mod common;

use common::{limits, put, sample, scratch};
use easylabs_legacy_import::{MigrationOptions, migrate};
use std::{fs, path::Path};

/// Every way `path` can appear in a text: as it is, with `/`, and escaped in JSON.
fn forms(path: &Path) -> Vec<String> {
    let plain = path.display().to_string();
    let plain = plain.strip_prefix(r"\\?\").unwrap_or(&plain).to_owned();
    let mut forms = vec![
        plain.clone(),
        plain.replace('\\', "/"),
        plain.replace('\\', "\\\\"),
    ];
    forms.retain(|form| form.len() > 3);
    forms.into_iter().map(|form| form.to_lowercase()).collect()
}

/// Every text the migration wrote about the files: the report and the summaries.
fn written_texts(new: &Path) -> Vec<(String, String)> {
    let mut texts = vec![(
        "report.json".to_owned(),
        fs::read_to_string(new.join("legacy-import/report.json")).expect("report"),
    )];
    for entry in fs::read_dir(new.join("legacy-import/summaries")).expect("summaries") {
        let path = entry.expect("entry").path();
        texts.push((
            path.file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned(),
            fs::read_to_string(&path).expect("summary"),
        ));
    }
    texts
}

#[test]
fn a_path_in_an_old_file_does_not_reach_the_report_or_the_summaries() {
    let old = scratch("privacy-old");
    let root = fs::canonicalize(&old).expect("root");
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .expect("a home folder");
    // The paths sit behind 50 letters, so that a preview of 64 characters would cut them.
    let note = format!("{}{}", "x".repeat(50), root.join("daten").display());
    let owner = format!("{}{}", "y".repeat(50), home.join("Dokumente").display());
    let mut shown = sample("misc/limits.json");
    shown["note"] = note.clone().into();
    shown["owner"] = owner.clone().into();
    put(
        &old,
        "limits.json",
        &serde_json::to_vec(&shown).expect("json"),
    );
    let recipe = serde_json::json!({
        "schema": "easylabs-graph-sgd-recipe-v1",
        "seed": 3,
        "pre_updates": 10,
        "sft_updates": 5,
        "learning_rate": 0.05,
        "note": note,
        "owner": owner,
    });
    put(
        &old,
        "recipe.json",
        &serde_json::to_vec(&recipe).expect("json"),
    );
    let new = scratch("privacy-new");
    let options = MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    };
    migrate(&old, &new, &options, &limits()).expect("migration");
    let mut needles = forms(&root);
    needles.extend(forms(&old));
    needles.extend(forms(&home));
    for (name, text) in written_texts(&new) {
        let text = text.to_lowercase();
        for needle in &needles {
            assert!(!text.contains(needle.as_str()), "{name} names {needle}");
        }
        if let Some(user) = home
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
        {
            assert!(!text.contains(&user), "{name} names the user folder");
        }
    }
}

/// Old files that put a place of this machine where the report names a field or gives a
/// reason: in a key, in the name of a listed file, in a node id and in a value.
#[test]
fn a_path_in_a_key_or_a_listed_name_does_not_reach_the_report() {
    let old = scratch("privacy-keys-old");
    let root = fs::canonicalize(&old).expect("root");
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .expect("a home folder");
    let in_home = home.join("my_secret_project").display().to_string();
    let in_old = root.join("leaked_extra.jsonl").display().to_string();
    let classic = serde_json::json!({
        "name": "PrivGraph",
        "nodes": [{"id": "n1", "kind": "input", "config": {
            in_home.clone(): null,
            format!("{}{in_old}", "z".repeat(70)): 1,
            "ok": in_home.clone(),
        }}],
        "edges": []
    });
    put(
        &old,
        "classic.json",
        &serde_json::to_vec(&classic).expect("json"),
    );
    let zero = "0".repeat(64);
    let preference = serde_json::json!({"schema": "easylabs-preference-dataset-v1", "files": [
        {"name": "train.jsonl", "bytes": 1, "sha256": zero},
        {"name": "dev.jsonl", "bytes": 1, "sha256": zero},
        {"name": "eval.jsonl", "bytes": 1, "sha256": zero},
        {"name": in_old.clone(), "bytes": 1, "sha256": zero},
        {"name": in_home.replace('\\', "/"), "bytes": 1, "sha256": zero},
    ]});
    put(
        &old,
        "pref.json",
        &serde_json::to_vec(&preference).expect("json"),
    );
    let run = serde_json::json!({"schema": "architecture-toy-run-a01", "steps": 1,
        "train_trace": [[1, 1.0, 0.5]], in_home.clone(): 1});
    put(
        &old,
        "run/run.json",
        &serde_json::to_vec(&run).expect("json"),
    );
    let new = scratch("privacy-keys-new");
    let options = MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    };
    let migration = migrate(&old, &new, &options, &limits()).expect("migration");
    let mut needles = forms(&root);
    needles.extend(forms(&old));
    needles.extend(forms(&home));
    // What the caller gets back says no more than what is written.
    let returned = serde_json::to_string(&migration)
        .expect("json")
        .to_lowercase();
    for needle in &needles {
        assert!(
            !returned.contains(needle.as_str()),
            "the result names {needle}"
        );
    }
    for (name, text) in written_texts(&new) {
        let text = text.to_lowercase();
        for needle in &needles {
            assert!(!text.contains(needle.as_str()), "{name} names {needle}");
        }
    }
    let _ = fs::remove_dir_all(old);
    let _ = fs::remove_dir_all(new);
}
