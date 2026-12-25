//! An export stopped at any step leaves nothing that looks like an export.

use super::{
    DESCRIPTION_FILE, ExportError, ExportPlaces, ExportedModel,
    adapter::MergedModel,
    write::{ExportRequest, Stage, export_with},
};
use crate::WeightsBuilder;
use easylabs_ir::{
    EngineInfo, Graph, Hardware, JsonFile, Limits, Recipe, SafetyProfile, TEMPORARY_SUFFIX,
    WriteOptions,
    faults::{FileSystem, on_this_thread},
    verify_file,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

const GRAPH: &str = r#"{
  "schema_version": 1,
  "name": "tiny",
  "nodes": [
    { "id": "ids", "block": "std.input_ids", "params": { "vocab": 4, "context": 2 } },
    { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } },
      "params": { "vocab": 4, "width": 2 } },
    { "id": "out", "block": "std.head", "inputs": { "x": { "node": "emb", "port": "out" } },
      "params": { "vocab": 4 } }
  ],
  "outputs": [{ "node": "out", "port": "out" }]
}"#;

const RECIPE: &str = r#"{
  "schema_version": 1,
  "graph": "graphs/main.json",
  "data": "data/tiny.json",
  "loss": { "id": "std.cross_entropy" },
  "optimizer": { "id": "std.adamw" },
  "schedule": { "id": "std.constant", "params": { "lr": 0.02 } },
  "steps": 3,
  "batch": 2,
  "seed": 7,
  "device": "cpu",
  "checkpoint_every": 1
}"#;

/// A folder of its own for one test, removed when the test ends in any way.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-export-unit-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("out")).unwrap();
        Self(folder)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn limits() -> Limits {
    SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 })
}

/// Writes a checkpoint of the tiny graph after 3 steps into `folder`, on request with an
/// adapter that has not moved, and returns its path and checksum.
fn checkpoint(folder: &Path, adapted: bool) -> (PathBuf, String) {
    let mut builder = WeightsBuilder::new();
    for (name, shape, values) in MODEL_TENSORS {
        builder.add_f32(name, shape.to_vec(), values).unwrap();
    }
    builder
        .add_f32("state:optimizer:moment", vec![2], &[9.0, 9.0])
        .unwrap();
    if adapted {
        for (name, shape, values) in &ADAPTER_TENSORS {
            builder.add_f32(*name, shape.to_vec(), values).unwrap();
        }
    }
    builder
        .insert_metadata(
            "easylabs",
            r#"{"format":"easylabs-checkpoint","schema_version":1,"fingerprint":"f","total_steps":3,"steps_done":3,"generators":{}}"#,
        )
        .unwrap();
    let path = folder.join("step3.safetensors");
    let sha256 = written(&builder, &path);
    (path, sha256)
}

/// The trainable tensors of the tiny graph.
const MODEL_TENSORS: [(&str, &[u64], &[f32]); 3] = [
    (
        "emb/weight",
        &[4, 2],
        &[0.5, -1.0, 2.0, 0.25, 3.0, 1.5, -2.5, 0.0],
    ),
    (
        "out/weight",
        &[2, 4],
        &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
    ),
    ("out/bias", &[4], &[0.1, 0.2, 0.3, 0.4]),
];

/// The adapter of the tiny graph: rank 1, `B` still zeros.
const ADAPTER_TENSORS: [(&str, [u64; 2], &[f32]); 2] = [
    ("lora:out/weight:a", [2, 1], &[0.5, -1.0]),
    ("lora:out/weight:b", [1, 4], &[0.0; 4]),
];

/// Writes `builder` to `path` and returns the checksum of the file.
fn written(builder: &WeightsBuilder, path: &Path) -> String {
    builder
        .write_file(
            path,
            WriteOptions { overwrite: false },
            &crate::WeightLimits::unbounded(),
        )
        .unwrap();
    format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
}

/// The merged weights and the adapter file that belong to the checkpoint with an adapter.
fn merged(folder: &Path) -> MergedModel {
    let open = |builder: &WeightsBuilder, name: &str| {
        let path = folder.join(name);
        let sha256 = written(builder, &path);
        verify_file(&path, &sha256, None, u64::MAX).unwrap()
    };
    let mut weights = WeightsBuilder::new();
    for (name, shape, values) in MODEL_TENSORS {
        weights.add_f32(name, shape.to_vec(), values).unwrap();
    }
    let mut adapter = WeightsBuilder::new();
    for (name, shape, values) in &ADAPTER_TENSORS {
        adapter.add_f32(*name, shape.to_vec(), values).unwrap();
    }
    let entry = serde_json::json!({
        "format": "easylabs-adapter",
        "schema_version": 2,
        "adapter": { "rank": 1, "alpha": 2.0, "targets": [{ "tensor": "out/weight" }] },
        "adapted": [{ "tensor": "out/weight", "shape": [2, 4] }],
        "graph": "1".repeat(64),
        "base": "2".repeat(64),
    });
    adapter
        .insert_metadata("easylabs", entry.to_string())
        .unwrap();
    MergedModel {
        weights: open(&weights, "merged.safetensors"),
        adapter: Some(open(&adapter, "adapter.safetensors")),
    }
}

/// Exports the checkpoint in `scratch` to `out/model`, stopped by `hook`.
fn export(
    scratch: &Scratch,
    hook: &mut dyn FnMut(Stage) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    export_kind(scratch, false, hook)
}

/// [`export`], on request of a checkpoint with an adapter, its merged weights and its file.
fn export_kind(
    scratch: &Scratch,
    adapted: bool,
    hook: &mut dyn FnMut(Stage) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    let (path, sha256) = checkpoint(&scratch.0, adapted);
    let limits = limits();
    let graph = Graph::from_json(GRAPH.as_bytes()).unwrap();
    let mut recipe = Recipe::from_json(RECIPE.as_bytes()).unwrap();
    if adapted {
        let adapter = r#"{"rank":1,"alpha":2.0,"targets":[{"tensor":"out/weight"}]}"#;
        recipe.adapter = Some(serde_json::from_str(adapter).unwrap());
    }
    let engine = EngineInfo {
        name: "test".to_owned(),
        version: "1".to_owned(),
    };
    let request = ExportRequest {
        checkpoint: verify_file(&path, &sha256, None, u64::MAX).unwrap(),
        step: 3,
        planned_steps: 3,
        finished: true,
        graph: &graph,
        recipe: &recipe,
        recipe_fingerprint: &recipe.fingerprint().unwrap(),
        dataset_fingerprint: "d",
        engine: &engine,
        exported_utc: None,
        limits: &limits,
    };
    export_with(
        &scratch.0.join("out").join("model"),
        "out/model",
        &ExportPlaces::default(),
        request,
        adapted.then(|| merged(&scratch.0)),
        hook,
    )
    .map(drop)
}

/// The names in the folder `out` of `scratch`.
fn left_in_out(scratch: &Scratch) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(scratch.0.join("out"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

const STAGES: [Stage; 7] = [
    Stage::Checked,
    Stage::Temporary,
    Stage::Tensor,
    Stage::Weights,
    Stage::Graph,
    Stage::Readme,
    Stage::Description,
];

/// The stages of an export with an adapter file.
const ADAPTED_STAGES: [Stage; 8] = [
    Stage::Checked,
    Stage::Temporary,
    Stage::Tensor,
    Stage::Weights,
    Stage::Adapter,
    Stage::Graph,
    Stage::Readme,
    Stage::Description,
];

/// Every stage of both kinds of export, with whether it is the one with an adapter.
fn every_stage() -> impl Iterator<Item = (bool, Stage)> {
    let plain = STAGES.into_iter().map(|stage| (false, stage));
    plain.chain(ADAPTED_STAGES.into_iter().map(|stage| (true, stage)))
}

#[test]
fn an_export_that_fails_at_any_step_leaves_nothing_behind() {
    for (adapted, stop) in every_stage() {
        let scratch = Scratch::new("fail");
        let mut seen = Vec::new();
        let error = export_kind(&scratch, adapted, &mut |stage| {
            seen.push(stage);
            if stage == stop {
                Err(ExportError::NoParameters)
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert_eq!(error, ExportError::NoParameters, "{stop:?}");
        assert_eq!(seen.last(), Some(&stop));
        assert!(
            left_in_out(&scratch).is_empty(),
            "{stop:?}: {:?}",
            left_in_out(&scratch)
        );
    }
}

#[test]
fn an_export_that_panics_at_any_step_leaves_nothing_behind() {
    for (adapted, stop) in every_stage() {
        let scratch = Scratch::new("panic");
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            export_kind(&scratch, adapted, &mut |stage| {
                assert_ne!(stage, stop, "stopped on purpose");
                Ok(())
            })
        }));
        assert!(outcome.is_err(), "{stop:?}");
        assert!(
            left_in_out(&scratch).is_empty(),
            "{stop:?}: {:?}",
            left_in_out(&scratch)
        );
    }
}

#[test]
fn an_export_that_runs_through_every_step_is_whole_and_reads_back() {
    for (adapted, stages) in [(false, &STAGES[..]), (true, &ADAPTED_STAGES[..])] {
        let scratch = Scratch::new("whole");
        let mut seen = Vec::new();
        export_kind(&scratch, adapted, &mut |stage| {
            seen.push(stage);
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, stages);
        assert_eq!(left_in_out(&scratch), ["model"]);
        let model = ExportedModel::open(&scratch.0.join("out").join("model"), &limits()).unwrap();
        assert_eq!(model.description().weights.tensors.len(), 3);
        assert_eq!(model.description().adapter.is_some(), adapted);
    }
}

#[test]
fn a_temporary_folder_left_by_a_crash_is_not_an_export() {
    // A crash between writing the weights and the description leaves the temporary folder
    // with some files; it is not read as an export.
    let scratch = Scratch::new("crash");
    let mut kept = None;
    let _ = export(&scratch, &mut |stage| {
        if stage == Stage::Graph {
            // Copy what the temporary folder holds now, as a crash would leave it.
            let temporary = fs::read_dir(scratch.0.join("out"))
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.extension().is_some_and(|end| end == "tmp"))
                .unwrap();
            let copy = scratch.0.join("left");
            fs::create_dir(&copy).unwrap();
            for entry in fs::read_dir(&temporary).unwrap() {
                let entry = entry.unwrap();
                fs::copy(entry.path(), copy.join(entry.file_name())).unwrap();
            }
            kept = Some(copy);
            return Err(ExportError::NoParameters);
        }
        Ok(())
    });
    let left = kept.unwrap();
    assert!(!left.join(DESCRIPTION_FILE).exists());
    let error = ExportedModel::open(&left, &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-045", "{error}");
}

/// The names in the export folder `out/model` of `scratch`.
fn in_export(scratch: &Scratch) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(scratch.0.join("out").join("model"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_temporary_file_a_write_could_not_remove_never_becomes_part_of_the_export() {
    let scratch = Scratch::new("left-over");
    on_this_thread(
        FileSystem::keeping_temporary_files("held by a scanner"),
        || export(&scratch, &mut |_| Ok(())),
    )
    .unwrap();
    assert_eq!(left_in_out(&scratch), ["model"]);
    assert_eq!(
        in_export(&scratch),
        [
            "README.md",
            DESCRIPTION_FILE,
            "graph.json",
            "model.safetensors"
        ]
    );
    ExportedModel::open(&scratch.0.join("out").join("model"), &limits()).unwrap();
}

/// Opens the file `path` as another program that lets nobody remove it: on Windows without
/// sharing that right, elsewhere with the lock a running write has on its temporary file.
fn hold(path: &Path) -> Option<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(path)
            .ok()
    }
    #[cfg(not(windows))]
    {
        let file = fs::File::open(path).ok()?;
        file.try_lock().ok()?;
        Some(file)
    }
}

#[test]
fn a_temporary_file_that_stays_held_stops_the_export_and_is_named() {
    use std::{cell::RefCell, fs::File, io, rc::Rc};

    let scratch = Scratch::new("held");
    // Another program opens each temporary file the moment the write wants to remove it,
    // and keeps it open without letting anyone remove it.
    let held: Rc<RefCell<Vec<File>>> = Rc::default();
    let holder = Rc::clone(&held);
    let file_system = FileSystem {
        remove: Box::new(move |path| {
            let temporary = path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(TEMPORARY_SUFFIX));
            if !temporary {
                return fs::remove_file(path);
            }
            if let Some(file) = hold(path) {
                holder.borrow_mut().push(file);
            }
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "held"))
        }),
        ..FileSystem::default()
    };
    let error = on_this_thread(file_system, || export(&scratch, &mut |_| Ok(()))).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-048", "{error}");
    let message = error.to_string();
    assert!(
        message.contains(".model.safetensors.") && message.contains("out/model"),
        "{message}"
    );
    assert!(
        !message.contains(&*scratch.0.to_string_lossy()),
        "{message}"
    );
    held.borrow_mut().clear();
    // Nothing looks like an export; what may stay is the temporary folder, which is not one.
    assert!(!scratch.0.join("out").join("model").exists());
    for name in left_in_out(&scratch) {
        assert!(name.ends_with(".tmp"), "{name}");
    }
}

#[test]
fn a_file_another_program_makes_under_the_name_of_the_export_while_it_runs_is_kept() {
    for stop in [Stage::Temporary, Stage::Weights, Stage::Description] {
        let scratch = Scratch::new("name-taken");
        let target = scratch.0.join("out").join("model");
        let result = export(&scratch, &mut |stage| {
            if stage == stop {
                fs::write(&target, b"a file of another program").unwrap();
            }
            Ok(())
        });
        assert_eq!(
            fs::read(&target).ok().as_deref(),
            Some(&b"a file of another program"[..]),
            "at {stop:?} the export answered {result:?} and the file of another program is \
             gone"
        );
        let error = result.unwrap_err();
        assert_eq!(error.code(), "EL-WEIGHTS-030", "{stop:?}: {error}");
        for name in left_in_out(&scratch) {
            assert!(
                name == "model" || name.ends_with(".tmp"),
                "{stop:?}: {name}"
            );
        }
    }
}
