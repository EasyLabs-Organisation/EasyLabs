//! Recognising an architecture from the names and shapes of the tensors, only where they
//! leave no doubt.

use crate::Header;
use serde::Serialize;
use std::collections::BTreeMap;

/// The architecture of a weight file, as far as the names and shapes of its tensors tell it
/// for certain. Anything that does not match a known scheme completely is `Unknown`;
/// nothing is guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Architecture {
    /// A decoder-only transformer whose tensors are named the way the `transformers`
    /// library names Llama-style models (Llama, SmolLM2, Qwen2, Mistral and others):
    /// `model.embed_tokens.weight`, `model.norm.weight`, an optional `lm_head.weight`, and
    /// for every layer `model.layers.<n>.` with `input_layernorm`, `post_attention_layernorm`,
    /// `self_attn.{q,k,v,o}_proj` and `mlp.{gate,up,down}_proj`.
    ///
    /// Recognised only if every layer from 0 on has all of these, the file holds no other
    /// tensor than optional attention biases, `q_norm`/`k_norm` and `rotary_emb.inv_freq` of
    /// layers that are there, and all shapes agree: no axis is empty, keys and values have
    /// the same rows and the queries a whole multiple of them, the output projection takes
    /// the queries back to the width, every bias is as long as the rows of its projection,
    /// the norms of the heads divide those rows, and every layer has the shapes of the
    /// first. The names do not tell which of these models it is, nor the number of
    /// attention heads, so neither is stated.
    LlamaStyleDecoder {
        /// The number of layers.
        layers: u64,
        /// The rows of the embedding: the size of the vocabulary.
        vocab_size: u64,
        /// The width of the model.
        hidden_size: u64,
        /// The inner width of the feed-forward part.
        intermediate_size: u64,
        /// Whether the output reuses the embedding, inferred from the missing
        /// `lm_head.weight`. This is a hint, not a fact of the file: whether the model really
        /// ties the two is written in its configuration, which a weight file does not hold.
        tied_embeddings: bool,
    },
    /// No known scheme matches completely.
    Unknown,
}

/// The tensors every layer of a Llama-style decoder has, after `model.layers.<n>.`.
const REQUIRED: [&str; 9] = [
    "input_layernorm.weight",
    "post_attention_layernorm.weight",
    "self_attn.q_proj.weight",
    "self_attn.k_proj.weight",
    "self_attn.v_proj.weight",
    "self_attn.o_proj.weight",
    "mlp.gate_proj.weight",
    "mlp.up_proj.weight",
    "mlp.down_proj.weight",
];

/// The tensors a layer may have in addition; each has one axis.
const OPTIONAL: [&str; 6] = [
    "self_attn.q_proj.bias",
    "self_attn.k_proj.bias",
    "self_attn.v_proj.bias",
    "self_attn.q_norm.weight",
    "self_attn.k_norm.weight",
    "self_attn.rotary_emb.inv_freq",
];

/// The architecture of the file whose header is `header`.
pub(crate) fn recognise(header: &Header) -> Architecture {
    llama_style(header).unwrap_or(Architecture::Unknown)
}

fn llama_style(header: &Header) -> Option<Architecture> {
    let shape = |name: &str| header.tensor(name).map(|tensor| tensor.shape());
    let &[vocab_size, hidden_size] = shape("model.embed_tokens.weight")? else {
        return None;
    };
    if vocab_size == 0 || hidden_size == 0 || shape("model.norm.weight")? != [hidden_size] {
        return None;
    }
    let lm_head = shape("lm_head.weight");
    if lm_head.is_some_and(|head| head != [vocab_size, hidden_size]) {
        return None;
    }
    // Which required tensors each layer has, as bits, and the optional ones with their length.
    let mut found: BTreeMap<u64, u16> = BTreeMap::new();
    let mut optional: Vec<(u64, &str, u64)> = Vec::new();
    for tensor in header.tensors() {
        let name = tensor.name();
        if matches!(
            name,
            "model.embed_tokens.weight" | "model.norm.weight" | "lm_head.weight"
        ) {
            continue;
        }
        let (layer, part) = layer_part(name)?;
        if let Some(bit) = REQUIRED.iter().position(|required| *required == part) {
            *found.entry(layer).or_default() |= 1 << bit;
        } else if let (true, &[length]) = (OPTIONAL.contains(&part), tensor.shape()) {
            optional.push((layer, part, length));
        } else {
            return None;
        }
    }
    let layers = found.len() as u64;
    let complete = (1u16 << REQUIRED.len()) - 1;
    let numbered = found.keys().copied().eq(0..layers);
    if layers == 0 || !numbered || found.values().any(|&bits| bits != complete) {
        return None;
    }
    let &[intermediate_size, width] = shape("model.layers.0.mlp.gate_proj.weight")? else {
        return None;
    };
    if width != hidden_size || intermediate_size == 0 {
        return None;
    }
    // Every layer has the attention of the first and the same norms and feed-forward part.
    let attention = |layer: u64| attention_rows(header, layer, hidden_size);
    let (query_rows, key_rows) = attention(0)?;
    for layer in 0..layers {
        let of = |part: &str| shape(&format!("model.layers.{layer}.{part}"));
        let fits = attention(layer)? == (query_rows, key_rows)
            && of("input_layernorm.weight")? == [hidden_size]
            && of("post_attention_layernorm.weight")? == [hidden_size]
            && of("mlp.gate_proj.weight")? == [intermediate_size, hidden_size]
            && of("mlp.up_proj.weight")? == [intermediate_size, hidden_size]
            && of("mlp.down_proj.weight")? == [hidden_size, intermediate_size];
        if !fits {
            return None;
        }
    }
    // Every optional tensor belongs to a layer that is there and fits its projections.
    for (layer, part, length) in optional {
        let fits = layer < layers
            && length > 0
            && match part {
                "self_attn.q_proj.bias" => length == query_rows,
                "self_attn.k_proj.bias" | "self_attn.v_proj.bias" => length == key_rows,
                "self_attn.q_norm.weight" => query_rows % length == 0,
                "self_attn.k_norm.weight" => key_rows % length == 0,
                _ => true,
            };
        if !fits {
            return None;
        }
    }
    Some(Architecture::LlamaStyleDecoder {
        layers,
        vocab_size,
        hidden_size,
        intermediate_size,
        tied_embeddings: lm_head.is_none(),
    })
}

/// The rows of the queries and of the keys in layer `layer`, if its four attention
/// projections fit together: queries, keys and values read the width of the model, keys and
/// values have the same rows, the queries a whole multiple of them, and the output turns the
/// queries back into the width. No axis is empty.
fn attention_rows(header: &Header, layer: u64, hidden_size: u64) -> Option<(u64, u64)> {
    let shape = |part: &str| {
        header
            .tensor(&format!("model.layers.{layer}.self_attn.{part}.weight"))
            .map(|tensor| tensor.shape())
    };
    let rows = |part: &str| match shape(part)? {
        &[rows, columns] if columns == hidden_size && rows > 0 => Some(rows),
        _ => None,
    };
    let (queries, keys) = (rows("q_proj")?, rows("k_proj")?);
    let fits = rows("v_proj")? == keys
        && queries % keys == 0
        && shape("o_proj")? == [hidden_size, queries];
    fits.then_some((queries, keys))
}

/// The layer number and the rest of a name `model.layers.<n>.<rest>`. The number is written
/// without leading zeros, as the scheme writes it.
fn layer_part(name: &str) -> Option<(u64, &str)> {
    let (number, part) = name.strip_prefix("model.layers.")?.split_once('.')?;
    let plain = !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && (number == "0" || !number.starts_with('0'));
    if plain {
        Some((number.parse().ok()?, part))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::layer_part;

    #[test]
    fn layer_numbers_are_read_strictly() {
        assert_eq!(
            layer_part("model.layers.12.mlp.up_proj.weight"),
            Some((12, "mlp.up_proj.weight"))
        );
        assert_eq!(layer_part("model.layers.0.x"), Some((0, "x")));
        for name in [
            "model.layers.01.x",
            "model.layers.-1.x",
            "model.layers..x",
            "model.layers.1",
            "layers.1.x",
            "model.layers.99999999999999999999.x",
        ] {
            assert_eq!(layer_part(name), None, "{name}");
        }
    }
}
