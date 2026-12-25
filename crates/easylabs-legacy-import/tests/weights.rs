//! Weights: checkpoints and adapters of the byte text model, the SmolLM2 calibration and
//! safetensors files.

mod common;

use common::{limits, sample, sample_bytes, sample_path, sorted, synthetic, transformer_weights};
use easylabs_legacy_import::{
    LegacyLimits, NamedTensor, TensorValues, facts_of, import_safetensors, import_weights,
    read_safetensors, write_safetensors,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const SHA: &str = "2c9c07653827edef008206648f429c7bc9bf2214986fba3608a61e4010634868";

/// Wraps `payload` as the old program saved a checkpoint or adapter.
fn sealed(payload: Value) -> Value {
    let bytes = serde_json::to_vec(&payload).expect("payload");
    json!({"payload": payload, "payload_sha256": facts_of(&bytes).sha256})
}

/// Eight hex digits per float, as `text_run::Run::body` packs weights.
fn packed(values: &[f32]) -> String {
    values
        .iter()
        .map(|value| format!("{:08x}", value.to_bits()))
        .collect()
}

fn model_length(width: usize, window: usize) -> usize {
    259 * width + window * width * width + width + 259 * width + 259
}

/// A checkpoint of the configurable model as the old program writes it; no real one
/// exists.
fn checkpoint_v2(width: usize, window: usize, sft: u64) -> Value {
    let weights: Vec<f32> = (0..model_length(width, window))
        .map(|index| index as f32 / 1000.0)
        .collect();
    let baseline = if sft == 0 {
        Value::Null
    } else {
        json!(packed(&vec![0.5; weights.len()]))
    };
    sealed(json!({
        "schema": "kb-neural-text-v2",
        "width": width,
        "seed": 17,
        "pre_lr_bits": 0.08_f32.to_bits(),
        "sft_lr_bits": 0.12_f32.to_bits(),
        "pre_updates": 40,
        "sft_updates": sft,
        "data": [SHA, SHA, SHA],
        "weights": packed(&weights),
        "baseline": baseline,
        "context_window": window
    }))
}

fn shapes(tensors: &[NamedTensor]) -> Vec<(String, Vec<usize>)> {
    tensors
        .iter()
        .map(|tensor| (tensor.name.clone(), tensor.shape.clone()))
        .collect()
}

#[test]
fn the_sample_checkpoint_becomes_five_named_tensors() {
    let file = sample("worker-output/pre-checkpoint.json");
    let import = import_weights(&file, &limits()).expect("checkpoint");
    assert_eq!(
        shapes(&import.tensors),
        [
            ("model/embedding.weight".to_owned(), vec![259, 12]),
            ("model/mixer.weight".to_owned(), vec![12, 4, 12]),
            ("model/mixer.bias".to_owned(), vec![12]),
            ("model/head.weight".to_owned(), vec![259, 12]),
            ("model/head.bias".to_owned(), vec![259]),
        ]
    );
    assert!(!import.convertibility.as_engine_checkpoint);
    assert!(import.convertibility.reason.contains("byte model"));
    assert_eq!(
        sorted(import.report.lost_fields()),
        [
            "payload.data",
            "payload.pre_lr_bits",
            "payload.pre_updates",
            "payload.seed",
            "payload.sft_lr_bits",
            "payload.sft_updates"
        ]
    );
    let first_bits = file["payload"]["weights"][0].as_u64().expect("bits");
    match &import.tensors[0].values {
        TensorValues::F32(values) => assert_eq!(u64::from(values[0].to_bits()), first_bits),
        other => panic!("{other:?}"),
    }
    let bytes = write_safetensors(&import.tensors, &BTreeMap::new()).expect("file");
    let (_, again) = read_safetensors(&bytes, &limits()).expect("read back");
    let mut expected = import.tensors.clone();
    expected.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(again, expected, "the values survive the round trip exactly");
}

#[test]
fn a_changed_checkpoint_is_refused_by_its_checksum() {
    let mut file = sample("worker-output/pre-checkpoint.json");
    file["payload"]["weights"][3] = json!(0);
    let error = import_weights(&file, &limits()).expect_err("changed");
    assert_eq!(error.code(), "EL-LEGACY-006");
    let mut payload = sample("worker-output/pre-checkpoint.json")["payload"].clone();
    payload["weights"][3] = json!(f32::NAN.to_bits());
    assert_eq!(
        import_weights(&sealed(payload.clone()), &limits())
            .expect_err("NaN")
            .code(),
        "EL-LEGACY-009"
    );
    payload["weights"].as_array_mut().expect("list").pop();
    assert_eq!(
        import_weights(&sealed(payload.clone()), &limits())
            .expect_err("short")
            .code(),
        "EL-LEGACY-005"
    );
    payload["weights"] = json!([u64::MAX]);
    assert_eq!(
        import_weights(&sealed(payload.clone()), &limits())
            .expect_err("bits")
            .code(),
        "EL-LEGACY-005"
    );
    payload["width"] = json!(1_000_000);
    assert_eq!(
        import_weights(&sealed(payload), &limits())
            .expect_err("width")
            .code(),
        "EL-LEGACY-005"
    );
}

#[test]
fn a_configurable_checkpoint_with_a_baseline_gives_ten_tensors() {
    let import = import_weights(&checkpoint_v2(4, 16, 8), &limits()).expect("checkpoint");
    let names: Vec<&str> = import
        .tensors
        .iter()
        .map(|tensor| tensor.name.as_str())
        .collect();
    assert_eq!(names.len(), 10);
    assert!(names.contains(&"baseline/mixer.weight"));
    assert_eq!(import.tensors[1].shape, [4, 16, 4]);
    match &import.tensors[2].values {
        TensorValues::F32(values) => assert_eq!(values[0], (259 * 4 + 16 * 16) as f32 / 1000.0),
        other => panic!("{other:?}"),
    }
    let mut no_baseline = checkpoint_v2(4, 16, 8)["payload"].clone();
    no_baseline["baseline"] = Value::Null;
    assert_eq!(
        import_weights(&sealed(no_baseline), &limits())
            .expect_err("baseline")
            .code(),
        "EL-LEGACY-005"
    );
    let mut bad_window = checkpoint_v2(4, 16, 0)["payload"].clone();
    bad_window["context_window"] = json!(4);
    assert_eq!(
        import_weights(&sealed(bad_window), &limits())
            .expect_err("window")
            .code(),
        "EL-LEGACY-005"
    );
    let mut not_hex = checkpoint_v2(4, 16, 0)["payload"].clone();
    not_hex["weights"] = json!("+0000000".repeat(model_length(4, 16)));
    assert_eq!(
        import_weights(&sealed(not_hex), &limits())
            .expect_err("sign")
            .code(),
        "EL-LEGACY-005"
    );
}

#[test]
fn a_midtraining_checkpoint_loses_its_lineage_only_to_the_summary() {
    let mut payload = checkpoint_v2(4, 4, 0)["payload"].clone();
    payload["schema"] = json!("kb-neural-text-mid-v1");
    payload["midtraining_origin"] = json!({
        "parent_payload_sha256": SHA, "parent_weights_sha256": SHA,
        "parent_train_sha256": SHA, "parent_pre_updates": 12
    });
    let import = import_weights(&sealed(payload), &limits()).expect("mid");
    assert_eq!(import.tensors.len(), 5);
    assert!(
        import
            .report
            .lost_fields()
            .contains(&"payload.midtraining_origin")
    );
    assert!(
        import
            .summary
            .get("payload.midtraining_origin.parent_pre_updates")
            == Some("12")
    );
}

#[test]
fn the_sample_adapters_become_their_factors() {
    let lora = import_weights(&sample("adapt/adapter.json"), &limits()).expect("LoRA");
    assert_eq!(
        shapes(&lora.tensors),
        [
            ("lora/a".to_owned(), vec![4, 12]),
            ("lora/b".to_owned(), vec![259, 4])
        ]
    );
    assert_eq!(
        sorted(lora.report.lost_fields()),
        [
            "payload.alpha_bits",
            "payload.base_sha256",
            "payload.data",
            "payload.lr_bits",
            "payload.steps",
            "payload.window"
        ]
    );
    assert!(lora.convertibility.reason.contains("adapters"));
    let bias = import_weights(&sample("adapt/output-bias.json"), &limits()).expect("bias");
    assert_eq!(
        shapes(&bias.tensors),
        [("output_bias/bias".to_owned(), vec![259])]
    );
    let mut wrong = sample("adapt/adapter.json")["payload"].clone();
    wrong["rank"] = json!(0);
    assert_eq!(
        import_weights(&sealed(wrong), &limits())
            .expect_err("rank")
            .code(),
        "EL-LEGACY-005"
    );
}

#[test]
fn the_sample_smollm2_calibration_keeps_its_numbers_exactly() {
    let file = sample("misc/smollm2-adapter.json");
    let import = import_weights(&file, &limits()).expect("calibration");
    assert_eq!(
        import.tensors[0].values,
        TensorValues::F64(vec![0.75, -0.5])
    );
    assert_eq!(
        import.tensors[1].values,
        TensorValues::I64(vec![9230, 2838])
    );
    assert!(import.report.lost_fields().contains(&"token_text"));
    assert!(!import.report.lost_fields().contains(&"bias"));
    let mut uneven = file.clone();
    uneven["token_ids"] = json!([1]);
    assert_eq!(
        import_weights(&uneven, &limits())
            .expect_err("uneven")
            .code(),
        "EL-LEGACY-005"
    );
    let mut negative = file;
    negative["token_ids"] = json!([-1, 2]);
    assert_eq!(
        import_weights(&negative, &limits())
            .expect_err("negative")
            .code(),
        "EL-LEGACY-005"
    );
}

#[test]
fn a_safetensors_file_of_the_architecture_lab_is_read_with_the_names_of_the_graph() {
    let bytes = transformer_weights();
    let import = import_safetensors(&bytes, &limits()).expect("weights");
    assert_eq!(import.tensors.len(), 16);
    let names: Vec<&str> = import
        .tensors
        .iter()
        .map(|tensor| tensor.name.as_str())
        .collect();
    assert!(names.contains(&"layer_01/weight"));
    assert!(names.contains(&"layer_03/qkv.weight"));
    assert!(names.contains(&"layer_06/weight"));
    assert_eq!(import.report.assumed_fields(), ["(tensor names)"]);
    assert!(import.report.is_complete());
    let small = LegacyLimits {
        max_weight_bytes: 1_000,
        ..limits()
    };
    assert_eq!(
        import_safetensors(&bytes, &small)
            .expect_err("bound")
            .code(),
        "EL-LEGACY-002"
    );
}

#[test]
fn damaged_and_hostile_safetensors_are_refused() {
    let tensor = NamedTensor {
        name: "w".to_owned(),
        shape: vec![2],
        values: TensorValues::F32(vec![1.0, 2.0]),
    };
    let good = write_safetensors(&[tensor], &BTreeMap::new()).expect("file");
    let header = |text: &str, data: &[u8]| {
        let mut bytes = (text.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(data);
        bytes
    };
    let cases = [
        good[..good.len() - 1].to_vec(),
        header(
            r#"{"w":{"dtype":"BF16","shape":[2],"data_offsets":[0,4]}}"#,
            &[0; 4],
        ),
        header(
            r#"{"w":{"dtype":"F32","shape":[2],"data_offsets":[0,8]},"v":{"dtype":"F32","shape":[1],"data_offsets":[4,8]}}"#,
            &[0; 8],
        ),
        header(
            r#"{"w":{"dtype":"F32","shape":[4294967296,4294967296],"data_offsets":[0,8]}}"#,
            &[0; 8],
        ),
        header(
            r#"{"w":{"dtype":"F32","shape":[1],"data_offsets":[0,4]}}"#,
            &f32::NAN.to_le_bytes(),
        ),
        header(
            r#"{"w":{"dtype":"F32","shape":[1],"data_offsets":[0,4]},"w":{"dtype":"F32","shape":[1],"data_offsets":[4,8]}}"#,
            &[0; 8],
        ),
        header(
            r#"{"0.w":{"dtype":"F32","shape":[1],"data_offsets":[0,4]},"layer_01/w":{"dtype":"F32","shape":[1],"data_offsets":[4,8]}}"#,
            &[0; 8],
        ),
        u64::MAX.to_le_bytes().to_vec(),
        Vec::new(),
    ];
    for (index, bytes) in cases.iter().enumerate() {
        let error = import_safetensors(bytes, &limits()).expect_err("refused");
        assert!(
            matches!(error.code(), "EL-LEGACY-009" | "EL-LEGACY-003"),
            "case {index}: {error}"
        );
    }
}

#[test]
fn an_empty_tensor_at_the_start_overlaps_nothing() {
    let header = br#"{"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]},"z":{"dtype":"F32","shape":[0],"data_offsets":[0,0]}}"#;
    let parsed =
        easylabs_legacy_import::parse_header(header, 4).expect("an empty tensor takes no bytes");
    assert_eq!(parsed.tensors.len(), 2);
    let inside = br#"{"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]},"z":{"dtype":"F32","shape":[0],"data_offsets":[4,4]}}"#;
    assert!(
        easylabs_legacy_import::parse_header(inside, 8).is_err(),
        "an empty tensor inside another one is refused, as the safetensors library does"
    );
}

#[test]
fn an_axis_of_zero_does_not_hide_an_overflow_of_the_others() {
    let header = format!(
        r#"{{"z":{{"dtype":"F32","shape":[0,{},2],"data_offsets":[0,0]}}}}"#,
        u64::MAX
    );
    let error = easylabs_legacy_import::parse_header(header.as_bytes(), 0)
        .expect_err("the element count overflows");
    assert_eq!(error.code(), "EL-LEGACY-009");
}

#[test]
fn wide_element_types_are_written_first_so_that_each_tensor_is_aligned() {
    let tensors = [
        NamedTensor {
            name: "a".to_owned(),
            shape: vec![1],
            values: TensorValues::F32(vec![1.0]),
        },
        NamedTensor {
            name: "b".to_owned(),
            shape: vec![1],
            values: TensorValues::F64(vec![2.0]),
        },
        NamedTensor {
            name: "c".to_owned(),
            shape: vec![1],
            values: TensorValues::I64(vec![3]),
        },
    ];
    let bytes = write_safetensors(&tensors, &BTreeMap::new()).expect("file");
    let (header, read) = read_safetensors(&bytes, &limits()).expect("read back");
    let starts: BTreeMap<&str, u64> = header
        .tensors
        .iter()
        .map(|info| (info.name.as_str(), info.start))
        .collect();
    assert_eq!(starts, BTreeMap::from([("b", 0), ("c", 8), ("a", 16)]));
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().expect("8 bytes")))
        .expect("length");
    assert_eq!(
        (8 + length) % 8,
        0,
        "the data part starts at a multiple of 8"
    );
    assert_eq!(read.len(), 3);
}

/// The model samples hold no learned values: they are exactly what the formula of
/// `tests/common/synthetic.rs` makes. With `EASYLABS_WRITE_SAMPLES` set, the files are
/// written anew instead.
#[test]
fn the_model_samples_are_made_by_their_formula() {
    for (path, bytes) in synthetic::samples() {
        if std::env::var_os("EASYLABS_WRITE_SAMPLES").is_some() {
            std::fs::write(sample_path(path), &bytes).expect("sample");
        }
        assert!(
            sample_bytes(path) == bytes,
            "{path} is not what tests/common/synthetic.rs makes"
        );
    }
}
