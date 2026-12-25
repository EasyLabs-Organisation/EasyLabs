//! The adapter file and the checkpoint of a run with an adapter: an adapter loads back onto
//! the model it was trained on bit for bit, is refused on any other model, a damaged file
//! is refused, and a run with an adapter continues exactly.

mod common;

use common::{
    Scratch, Task, bits, checked,
    llama_small::{self, random_weights, scores, small, task_rows},
    lora::{Tensors, is_adapter, model_part, refused_with, same_names, source, spec},
    loss_bits, mlp, parameters_of, read, train,
};
use easylabs_api::Session;
use easylabs_engine::{BurnEngine, LlamaShape};
use easylabs_ir::LoraSpec;
use safetensors::{Dtype, SafeTensors, tensor::TensorView};
use std::{collections::HashMap, fs, path::Path};

fn adapter() -> LoraSpec {
    spec(4, 8.0, &["l*_attn/query", "l*_mlp/down", "embed/weight"])
}

/// A session of `shape` with AdamW and random weights of `seed`.
fn session_of(shape: &LlamaShape, seed: u64) -> Box<dyn Session> {
    let mut session = llama_small::setup(shape).with_adamw().cpu();
    let (_, mut weights) = random_weights(shape, seed);
    session
        .load_weights(&mut weights, &shape.weight_plan())
        .unwrap();
    session
}

/// A session of the tied small model trained with an adapter for four steps, and the path
/// of its adapter file in `scratch`.
fn trained(scratch: &Scratch) -> (Box<dyn Session>, std::path::PathBuf) {
    let shape = small(true, false, 2);
    let mut session = session_of(&shape, 21);
    session.adapt(&adapter()).unwrap();
    train(session.as_mut(), &mut Task::new(22), 4);
    let path = scratch.file("adapter.safetensors");
    session.save_adapter(&path).unwrap();
    (session, path)
}

/// The tensors of the adapter in a session.
fn adapter_part(tensors: &Tensors) -> Tensors {
    tensors
        .iter()
        .filter(|(name, _)| is_adapter(name))
        .map(|(name, tensor)| (name.clone(), tensor.clone()))
        .collect()
}

#[test]
fn an_adapter_file_loads_back_onto_its_model_bit_for_bit() {
    let scratch = Scratch::new("lora-file");
    let (mut original, path) = trained(&scratch);
    let rows = task_rows(30);
    let expected = scores(original.as_mut(), &rows);
    let tensors = parameters_of(original.as_ref());

    // The file holds the adapter alone.
    let file = read(&path);
    let names: Vec<String> = SafeTensors::deserialize(&file)
        .unwrap()
        .names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(names.len(), 2 * 5);
    assert!(names.iter().all(|name| is_adapter(name)), "{names:?}");

    let mut loaded = session_of(&small(true, false, 2), 21);
    loaded.load_adapter(checked(&path), &adapter()).unwrap();
    assert_eq!(bits(&scores(loaded.as_mut(), &rows)), bits(&expected));
    let again = parameters_of(loaded.as_ref());
    for (name, (_, values)) in &adapter_part(&tensors) {
        assert_eq!(bits(&again[name].1), bits(values), "{name}");
    }
    assert_eq!(
        loaded.parameter_count().unwrap(),
        original.parameter_count().unwrap()
    );
    // Saving it again gives the same bytes.
    let path_again = scratch.file("again.safetensors");
    loaded.save_adapter(&path_again).unwrap();
    assert_eq!(read(&path_again), file);
    // An existing file is not replaced.
    let error = loaded.save_adapter(&path).unwrap_err();
    assert_eq!(error.code(), "EL-API-405", "{error}");
    assert_eq!(read(&path), file);
}

#[test]
fn an_adapter_is_attached_with_the_numbers_a_checkpoint_holds() {
    let scratch = Scratch::new("lora-numbers");
    let (mut original, _) = trained(&scratch);
    let rows = task_rows(30);
    let expected = scores(original.as_mut(), &rows);
    let held = adapter_part(&parameters_of(original.as_ref()));

    let mut session = session_of(&small(true, false, 2), 21);
    session.adapt_with(&adapter(), &mut source(&held)).unwrap();
    assert_eq!(bits(&scores(session.as_mut(), &rows)), bits(&expected));
    let again = scratch.file("numbers.safetensors");
    session.save_adapter(&again).unwrap();
    assert_eq!(
        read(&again),
        read(&scratch.file("adapter.safetensors")),
        "the same adapter gives the same file"
    );

    // One tensor missing, one too much, one of another shape: nothing is attached.
    let (name, (_, values)) = held.iter().next().unwrap();
    let mut missing = held.clone();
    missing.remove(name);
    let mut more = held.clone();
    more.insert("embed/weight".to_owned(), (vec![1], vec![0.0]));
    let mut flat = held.clone();
    flat.insert(name.clone(), (vec![values.len()], values.clone()));
    for (tensors, code) in [
        (missing, "EL-ENGINE-305"),
        (more, "EL-ENGINE-306"),
        (flat, "EL-ENGINE-307"),
    ] {
        let mut session = session_of(&small(true, false, 2), 21);
        let error = session
            .adapt_with(&adapter(), &mut source(&tensors))
            .unwrap_err();
        refused_with(&error, "EL-API-408", code);
        assert_eq!(session.parameter_count().unwrap().frozen, 0);
    }
}

#[test]
fn an_adapter_file_is_refused_on_another_model_and_changes_nothing() {
    let scratch = Scratch::new("lora-other");
    let (_, path) = trained(&scratch);
    let shape = small(true, false, 2);

    // The same shapes, other numbers: other random weights, or a single number changed.
    let mut other_numbers = session_of(&shape, 99);
    let error = other_numbers
        .load_adapter(checked(&path), &adapter())
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-412");
    assert!(error.to_string().contains("numbers"), "{error}");

    let mut nudged = model_part(&parameters_of(session_of(&shape, 21).as_ref()));
    let (_, values) = nudged.get_mut("l1_norm2/gain").unwrap();
    values[3] = f32::from_bits(values[3].to_bits() + 1);
    let mut one_number = llama_small::setup(&shape).with_adamw().cpu();
    one_number
        .load_weights(&mut source(&nudged), &same_names(nudged.keys()))
        .unwrap();
    let error = one_number
        .load_adapter(checked(&path), &adapter())
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-412");

    // Other shapes: a wider feed-forward part.
    let wider = LlamaShape {
        hidden: 32,
        ..shape.clone()
    };
    let mut other_shapes = session_of(&wider, 21);
    let error = other_shapes
        .load_adapter(checked(&path), &adapter())
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-412");
    assert!(
        error.to_string().contains("of shape [24, 16]")
            && error.to_string().contains("of shape [32, 16]"),
        "{error}"
    );

    // A model in which the adapter chooses nothing.
    let mut plain = common::Setup::new(mlp()).cpu();
    let error = plain.load_adapter(checked(&path), &adapter()).unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-405");

    // Each refused session is as it was, and takes an adapter of its own.
    for session in [&mut other_numbers, &mut one_number, &mut other_shapes] {
        let count = session.parameter_count().unwrap();
        assert_eq!(count.frozen, 0);
        session.adapt(&adapter()).unwrap();
    }
}

/// The bytes of the adapter file at `path` with its tensors changed by `change`; the header
/// entry of EasyLabs stays as it is.
fn rewritten(
    path: &Path,
    change: impl FnOnce(&mut Vec<(String, Dtype, Vec<usize>, Vec<u8>)>),
) -> Vec<u8> {
    let bytes = read(path);
    let (_, metadata) = SafeTensors::read_metadata(&bytes).unwrap();
    let entries: HashMap<String, String> = metadata.metadata().clone().unwrap();
    let file = SafeTensors::deserialize(&bytes).unwrap();
    let mut tensors: Vec<(String, Dtype, Vec<usize>, Vec<u8>)> = file
        .tensors()
        .into_iter()
        .map(|(name, view)| {
            (
                name,
                view.dtype(),
                view.shape().to_vec(),
                view.data().to_vec(),
            )
        })
        .collect();
    change(&mut tensors);
    let views: Vec<(String, TensorView<'_>)> = tensors
        .iter()
        .map(|(name, dtype, shape, data)| {
            (
                name.clone(),
                TensorView::new(*dtype, shape.clone(), data).unwrap(),
            )
        })
        .collect();
    safetensors::serialize(views, Some(entries)).unwrap()
}

#[test]
fn a_damaged_adapter_file_is_refused_with_its_reason() {
    let scratch = Scratch::new("lora-damaged");
    let (_, path) = trained(&scratch);
    let shape = small(true, false, 2);
    type Damage = fn(&mut Vec<(String, Dtype, Vec<usize>, Vec<u8>)>);
    let damages: [(&str, Damage, &str); 5] = [
        (
            "not-finite",
            |tensors| tensors[0].3[..4].copy_from_slice(&f32::NAN.to_le_bytes()),
            "EL-ENGINE-006",
        ),
        (
            "transposed",
            |tensors| tensors[0].2.reverse(),
            "EL-ENGINE-018",
        ),
        ("missing", |tensors| drop(tensors.pop()), "EL-ENGINE-015"),
        (
            "extra",
            |tensors| {
                let mut extra = tensors[0].clone();
                extra.0 = "lora:extra".to_owned();
                tensors.push(extra);
            },
            "EL-ENGINE-015",
        ),
        (
            "whole-numbers",
            |tensors| tensors[0].1 = Dtype::I32,
            "EL-ENGINE-011",
        ),
    ];
    for (name, damage, code) in damages {
        let damaged = scratch.file(name);
        fs::write(&damaged, rewritten(&path, damage)).unwrap();
        let mut session = session_of(&shape, 21);
        let error = session
            .load_adapter(checked(&damaged), &adapter())
            .unwrap_err();
        refused_with(&error, "EL-API-405", code);
        assert_eq!(session.parameter_count().unwrap().frozen, 0, "{name}");
    }

    // A cut file, a checkpoint given as an adapter and an adapter given as a checkpoint.
    let cut = scratch.file("cut");
    fs::write(&cut, &read(&path)[..read(&path).len() - 3]).unwrap();
    let mut session = session_of(&shape, 21);
    let error = session.load_adapter(checked(&cut), &adapter()).unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-007");
    let checkpoint = scratch.file("checkpoint");
    session.save(&checkpoint).unwrap();
    let error = session
        .load_adapter(checked(&checkpoint), &adapter())
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-009");
    let error = session.load(checked(&path)).unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-009");

    assert_eq!(session.parameter_count().unwrap().frozen, 0);
}

#[test]
fn an_adapter_file_larger_than_a_session_reads_is_refused_before_it_is_read() {
    let scratch = Scratch::new("lora-large");
    // An adapter of rank 32 on every matrix of the small model without attention has more
    // numbers (10 240) than the model itself (6 272).
    let mut large = common::Setup::new(mlp()).cpu();
    large.adapt(&spec(32, 1.0, &["*/weight"])).unwrap();
    let path = scratch.file("large");
    large.save_adapter(&path).unwrap();
    let size = read(&path).len() as u64;
    let plain_size =
        common::saved_bytes(common::Setup::new(mlp()).cpu().as_ref(), &scratch, "plain").len()
            as u64;
    assert!(plain_size + 4096 < size, "{plain_size} {size}");

    let mut setup = common::Setup::new(mlp());
    setup.engine = BurnEngine::new().with_checkpoint_limit(plain_size + 4096);
    let mut session = setup.cpu();
    let error = session
        .load_adapter(checked(&path), &spec(32, 1.0, &["*/weight"]))
        .unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-001");
    assert_eq!(session.parameter_count().unwrap().frozen, 0);
}

#[test]
fn a_run_with_an_adapter_continues_bit_for_bit_and_only_with_the_same_adapter() {
    let scratch = Scratch::new("lora-continue");
    let shape = small(false, true, 1);
    let mut task = Task::new(40);
    let mut original = session_of(&shape, 41);
    original.adapt(&adapter()).unwrap();
    train(original.as_mut(), &mut task, 3);
    let path = scratch.file("three");
    original.save(&path).unwrap();
    let next: Vec<_> = (0..3).map(|_| task.next_batch()).collect();
    let expected: Vec<_> = next
        .iter()
        .map(|batch| original.train_step(batch).unwrap())
        .collect();

    let mut resumed = session_of(&shape, 41);
    resumed.adapt(&adapter()).unwrap();
    resumed.load(checked(&path)).unwrap();
    assert_eq!(resumed.steps_done(), 3);
    let reports: Vec<_> = next
        .iter()
        .map(|batch| resumed.train_step(batch).unwrap())
        .collect();
    assert_eq!(loss_bits(&reports), loss_bits(&expected));
    let (left, right) = (
        parameters_of(resumed.as_ref()),
        parameters_of(original.as_ref()),
    );
    assert_eq!(left.len(), right.len());
    for (name, (_, values)) in &right {
        assert_eq!(bits(&left[name].1), bits(values), "{name}");
    }

    // Without the adapter, or with another one, the checkpoint belongs to another run.
    let mut without = session_of(&shape, 41);
    let error = without.load(checked(&path)).unwrap_err();
    refused_with(&error, "EL-API-405", "EL-ENGINE-013");
    for other in [
        spec(2, 8.0, &["l*_attn/query", "l*_mlp/down", "embed/weight"]),
        spec(4, 4.0, &["l*_attn/query", "l*_mlp/down", "embed/weight"]),
        spec(4, 8.0, &["l*_attn/query", "l*_mlp/down"]),
    ] {
        let mut session = session_of(&shape, 41);
        session.adapt(&other).unwrap();
        let error = session.load(checked(&path)).unwrap_err();
        refused_with(&error, "EL-API-405", "EL-ENGINE-013");
    }

    // An adapter loaded from its file continues the same run as one attached anew.
    let adapter_path = scratch.file("adapter");
    let mut fresh = session_of(&shape, 41);
    fresh.adapt(&adapter()).unwrap();
    fresh.save_adapter(&adapter_path).unwrap();
    let mut from_file = session_of(&shape, 41);
    from_file
        .load_adapter(checked(&adapter_path), &adapter())
        .unwrap();
    from_file.load(checked(&path)).unwrap();
    let reports: Vec<_> = next
        .iter()
        .map(|batch| from_file.train_step(batch).unwrap())
        .collect();
    assert_eq!(loss_bits(&reports), loss_bits(&expected));
}

/// The temporary files in the folder of `path`.
fn temporary_files_beside(path: &Path) -> Vec<String> {
    fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(easylabs_ir::TEMPORARY_SUFFIX))
        .collect()
}

#[test]
fn a_temporary_file_the_adapter_write_leaves_is_reported() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let scratch = Scratch::new("lora-file-left-over");
    let shape = small(true, false, 2);
    let mut session = session_of(&shape, 21);
    session.adapt(&adapter()).unwrap();
    let path = scratch.file("adapter.safetensors");
    let held = FileSystem::keeping_temporary_files("held open");
    let result = on_this_thread(held, || session.save_adapter(&path));
    let left = temporary_files_beside(&path);
    let reported = format!("{result:?}");
    assert!(path.is_file(), "{reported}");
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left.iter().all(|name| reported.contains(name.as_str())),
        "{left:?} stays and the result {reported} does not name it"
    );
}
