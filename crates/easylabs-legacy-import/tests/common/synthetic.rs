//! The model samples of `tests/data` that hold numbers a model learns: a checkpoint, a
//! LoRA adapter and an output bias of the old byte model, and the calibration of SmolLM2.
//! Their weights are made here from a formula, so that the repository holds no learned
//! value of any model; everything else (field names, counters, sizes, checksums of data
//! files, token ids of the public SmolLM2 tokenizer) has the layout the old program wrote.
//! `tests/weights.rs` checks that the files are exactly what these functions make.

use easylabs_legacy_import::facts_of;
use serde_json::{Value, json};

/// The bits of a 32-bit float between -0.125 and 0.125, the same for the same `index` and
/// `salt`, spread over 2001 steps.
pub fn bits(index: usize, salt: u32) -> u32 {
    let index = u32::try_from(index).unwrap_or(u32::MAX);
    let step = index.wrapping_mul(2_654_435_761).wrapping_add(salt) % 2001;
    ((step as f32 - 1000.0) / 8000.0).to_bits()
}

fn floats(count: usize, salt: u32) -> Vec<u32> {
    (0..count).map(|index| bits(index, salt)).collect()
}

/// `payload` with the checksum the old program sealed it with: SHA-256 of its compact
/// JSON.
fn sealed(payload: Value) -> Value {
    let bytes = serde_json::to_vec(&payload).expect("payload");
    json!({"payload": payload, "payload_sha256": facts_of(&bytes).sha256})
}

/// A checkpoint of the byte model, width 12 and window 4, after 96 pretraining updates on
/// the job of `tests/data/job`, whose three files it names by checksum.
pub fn checkpoint() -> Value {
    let width = 12;
    let length = 259 * width + 4 * width * width + width + 259 * width + 259;
    sealed(json!({
        "baseline": null,
        "data": [
            "2c9c07653827edef008206648f429c7bc9bf2214986fba3608a61e4010634868",
            "8bd22a22d26ffa93a8862e9c2a32a89b8d4d07a2fb2032f3e767c7ecfcccbbeb",
            "f462e947de4237624c608b6ad88d0695df83cf20dee4642faeecf92da3df7f1f"
        ],
        "pre_lr_bits": 0.08_f32.to_bits(),
        "pre_updates": 96,
        "schema": "kb-neural-text-v1",
        "seed": 17,
        "sft_lr_bits": 0.12_f32.to_bits(),
        "sft_updates": 0,
        "weights": floats(length, 1),
        "width": width
    }))
}

/// An adapter of the byte model: a LoRA of rank 4 (`rank` 4) or an output bias (`rank` 0),
/// with the checksums of a base and two data files as the old program recorded them.
fn adapter(schema: &str, rank: usize) -> Value {
    let (a, b, alpha) = if rank == 0 {
        (floats(259, 3), Vec::new(), 1.0_f32)
    } else {
        (floats(rank * 12, 5), floats(259 * rank, 7), 8.0_f32)
    };
    sealed(json!({
        "a": a,
        "alpha_bits": alpha.to_bits(),
        "b": b,
        "base_sha256": "cbfdba4e9f888f8be9138e9707bf0d0b9f7fc6909e0126008b30f4f71ab1f5f8",
        "data": [
            "b2894f78dd9ebb8702b6e3ca0e1061cf5361a79a2739a91a0de5b42a47841391",
            "9d059cb7219ead009f3164d5936ce8176d07e836cf98fa777ab5a1db9c2bc015"
        ],
        "lr_bits": 0.2_f32.to_bits(),
        "rank": rank,
        "schema": schema,
        "steps": 73,
        "width": 12,
        "window": 4
    }))
}

/// A two-number calibration of SmolLM2 for the tokens " Yes" and " No".
pub fn calibration() -> Value {
    json!({
        "basis": "sparse additive bias on full-vocabulary logits",
        "bias": [0.75, -0.5],
        "config_sha256": "8eb740e8bbe4cff95ea7b4588d17a2432deb16e8075bc5828ff7ba9be94d982a",
        "fixture": "dispatch-and-policy-next-token-v1",
        "l2": 0.004,
        "lr": 0.4,
        "model": "smollm2_text",
        "model_sha256": "5af571cbf074e6d21a03528d2330792e532ca608f24ac70a143f6b369968ab8c",
        "schema": "kb-openweight-logit-adapter-v1",
        "token_ids": [9230, 2838],
        "token_text": [" Yes", " No"],
        "tokenizer_sha256": "9ca9acddb6525a194ec8ac7a87f24fbba7232a9a15ffa1af0c1224fcd888e47c",
        "training_sha256": "421f5fb6d2d4d5dad97c6847b3379836be55b1d330a4b785a2fbe15ef7b5255b",
        "updates": 80
    })
}

/// Every made sample: its path under `tests/data` and its bytes, compact JSON for the
/// sealed files as the old program wrote them, indented JSON for the calibration.
pub fn samples() -> Vec<(&'static str, Vec<u8>)> {
    let compact = |value: Value| serde_json::to_vec(&value).expect("json");
    let mut indented = serde_json::to_vec_pretty(&calibration()).expect("json");
    indented.push(b'\n');
    vec![
        ("worker-output/pre-checkpoint.json", compact(checkpoint())),
        (
            "adapt/adapter.json",
            compact(adapter("kb-native-lora-v1", 4)),
        ),
        (
            "adapt/output-bias.json",
            compact(adapter("kb-native-output-bias-v1", 0)),
        ),
        ("misc/smollm2-adapter.json", indented),
    ]
}
