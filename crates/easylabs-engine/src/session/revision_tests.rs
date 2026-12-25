//! Files that an earlier revision of the standard blocks wrote for this very model are
//! refused with that reason, not as files of another model: a checkpoint of a run on
//! preference pairs, an adapter file and a reference. The model identity those files carry
//! names the revision of the standard blocks, and so does the identity of a checkpoint of
//! a run on preference pairs, through the model the run started with.
//!
//! Whoever takes only the weights of a checkpoint learns the revision instead, from the
//! header of the file. What the identity of a request is computed from is written out here
//! once, so that a change of it is noticed: it would cut every run off from its checkpoints.

use crate::{
    BurnEngine,
    checkpoint::{self, HeaderLimits},
    error::CheckpointError,
    fingerprint::{
        RequestIdentity, RunKind, STANDARD_BLOCKS_REVISION, checkpoint_identity, checkpoint_origin,
        model_identity, request_identity,
    },
    reference_start, standard_registry,
};
use easylabs_api::{CompileRequest, Engine, EngineError, PortTypes, PreferencePair, Session};
use easylabs_ir::{
    BlockUse, DType, DeviceChoice, Dim, Graph, Hardware, LoraSpec, LoraTarget, ParamValue,
    PreferenceSpec, SafetyProfile, TensorType, fingerprint, fingerprint_json, verify_file,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

/// A use of the block `id` with the parameters `params`.
fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: id.into(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    }
}

/// The identities of the reference graph without attention, by revision of the standard
/// blocks (1 to 4): of the request and of the model.
struct Identities {
    requests: Vec<(u32, String)>,
    models: Vec<(u32, String)>,
}

/// Runs `test` with the request of the reference graph without attention and the
/// identities of its request and model with every revision.
fn with_request<T>(test: impl FnOnce(&CompileRequest<'_>, &Identities) -> T) -> T {
    let graph = Graph::from_json(include_bytes!("../../tests/data/mlp.json")).unwrap();
    let registry = standard_registry().unwrap();
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    let token = TensorType {
        dtype: DType::I64,
        shape: vec![
            Dim::Symbol("batch".to_owned()),
            Dim::Symbol("seq".to_owned()),
        ],
    };
    let batch = PortTypes::from([
        ("ids".to_owned(), token.clone()),
        (easylabs_api::TARGET.to_owned(), token),
    ]);
    let (loss, optimizer) = (
        block_use("std.cross_entropy", &[]),
        block_use("std.sgd", &[]),
    );
    let schedule = block_use("std.constant", &[("lr", ParamValue::Float(0.5))]);
    let request = CompileRequest {
        graph: &graph,
        registry: &registry,
        limits: &limits,
        batch: &batch,
        loss: &loss,
        optimizer: &optimizer,
        schedule: &schedule,
        total_steps: 5,
        device: DeviceChoice::Cpu,
        seed: 3,
    };
    let all = |identity: RequestIdentity| {
        let mut revisions = identity.earlier;
        revisions.push((STANDARD_BLOCKS_REVISION, identity.current));
        revisions
    };
    let identities = Identities {
        requests: all(request_identity(&request).unwrap()),
        models: all(model_identity(&request).unwrap()),
    };
    test(&request, &identities)
}

/// A path in the folder for temporary files. The tests of a process run at the same time: every call
/// gives a path of its own.
fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "easylabs-engine-revision-files-{}-{number}-{name}",
        std::process::id()
    ))
}

/// Writes `bytes` to `path` and checks the file as a caller does before handing it over.
fn written(path: &PathBuf, bytes: &[u8]) -> easylabs_ir::VerifiedFile {
    fs::write(path, bytes).unwrap();
    verify_file(path, &fingerprint(bytes), None, u64::MAX).unwrap()
}

/// The free entries of the header of the checkpoint file `bytes`.
fn entries(bytes: &[u8]) -> BTreeMap<String, String> {
    let (_, metadata) = safetensors::SafeTensors::read_metadata(bytes).unwrap();
    metadata.metadata().clone().unwrap().into_iter().collect()
}

/// How a block of the engine without a formula or a script is described in the identity of
/// a request.
fn native(kind: &str, params: &Value, inputs: &Value, outputs: &Value) -> Value {
    json!({
        "kind": kind,
        "params": params,
        "inputs": inputs,
        "outputs": outputs,
        "source": { "native": null },
        "origin": null,
    })
}

/// If this test fails, no checkpoint written so far continues its run: the computation of the
/// identity changed, or the description of one of these blocks. Correct the test only if that
/// is meant, and raise [`STANDARD_BLOCKS_REVISION`] if a block computes differently.
#[test]
fn the_identity_of_a_run_is_computed_from_exactly_these_values() {
    // The graph as it is written in full, with the empty maps its file leaves out.
    let mut graph: Value =
        serde_json::from_slice(include_bytes!("../../tests/data/mlp.json")).unwrap();
    graph["nodes"][0]["inputs"] = json!({});
    graph["nodes"][3]["params"] = json!({});
    let required = |name: &str| json!({ "name": name, "kind": "int", "default": null });
    let wired = json!([{ "name": "x", "batch": false }]);
    let (none, out) = (json!([]), json!(["out"]));
    let ids = json!([{ "name": "ids", "batch": true }]);
    let tokens = json!({ "dtype": "i64", "shape": ["batch", "seq"] });
    let bias = json!({ "name": "bias", "kind": "bool", "default": true });
    let momentum = json!({ "name": "momentum", "kind": "float", "default": 0.0 });
    let decay = json!({ "name": "weight_decay", "kind": "float", "default": 0.0 });
    let rate = json!([{ "name": "lr", "kind": "float", "default": null }]);
    let (vocab, width) = (required("vocab"), required("width"));
    let blocks = json!({
        "std.input_ids": native("layer", &json!([vocab, required("context")]), &ids, &out),
        "std.embedding": native("layer", &json!([vocab, width]), &wired, &out),
        "std.linear": native("layer", &json!([width, bias]), &wired, &out),
        "std.gelu": native("layer", &none, &wired, &out),
        "std.head": native("layer", &json!([vocab]), &wired, &out),
        "std.cross_entropy": native("loss", &none, &none, &none),
        "std.sgd": native("optimizer", &json!([momentum, decay]), &none, &none),
        "std.constant": native("schedule", &rate, &none, &none),
    });
    let stated = json!({
        "graph": fingerprint_json(&graph),
        "batch": { "ids": tokens, "target": tokens },
        "loss": { "id": "std.cross_entropy", "params": {} },
        "optimizer": { "id": "std.sgd", "params": {} },
        "schedule": { "id": "std.constant", "params": { "lr": 0.5 } },
        "seed": 3,
        "blocks": blocks,
        "standard_blocks": 4,
    });
    with_request(|request, _| {
        assert_eq!(
            checkpoint_identity(request, 4).unwrap(),
            fingerprint_json(&stated)
        );
    });
}

#[test]
fn the_revision_that_wrote_a_checkpoint_is_read_from_its_header() {
    with_request(|request, identities| {
        let session = BurnEngine::new().compile(request).unwrap();
        let path = scratch("revision.safetensors");
        session.save(&path).unwrap();
        let mut saved = checkpoint::decode(&fs::read(&path).unwrap()).unwrap();
        fs::remove_file(&path).unwrap();
        saved.steps_done = 2;
        // Sequences of another length: a run that was not this one.
        let other = PortTypes::from([(
            "ids".to_owned(),
            TensorType {
                dtype: DType::I64,
                shape: vec![Dim::Fixed(2), Dim::Fixed(3)],
            },
        )]);
        let revision = |saved: &checkpoint::Checkpoint, batches: Vec<PortTypes>| {
            let entries = entries(&checkpoint::encode(saved).unwrap());
            let origin =
                checkpoint_origin(request, &RunKind::default(), batches, &path, &entries).unwrap();
            assert_eq!(origin.steps_done, 2);
            origin.revision
        };
        assert_eq!(saved.fingerprint, checkpoint_identity(request, 4).unwrap());
        for (written, identity) in &identities.requests {
            assert_eq!(checkpoint_identity(request, *written).unwrap(), *identity);
            saved.fingerprint = identity.clone();
            // The batch of the run is found among others, wherever it stands.
            let batches = vec![other.clone(), request.batch.clone()];
            assert_eq!(revision(&saved, batches), Some(*written));
            assert_eq!(revision(&saved, vec![other.clone()]), None);
            assert_eq!(revision(&saved, Vec::new()), None);
        }
        // What a later revision of the blocks would write, and an identity of nothing.
        for unknown in [checkpoint_identity(request, 5).unwrap(), "0".repeat(64)] {
            saved.fingerprint = unknown;
            assert_eq!(revision(&saved, vec![request.batch.clone()]), None);
        }
    });
}

#[test]
fn the_revision_that_wrote_a_checkpoint_with_an_adapter_is_read_from_its_header() {
    with_request(|request, _| {
        let mut session = BurnEngine::new().compile(request).unwrap();
        session.adapt(&adapter()).unwrap();
        let path = scratch("revision-adapter.safetensors");
        session.save(&path).unwrap();
        let entries = entries(&fs::read(&path).unwrap());
        fs::remove_file(&path).unwrap();
        let revision = |adapter: Option<&LoraSpec>| {
            let batches = [request.batch.clone()];
            let kind = RunKind {
                adapter,
                preference: None,
            };
            checkpoint_origin(request, &kind, batches, &path, &entries)
                .unwrap()
                .revision
        };
        assert_eq!(revision(Some(&adapter())), Some(STANDARD_BLOCKS_REVISION));
        // Neither a plain run nor one with another adapter wrote it.
        assert_eq!(revision(None), None);
        let mut other = adapter();
        other.alpha = 8.0;
        assert_eq!(revision(Some(&other)), None);
    });
}

#[test]
fn the_revision_that_wrote_a_checkpoint_of_a_run_on_pairs_is_told_with_its_reference() {
    with_request(|request, _| {
        let spec = PreferenceSpec { beta: 0.1 };
        for adapted in [None, Some(adapter())] {
            let mut session = BurnEngine::new().compile(request).unwrap();
            if let Some(adapter) = &adapted {
                session.adapt(adapter).unwrap();
            }
            session.prefer(&spec).unwrap();
            let pair = PreferencePair {
                prompt: vec![1],
                chosen: vec![2],
                rejected: vec![3],
            };
            let reference = session.preference_reference(&[pair]).unwrap();
            let read = |name: &str, save: &dyn Fn(&Path)| {
                let path = scratch(name);
                save(&path);
                let entries = entries(&fs::read(&path).unwrap());
                fs::remove_file(&path).unwrap();
                (path, entries)
            };
            let (path, held) = read("revision-pairs.safetensors", &|path| {
                session.save_preference_reference(&reference, path).unwrap();
            });
            let start = reference_start(&path, &held).unwrap();
            let (path, held) = read("revision-pairs-run.safetensors", &|path| {
                session.save(path).unwrap();
            });
            let revision = |preference: Option<(&PreferenceSpec, &str)>| {
                let kind = RunKind {
                    adapter: adapted.as_ref(),
                    preference,
                };
                let batches = [request.batch.clone()];
                checkpoint_origin(request, &kind, batches, &path, &held)
                    .unwrap()
                    .revision
            };
            assert_eq!(
                revision(Some((&spec, &start))),
                Some(STANDARD_BLOCKS_REVISION)
            );
            // Neither a run without pairs, nor one of another beta or another start wrote it.
            assert_eq!(revision(None), None);
            assert_eq!(
                revision(Some((&PreferenceSpec { beta: 0.2 }, &start))),
                None
            );
            assert_eq!(revision(Some((&spec, "other"))), None);
        }
    });
}

#[test]
fn a_header_that_does_not_fit_the_run_is_refused_as_a_session_refuses_it() {
    with_request(|request, identities| {
        let (_, current) = identities.requests.last().unwrap();
        let refused = |entries: &BTreeMap<String, String>| {
            let batches = [request.batch.clone()];
            checkpoint_origin(
                request,
                &RunKind::default(),
                batches,
                Path::new("step2"),
                entries,
            )
            .map(|origin| origin.steps_done)
            .map_err(|error| error.cause_code())
        };
        let header = |total_steps: u64, steps_done: u64| {
            let entry = json!({
                "format": "easylabs-checkpoint",
                "schema_version": 1,
                "fingerprint": current,
                "total_steps": total_steps,
                "steps_done": steps_done,
                "generators": {},
            });
            BTreeMap::from([("easylabs".to_owned(), entry.to_string())])
        };
        assert_eq!(refused(&header(5, 2)), Ok(2));
        let length = CheckpointError::OtherLength {
            found: 6,
            expected: 5,
        };
        assert_eq!(refused(&header(6, 2)), Err(length.code()));
        let past = CheckpointError::PastTheEnd { done: 6, total: 5 };
        assert_eq!(refused(&header(5, 6)), Err(past.code()));
        let none = CheckpointError::NoHeader { key: "easylabs" };
        assert_eq!(refused(&BTreeMap::new()), Err(none.code()));
    });
}

/// The adapter of the tests: rank 2 on the first linear layer.
fn adapter() -> LoraSpec {
    LoraSpec {
        rank: 2,
        alpha: 4.0,
        targets: vec![LoraTarget {
            tensor: "l1/weight".to_owned(),
            block: None,
        }],
    }
}

/// Pairs of the vocabulary of the reference graph.
fn pairs() -> Vec<PreferencePair> {
    vec![
        PreferencePair {
            prompt: vec![1, 2],
            chosen: vec![3, 4],
            rejected: vec![5],
        },
        PreferencePair {
            prompt: vec![6],
            chosen: vec![7],
            rejected: vec![8, 9],
        },
    ]
}

/// The identity of the numbers of `tensors` in this order, as a run on preference pairs
/// computes it for the model it starts with.
fn numbers_identity(tensors: &[(&String, &checkpoint::SavedTensor)]) -> String {
    let tensors: Vec<Value> = tensors
        .iter()
        .map(|(name, tensor)| {
            let checkpoint::SavedValues::F32(values) = &tensor.values else {
                panic!("{name} holds no numbers");
            };
            let bytes: Vec<u8> = values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect();
            json!({ "name": name, "shape": tensor.shape, "sha256": fingerprint(&bytes) })
        })
        .collect();
    fingerprint_json(&Value::Array(tensors))
}

/// The identity of the numbers of the model of `session` that, with the model identity
/// `model`, gives `start`. The numbers are read from a checkpoint; their order in the
/// session is that of the nodes of the graph, and within a node one of the two orders of
/// its tensors.
fn numbers_of_start(session: &dyn Session, model: &str, start: &str) -> String {
    let path = scratch("numbers.safetensors");
    session.save(&path).unwrap();
    let saved = checkpoint::decode(&fs::read(&path).unwrap()).unwrap();
    fs::remove_file(&path).unwrap();
    let nodes = ["emb", "l1", "l2", "out"];
    let mut groups: Vec<Vec<(&String, &checkpoint::SavedTensor)>> = nodes
        .iter()
        .map(|node| {
            saved
                .parameters
                .iter()
                .filter(|(name, _)| name.starts_with(&format!("{node}/")))
                .collect()
        })
        .collect();
    let choices = 1usize << groups.len();
    for choice in 0..choices {
        let mut ordered = Vec::new();
        for (index, group) in groups.iter_mut().enumerate() {
            let mut group = group.clone();
            if choice & (1 << index) != 0 {
                group.reverse();
            }
            ordered.extend(group);
        }
        let numbers = numbers_identity(&ordered);
        if fingerprint_json(&json!({ "graph": model, "numbers": numbers })) == start {
            return numbers;
        }
    }
    panic!("no order of the tensors gives the start of the run");
}

#[test]
fn an_adapter_file_of_an_earlier_revision_is_refused_as_such() {
    with_request(|request, identities| {
        let mut session = BurnEngine::new().compile(request).unwrap();
        session.adapt(&adapter()).unwrap();
        let path = scratch("adapter.safetensors");
        session.save_adapter(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        let Ok(mut file) = checkpoint::adapter::decode(&bytes, &HeaderLimits::NONE) else {
            panic!("the adapter file cannot be read back");
        };
        assert_eq!(file.graph, identities.models[3].1);
        file.graph = identities.models[2].1.clone();
        let checked = written(&path, &checkpoint::adapter::encode(&file).unwrap());
        let mut fresh = BurnEngine::new().compile(request).unwrap();
        let error = fresh.load_adapter(checked, &adapter()).unwrap_err();
        fs::remove_file(&path).unwrap();
        let message = error.to_string();
        assert!(
            message.contains(
                "an earlier version of the built-in blocks (revision 3; this version computes \
                 revision 4)"
            ),
            "{message}"
        );
    });
}

#[test]
fn a_reference_of_an_earlier_revision_is_refused_as_such() {
    with_request(|request, identities| {
        let spec = PreferenceSpec { beta: 0.5 };
        let mut session = BurnEngine::new().compile(request).unwrap();
        session.prefer(&spec).unwrap();
        let reference = session.preference_reference(&pairs()).unwrap();
        let numbers = numbers_of_start(session.as_ref(), &identities.models[3].1, &reference.model);
        let mut earlier = reference.clone();
        earlier.model = fingerprint_json(&json!({
            "graph": identities.models[1].1,
            "numbers": numbers,
        }));
        let path = scratch("reference.safetensors");
        let checked = written(&path, &checkpoint::reference::encode(&earlier).unwrap());
        let error = session.load_preference_reference(checked).unwrap_err();
        fs::remove_file(&path).unwrap();
        let message = error.to_string();
        assert!(
            message.contains(
                "an earlier version of the built-in blocks (revision 2; this version computes \
                 revision 4)"
            ),
            "{message}"
        );
    });
}

#[test]
fn a_checkpoint_of_a_run_on_preference_pairs_of_an_earlier_revision_is_refused_as_such() {
    with_request(|request, identities| {
        let spec = PreferenceSpec { beta: 0.5 };
        let preferring = || -> Box<dyn Session> {
            let mut session = BurnEngine::new().compile(request).unwrap();
            session.prefer(&spec).unwrap();
            session
        };
        let mut session = preferring();
        let start = session
            .preference_reference(&pairs())
            .map(|reference| reference.model);
        let path = scratch("run.safetensors");
        session.save(&path).unwrap();
        let mut saved = checkpoint::decode(&fs::read(&path).unwrap()).unwrap();
        let start = start.unwrap();
        let numbers = numbers_of_start(session.as_ref(), &identities.models[3].1, &start);
        let identity = |revision: usize| {
            let start = fingerprint_json(&json!({
                "graph": identities.models[revision].1,
                "numbers": numbers,
            }));
            fingerprint_json(&json!({
                "request": identities.requests[revision].1,
                "frozen": [],
                "preference": { "beta": 0.5f32.to_bits(), "start": start },
            }))
        };
        // The identity of this very run, as this version computes it.
        assert_eq!(saved.fingerprint, identity(3));
        saved.fingerprint = identity(2);
        let checked = written(&path, &checkpoint::encode(&saved).unwrap());
        let error: EngineError = preferring().load(checked).unwrap_err();
        fs::remove_file(&path).unwrap();
        let message = error.to_string();
        assert!(
            message.contains("(revision 3; this version computes revision 4)")
                && message.ends_with("(EL-ENGINE-029)"),
            "{message}"
        );
    });
}
