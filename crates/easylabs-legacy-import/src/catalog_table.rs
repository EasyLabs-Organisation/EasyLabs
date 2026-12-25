//! The entries of the catalog, one per file format of the old program.

use crate::catalog::{
    FormatSpec, Key,
    Key::{Extension, FileName, Inner, Schema},
    Support::{self, Full, Partial, Unsupported, ViewOnly},
};

const fn spec(
    id: &'static str,
    key: Key,
    purpose: &'static str,
    support: Support,
    target: &'static str,
    note: &'static str,
) -> FormatSpec {
    FormatSpec {
        id,
        key,
        purpose,
        support,
        target,
        note,
    }
}

/// A report of a run or a check that EasyLabs shows as a summary.
const fn view(id: &'static str, purpose: &'static str, note: &'static str) -> FormatSpec {
    spec(id, Schema, purpose, ViewOnly, "summary", note)
}

const SELF_TEST: &str = "a self-test report; the self-test switches of the old program are deliberately dropped, tests replace them";
const DERIVED: &str = "a document the old program derived from a graph or job; EasyLabs derives its own from the imported graph";
const RESULT: &str = "a result of the old program; EasyLabs compares its own runs, the summary keeps every value readable";
const NO_LORA: &str = "it belongs to a training of an adapter (LoRA) in the old program that built on a run which is not in the new project, so no new file is made of it; the summary keeps every value readable, and a new adapter can be trained in the area Train";
const NO_DPO: &str = "it belongs to a training on preference pairs (DPO) in the old program that built on a run which is not in the new project, so no new file is made of it; the summary keeps every value readable, and a new training on pairs can be started in the area Train";
const NO_SSH: &str = "it belongs to the remote work of the old program over SSH, which cannot be continued in EasyLabs";
const NO_DEVICE: &str = "it belongs to the device checks and device jobs of the old program; EasyLabs looks at the devices of this computer itself";
const NO_MCP: &str =
    "it belongs to the connection of the old program with AI programs, which EasyLabs does not use";
const NO_COLAB_NOTEBOOK: &str = "it belongs to the hand-over of the old program to Google Colab; EasyLabs makes no run of a notebook";
const NO_MEDIA: &str = "EasyLabs has media datasets with a manifest of its own and makes none of this file; add the files again in the area Data";
const PROGRAM_DATA: &str = "part of the old program, not a file a user made";

/// Every format, grouped by what the old program used it for.
#[rustfmt::skip]
pub(crate) const FORMATS: &[FormatSpec] = &[
    // Graphs and recipes.
    spec("ai-studio-project-v1", Schema, "project of inputs, models and outputs (platform, studio 0.3, Rust core)", Partial, "graph", "the field mode (load, compose, attach, train) has no place; blocks with own ports or code are refused by the graph importer"),
    spec("easy-labs-tensor-graph-v1", Schema, "graph of tensor operators", Partial, "graph", "batch is lost: the old graph trainer took one row per update and never read it; no recipe is made, as nothing ties a graph SGD recipe to its graph"),
    spec("studio-architecture-a01", Schema, "model as a list of layers, with training settings", Partial, "graph", "the training settings become no recipe: the old program trained on a task it made up while running, which has no data file"),
    spec("classic-graph-v0.1-v0.2", Key::Fields(&["name", "nodes", "edges"]), "classic graph of the browser studios 0.1 and 0.2: text, numbers, lists, merge", Partial, "graph", "code text of blocks and settings that are lists or objects; EasyLabs cannot run the blocks of the classic studios"),
    spec("easylabs-graph-sgd-recipe-v1", Schema, "SGD recipe of the graph training pilot", ViewOnly, "copied unchanged", "it names no graph and the old program kept no other link to the tensor graph it trained; every value is reported as not unique"),
    spec("easylabs-graph-lora-recipe-v1", Schema, "LoRA recipe of the graph pilot", ViewOnly, "summary", NO_LORA),
    spec("easylabs-graph-dpo-recipe-v1", Schema, "DPO recipe of the graph pilot", ViewOnly, "summary", NO_DPO),
    view("kb-component-plan-v1", "plan of components from the catalog of 400", "the component catalog is not in EasyLabs; its runnable entries are templates there"),
    view("kb-module-v1", "module draft (Rust, Python or pseudo code as text, never run)", "EasyLabs has no module drafts; the script stage replaces them"),
    view("kb-native-compose-v1", "result of the text compose example", RESULT),
    view("studio-algorithm-a01", "own formula of the algorithm workshop", "the formula text can be typed into the formula stage; the variants A/B are not in EasyLabs"),
    view("algorithm-probe-a01", "check of a formula: values, gradient, finite differences", RESULT),
    view("easy-labs-tensor-plan-v1", "shape plan of a tensor graph", DERIVED),
    view("easy-labs-native-cpu-graph-plan-v1", "CPU plan of a graph with weight layout", DERIVED),
    view("easy-labs-cpu-weight-binding-v1", "binding of weights to a CPU plan", DERIVED),
    view("easy-labs-graph-token-input-v1", "token input of a CPU forward pass", DERIVED),
    view("easy-labs-cpu-forward-preflight-v1", "check before a CPU forward pass", DERIVED),
    view("easy-labs-cpu-forward-result-v1", "result of a CPU forward pass", RESULT),
    view("easylabs-cpu-graph-data-job-v1", "data job of the graph training", DERIVED),
    view("easylabs-cpu-graph-data-reopen-v1", "reopened data job of the graph training", DERIVED),
    view("easylabs-graph-byte-batch-plan-v1", "byte batch plan of the graph training", DERIVED),
    view("easylabs-graph-holdout-commit-v1", "held-out prompts of the graph training", DERIVED),
    view("easylabs-graph-sgd-preflight-v1", "check before a graph training", DERIVED),
    view("easylabs-graph-sgd-run-v1", "result of a graph training", RESULT),
    view("easylabs-graph-evaluation-preflight-v1", "check before a graph evaluation", DERIVED),
    view("easylabs-graph-evaluation-result-v1", "result of a graph evaluation", RESULT),
    view("easylabs-graph-token-metrics-v1", "token metrics of a graph evaluation", RESULT),
    view("easylabs-native-graph-lora-v1", "metadata of a graph LoRA run", NO_LORA),
    view("easylabs-graph-lora-preflight-v1", "check before a graph LoRA run", NO_LORA),
    view("easylabs-graph-lora-result-v1", "result of a graph LoRA run", NO_LORA),
    view("easylabs-graph-lora-comparison-preflight-v1", "check before a LoRA comparison", NO_LORA),
    view("easylabs-graph-lora-comparison-result-v1", "result of a LoRA comparison", NO_LORA),
    view("easylabs-graph-lora-paired-token-comparison-v1", "paired token comparison base against LoRA", NO_LORA),
    view("easylabs-graph-lora-inference-preflight-v1", "check before generating with LoRA", NO_LORA),
    view("easylabs-graph-lora-inference-result-v1", "text generated with LoRA", NO_LORA),
    view("easylabs-graph-dpo-preflight-v1", "check before a DPO run", NO_DPO),
    view("easylabs-graph-dpo-result-v1", "result of a DPO run", NO_DPO),
    view("easylabs-graph-dpo-comparison-preflight-v1", "check before a DPO comparison", NO_DPO),
    view("easylabs-graph-dpo-comparison-result-v1", "result of a DPO comparison", NO_DPO),
    view("easylabs-graph-dpo-comparison-v1", "DPO comparison before and after", NO_DPO),
    // Jobs, orders, results.
    view("kb-lab-flow-v1", "lab plan of twelve phases with methods", "the twelve-phase learning path is not in EasyLabs"),
    view("kb-lab-readiness-v1", "readiness of a lab plan", "the twelve-phase learning path is not in EasyLabs"),
    spec("kb-lab-order-v1", Schema, "lab order: a versioned snapshot of a lab plan", ViewOnly, "summary", "an order holds a plan, not a run; the summary keeps plan, check and revision"),
    spec("kb-lab-order-v2", Schema, "lab order bound to three data fingerprints", ViewOnly, "summary", "an order holds a plan, not a run; the summary keeps plan, check, revision and data checksums"),
    spec("kb-lab-job-receipt-v1", Schema, "receipt of an exported fixed text job", Partial, "summary + recipes", "the old byte model has no block in EasyLabs; profile and receipt state stay in the summary"),
    spec("kb-lab-job-receipt-v2", Schema, "receipt of an exported configurable text job", Partial, "summary + recipes", "the old byte model has no block in EasyLabs; profile and receipt state stay in the summary"),
    spec("kb-lab-mid-job-receipt-v1", Schema, "receipt of an exported midtraining job", Partial, "summary + recipes", "the checkpoint it started from is no run of the new project, so no recipe names it; the old byte model has no block in EasyLabs"),
    spec("kb-text-worker-job-v1", Schema, "fixed text job for the worker", Partial, "summary + recipes + dataset", "the compute profile (CPU, RAM, GPU, NPU requests) has no place in a recipe; the old byte model has no block in EasyLabs"),
    spec("kb-native-text-worker-job-v2", Schema, "configurable text job for the worker", Partial, "summary + recipes + dataset", "the compute profile has no place in a recipe; the old byte model has no block in EasyLabs"),
    spec("kb-native-text-mid-worker-job-v1", Schema, "midtraining job for the worker", Partial, "summary + recipes + dataset", "the checkpoint it started from is no run of the new project, so no recipe names it; the compute profile has no place in a recipe"),
    view("kb-text-worker-report-v1", "report of a finished worker text job", RESULT),
    view("kb-native-worker-inspection-v1", "check of a worker job before it runs", DERIVED),
    view("kb-native-text-preflight-v1", "check before a text training", DERIVED),
    view("kb-native-midtraining-preflight-v1", "check before a midtraining", DERIVED),
    spec("architecture-toy-run-a01", Schema, "report of a run of the architecture lab with loss trace", Partial, "summary + loss trace", "the course of its loss goes into a file in legacy-import/traces if the learning rate is known; EasyLabs cannot continue, evaluate or compare the run; the gradient norms and the losses on unseen data stay in the summary"),
    view("ai-studio-run-v1", "trace of a platform run", RESULT),
    spec("ki-baukasten-qwen-offline-v01", Inner("recipe"), "run of the Qwen program with resumable steps", ViewOnly, "summary", RESULT),
    view("kb-native-run-v1", "answer of a chat with SmolLM2 or Qwen", RESULT),
    view("kb-rust-check-v1", "check of a project by the Rust core", DERIVED),
    view("kb-rust-run-v1", "run of a project by the Rust core", RESULT),
    view("kb-native-result-inspection-v1", "check of a result folder", RESULT),
    view("kb-native-result-comparison-v1", "A/B comparison of two results", RESULT),
    view("kb-native-result-fingerprints-v1", "fingerprints of the files of a result (result-fingerprints.json)", RESULT),
    view("kb-neural-text-eval-v1", "evaluation of a text model before and after", RESULT),
    view("kb-text-context-study-v1", "context window study", RESULT),
    view("kb-context-legacy-check-v1", "check that an old text checkpoint resumes", SELF_TEST),
    view("kb-native-moe-experiment-v1", "mixture-of-experts experiment", RESULT),
    view("kb-native-openweight-run-v1", "report of a SmolLM2 calibration", RESULT),
    view("kb-native-lora-eval-v1", "evaluation of a byte-model LoRA or output bias", RESULT),
    view("kb-lab-bandit-result-v1", "policy and report of the bandit exercise", "the bandit exercise is not in EasyLabs"),
    view("kb-lab-smoke-v1", "self-test of the AI lab", SELF_TEST),
    view("kb-native-lora-smoke-v1", "self-test of the byte-model LoRA", SELF_TEST),
    view("kb-neural-text-smoke-v1", "self-test of the text model", SELF_TEST),
    view("kb-registry-smoke-v1", "self-test of the component catalog", SELF_TEST),
    view("kb-native-workshop-smoke-v1", "self-test of the workshop", SELF_TEST),
    view("kb-native-3d-smoke-v1", "self-test of the 3D view", SELF_TEST),
    view("kb-parity-smoke-v1", "self-test of equal results pure Rust against Candle", SELF_TEST),
    view("kb-simple-chat-smoke-v1", "self-test of the chat page", SELF_TEST),
    view("kb-adaptive-ui-v1", "layout self-test of a page", SELF_TEST),
    view("kb-register-ui-v1", "self-test of the component page", SELF_TEST),
    // Datasets and preferences.
    spec("easylabs-curated-text-dataset-v1", Schema, "manifest of a curated text dataset (dataset-manifest.json)", Partial, "dataset manifests", "counts, policy and license status stay in the report; curated.jsonl is copied but no manifest lists it"),
    spec("text-dataset-file", FileName(&["train.txt", "sft.jsonl", "dev.jsonl", "eval.jsonl", "curated.jsonl", "train.jsonl"]), "data file of a text job or dataset", Full, "copied unchanged", "listed in a dataset manifest when its old manifest or job is in the same folder"),
    spec("easylabs-preference-dataset-v1", Schema, "manifest of a preference dataset (preference-manifest.json)", Partial, "dataset manifest", "raw checksum, record count, policy and license status stay in the report; provenance.jsonl is copied but no manifest lists it"),
    spec("preference-provenance-lines", FileName(&["provenance.jsonl"]), "per-pair source, family and license of a preference dataset", ViewOnly, "copied unchanged", "a dataset manifest has no place for per-record provenance"),
    spec("kb-human-preferences-v1", Schema, "preference pairs collected by hand", Partial, "dataset", "the source of each pair (always human_manual) is lost; the file has no split, all pairs go into one"),
    view("easylabs-preference-verification-v1", "check of a preference dataset", DERIVED),
    view("easylabs-media-reference-inspection-v1", "check of a media manifest", NO_MEDIA),
    spec("media-manifest-lines", Key::Fields(&["id", "source", "family", "split", "kind", "path", "sha256"]), "media manifest, one JSON line per file: id, source, family, split, kind, path, sha256", ViewOnly, "summary", NO_MEDIA),
    view("easylabs-media-preprocess-v1", "PNG and WAV metadata", NO_MEDIA),
    // Settings.
    spec("kb-native-preferences-v1", Schema, "settings: expert mode, language, theme, scale, compute profile", Partial, "settings", "the old settings are only copied and have no effect, as EasyLabs has settings of its own; the GPU, VRAM and NPU requests have no place even in the copy; the CPU budget is copied only when the number of logical processors is known"),
    spec("kb-native-preferences-v2", Schema, "named only in a test of the old program, which refuses it", Unsupported, "nothing", "the old program never wrote this version, so there is no file of it to read"),
    spec("kb-compute-profile-v1", Schema, "compute profile: CPU, RAM, GPU, VRAM and NPU budget", Partial, "settings", "the old settings are only copied and have no effect, as EasyLabs has settings of its own; the GPU, VRAM and NPU requests have no place even in the copy; the CPU budget is copied only when the number of logical processors is known"),
    view("kb-hard-limits-v1", "record of the hard limits a capped worker ran under (limits.json)", "a record of what applied then; limits of a new run come from the safety profile"),
    // Weights and checkpoints.
    spec("kb-neural-text-v1", Inner("payload"), "checkpoint of the byte text model, four-token window", Partial, "tensors", "weights become named tensors; learning rates, counters and data pins stay in the summary; EasyLabs cannot run or resume the old byte model"),
    spec("kb-neural-text-v2", Inner("payload"), "checkpoint of the byte text model, window 16 to 64", Partial, "tensors", "weights become named tensors; learning rates, counters and data pins stay in the summary; EasyLabs cannot run or resume the old byte model"),
    spec("kb-neural-text-mid-v1", Inner("payload"), "checkpoint of a midtraining of the byte text model", Partial, "tensors", "weights become named tensors; the lineage stays in the summary; EasyLabs cannot run or resume the old byte model"),
    spec("kb-native-lora-v1", Inner("payload"), "LoRA adapter of the byte text model", Partial, "tensors", "the factors become named tensors; the base they belong to stays in the summary; EasyLabs cannot run the old byte model they adapt"),
    spec("kb-native-output-bias-v1", Inner("payload"), "output bias adapter of the byte text model", Partial, "tensors", "the bias becomes a named tensor; the base it belongs to stays in the summary"),
    spec("kb-openweight-logit-adapter-v1", Schema, "two-number calibration of SmolLM2 (not LoRA)", Partial, "tensors", "bias and token ids become named tensors; no block of EasyLabs adds them to the output of a model"),
    spec("easylabs-graph-train-checkpoint-v1", Schema, "manifest of a graph training checkpoint (manifest.json beside weights.safetensors)", ViewOnly, "summary", "the weights are carried by their safetensors file; the manifest itself is only shown: counters and pins are in the summary, and there is no optimizer state to carry"),
    spec("easylabs-native-graph-lora-artifact-v1", Schema, "manifest of a graph LoRA adapter (adapter-manifest.json beside adapter.safetensors)", ViewOnly, "summary", NO_LORA),
    spec("safetensors-weights", Extension("safetensors"), "weights: architecture lab, graph checkpoints, LoRA factors, Colab return", Partial, "tensors", "names and shapes are kept as they are; whether the blocks of EasyLabs use the same layout is not checked"),
    spec("hugging-face-model-file", FileName(&["config.json", "generation_config.json", "special_tokens_map.json", "tokenizer.json", "tokenizer_config.json", "preprocessor_config.json", "video_preprocessor_config.json", "model.safetensors.index.json", "vocab.json", "merges.txt", "chat_template.jinja"]), "file of a downloaded model (SmolLM2, Qwen)", Unsupported, "nothing", "it is part of a ready-made model; EasyLabs does not take such a model over from an old folder"),
    // Remote work, devices, agents.
    spec("colab-notebook", Extension("ipynb"), "Colab notebook with a text job (kb-portable-colab-v1)", ViewOnly, "summary", NO_COLAB_NOTEBOOK),
    view("kb-portable-colab-report-v1", "report of a portable notebook run", NO_COLAB_NOTEBOOK),
    view("native-studio-colab-report-v1", "report of a Colab run of the tiny transformer", NO_COLAB_NOTEBOOK),
    view("easylabs-colab-handoff-v1", "receipt of a Colab hand-over package", NO_COLAB_NOTEBOOK),
    view("easylabs-ssh-stage-v1", "SSH package prepared locally", NO_SSH),
    view("easylabs-ssh-launch-preview-v1", "preview of an SSH start", NO_SSH),
    view("kb-ssh-worker-v1", "result of an SSH start", NO_SSH),
    view("easylabs-remote-result-inspection-v1", "check of a returned SSH result", NO_SSH),
    view("easylabs-legacy-job-link-v1", "link of a returned result to its job", NO_SSH),
    view("easylabs-openvino-npu-job-v1", "NPU job description", NO_DEVICE),
    view("easylabs-openvino-npu-preflight-v1", "NPU readiness check", NO_DEVICE),
    view("easylabs-openvino-device-inventory-v1", "OpenVINO device list", NO_DEVICE),
    view("easylabs-openvino-ir-artifact-v1", "OpenVINO model artifact", NO_DEVICE),
    view("easylabs-openvino-npu-input-v1", "NPU input", NO_DEVICE),
    view("easylabs-openvino-npu-inference-preflight-v1", "check before an NPU inference", NO_DEVICE),
    view("easylabs-openvino-npu-inference-result-v1", "result of an NPU inference", NO_DEVICE),
    view("easylabs-intel-xpu-job-v1", "Intel XPU job description", NO_DEVICE),
    view("easylabs-intel-xpu-preflight-v1", "Intel XPU readiness check", NO_DEVICE),
    view("easylabs-xpu-tensor-test-v1", "Intel XPU tensor probe", NO_DEVICE),
    view("easylabs-accelerator-tensor-test-v1", "CUDA, ROCm or XPU kernel probe", NO_DEVICE),
    view("easylabs-backend-evidence-v1", "Python environments found for CUDA, ROCm, XPU, NPU", NO_DEVICE),
    view("easylabs-mcp-graph-job-status-v1", "graph job summary shared with agents", NO_MCP),
    view("easylabs-workbench-capabilities-v1", "machine-readable list of what the old program can do", NO_MCP),
    spec("agent-configuration", Key::FieldsInclude(&["mcpServers"]), "MCP configuration example for an agent", ViewOnly, "summary", NO_MCP),
    spec("opencode-configuration", Key::FieldsInclude(&["$schema", "mcp"]), "OpenCode configuration written for an agent", ViewOnly, "summary", NO_MCP),
    // Lists and databases of the old program.
    spec("program-catalog", FileName(&["register_01_02.json", "register_03_04.json", "register_05_06.json", "register_07_08.json", "register_09_10.json", "architecture_catalog.json", "algorithm_sources.json"]), "catalog of components, architectures or algorithm sources", ViewOnly, "summary", PROGRAM_DATA),
    spec("platform-model-list", FileName(&["installierte_modelle.json", "modellquellen.json", "smollm2-model-files.json"]), "models the old platform knew, with checksums", ViewOnly, "summary", PROGRAM_DATA),
    spec("algorithm-source-list", Key::FieldsInclude(&["project", "license", "commit", "files", "execution"]), "source and license of the micrograd examples", ViewOnly, "summary", PROGRAM_DATA),
    spec("sqlite-database", Extension("sqlite"), "run database of the Qwen program (laeufe.sqlite)", Unsupported, "nothing", "reading SQLite needs a library that is not a dependency of EasyLabs"),
    spec("sqlite3-database", Extension("sqlite3"), "revisions and tasks of the old bridge (workspace.sqlite3)", Unsupported, "nothing", "reading SQLite needs a library that is not a dependency of EasyLabs"),
];
