//! A migration does not change what the carried files hold. What it says about them: which
//! of them name a place of this machine.

mod common;

use common::{limits, put, sample, scratch};
use easylabs_legacy_import::{MigrationOptions, migrate};
use serde_json::{Value, json};
use std::fs;

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    }
}

#[test]
fn a_new_file_that_names_a_folder_of_the_user_is_listed_with_its_field() {
    let old = scratch("kept-places-old");
    let new = scratch("kept-places-new");
    let letters = old.join("letters").display().to_string();
    let mut graph = sample("classic/Qwen_Beispielprojekt.json");
    graph["nodes"][0]["config"]["source"] = json!(letters);
    let bytes = serde_json::to_vec(&graph).unwrap();
    put(&old, "graph.json", &bytes);
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");

    let text = fs::read(new.join("graphs/graph.json")).unwrap();
    let made: Value = serde_json::from_slice(&text).unwrap();
    assert_eq!(made["nodes"][0]["params"]["source"], json!(letters));

    let listed: Vec<(&str, &str)> = migration.files[0]
        .reports
        .iter()
        .flat_map(|report| &report.places)
        .map(|item| (item.field.as_str(), item.value.as_str()))
        .collect();
    let field = "graphs/graph.json: nodes[0].params.source";
    let (_, value) = listed
        .iter()
        .find(|(name, _)| *name == field)
        .expect("the field is listed");
    assert!(value.starts_with("<old folder>"), "{value}");
    assert!(
        listed
            .iter()
            .any(|(name, _)| *name == "(graphs/graph.json)"),
        "{listed:?}"
    );
    let report = fs::read_to_string(new.join("legacy-import/report.json")).unwrap();
    assert!(report.contains(field), "{report}");
    let _ = fs::remove_dir_all(old);
    let _ = fs::remove_dir_all(new);
}

/// The copies hold everything, also a file with access keys. The report says so before it
/// says anything else.
#[test]
fn the_report_starts_with_what_the_copies_may_give_away() {
    let old = scratch("sharing-old");
    let new = scratch("sharing-new");
    put(&old, ".env", b"KEY=not-for-others\n");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    assert!(new.join("legacy-import/original/.env").exists());
    assert!(migration.before_sharing.contains("legacy-import"));
    let report = fs::read_to_string(new.join("legacy-import/report.json")).unwrap();
    let first = report.lines().nth(1).unwrap().trim_start();
    assert!(first.starts_with("\"before_sharing\""), "{first}");
    let _ = fs::remove_dir_all(old);
    let _ = fs::remove_dir_all(new);
}
