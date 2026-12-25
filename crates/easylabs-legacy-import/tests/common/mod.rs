//! Helpers shared by the tests: the sample files (see `tests/data/README.md`) and a scratch
//! folder per test.

#![allow(dead_code)]

pub mod synthetic;

use easylabs_ir::{Hardware, SafetyProfile};
use easylabs_legacy_import::{
    LegacyError, LegacyLimits, Migration, MigrationOptions, Progress, Stage, migrate_watched,
    read_json,
};
use serde_json::Value;
use std::{
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// The bounds of the standard profile on a machine with 16 GiB.
pub fn limits() -> LegacyLimits {
    LegacyLimits::from_limits(&SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 }))
}

/// The path of the sample `relative` (with `/`) under `tests/data`.
pub fn sample_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(relative)
}

/// The sample `relative`, read as JSON.
pub fn sample(relative: &str) -> Value {
    match read_json(&sample_path(relative), &limits()) {
        Ok(value) => value,
        Err(error) => panic!("sample {relative}: {error}"),
    }
}

/// The bytes of the sample `relative`.
pub fn sample_bytes(relative: &str) -> Vec<u8> {
    fs::read(sample_path(relative)).expect("sample")
}

/// A new, empty folder for one test, below the scratch folder of cargo.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("legacy-import")
        .join(format!("{name}-{}-{number}", std::process::id()));
    if folder.exists() {
        fs::remove_dir_all(&folder).expect("old scratch folder");
    }
    fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

/// Writes `bytes` to `folder/relative`, making the folders on the way.
pub fn put(folder: &Path, relative: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("folder");
    }
    fs::write(&path, bytes).expect("file");
    path
}

/// Migrates `old` into `new` while another program does `meddle`: once, as the migration comes
/// to `stage`. A new folder that holds anything else before is refused, so whatever is to be in
/// the way of a migration appears while it runs.
pub fn migrate_while(
    old: &Path,
    new: &Path,
    options: &MigrationOptions,
    limits: &LegacyLimits,
    stage: Stage,
    meddle: impl FnOnce(),
) -> Result<Migration, LegacyError> {
    let mut meddle = Some(meddle);
    let mut watch = |progress: Progress| {
        if progress.stage == stage
            && let Some(meddle) = meddle.take()
        {
            meddle();
        }
        ControlFlow::Continue(())
    };
    let migration = migrate_watched(old, new, options, limits, &mut watch);
    assert!(meddle.is_none(), "the migration never came to {stage:?}");
    migration
}

/// The names and shapes of the weights the architecture lab saved for the small
/// transformer of `architektur/Lauf_Transformer_A01/architecture.json`: embedding, position
/// table, attention, feed-forward block, norm and head, named after the position of their
/// layer, in the order the lab wrote them.
const TRANSFORMER_TENSORS: [(&str, &[u64]); 16] = [
    ("0.weight", &[16, 48]),
    ("1.w", &[1, 16, 48]),
    ("2.n.bias", &[48]),
    ("2.n.weight", &[48]),
    ("2.o.bias", &[48]),
    ("2.o.weight", &[48, 48]),
    ("2.qkv.bias", &[144]),
    ("2.qkv.weight", &[144, 48]),
    ("3.f.0.bias", &[48]),
    ("3.f.0.weight", &[48]),
    ("3.f.1.bias", &[96]),
    ("3.f.1.weight", &[96, 48]),
    ("3.f.3.bias", &[48]),
    ("3.f.3.weight", &[48, 96]),
    ("4.weight", &[48]),
    ("5.weight", &[16, 48]),
];

/// A safetensors file with the layout of the weights of the small transformer, made here
/// byte by byte and without the code under test: the values are made up (`(i % 97 - 48) /
/// 512` for the `i`-th number of the file), so no trained model is part of the tests.
pub fn transformer_weights() -> Vec<u8> {
    let mut header = String::from("{");
    let mut offset = 0_u64;
    for (index, (name, shape)) in TRANSFORMER_TENSORS.iter().enumerate() {
        let count: u64 = shape.iter().product();
        let shape: Vec<String> = shape.iter().map(u64::to_string).collect();
        if index > 0 {
            header.push(',');
        }
        header.push_str(&format!(
            r#""{name}":{{"dtype":"F32","shape":[{}],"data_offsets":[{offset},{}]}}"#,
            shape.join(","),
            offset + 4 * count
        ));
        offset += 4 * count;
    }
    header.push('}');
    while header.len() % 8 != 0 {
        header.push(' ');
    }
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    for number in 0..offset / 4 {
        let value = ((number % 97) as f32 - 48.0) / 512.0;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// The lost fields of a report, sorted.
pub fn sorted(fields: Vec<&str>) -> Vec<String> {
    let mut fields: Vec<String> = fields.into_iter().map(str::to_owned).collect();
    fields.sort();
    fields
}

/// Makes `link` a junction (Windows) or symbolic link (elsewhere) to the folder `target`,
/// judged by its result (see [`easylabs_ir::test_links`]). A junction needs no special right
/// on Windows, unlike a symbolic link. The tests here check that a link is not followed,
/// which they can do also in a session that may not go through one.
pub fn folder_link(link: &Path, target: &Path) -> Result<(), String> {
    easylabs_ir::test_links::try_link_folder(link, target).map(|_| ())
}

/// Makes `link` a symbolic link to the file `target`, if this machine allows it.
pub fn file_link(link: &Path, target: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    made.map_err(|error| error.to_string())
}

/// Checks that every recipe and every dataset manifest a migration wrote names only files
/// the same migration wrote, and that each named file is the one meant: a graph that loads,
/// a manifest that loads, and data whose size and checksum match the manifest.
pub fn assert_references_hold(new: &Path, written: &[String]) {
    use easylabs_ir::{DatasetManifest, Graph, JsonFile, Recipe};
    let ir =
        easylabs_ir::SafetyProfile::Standard.limits(&easylabs_ir::Hardware { memory_mib: 16_384 });
    let manifest_ok = |path: &str| {
        assert!(
            written.iter().any(|file| file == path),
            "{path} was not written"
        );
        let manifest = DatasetManifest::load(&new.join(path)).expect(path);
        manifest.check(&ir).expect(path);
        for split in &manifest.splits {
            assert!(
                written.contains(&split.file),
                "{path} names {}, which the migration did not write",
                split.file
            );
            split
                .open_verified(new, &ir)
                .unwrap_or_else(|error| panic!("{path}: {}: {error}", split.file));
        }
    };
    for path in written {
        if path.starts_with("recipes/") {
            let recipe = Recipe::load(&new.join(path)).expect(path);
            recipe.check(&ir).expect(path);
            assert!(
                written.contains(&recipe.graph),
                "{path} names the graph {}, which the migration did not write",
                recipe.graph
            );
            Graph::load(&new.join(&recipe.graph)).expect(&recipe.graph);
            manifest_ok(&recipe.data);
        } else if path.starts_with("data/") && path.ends_with(".json") {
            manifest_ok(path);
        }
    }
}
