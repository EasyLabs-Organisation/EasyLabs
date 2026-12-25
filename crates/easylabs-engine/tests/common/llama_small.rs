//! Small models built like Llama for the task of the tests, random weights for them under
//! the published names, and helpers to ask a session for its scores.

use super::{CONTEXT, Setup, Task, VOCAB, llama_reference::Published};
use easylabs_api::{Batch, Generator, HostTensor, HostValues, Session, WeightMap};
use easylabs_engine::LlamaShape;

/// A small model of the family, for the task of the tests.
pub fn small(tied: bool, attention_bias: bool, kv_heads: usize) -> LlamaShape {
    LlamaShape {
        vocab: VOCAB,
        width: 16,
        layers: 2,
        heads: 4,
        kv_heads,
        hidden: 24,
        context: CONTEXT,
        theta: 10_000.0,
        epsilon: 1e-5,
        tied,
        attention_bias,
    }
}

/// The shapes the tests go through: tied like SmolLM2, and with biases and one shared key
/// and value head, untied.
pub fn shapes() -> Vec<LlamaShape> {
    vec![small(true, false, 2), small(false, true, 1)]
}

/// The setup of a session for `shape`.
pub fn setup(shape: &LlamaShape) -> Setup {
    Setup::new(shape.graph().unwrap())
}

/// The shape a published model stores the tensor `name` in.
pub fn published_shape(shape: &LlamaShape, name: &str) -> Vec<usize> {
    let (width, hidden, vocab) = (shape.width, shape.hidden, shape.vocab);
    let shared = width / shape.heads * shape.kv_heads;
    let part = name.rsplit_once(".layers.").map_or(name, |(_, rest)| {
        rest.split_once('.').map_or(rest, |(_, part)| part)
    });
    match part {
        "model.embed_tokens.weight" | "lm_head.weight" => vec![vocab, width],
        "model.norm.weight"
        | "input_layernorm.weight"
        | "post_attention_layernorm.weight"
        | "self_attn.q_proj.bias" => vec![width],
        "self_attn.q_proj.weight" | "self_attn.o_proj.weight" => vec![width, width],
        "self_attn.k_proj.weight" | "self_attn.v_proj.weight" => vec![shared, width],
        "self_attn.k_proj.bias" | "self_attn.v_proj.bias" => vec![shared],
        "mlp.gate_proj.weight" | "mlp.up_proj.weight" => vec![hidden, width],
        "mlp.down_proj.weight" => vec![width, hidden],
        other => panic!("no published tensor {other}"),
    }
}

/// Random weights under the published names, in the published layout, and the same as a
/// source for a session.
pub fn random_weights(shape: &LlamaShape, seed: u64) -> (Published, WeightMap) {
    let mut published = Published::new();
    let mut map = WeightMap::new();
    for binding in shape.weight_plan().bindings {
        let name = binding.source;
        let dims = published_shape(shape, &name);
        let mut generator = Generator::for_name(seed, &name);
        let count: usize = dims.iter().product();
        let values: Vec<f32> = if name.ends_with("norm.weight") {
            (0..count).map(|_| generator.uniform(0.8, 1.2)).collect()
        } else if name.contains("embed") {
            (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect()
        } else {
            (0..count).map(|_| generator.uniform(-0.4, 0.4)).collect()
        };
        map.insert_f32(&name, &dims, &values).unwrap();
        published.insert(name, values);
    }
    (published, map)
}

/// A batch of token ids without targets.
pub fn ids_batch(rows: &[Vec<i64>]) -> Batch {
    let shape = vec![rows.len(), rows[0].len()];
    Batch::from([(
        "ids".to_owned(),
        HostTensor::i64(shape, rows.concat()).unwrap(),
    )])
}

/// The scores of the session for `rows`, row by row and position by position.
pub fn scores(session: &mut dyn Session, rows: &[Vec<i64>]) -> Vec<f32> {
    let report = session.eval(&ids_batch(rows)).unwrap();
    match report.outputs[0].values() {
        HostValues::F32(values) => values.clone(),
        HostValues::I64(_) => panic!("scores are floating point numbers"),
    }
}

/// Rows of token ids from the task.
pub fn task_rows(seed: u64) -> Vec<Vec<i64>> {
    let (ids, _) = Task::new(seed).next_rows();
    ids.chunks(CONTEXT).map(<[i64]>::to_vec).collect()
}
