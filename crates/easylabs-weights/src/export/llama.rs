//! Models built like Llama: recognising their graph, the names the transformers library
//! gives their weights, and the configuration file it reads.
//!
//! The engine builds such a model from a configuration (`LlamaShape::graph` in
//! `easylabs-engine`) and loads published weights by a plan of names
//! (`LlamaShape::weight_plan`). This module recognises exactly that graph and names the
//! weights by the same plan, so that an export of such a model reads back through the path
//! of any published model. It does not depend on the engine; the tests of the worker compare
//! both for many shapes.

use easylabs_api::WeightLayout;
use easylabs_ir::{Graph, ParamValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The sizes and settings of a model built like Llama, as an export records them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlamaFacts {
    /// The number of tokens of the vocabulary.
    pub vocab: u64,
    /// The number of features per position.
    pub width: u64,
    /// The number of layers.
    pub layers: u64,
    /// The number of query heads.
    pub heads: u64,
    /// The number of key and value heads.
    pub kv_heads: u64,
    /// The width inside the feed-forward part.
    pub hidden: u64,
    /// The longest sequence the model takes.
    pub context: u64,
    /// The base of the rotary positions.
    pub theta: f64,
    /// The small number every RMSNorm adds before it divides.
    pub epsilon: f64,
    /// Whether the output head uses the table of the embedding.
    pub tied: bool,
    /// Whether the projections of queries, keys and values add a bias.
    pub attention_bias: bool,
}

impl LlamaFacts {
    /// Whether the sizes fit together as the engine requires.
    fn fits(&self) -> bool {
        let sizes = [
            self.vocab,
            self.width,
            self.layers,
            self.heads,
            self.kv_heads,
            self.hidden,
            self.context,
        ];
        let positive = |value: f64| value.is_finite() && value > 0.0;
        !sizes.contains(&0)
            && self.width.is_multiple_of(self.heads)
            && (self.width / self.heads).is_multiple_of(2)
            && self.heads.is_multiple_of(self.kv_heads)
            && positive(self.theta)
            && positive(self.epsilon)
    }

    /// The graph the engine builds for these facts, node for node as `LlamaShape::graph`
    /// writes it; none if the sizes do not fit together.
    pub fn graph(&self) -> Option<Graph> {
        if !self.fits() {
            return None;
        }
        let wired = |node: &str, port: &str| json!({ "node": node, "port": port });
        let mut nodes = vec![
            json!({ "id": "ids", "block": "std.input_ids",
                    "params": { "vocab": self.vocab, "context": self.context } }),
            json!({ "id": "embed",
                    "block": if self.tied { "std.tied_embedding" } else { "std.embedding" },
                    "inputs": { "x": wired("ids", "out") },
                    "params": { "vocab": self.vocab, "width": self.width } }),
        ];
        let mut stream = "embed".to_owned();
        for layer in 0..self.layers {
            let name = |part: &str| format!("l{layer}_{part}");
            nodes.extend([
                json!({ "id": name("norm1"), "block": "std.rmsnorm",
                        "inputs": { "x": wired(&stream, "out") },
                        "params": { "epsilon": self.epsilon } }),
                json!({ "id": name("attn"), "block": "std.grouped_attention",
                        "inputs": { "x": wired(&name("norm1"), "out") },
                        "params": { "heads": self.heads, "kv_heads": self.kv_heads,
                                    "theta": self.theta, "bias": self.attention_bias } }),
                json!({ "id": name("res1"), "block": "std.add",
                        "inputs": { "a": wired(&stream, "out"), "b": wired(&name("attn"), "out") } }),
                json!({ "id": name("norm2"), "block": "std.rmsnorm",
                        "inputs": { "x": wired(&name("res1"), "out") },
                        "params": { "epsilon": self.epsilon } }),
                json!({ "id": name("mlp"), "block": "std.swiglu",
                        "inputs": { "x": wired(&name("norm2"), "out") },
                        "params": { "hidden": self.hidden } }),
                json!({ "id": name("res2"), "block": "std.add",
                        "inputs": { "a": wired(&name("res1"), "out"), "b": wired(&name("mlp"), "out") } }),
            ]);
            stream = name("res2");
        }
        nodes.push(json!({ "id": "norm", "block": "std.rmsnorm",
                           "inputs": { "x": wired(&stream, "out") },
                           "params": { "epsilon": self.epsilon } }));
        nodes.push(if self.tied {
            json!({ "id": "head", "block": "std.tied_head",
                    "inputs": { "x": wired("norm", "out"), "table": wired("embed", "table") } })
        } else {
            json!({ "id": "head", "block": "std.linear",
                    "inputs": { "x": wired("norm", "out") },
                    "params": { "width": self.vocab, "bias": false } })
        });
        Graph::from_value(json!({
            "schema_version": 1,
            "name": "llama",
            "nodes": nodes,
            "outputs": [wired("head", "out")],
        }))
        .ok()
    }

    /// Where every published tensor goes in the graph, as `LlamaShape::weight_plan` binds
    /// it: the name in the file of a published model, the trainable tensor
    /// (`<node>/<name>`) and how the file holds it.
    pub fn bindings(&self) -> Vec<(String, String, WeightLayout)> {
        let mut bindings = vec![(
            "model.embed_tokens.weight".to_owned(),
            "embed/weight".to_owned(),
            WeightLayout::Model,
        )];
        for layer in 0..self.layers {
            let mut bind = |part: &str, parameter: String, layout| {
                bindings.push((format!("model.layers.{layer}.{part}"), parameter, layout));
            };
            let node = |part: &str, name: &str| format!("l{layer}_{part}/{name}");
            bind(
                "input_layernorm.weight",
                node("norm1", "gain"),
                WeightLayout::Model,
            );
            for (projection, name) in [
                ("q_proj", "query"),
                ("k_proj", "key"),
                ("v_proj", "value"),
                ("o_proj", "out"),
            ] {
                bind(
                    &format!("self_attn.{projection}.weight"),
                    node("attn", name),
                    WeightLayout::Transposed,
                );
            }
            if self.attention_bias {
                for (projection, name) in [
                    ("q_proj", "query_bias"),
                    ("k_proj", "key_bias"),
                    ("v_proj", "value_bias"),
                ] {
                    bind(
                        &format!("self_attn.{projection}.bias"),
                        node("attn", name),
                        WeightLayout::Model,
                    );
                }
            }
            bind(
                "post_attention_layernorm.weight",
                node("norm2", "gain"),
                WeightLayout::Model,
            );
            for projection in ["gate", "up", "down"] {
                bind(
                    &format!("mlp.{projection}_proj.weight"),
                    node("mlp", projection),
                    WeightLayout::Transposed,
                );
            }
        }
        bindings.push((
            "model.norm.weight".to_owned(),
            "norm/gain".to_owned(),
            WeightLayout::Model,
        ));
        if !self.tied {
            bindings.push((
                "lm_head.weight".to_owned(),
                "head/weight".to_owned(),
                WeightLayout::Transposed,
            ));
        }
        bindings
    }

    /// The configuration file of the transformers library for these facts (`config.json`).
    ///
    /// A model with a bias on queries, keys and values is written as `qwen2`, the model type
    /// with exactly that bias; one without as `llama`. The engine reads both back with
    /// `LlamaShape::from_config`.
    pub fn config(&self) -> Value {
        let (model_type, architecture) = if self.attention_bias {
            ("qwen2", "Qwen2ForCausalLM")
        } else {
            ("llama", "LlamaForCausalLM")
        };
        let mut config = json!({
            "architectures": [architecture],
            "model_type": model_type,
            "vocab_size": self.vocab,
            "hidden_size": self.width,
            "intermediate_size": self.hidden,
            "num_hidden_layers": self.layers,
            "num_attention_heads": self.heads,
            "num_key_value_heads": self.kv_heads,
            "head_dim": self.width / self.heads,
            "max_position_embeddings": self.context,
            "rope_theta": self.theta,
            "rms_norm_eps": self.epsilon,
            "tie_word_embeddings": self.tied,
            "hidden_act": "silu",
            "rope_scaling": null,
            "torch_dtype": "float32",
        });
        if let Some(map) = config.as_object_mut() {
            if self.attention_bias {
                map.insert("use_sliding_window".to_owned(), json!(false));
            } else {
                map.insert("attention_bias".to_owned(), json!(false));
                map.insert("mlp_bias".to_owned(), json!(false));
            }
        }
        config
    }
}

/// The facts of `graph` if it is exactly the graph the engine builds for a model like
/// Llama; none for every other graph.
pub fn recognise(graph: &Graph) -> Option<LlamaFacts> {
    let node = |id: &str| graph.nodes.iter().find(|node| node.id.as_str() == id);
    let param = |id: &str, name: &str| node(id).and_then(|node| node.params.get(name));
    let count = |id: &str, name: &str| {
        param(id, name)
            .and_then(ParamValue::as_int)
            .and_then(|value| u64::try_from(value).ok())
    };
    let float = |id: &str, name: &str| param(id, name).and_then(ParamValue::as_float);
    // ids, embed, six nodes per layer, norm, head.
    let layers = graph.nodes.len().checked_sub(4)?;
    if layers == 0 || !layers.is_multiple_of(6) {
        return None;
    }
    let tied = match node("embed")?.block.as_str() {
        "std.tied_embedding" => true,
        "std.embedding" => false,
        _ => return None,
    };
    let facts = LlamaFacts {
        vocab: count("ids", "vocab")?,
        width: count("embed", "width")?,
        layers: u64::try_from(layers / 6).ok()?,
        heads: count("l0_attn", "heads")?,
        kv_heads: count("l0_attn", "kv_heads")?,
        hidden: count("l0_mlp", "hidden")?,
        context: count("ids", "context")?,
        theta: float("l0_attn", "theta")?,
        epsilon: float("l0_norm1", "epsilon")?,
        tied,
        attention_bias: param("l0_attn", "bias")?.as_bool()?,
    };
    if !facts.fits() {
        return None;
    }
    // The name is for people; everything else has to be the graph the engine builds.
    let mut expected = facts.graph()?;
    expected.name.clone_from(&graph.name);
    let same = expected.fingerprint().ok()? == graph.fingerprint().ok()?;
    same.then_some(facts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small(tied: bool, attention_bias: bool) -> LlamaFacts {
        LlamaFacts {
            vocab: 40,
            width: 12,
            layers: 2,
            heads: 3,
            kv_heads: 1,
            hidden: 20,
            context: 16,
            theta: 10_000.0,
            epsilon: 1e-5,
            tied,
            attention_bias,
        }
    }

    #[test]
    fn the_graph_of_the_facts_is_recognised_with_the_same_facts() {
        for (tied, bias) in [(true, false), (false, true), (false, false), (true, true)] {
            let facts = small(tied, bias);
            let graph = facts.graph().unwrap();
            assert_eq!(recognise(&graph), Some(facts));
        }
    }

    #[test]
    fn a_graph_that_differs_in_one_place_is_not_recognised_but_its_name_is_free() {
        let facts = small(true, false);
        let mut graph = facts.graph().unwrap();
        graph.name = "renamed".to_owned();
        assert_eq!(recognise(&graph), Some(facts.clone()));
        let mut graph = facts.graph().unwrap();
        graph.nodes[3]
            .params
            .insert("kv_heads".to_owned(), ParamValue::Int(3));
        assert_eq!(recognise(&graph), None);
        let mut graph = facts.graph().unwrap();
        graph.nodes.swap(2, 3);
        assert_eq!(recognise(&graph), None);
    }

    #[test]
    fn tied_weights_are_named_once_and_untied_ones_have_a_head() {
        let tied = small(true, false).bindings();
        assert!(tied.iter().all(|(name, ..)| name != "lm_head.weight"));
        assert_eq!(
            tied.iter()
                .filter(|(_, parameter, _)| parameter == "embed/weight")
                .count(),
            1
        );
        let untied = small(false, true).bindings();
        assert!(untied.iter().any(|(name, parameter, layout)| {
            name == "lm_head.weight"
                && parameter == "head/weight"
                && *layout == WeightLayout::Transposed
        }));
        assert_eq!(untied.len(), tied.len() + 1 + 2 * 3);
    }
}
