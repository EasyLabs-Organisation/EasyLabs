//! Models built like Llama: the graph of the standard blocks that computes what such a
//! published model computes, and the plan that puts its published weights into it.
//!
//! The family covers every decoder whose layers are, in this order: RMSNorm, attention
//! with grouped key and value heads and rotary positions, a residual sum, RMSNorm, a SwiGLU
//! feed-forward and a residual sum; after the last layer one more RMSNorm and an output
//! head without bias, which may share its matrix with the embedding. SmolLM2 and Qwen2.5
//! are built like this; Qwen2.5 adds a bias to the projections of queries, keys and values.
//! A bias on the output projection of attention, which Llama models with
//! `attention_bias` have, is not built.

use easylabs_api::{WeightBinding, WeightLayout, WeightPlan};
use easylabs_ir::Graph;
use serde_json::{Value, json};

/// Why a configuration does not describe a model this module can build.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the configuration does not describe a model this engine can build: {reason}")]
pub struct LlamaConfigError {
    /// What does not fit, in words.
    pub reason: String,
}

/// The sizes and settings of a model built like Llama.
#[derive(Debug, Clone, PartialEq)]
pub struct LlamaShape {
    /// The number of tokens of the vocabulary.
    pub vocab: usize,
    /// The number of features per position.
    pub width: usize,
    /// The number of layers.
    pub layers: usize,
    /// The number of query heads.
    pub heads: usize,
    /// The number of key and value heads; it divides `heads`.
    pub kv_heads: usize,
    /// The width inside the feed-forward part.
    pub hidden: usize,
    /// The longest sequence the model takes.
    pub context: usize,
    /// The base of the rotary positions.
    pub theta: f64,
    /// The small number every RMSNorm adds before it divides.
    pub epsilon: f64,
    /// Whether the output head uses the table of the embedding.
    pub tied: bool,
    /// Whether the projections of queries, keys and values add a bias, as in Qwen2. The
    /// output projection has none either way.
    pub attention_bias: bool,
}

/// The base of the angles of the rotary positions where a file states none.
const DEFAULT_BASE: f64 = 10_000.0;

/// The base of the angles of the rotary positions `config` states: as `rope_theta`, or in
/// `rope_parameters` as newer files have it. A scaling or a setting in there that is not
/// computed is refused, and so are two places that state different bases.
fn rotary_base(config: &Value) -> Result<f64, LlamaConfigError> {
    let refused = |reason: String| LlamaConfigError { reason };
    let stated = |holder: &Value| match holder.get("rope_theta") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|value| value.is_finite() && *value > 0.0)
            .map(Some)
            .ok_or_else(|| refused("\"rope_theta\" is not a positive number".to_owned())),
    };
    let alone = stated(config)?;
    let parameters = match config.get("rope_parameters") {
        None | Some(Value::Null) => return Ok(alone.unwrap_or(DEFAULT_BASE)),
        Some(parameters) => parameters,
    };
    let settings = parameters
        .as_object()
        .ok_or_else(|| refused("\"rope_parameters\" is not a list of settings".to_owned()))?;
    for (name, value) in settings.iter().filter(|(_, value)| !value.is_null()) {
        match name.as_str() {
            "rope_theta" => {}
            "rope_type" | "type" if value.as_str() == Some("default") => {}
            "rope_type" | "type" => {
                return Err(refused(format!(
                    "the rotary positions are scaled (\"{name}\" is {value} in \
                     \"rope_parameters\"), which is not built"
                )));
            }
            _ => {
                return Err(refused(format!(
                    "\"rope_parameters\" holds the setting \"{name}\", which is not built"
                )));
            }
        }
    }
    match (alone, stated(parameters)?) {
        (Some(alone), Some(inside)) if alone != inside => Err(refused(format!(
            "the base of the rotary positions is {alone} as \"rope_theta\" and {inside} in \
             \"rope_parameters\""
        ))),
        (alone, inside) => Ok(alone.or(inside).unwrap_or(DEFAULT_BASE)),
    }
}

impl LlamaShape {
    /// The shape of SmolLM2-135M, as its published configuration states it.
    pub fn smollm2_135m() -> Self {
        Self {
            vocab: 49_152,
            width: 576,
            layers: 30,
            heads: 9,
            kv_heads: 3,
            hidden: 1_536,
            context: 8_192,
            theta: 100_000.0,
            epsilon: 1e-5,
            tied: true,
            attention_bias: false,
        }
    }

    /// The shape a configuration file of the format of the transformers library describes
    /// (`config.json`), for the model types `llama` and `qwen2`. Settings this engine does
    /// not compute, such as a scaled rotation or another activation, are refused rather
    /// than ignored.
    pub fn from_config(config: &Value) -> Result<Self, LlamaConfigError> {
        let refused = |reason: String| LlamaConfigError { reason };
        let size = |key: &str| -> Result<usize, LlamaConfigError> {
            config
                .get(key)
                .and_then(Value::as_u64)
                .and_then(|value| usize::try_from(value).ok())
                .filter(|value| *value > 0)
                .ok_or_else(|| refused(format!("\"{key}\" is not a positive whole number")))
        };
        let number = |key: &str, default: f64| -> Result<f64, LlamaConfigError> {
            match config.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(value) => value
                    .as_f64()
                    .filter(|value| value.is_finite() && *value > 0.0)
                    .ok_or_else(|| refused(format!("\"{key}\" is not a positive number"))),
            }
        };
        let switch = |key: &str, default: bool| -> Result<bool, LlamaConfigError> {
            match config.get(key) {
                None | Some(Value::Null) => Ok(default),
                Some(value) => value
                    .as_bool()
                    .ok_or_else(|| refused(format!("\"{key}\" is not true or false"))),
            }
        };
        let model_type = config.get("model_type").and_then(Value::as_str);
        let qwen = match model_type {
            Some("llama") => false,
            Some("qwen2") => true,
            other => {
                return Err(refused(format!(
                    "the model type is {other:?}; \"llama\" and \"qwen2\" are built"
                )));
            }
        };
        let activation = config.get("hidden_act").and_then(Value::as_str);
        if activation != Some("silu") {
            return Err(refused(format!(
                "the activation is {activation:?}; only \"silu\" is built"
            )));
        }
        if !matches!(config.get("rope_scaling"), None | Some(Value::Null)) {
            return Err(refused(
                "the rotary positions are scaled (\"rope_scaling\"), which is not built".to_owned(),
            ));
        }
        if switch("rope_interleaved", false)? {
            return Err(refused(
                "the rotary positions pair neighbouring features (\"rope_interleaved\"); the \
                 two halves of a head are paired here"
                    .to_owned(),
            ));
        }
        if switch("mlp_bias", false)? {
            return Err(refused(
                "the feed-forward part adds a bias (\"mlp_bias\"), which is not built".to_owned(),
            ));
        }
        // The transformers library gives a Llama model with "attention_bias" a bias on all
        // four projections, the output projection included; Qwen2 has one on queries, keys
        // and values only, whatever the setting says.
        if !qwen && switch("attention_bias", false)? {
            return Err(refused(
                "the projections add a bias (\"attention_bias\"), the output projection \
                 (\"o_proj\") included, which is not built"
                    .to_owned(),
            ));
        }
        if switch("use_sliding_window", false)? {
            return Err(refused(
                "attention looks at a sliding window (\"use_sliding_window\"), which is not built"
                    .to_owned(),
            ));
        }
        let heads = size("num_attention_heads")?;
        let shape = Self {
            vocab: size("vocab_size")?,
            width: size("hidden_size")?,
            layers: size("num_hidden_layers")?,
            heads,
            kv_heads: match config.get("num_key_value_heads") {
                None | Some(Value::Null) => heads,
                Some(_) => size("num_key_value_heads")?,
            },
            hidden: size("intermediate_size")?,
            context: size("max_position_embeddings")?,
            theta: rotary_base(config)?,
            epsilon: number("rms_norm_eps", 1e-6)?,
            tied: switch("tie_word_embeddings", false)?,
            attention_bias: qwen,
        };
        if let Some(head_dim) = config.get("head_dim").filter(|value| !value.is_null()) {
            let stated = head_dim
                .as_u64()
                .and_then(|value| usize::try_from(value).ok());
            if stated != Some(shape.width / shape.heads) {
                return Err(refused(format!(
                    "\"head_dim\" is {head_dim}, not the width {} divided by the {} heads",
                    shape.width, shape.heads
                )));
            }
        }
        shape.check()?;
        Ok(shape)
    }

    /// Requires the sizes to fit together.
    pub fn check(&self) -> Result<(), LlamaConfigError> {
        let refused = |reason: String| Err(LlamaConfigError { reason });
        let sizes = [
            self.vocab,
            self.width,
            self.layers,
            self.heads,
            self.kv_heads,
            self.hidden,
            self.context,
        ];
        if sizes.contains(&0) {
            return refused("every size has to be at least 1".to_owned());
        }
        if !self.width.is_multiple_of(self.heads) {
            return refused(format!(
                "the width {} is not a multiple of the {} heads",
                self.width, self.heads
            ));
        }
        if !(self.width / self.heads).is_multiple_of(2) {
            return refused(format!(
                "a head has {} features; rotary positions need an even number",
                self.width / self.heads
            ));
        }
        if !self.heads.is_multiple_of(self.kv_heads) {
            return refused(format!(
                "the {} heads are not a multiple of the {} key and value heads",
                self.heads, self.kv_heads
            ));
        }
        let positive = |value: f64| value.is_finite() && value > 0.0;
        if !positive(self.theta) || !positive(self.epsilon) {
            return refused("theta and epsilon have to be positive numbers".to_owned());
        }
        // The rotary positions compute with the base as a 32-bit number, which has to be at
        // least 1 and finite.
        let theta = self.theta as f32;
        if !(theta.is_finite() && theta >= 1.0) {
            return refused(format!(
                "theta is {}; it has to be at least 1 and finite as a 32-bit number",
                self.theta
            ));
        }
        Ok(())
    }

    /// The number of trainable numbers of the model: refused for sizes that do not fit
    /// together (see [`LlamaShape::check`]) and for a count past `u64::MAX`.
    pub fn parameter_count(&self) -> Result<u64, LlamaConfigError> {
        self.check()?;
        let too_many = || LlamaConfigError {
            reason: "the model has more trainable numbers than a 64-bit count holds".to_owned(),
        };
        let wide = |count: usize| u64::try_from(count).map_err(|_| too_many());
        let product = |factors: &[u64]| {
            factors
                .iter()
                .try_fold(1_u64, |product, factor| product.checked_mul(*factor))
                .ok_or_else(too_many)
        };
        let total = |terms: &[u64]| {
            terms
                .iter()
                .try_fold(0_u64, |total, term| total.checked_add(*term))
                .ok_or_else(too_many)
        };
        let (width, hidden) = (wide(self.width)?, wide(self.hidden)?);
        // `check` made sure that the heads divide the width.
        let shared = product(&[width / wide(self.heads)?, wide(self.kv_heads)?])?;
        let biases = if self.attention_bias {
            total(&[width, product(&[2, shared])?])?
        } else {
            0
        };
        let attention = total(&[
            product(&[2, width, width])?,
            product(&[2, width, shared])?,
            biases,
        ])?;
        let layer = total(&[
            attention,
            product(&[3, width, hidden])?,
            product(&[2, width])?,
        ])?;
        let table = product(&[wide(self.vocab)?, width])?;
        let head = if self.tied { 0 } else { table };
        total(&[table, product(&[wide(self.layers)?, layer])?, width, head])
    }

    /// The graph of the model: token ids in, a score for every token of the vocabulary at
    /// every position out.
    ///
    /// The nodes are `ids`, `embed`, per layer `l<i>_norm1`, `l<i>_attn`, `l<i>_res1`,
    /// `l<i>_norm2`, `l<i>_mlp`, `l<i>_res2` with `i` counted from 0, then `norm` and
    /// `head`.
    pub fn graph(&self) -> Result<Graph, LlamaConfigError> {
        self.check()?;
        let wired = |node: &str, port: &str| json!({ "node": node, "port": port });
        let int = |value: usize| json!(value);
        let mut nodes = vec![
            json!({ "id": "ids", "block": "std.input_ids",
                    "params": { "vocab": int(self.vocab), "context": int(self.context) } }),
            json!({ "id": "embed",
                    "block": if self.tied { "std.tied_embedding" } else { "std.embedding" },
                    "inputs": { "x": wired("ids", "out") },
                    "params": { "vocab": int(self.vocab), "width": int(self.width) } }),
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
                        "params": { "heads": int(self.heads), "kv_heads": int(self.kv_heads),
                                    "theta": self.theta, "bias": self.attention_bias } }),
                json!({ "id": name("res1"), "block": "std.add",
                        "inputs": { "a": wired(&stream, "out"), "b": wired(&name("attn"), "out") } }),
                json!({ "id": name("norm2"), "block": "std.rmsnorm",
                        "inputs": { "x": wired(&name("res1"), "out") },
                        "params": { "epsilon": self.epsilon } }),
                json!({ "id": name("mlp"), "block": "std.swiglu",
                        "inputs": { "x": wired(&name("norm2"), "out") },
                        "params": { "hidden": int(self.hidden) } }),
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
                    "params": { "width": int(self.vocab), "bias": false } })
        });
        let graph = json!({
            "schema_version": 1,
            "name": "llama",
            "nodes": nodes,
            "outputs": [wired("head", "out")],
        });
        Graph::from_value(graph).map_err(|error| LlamaConfigError {
            reason: format!("the graph could not be written: {error}"),
        })
    }

    /// Where every tensor of a published model of this shape goes in [`LlamaShape::graph`],
    /// under the names of the transformers library. Every matrix of a linear layer is
    /// stored there as `[outputs, inputs]` and transposed on the way in; the table of the
    /// embedding and the gains of the norms are stored as the model holds them.
    pub fn weight_plan(&self) -> WeightPlan {
        let mut bindings = vec![WeightBinding::new(
            "model.embed_tokens.weight",
            "embed/weight",
            WeightLayout::Model,
        )];
        for layer in 0..self.layers {
            let published = |part: &str| format!("model.layers.{layer}.{part}");
            let node = |part: &str, name: &str| format!("l{layer}_{part}/{name}");
            let mut bind = |source: &str, parameter: String, layout| {
                bindings.push(WeightBinding::new(&published(source), &parameter, layout));
            };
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
        bindings.push(WeightBinding::new(
            "model.norm.weight",
            "norm/gain",
            WeightLayout::Model,
        ));
        if !self.tied {
            bindings.push(WeightBinding::new(
                "lm_head.weight",
                "head/weight",
                WeightLayout::Transposed,
            ));
        }
        WeightPlan {
            bindings,
            keep_initial: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LlamaShape;
    use serde_json::json;

    #[test]
    fn smollm2_has_its_published_number_of_parameters() {
        // 134,515,008 trainable numbers, the table of the embedding counted once.
        assert_eq!(
            LlamaShape::smollm2_135m().parameter_count(),
            Ok(134_515_008)
        );
    }

    #[test]
    fn the_configuration_of_smollm2_gives_its_shape() {
        let config = json!({
            "model_type": "llama", "hidden_act": "silu", "hidden_size": 576,
            "intermediate_size": 1536, "num_hidden_layers": 30, "num_attention_heads": 9,
            "num_key_value_heads": 3, "vocab_size": 49152, "max_position_embeddings": 8192,
            "rope_theta": 100000.0, "rms_norm_eps": 1e-5, "tie_word_embeddings": true,
            "rope_scaling": null, "attention_bias": false, "mlp_bias": false, "head_dim": 64
        });
        assert_eq!(
            LlamaShape::from_config(&config),
            Ok(LlamaShape::smollm2_135m())
        );
        let mut scaled = config.clone();
        scaled["rope_scaling"] = json!({ "rope_type": "llama3", "factor": 8.0 });
        assert!(LlamaShape::from_config(&scaled).is_err());
        let mut gelu = config.clone();
        gelu["hidden_act"] = json!("gelu");
        assert!(LlamaShape::from_config(&gelu).is_err());
        let mut uneven = config;
        uneven["num_key_value_heads"] = json!(4);
        assert!(LlamaShape::from_config(&uneven).is_err());
    }

    /// A configuration of the given model type with a small shape.
    fn small(model_type: &str) -> serde_json::Value {
        json!({
            "model_type": model_type, "hidden_act": "silu", "hidden_size": 64,
            "intermediate_size": 96, "num_hidden_layers": 2, "num_attention_heads": 4,
            "num_key_value_heads": 2, "vocab_size": 100, "max_position_embeddings": 32,
        })
    }

    #[test]
    fn a_bias_is_built_exactly_where_the_format_puts_one() {
        // In the format of the transformers library a Llama model with "attention_bias"
        // adds a bias to all four projections, the output projection included; the output
        // projection here has none, so such a model is refused, not built without it.
        let mut config = small("llama");
        config["attention_bias"] = json!(true);
        let error = LlamaShape::from_config(&config).unwrap_err();
        assert!(error.reason.contains("o_proj"), "{error}");
        // Without it, or with it switched off, there is no bias anywhere.
        for stated in [None, Some(json!(false)), Some(json!(null))] {
            let mut config = small("llama");
            if let Some(stated) = stated {
                config["attention_bias"] = stated;
            }
            let shape = LlamaShape::from_config(&config).unwrap();
            assert!(!shape.attention_bias);
            assert!(
                shape
                    .weight_plan()
                    .bindings
                    .iter()
                    .all(|binding| !binding.source.ends_with(".bias"))
            );
        }
        // Qwen2 adds a bias to queries, keys and values and none to the output projection,
        // whatever "attention_bias" says: the library does not read it for this type.
        for stated in [None, Some(json!(true)), Some(json!(false))] {
            let mut config = small("qwen2");
            if let Some(stated) = stated {
                config["attention_bias"] = stated;
            }
            let shape = LlamaShape::from_config(&config).unwrap();
            assert!(shape.attention_bias);
            let biases: Vec<String> = shape
                .weight_plan()
                .bindings
                .iter()
                .filter(|binding| binding.source.ends_with(".bias"))
                .map(|binding| binding.source.clone())
                .collect();
            assert_eq!(biases.len(), 2 * 3);
            assert!(biases.iter().all(|name| !name.contains("o_proj")));
        }
    }

    #[test]
    fn the_count_of_a_shape_that_does_not_fit_together_or_overflows_is_refused() {
        let smollm2 = LlamaShape::smollm2_135m;
        // Sizes that do not fit together: refused as `check` refuses them, no panic.
        for shape in [
            LlamaShape {
                heads: 0,
                ..smollm2()
            },
            LlamaShape {
                kv_heads: 0,
                ..smollm2()
            },
            LlamaShape {
                width: 0,
                ..smollm2()
            },
            LlamaShape {
                heads: 7,
                ..smollm2()
            },
            LlamaShape {
                kv_heads: 2,
                ..smollm2()
            },
            LlamaShape {
                theta: 0.5,
                ..smollm2()
            },
        ] {
            assert!(shape.check().is_err(), "{shape:?}");
            assert_eq!(shape.parameter_count(), Err(shape.check().unwrap_err()));
        }
        // Counts past 64 bits: refused, no wrap and no panic.
        let huge = 1_usize << 40;
        for shape in [
            LlamaShape {
                vocab: usize::MAX,
                ..smollm2()
            },
            LlamaShape {
                hidden: huge,
                layers: huge,
                ..smollm2()
            },
            LlamaShape {
                width: 1 << 34,
                heads: 1 << 33,
                kv_heads: 1 << 33,
                ..smollm2()
            },
        ] {
            let error = shape.parameter_count().unwrap_err();
            assert!(error.reason.contains("64-bit"), "{shape:?}: {error}");
        }
        // Up to the edge of 64 bits the count is exact: the table alone of a vocabulary of
        // 2^54 tokens of width 576 takes 576 * 2^54 numbers.
        let edge = LlamaShape {
            vocab: 1 << 54,
            layers: 1,
            ..smollm2()
        };
        let rest = smollm2().parameter_count().unwrap() - 49_152 * 576;
        let per_layer = (rest - 576) / 30;
        assert_eq!(
            edge.parameter_count(),
            Ok(576 * (1_u64 << 54) + per_layer + 576)
        );
    }

    #[test]
    fn every_published_tensor_has_one_place() {
        for (tied, attention_bias) in [(true, false), (false, true)] {
            let shape = LlamaShape {
                layers: 2,
                tied,
                attention_bias,
                ..LlamaShape::smollm2_135m()
            };
            let plan = shape.weight_plan();
            let per_layer = 9 + if attention_bias { 3 } else { 0 };
            let expected = 1 + 2 * per_layer + 1 + usize::from(!tied);
            assert_eq!(plan.bindings.len(), expected);
            let mut sources: Vec<&str> = plan
                .bindings
                .iter()
                .map(|binding| binding.source.as_str())
                .collect();
            sources.sort_unstable();
            sources.dedup();
            assert_eq!(sources.len(), expected);
        }
    }
}
