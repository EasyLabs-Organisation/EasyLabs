//! The description of an export (`easylabs-export.json`) and its README.

use super::{
    CONFIG_FILE, DESCRIPTION_FILE, GRAPH_FILE, README_FILE, WEIGHTS_FILE, adapter::AdapterFacts,
    llama::LlamaFacts,
};
use easylabs_ir::{BlockUse, DeviceChoice, PreferenceSpec};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// The value of `format` in the description.
pub const EXPORT_FORMAT: &str = "easylabs-export";
/// The version of the format of the description this build writes and reads.
pub const EXPORT_SCHEMA_VERSION: u32 = 1;

/// What an export folder holds, as its description file `easylabs-export.json` states it.
///
/// It holds nothing about the machine or the person: no folder, no user or machine name,
/// no name of the run or project, no device, and no time except `exported_utc`, which the
/// person can leave out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportDescription {
    /// Always `easylabs-export`.
    pub format: String,
    /// The version of this format, 1.
    pub schema_version: u32,
    /// The version of EasyLabs that wrote the export.
    pub easylabs_version: String,
    /// When the export was written, in UTC (`YYYY-MM-DDTHH:MM:SSZ`); left out on request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_utc: Option<String>,
    /// Every other file of the folder with its size and SHA-256 checksum.
    pub files: Vec<ExportedFile>,
    /// The weights in `model.safetensors`.
    pub weights: WeightsFacts,
    /// The model the weights belong to.
    pub model: ModelFacts,
    /// The adapter merged into the weights, for a model that was trained through one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<AdapterFacts>,
    /// How the weights were trained.
    pub training: TrainingFacts,
}

/// A file of an export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportedFile {
    /// The name of the file in the export folder.
    pub name: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Its SHA-256 checksum, 64 lower-case hex digits.
    pub sha256: String,
}

/// How the tensors of `model.safetensors` are named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Naming {
    /// The names of the trainable tensors in EasyLabs, `<node>/<name>`, each in the shape the
    /// model holds it: a matrix of a linear layer as `[inputs, outputs]`.
    Easylabs,
    /// The names the transformers library gives a model built like Llama, each matrix of a
    /// linear layer as `[outputs, inputs]`; `config.json` describes the model.
    Transformers,
}

/// How a tensor of the file is held, measured against the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// In the shape and order of the model.
    Model,
    /// A matrix the model holds as `[inputs, outputs]`, stored as `[outputs, inputs]`.
    Transposed,
}

/// One tensor of `model.safetensors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportedTensor {
    /// The name in the file.
    pub name: String,
    /// The trainable tensor of the model it belongs to, `<node>/<name>`.
    pub parameter: String,
    /// The shape in the file.
    pub shape: Vec<u64>,
    /// How the file holds it.
    pub layout: Layout,
}

/// The weights of an export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightsFacts {
    /// The weight file, `model.safetensors`.
    pub file: String,
    /// The type of every number, `F32`.
    pub dtype: String,
    /// How the tensors are named.
    pub naming: Naming,
    /// The number of trainable numbers. A table the output head shares with the embedding
    /// is stored and counted once.
    pub parameter_count: u64,
    /// Every tensor, sorted by name as in the file.
    pub tensors: Vec<ExportedTensor>,
}

/// The model of an export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFacts {
    /// The graph file, `graph.json`, in the format of EasyLabs.
    pub graph_file: String,
    /// The name the graph gives itself.
    pub graph_name: String,
    /// The fingerprint of the graph: the SHA-256 checksum of its canonical form.
    pub graph_fingerprint: String,
    /// The number of nodes of the graph.
    pub nodes: u64,
    /// The sizes of the model if it is built like Llama; then `config.json` describes it
    /// for the transformers library.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub llama: Option<LlamaFacts>,
}

/// How the weights of an export were trained.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingFacts {
    /// The training steps the weights hold.
    pub step: u64,
    /// The steps the recipe plans.
    pub planned_steps: u64,
    /// Whether the run had reached its planned steps at this checkpoint.
    pub finished: bool,
    /// The SHA-256 checksum of the checkpoint the weights come from.
    pub checkpoint_sha256: String,
    /// The fingerprint of what the checkpoint was made for: graph, recipe and data.
    pub checkpoint_fingerprint: String,
    /// The fingerprint of the recipe.
    pub recipe_fingerprint: String,
    /// The fingerprint of the dataset manifest.
    pub dataset_fingerprint: String,
    /// The loss of the recipe.
    pub loss: BlockUse,
    /// The training on preference pairs, for a run that learned from them instead of from
    /// `loss`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preference: Option<PreferenceSpec>,
    /// The optimizer of the recipe.
    pub optimizer: BlockUse,
    /// The learning rate schedule of the recipe.
    pub schedule: BlockUse,
    /// The examples per step.
    pub batch: u32,
    /// The seed of every random number of the run.
    pub seed: u64,
    /// The kind of device the recipe asks for.
    pub device: DeviceChoice,
    /// The name of the engine that computed the run.
    pub engine: String,
    /// The version of that engine.
    pub engine_version: String,
}

/// The README of an export, for whoever finds the folder: in English, and with an adapter
/// in English and in German.
pub(crate) fn readme(description: &ExportDescription) -> String {
    let mut text = english(description);
    if let Some(adapter) = &description.adapter {
        let _ = writeln!(text, "\n---\n");
        text.push_str(&german(description, adapter));
    }
    text
}

/// The English README of an export.
fn english(description: &ExportDescription) -> String {
    let weights = &description.weights;
    let model = &description.model;
    let training = &description.training;
    let mut text = String::new();
    let _ = writeln!(text, "# Model exported from EasyLabs\n");
    let _ = writeln!(
        text,
        "This folder holds the weights of a model trained with EasyLabs {}, after {} of {} \
         planned training steps{}.\n",
        description.easylabs_version,
        training.step,
        training.planned_steps,
        if training.finished {
            " (the run was finished)"
        } else {
            ""
        }
    );
    let _ = writeln!(text, "## Files\n");
    let _ = writeln!(
        text,
        "- `{WEIGHTS_FILE}`: every trainable tensor of the model{}, {} numbers as 32-bit \
         floating point (F32), in the safetensors format \
         (<https://github.com/huggingface/safetensors>).",
        if description.adapter.is_some() {
            ", with the adapter merged in"
        } else {
            ""
        },
        weights.parameter_count
    );
    if let Some(adapter) = &description.adapter
        && let Some(file) = &adapter.file
    {
        let _ = writeln!(
            text,
            "- `{file}`: the adapter on its own, {} numbers; see below.",
            adapter.parameter_count
        );
    }
    let _ = writeln!(
        text,
        "- `{GRAPH_FILE}`: the model graph in the format of EasyLabs, \"{}\" with {} blocks.",
        model.graph_name, model.nodes
    );
    if model.llama.is_some() {
        let _ = writeln!(
            text,
            "- `{CONFIG_FILE}`: the configuration of the model in the format of the \
             transformers library."
        );
    }
    let _ = writeln!(
        text,
        "- `{DESCRIPTION_FILE}`: what this folder holds: the name, shape and layout of every \
         tensor, the fingerprint of the graph, the recipe in short, and the size and SHA-256 \
         checksum of every other file."
    );
    let _ = writeln!(text, "- `{README_FILE}`: this text.");
    if let Some(adapter) = &description.adapter {
        adapter_in_english(&mut text, description, adapter);
    }
    let _ = writeln!(text, "\n## Names of the tensors\n");
    match weights.naming {
        Naming::Easylabs => {
            let _ = writeln!(
                text,
                "Each tensor has the name of the trainable tensor in EasyLabs, \
                 `<block>/<name>`, and the shape the model holds it in: the matrix of a \
                 linear layer is `[inputs, outputs]`, so `y = x · W + b`. Programs other than \
                 EasyLabs can read the numbers, but need the graph to know what they compute."
            );
        }
        Naming::Transformers => {
            let _ = writeln!(
                text,
                "The model is built like Llama. Each tensor has the name the transformers \
                 library gives it (`model.layers.<n>.self_attn.q_proj.weight`, ...), and the \
                 matrix of every linear layer is stored as `[outputs, inputs]`, as PyTorch \
                 stores it. `{DESCRIPTION_FILE}` names the tensor of EasyLabs each one \
                 belongs to."
            );
            if model.llama.as_ref().is_some_and(|llama| llama.tied) {
                let _ = writeln!(
                    text,
                    "\nThe output head shares its matrix with the embedding \
                     (`tie_word_embeddings`), so the file holds it once, as \
                     `model.embed_tokens.weight`, and has no `lm_head.weight`."
                );
            }
        }
    }
    let _ = writeln!(text, "\n## Reading it back\n");
    let _ = writeln!(
        text,
        "EasyLabs reads this folder back only if every file still has the size and checksum \
         recorded in `{DESCRIPTION_FILE}`. Change nothing in it; copy the whole folder."
    );
    text
}

/// What the English README says about the adapter, in place of nothing for a model that
/// was trained as a whole.
fn adapter_in_english(text: &mut String, description: &ExportDescription, adapter: &AdapterFacts) {
    let _ = writeln!(text, "\n## The adapter (LoRA)\n");
    let _ = writeln!(
        text,
        "This model was not trained as a whole. A trained model was taken, its numbers were \
         frozen, and a small addition was trained for {} of its matrices: for each matrix `W` \
         a pair of matrices `A` and `B` of rank {}, {} numbers in all. The model computes \
         with `W + (alpha / rank) · A · B`, here with alpha = {}.\n",
        adapter.matrices.len(),
        adapter.rank,
        adapter.parameter_count,
        adapter.alpha
    );
    let _ = writeln!(
        text,
        "- `{WEIGHTS_FILE}` already holds the sums. It is the whole adapted model; a program \
         that reads it needs to know nothing about LoRA."
    );
    if let Some(file) = &adapter.file {
        let _ = writeln!(
            text,
            "- `{file}` holds only `A` (`lora:<block>/<name>:a`) and `B` \
             (`lora:<block>/<name>:b`), in the format of EasyLabs. It belongs on the model as it \
             was before, not on `{WEIGHTS_FILE}`: there the addition would count twice. Whoever \
             has the model from before can turn it into this one with the small file alone."
        );
    } else {
        let _ = writeln!(
            text,
            "- The adapter on its own (`A` and `B`) is not part of this folder."
        );
    }
    let _ = writeln!(
        text,
        "- `{DESCRIPTION_FILE}` names under `adapter` the rank, alpha, the chosen matrices and \
         the checksum of the numbers of the model from before (`base_sha256`: {}).",
        adapter.base_sha256
    );
    if description.weights.naming == Naming::Transformers && adapter.file.is_some() {
        let _ = writeln!(
            text,
            "\nThe adapter file uses the names and shapes of EasyLabs, where the matrix of a \
             linear layer is `[inputs, outputs]`, also for this model."
        );
    }
}

/// The German README of an export with an adapter. It says what the English one says.
fn german(description: &ExportDescription, adapter: &AdapterFacts) -> String {
    let weights = &description.weights;
    let model = &description.model;
    let training = &description.training;
    let mut text = String::new();
    let _ = writeln!(text, "# Aus EasyLabs exportiertes Modell\n");
    let _ = writeln!(
        text,
        "Dieser Ordner enthält die Gewichte eines Modells, das mit EasyLabs {} trainiert wurde, \
         nach {} von {} geplanten Trainingsschritten{}.\n",
        description.easylabs_version,
        training.step,
        training.planned_steps,
        if training.finished {
            " (der Lauf war fertig)"
        } else {
            ""
        }
    );
    let _ = writeln!(text, "## Dateien\n");
    let _ = writeln!(
        text,
        "- `{WEIGHTS_FILE}`: jeder Gewichtstensor des Modells, die Ergänzung eingerechnet, {} \
         Zahlen als 32-Bit-Gleitkommazahlen (F32), im safetensors-Format \
         (<https://github.com/huggingface/safetensors>).",
        weights.parameter_count
    );
    if let Some(file) = &adapter.file {
        let _ = writeln!(
            text,
            "- `{file}`: die Ergänzung für sich, {} Zahlen; siehe unten.",
            adapter.parameter_count
        );
    }
    let _ = writeln!(
        text,
        "- `{GRAPH_FILE}`: der Modellgraph im Format von EasyLabs, „{}“ mit {} Bausteinen.",
        model.graph_name, model.nodes
    );
    if model.llama.is_some() {
        let _ = writeln!(
            text,
            "- `{CONFIG_FILE}`: die Konfiguration des Modells im Format der Bibliothek \
             transformers."
        );
    }
    let _ = writeln!(
        text,
        "- `{DESCRIPTION_FILE}`: was dieser Ordner enthält: Name, Form und Anordnung jedes \
         Tensors, die Prüfsumme des Graphen, das Rezept in Kurzform, die Ergänzung sowie \
         Größe und SHA-256-Prüfsumme jeder anderen Datei."
    );
    let _ = writeln!(text, "- `{README_FILE}`: dieser Text.");
    let _ = writeln!(text, "\n## Die Ergänzung (LoRA-Adapter)\n");
    let _ = writeln!(
        text,
        "Dieses Modell wurde nicht als Ganzes trainiert. Ein trainiertes Modell wurde \
         genommen, seine Zahlen wurden eingefroren, und für {} seiner Matrizen wurde eine \
         kleine Ergänzung trainiert: zu jeder Matrix `W` ein Paar von Matrizen `A` und `B` vom \
         Rang {}, zusammen {} Zahlen. Das Modell rechnet mit `W + (alpha / rang) · A · B`, \
         hier mit alpha = {}.\n",
        adapter.matrices.len(),
        adapter.rank,
        adapter.parameter_count,
        adapter.alpha
    );
    let _ = writeln!(
        text,
        "- `{WEIGHTS_FILE}` enthält die Summen schon. Es ist das ganze angepasste Modell; ein \
         Programm, das es liest, muss nichts über LoRA wissen."
    );
    if let Some(file) = &adapter.file {
        let _ = writeln!(
            text,
            "- `{file}` enthält nur `A` (`lora:<Baustein>/<Name>:a`) und `B` \
             (`lora:<Baustein>/<Name>:b`), im Format von EasyLabs. Es gehört auf das Modell, wie es \
             vorher war, nicht auf `{WEIGHTS_FILE}`: Dort würde die Ergänzung doppelt zählen. Wer \
             das Modell von vorher hat, macht daraus allein mit der kleinen Datei dieses hier."
        );
    } else {
        let _ = writeln!(
            text,
            "- Die Ergänzung für sich (`A` und `B`) liegt diesem Ordner nicht bei."
        );
    }
    let _ = writeln!(
        text,
        "- `{DESCRIPTION_FILE}` nennt unter `adapter` den Rang, alpha, die ausgewählten Matrizen \
         und die Prüfsumme der Zahlen des Modells von vorher (`base_sha256`: {}).",
        adapter.base_sha256
    );
    if weights.naming == Naming::Transformers && adapter.file.is_some() {
        let _ = writeln!(
            text,
            "\nDie Datei der Ergänzung verwendet auch bei diesem Modell die Namen und Formen von \
             EasyLabs, wo die Matrix einer linearen Schicht `[Eingänge, Ausgänge]` ist."
        );
    }
    let _ = writeln!(text, "\n## Namen der Tensoren\n");
    match weights.naming {
        Naming::Easylabs => {
            let _ = writeln!(
                text,
                "Jeder Tensor trägt den Namen des trainierbaren Tensors in EasyLabs, \
                 `<Baustein>/<Name>`, und hat die Form, in der das Modell ihn hält: Die Matrix \
                 einer linearen Schicht ist `[Eingänge, Ausgänge]`, also `y = x · W + b`. \
                 Andere Programme als EasyLabs können die Zahlen lesen, brauchen aber den \
                 Graphen, um zu wissen, was sie berechnen."
            );
        }
        Naming::Transformers => {
            let _ = writeln!(
                text,
                "Das Modell ist wie Llama gebaut. Jeder Tensor trägt den Namen, den ihm die \
                 Bibliothek transformers gibt (`model.layers.<n>.self_attn.q_proj.weight`, …), \
                 und die Matrix jeder linearen Schicht ist als `[Ausgänge, Eingänge]` \
                 gespeichert, so wie PyTorch sie speichert. `{DESCRIPTION_FILE}` nennt zu jedem \
                 den Tensor von EasyLabs, zu dem er gehört."
            );
            if model.llama.as_ref().is_some_and(|llama| llama.tied) {
                let _ = writeln!(
                    text,
                    "\nDer Ausgabekopf teilt sich seine Matrix mit der Einbettung \
                     (`tie_word_embeddings`). Deshalb steht sie nur einmal in der Datei, als \
                     `model.embed_tokens.weight`, und es gibt kein `lm_head.weight`."
                );
            }
        }
    }
    let _ = writeln!(text, "\n## Wieder einlesen\n");
    let _ = writeln!(
        text,
        "EasyLabs liest diesen Ordner nur wieder ein, wenn jede Datei noch die Größe und die \
         Prüfsumme hat, die in `{DESCRIPTION_FILE}` steht. Ändere nichts darin; kopiere immer \
         den ganzen Ordner."
    );
    text
}
