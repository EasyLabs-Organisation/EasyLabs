//! The samples whose fields the completeness test walks: one folder per format that
//! EasyLabs carries, with the files the walked file needs beside it.

use crate::common::{sample, sample_bytes};
use easylabs_legacy_import::facts_of;
use serde_json::{Value, json};

const SHA: &str = "2c9c07653827edef008206648f429c7bc9bf2214986fba3608a61e4010634868";

/// One old folder: the file whose fields are walked, and the files it needs beside it.
pub struct Case {
    /// What the case is, for messages.
    pub name: &'static str,
    /// The path of the walked file in the old folder.
    pub subject: &'static str,
    /// The walked file.
    pub value: Value,
    /// The files beside it, by name in its folder or by path in the old folder.
    pub beside: Vec<(&'static str, Vec<u8>)>,
}

/// A case of the file `value` alone.
pub fn case(name: &'static str, subject: &'static str, value: Value) -> Case {
    Case {
        name,
        subject,
        value,
        beside: Vec::new(),
    }
}

fn job_data() -> Vec<(&'static str, Vec<u8>)> {
    ["train.txt", "sft.jsonl", "eval.jsonl"]
        .into_iter()
        .map(|name| (name, sample_bytes(&format!("job/{name}"))))
        .collect()
}

fn sealed(payload: Value) -> Value {
    let bytes = serde_json::to_vec(&payload).expect("payload");
    json!({"payload": payload, "payload_sha256": facts_of(&bytes).sha256})
}

/// The checksum of `bytes`, as the old manifests state it.
pub fn sha(bytes: &[u8]) -> String {
    facts_of(bytes).sha256
}

/// One case per format that EasyLabs carries.
pub fn cases() -> Vec<Case> {
    let mut job_v2 = sample("job/job.json");
    job_v2["schema"] = json!("kb-native-text-worker-job-v2");
    job_v2["recipe"] =
        json!({"seed": 5, "width": 16, "context_tokens": 32, "pre_updates": 40, "sft_updates": 20});
    let mut job_mid = job_v2.clone();
    job_mid["schema"] = json!("kb-native-text-mid-worker-job-v1");
    job_mid["checkpoint_sha256"] = json!(SHA);
    let start = sample_bytes("worker-output/pre-checkpoint.json");
    let mut job_mid_started = job_mid.clone();
    job_mid_started["checkpoint_sha256"] = json!(sha(&start));
    let receipt = |schema: &str| {
        json!({
            "schema": schema, "order_sha256": SHA, "job_sha256": SHA,
            "backend": "native_configurable_cpu_text_worker_v2", "state": "prepared_not_started",
            "recipe": {"seed": 5, "width": 16, "context_tokens": 32, "pre_updates": 40, "sft_updates": 20,
                       "pre_lr_decimal": "0.08", "sft_lr_decimal": "0.12", "worker_threads": 1},
            "profile": job_v2["profile"], "hard_limits_applied": false, "cloud_compatible": false,
            "dataset_binding": null
        })
    };
    let mut receipt_mid = receipt("kb-lab-mid-job-receipt-v1");
    receipt_mid["checkpoint_sha256"] = json!(SHA);
    receipt_mid["midtraining_preflight"] = json!({"schema": "kb-native-midtraining-preflight-v1"});
    let settings = sample("settings/Native-Preferences.json");

    let train = b"ein kurzer Text\n".to_vec();
    let sft = b"{\"prompt\":\"a\",\"answer\":\"b\"}\n".to_vec();
    let dev = b"{\"prompt\":\"c\",\"answer\":\"d\"}\n".to_vec();
    let eval = b"{\"prompt\":\"e\",\"answer\":\"f\"}\n".to_vec();
    let file = |bytes: &[u8]| json!({"sha256": sha(bytes), "bytes": bytes.len()});
    let curated = json!({
        "schema": "easylabs-curated-text-dataset-v1", "raw_sha256": SHA, "raw_records": 4,
        "kept_records": 4, "same_split_duplicates_dropped": 0,
        "splits": [{"id": "train", "causal_documents": 1, "instruction_pairs": 1, "sha256": SHA}],
        "files": {"train.txt": file(&train), "sft.jsonl": file(&sft), "dev.jsonl": file(&dev), "eval.jsonl": file(&eval)},
        "policy": "exact", "license_status": "declared_not_verified", "model_started": false
    });
    let pairs = |n: &str| format!("{{\"prompt\":\"{n}\",\"chosen\":\"a\",\"rejected\":\"b\"}}\n");
    let (p_train, p_dev, p_eval) = (pairs("x"), pairs("y"), pairs("z"));
    let named = |name: &str, bytes: &[u8]| json!({"name": name, "bytes": bytes.len(), "sha256": sha(bytes)});
    let preference = json!({
        "schema": "easylabs-preference-dataset-v1", "raw_sha256": SHA, "records": 3,
        "license_status": "declared_not_verified", "split_policy": "exact",
        "format": "explicit_text_prompt_chosen_rejected",
        "files": [named("train.jsonl", p_train.as_bytes()), named("dev.jsonl", p_dev.as_bytes()), named("eval.jsonl", p_eval.as_bytes())],
        "splits": [{"id": "train", "pairs": 1}, {"id": "dev", "pairs": 1}, {"id": "eval", "pairs": 1}],
        "training_started": false
    });
    let mut checkpoint_v2 = sample("worker-output/pre-checkpoint.json")["payload"].clone();
    checkpoint_v2["schema"] = json!("kb-neural-text-v2");
    checkpoint_v2["context_window"] = json!(16);
    let width = 4_usize;
    let length = 259 * width + 16 * width * width + width + 259 * width + 259;
    checkpoint_v2["width"] = json!(width);
    checkpoint_v2["weights"] = json!("3f000000".repeat(length));
    let mut checkpoint_mid = checkpoint_v2.clone();
    checkpoint_mid["schema"] = json!("kb-neural-text-mid-v1");
    checkpoint_mid["midtraining_origin"] = json!({
        "parent_payload_sha256": SHA, "parent_weights_sha256": SHA,
        "parent_train_sha256": SHA, "parent_pre_updates": 12
    });

    vec![
        case(
            "platform project",
            "projekt.json",
            sample("plattform/beispiel_plattform.json"),
        ),
        case(
            "tensor graph",
            "graph.json",
            json!({
                "schema": "easy-labs-tensor-graph-v1", "batch": 12, "context": 16, "vocab": 16,
                "nodes": [
                    {"id": "tokens", "op": "input_ids", "inputs": [], "options": {}},
                    {"id": "layer_01", "op": "embedding", "inputs": ["tokens"], "options": {"width": 8}},
                    {"id": "layer_02", "op": "head", "inputs": ["layer_01"], "options": {}}
                ],
                "output": "layer_02"
            }),
        ),
        case(
            "architecture",
            "model.json",
            sample("architektur/Beispiel_Transformer.json"),
        ),
        case(
            "architecture GRU",
            "gru.json",
            sample("architektur/Beispiel_GRU.json"),
        ),
        case(
            "architecture of the algorithm workshop",
            "graph-a.json",
            sample("algorithmen/Graph_A.json"),
        ),
        case(
            "classic graph",
            "classic.json",
            sample("classic/Qwen_Beispielprojekt.json"),
        ),
        Case {
            beside: vec![(
                "Lauf_A01/architecture.json",
                sample_bytes("architektur/Lauf_Transformer_A01/architecture.json"),
            )],
            ..case(
                "toy run",
                "Lauf_A01/report.json",
                sample("architektur/Lauf_Transformer_A01/report.json"),
            )
        },
        Case {
            beside: job_data(),
            ..case("fixed text job", "job.json", sample("job/job.json"))
        },
        Case {
            beside: job_data(),
            ..case("configurable text job", "job.json", job_v2.clone())
        },
        Case {
            beside: job_data(),
            ..case("midtraining job", "job.json", job_mid)
        },
        Case {
            beside: job_data()
                .into_iter()
                .chain([("mid-start.json", start)])
                .collect(),
            ..case(
                "midtraining job with its checkpoint",
                "job.json",
                job_mid_started,
            )
        },
        case(
            "receipt v1",
            "receipt.json",
            receipt("kb-lab-job-receipt-v1"),
        ),
        case(
            "receipt v2",
            "receipt.json",
            receipt("kb-lab-job-receipt-v2"),
        ),
        case("midtraining receipt", "receipt.json", receipt_mid),
        Case {
            beside: vec![
                ("train.txt", train.clone()),
                ("sft.jsonl", sft.clone()),
                ("dev.jsonl", dev.clone()),
                ("eval.jsonl", eval.clone()),
            ],
            ..case("curated dataset", "dataset-manifest.json", curated)
        },
        Case {
            beside: vec![
                ("train.jsonl", p_train.into_bytes()),
                ("dev.jsonl", p_dev.into_bytes()),
                ("eval.jsonl", p_eval.into_bytes()),
            ],
            ..case("preference dataset", "preference-manifest.json", preference)
        },
        case(
            "preference pairs",
            "pairs.json",
            json!({
                "schema": "kb-human-preferences-v1",
                "pairs": [{"prompt": "Ist Schnee weiß?", "chosen": "Ja", "rejected": "Nein", "source": "human_manual"}]
            }),
        ),
        case("settings", "Native-Preferences.json", settings.clone()),
        case(
            "compute profile",
            "compute.json",
            settings["compute"].clone(),
        ),
        case(
            "checkpoint v1",
            "pre-checkpoint.json",
            sample("worker-output/pre-checkpoint.json"),
        ),
        case("checkpoint v2", "checkpoint.json", sealed(checkpoint_v2)),
        case(
            "midtraining checkpoint",
            "checkpoint.json",
            sealed(checkpoint_mid),
        ),
        case("LoRA adapter", "adapter.json", sample("adapt/adapter.json")),
        case(
            "output bias",
            "output-bias.json",
            sample("adapt/output-bias.json"),
        ),
        case(
            "logit adapter",
            "smollm2-adapter.json",
            sample("misc/smollm2-adapter.json"),
        ),
    ]
}
