//! Old project folders whose files are damaged at random or hold values nobody expects:
//! the migration ends, says what it did with every file, and never writes a project file
//! that EasyLabs itself refuses. And a text of an old file that names a place of the user.

mod common;

use common::{assert_references_hold, limits, put, sample, sample_bytes, scratch, synthetic};
use easylabs_ir::{Graph, ProjectFile, SafetyProfile, TomlFile, order};
use easylabs_legacy_import::{Migration, MigrationOptions, facts_of, migrate};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

/// SplitMix64: small, and the same numbers on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound.max(1) as u64).unwrap()
    }
}

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    }
}

/// Every sample that is one file: its name in the old folder and its bytes.
fn files() -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = [
        "algorithmen/Graph_A.json",
        "architektur/Beispiel_GRU.json",
        "architektur/Beispiel_Transformer.json",
        "architektur/Lauf_Transformer_A01/architecture.json",
        "architektur/Lauf_Transformer_A01/report.json",
        "classic/Qwen_Beispielprojekt.json",
        "job/job.json",
        "job/unsupported.json",
        "misc/lab-smoke.json",
        "misc/limits.json",
        "plattform/beispiel_plattform.json",
        "plattform/letzter_plattformlauf.json",
        "settings/Native-Preferences.json",
    ]
    .into_iter()
    .map(|name| {
        let short = name.rsplit('/').next().unwrap().to_owned();
        (short, sample_bytes(name))
    })
    .collect();
    for (name, bytes) in synthetic::samples() {
        files.push((name.rsplit('/').next().unwrap().to_owned(), bytes));
    }
    files.push((
        "weights.safetensors".to_owned(),
        common::transformer_weights(),
    ));
    files
}

fn damage_bytes(bytes: &mut Vec<u8>, rng: &mut Rng) {
    // The first kilobytes hold what a reader decides on.
    let within = if rng.below(2) == 0 {
        bytes.len().min(2_048)
    } else {
        bytes.len()
    };
    let at = rng.below(within);
    match rng.below(4) {
        0 => bytes[at] ^= 1 << rng.below(8),
        1 => bytes[at] = b"0123456789\"{}[],:-e"[rng.below(19)],
        2 => bytes.truncate(at.max(1)),
        _ => {
            bytes.remove(at);
        }
    }
}

/// Replaces one value somewhere in `value` by one a file should not have there.
fn damage_value(value: &mut Value, rng: &mut Rng) {
    let len = match value {
        Value::Object(map) => map.len(),
        Value::Array(items) => items.len(),
        _ => 0,
    };
    if len > 0 && rng.below(10) > 0 {
        let index = rng.below(len);
        let inner = match value {
            Value::Object(map) => map.iter_mut().nth(index).map(|(_, inner)| inner),
            Value::Array(items) => items.get_mut(index),
            _ => None,
        };
        return damage_value(inner.unwrap(), rng);
    }
    let odd = [
        Value::Null,
        json!(true),
        json!(-1),
        json!(0),
        json!(u64::MAX),
        json!(i64::MIN),
        json!(0.5),
        json!(1e300),
        json!(-0.0),
        json!(""),
        json!("../../outside"),
        json!("CON"),
        json!("C:\\Windows\\system.ini"),
        json!("a:stream"),
        json!("\u{202E}gnp.exe\u{0}"),
        json!([]),
        json!([[[[[[]]]]]]),
        json!({}),
        json!({"schema": 1}),
    ];
    *value = odd[rng.below(odd.len())].clone();
}

/// The checksum the old program sealed a payload with, made new for a changed payload, so
/// that the readers behind the checksum are reached.
fn seal(value: &mut Value) {
    if value.get("payload_sha256").is_some()
        && let Some(payload) = value.get("payload")
    {
        let sum = facts_of(&serde_json::to_vec(payload).unwrap()).sha256;
        value["payload_sha256"] = json!(sum);
    }
}

/// What has to hold for a migration of whatever files. Returns the graphs that EasyLabs
/// itself refuses, each with the reason, so that a run shows all of them.
fn assert_sound(old: &Path, new: &Path, migration: &Migration) -> Vec<String> {
    let mut refused = Vec::new();
    let ir = SafetyProfile::Standard.limits(&easylabs_ir::Hardware { memory_mib: 16_384 });
    ProjectFile::load(&new.join("easylabs.toml"), 1 << 20).expect("project file");
    assert_eq!(migration.files.len(), migration.survey.files.len());
    for file in &migration.files {
        match &file.copied_to {
            Some(copy) => assert_eq!(
                fs::read(new.join(copy)).unwrap(),
                fs::read(old.join(&file.path)).unwrap(),
                "{}",
                file.path
            ),
            None => assert!(file.not_copied.is_some(), "{}", file.path),
        }
        for made in &file.made {
            assert!(new.join(made).is_file(), "{made}");
            if made.starts_with("graphs/") {
                let graph = Graph::load(&new.join(made)).expect(made);
                if let Err(error) = order(&graph, &ir.graph) {
                    refused.push(format!("{} became {made}: {error}", file.path));
                }
            }
        }
        // A file that became nothing says why, or its format is one that is only shown.
        let said = !file.problems.is_empty() || !file.reports.is_empty() || file.format.is_none();
        let shown_only = file.format.is_some() && file.made.is_empty();
        assert!(said || shown_only || !file.made.is_empty(), "{file:?}");
    }
    assert_references_hold(new, &migration.written);
    refused
}

#[test]
fn a_folder_of_damaged_files_is_carried_over_as_far_as_it_holds() {
    let samples = files();
    let mut rng = Rng(20_261_221);
    let (mut made, mut problems) = (0, BTreeSet::new());
    let mut refused = Vec::new();
    for _ in 0..4 {
        let old = scratch("damaged-old");
        let new = scratch("damaged-new");
        for variant in 0..8 {
            for (name, bytes) in &samples {
                let mut bytes = bytes.clone();
                match serde_json::from_slice::<Value>(&bytes) {
                    Ok(mut value) if variant % 4 != 0 => {
                        for _ in 0..rng.below(3) + 1 {
                            damage_value(&mut value, &mut rng);
                        }
                        seal(&mut value);
                        bytes = serde_json::to_vec(&value).unwrap();
                    }
                    _ => damage_bytes(&mut bytes, &mut rng),
                }
                let place = format!("v{variant}/{}/{name}", name.split('.').next().unwrap());
                put(&old, &place, &bytes);
                if name == "job.json" {
                    for part in ["train.txt", "sft.jsonl", "eval.jsonl"] {
                        let mut bytes = sample_bytes(&format!("job/{part}"));
                        if rng.below(3) == 0 {
                            damage_bytes(&mut bytes, &mut rng);
                        }
                        put(&old, &format!("v{variant}/job/{part}"), &bytes);
                    }
                }
            }
        }
        let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
        refused.extend(assert_sound(&old, &new, &migration));
        made += migration
            .files
            .iter()
            .map(|file| file.made.len())
            .sum::<usize>();
        problems.extend(
            migration
                .files
                .iter()
                .flat_map(|file| &file.problems)
                .map(|problem| problem.code.clone()),
        );
        fs::remove_dir_all(&old).unwrap();
        fs::remove_dir_all(&new).unwrap();
    }
    println!("{made} files made, codes {problems:?}");
    assert!(made > 40, "{made}");
    assert!(problems.len() >= 3, "{problems:?}");
    assert!(
        refused.is_empty(),
        "graphs made without a word that EasyLabs refuses:\n{}",
        refused.join("\n")
    );
}

/// A graph of the old program may hold the home folder of its user as the value of a
/// setting. The graph made from it is a file the user passes on. It may keep the text, but
/// then the report of the migration has to name the setting, as it is the only place where
/// the user could learn of it.
#[test]
fn a_place_of_the_user_carried_into_a_graph_is_named_in_the_report() {
    let old = scratch("place-old");
    let new = scratch("place-new");
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from)
        .expect("a home folder");
    let place = home.join("Dokumente").join("Briefe").display().to_string();
    let mut graph = sample("classic/Qwen_Beispielprojekt.json");
    graph["nodes"][0]["config"]["quelle"] = json!(place);
    put(&old, "Projekt.json", &serde_json::to_vec(&graph).unwrap());
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    let as_json = place.replace('\\', "\\\\");
    for file in &migration.files {
        for made in &file.made {
            let text = fs::read_to_string(new.join(made)).unwrap();
            if text.contains(&as_json) || text.contains(&place) {
                let said = serde_json::to_string(&(&file.reports, &file.problems)).unwrap();
                assert!(
                    said.contains("quelle"),
                    "{made} holds a folder of the user, and the report says only {said}"
                );
            }
        }
    }
    let _ = fs::remove_dir_all(old);
    let _ = fs::remove_dir_all(new);
}
