//! The overview for the user interface: parameters, bytes per type, layers and the
//! architecture, as far as the names tell it for certain.

mod common;

use common::{header_of, roomy_limits};
use easylabs_weights::{Architecture, Dtype, WeightsBuilder, summarize};

/// A decoder named the way Llama-style models are named, with tiny shapes: vocabulary 10,
/// width 4, inner width 6, `layers` layers.
fn llama_style(layers: u64, extra: &[(&str, Vec<u64>)], skip: &str) -> WeightsBuilder {
    llama_style_without(layers, extra, &[skip])
}

/// The same decoder without the tensors named in `skip`; the `extra` tensors are added
/// whatever their name.
fn llama_style_without(layers: u64, extra: &[(&str, Vec<u64>)], skip: &[&str]) -> WeightsBuilder {
    let mut builder = WeightsBuilder::new();
    let mut put = |name: String, shape: Vec<u64>| {
        let count: u64 = shape.iter().product();
        let data = vec![0u8; count as usize * 2];
        builder.add_raw(name, Dtype::Bf16, shape, data).unwrap();
    };
    let mut add = |name: String, shape: Vec<u64>| {
        if !skip.contains(&name.as_str()) {
            put(name, shape);
        }
    };
    add("model.embed_tokens.weight".into(), vec![10, 4]);
    add("model.norm.weight".into(), vec![4]);
    for layer in 0..layers {
        let p = format!("model.layers.{layer}");
        add(format!("{p}.input_layernorm.weight"), vec![4]);
        add(format!("{p}.post_attention_layernorm.weight"), vec![4]);
        add(format!("{p}.self_attn.q_proj.weight"), vec![4, 4]);
        add(format!("{p}.self_attn.k_proj.weight"), vec![2, 4]);
        add(format!("{p}.self_attn.v_proj.weight"), vec![2, 4]);
        add(format!("{p}.self_attn.o_proj.weight"), vec![4, 4]);
        add(format!("{p}.mlp.gate_proj.weight"), vec![6, 4]);
        add(format!("{p}.mlp.up_proj.weight"), vec![6, 4]);
        add(format!("{p}.mlp.down_proj.weight"), vec![4, 6]);
    }
    for (name, shape) in extra {
        put((*name).to_owned(), shape.clone());
    }
    builder
}

fn summary_of(builder: &WeightsBuilder) -> easylabs_weights::WeightsSummary {
    let bytes = builder.to_bytes(&roomy_limits()).unwrap();
    summarize(&header_of(&bytes, &roomy_limits()).unwrap())
}

#[test]
fn parameters_and_bytes_are_counted_per_dtype() {
    let mut builder = WeightsBuilder::new();
    builder.add_f32("a.weight", vec![2, 3], &[0.0; 6]).unwrap();
    builder.add_f32("a.bias", vec![3], &[0.0; 3]).unwrap();
    builder
        .add_raw("b.weight", Dtype::Bf16, vec![5], vec![0; 10])
        .unwrap();
    builder.add_i64("steps", vec![], &[1]).unwrap();
    let summary = summary_of(&builder);
    assert_eq!(summary.tensor_count, 4);
    assert_eq!(summary.parameter_count, 15);
    assert_eq!(summary.data_bytes, 24 + 12 + 10 + 8);
    let usage: Vec<(Dtype, usize, u64, u64)> = summary
        .by_dtype
        .iter()
        .map(|u| (u.dtype, u.tensors, u.parameters, u.bytes))
        .collect();
    assert_eq!(
        usage,
        [
            (Dtype::Bf16, 1, 5, 10),
            (Dtype::F32, 2, 9, 36),
            (Dtype::I64, 1, 1, 8)
        ]
    );
}

#[test]
fn layers_are_grouped_by_their_number_in_natural_order() {
    let summary = summary_of(&llama_style(12, &[], ""));
    let names: Vec<&str> = summary.layers.iter().map(|l| l.name.as_str()).collect();
    let mut expected = vec!["model.embed_tokens".to_owned()];
    expected.extend((0..12).map(|layer| format!("model.layers.{layer}")));
    expected.push("model.norm".to_owned());
    assert_eq!(names, expected);
    let layer = &summary.layers[1];
    assert_eq!(layer.tensors, 9);
    assert_eq!(layer.parameters, 4 + 4 + 16 + 8 + 8 + 16 + 24 + 24 + 24);
    assert_eq!(layer.bytes, layer.parameters * 2);

    // Names without a number: legacy EasyLabs files number the top level.
    let mut builder = WeightsBuilder::new();
    builder.add_f32("0.weight", vec![1], &[0.0]).unwrap();
    builder.add_f32("2.n.bias", vec![1], &[0.0]).unwrap();
    builder.add_f32("10.f.0.bias", vec![1], &[0.0]).unwrap();
    builder.add_f32("head", vec![1], &[0.0]).unwrap();
    let names: Vec<String> = summary_of(&builder)
        .layers
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert_eq!(names, ["0", "2", "10", "head"]);
}

#[test]
fn a_llama_style_decoder_is_recognised_with_its_sizes() {
    let summary = summary_of(&llama_style(3, &[], ""));
    assert_eq!(
        summary.architecture,
        Architecture::LlamaStyleDecoder {
            layers: 3,
            vocab_size: 10,
            hidden_size: 4,
            intermediate_size: 6,
            tied_embeddings: true,
        }
    );
    let with_head = summary_of(&llama_style(
        2,
        &[
            ("lm_head.weight", vec![10, 4]),
            ("model.layers.0.self_attn.q_proj.bias", vec![4]),
            ("model.layers.1.self_attn.q_proj.bias", vec![4]),
        ],
        "",
    ));
    assert!(matches!(
        with_head.architecture,
        Architecture::LlamaStyleDecoder {
            layers: 2,
            tied_embeddings: false,
            ..
        }
    ));
}

#[test]
fn anything_less_certain_is_unknown() {
    // One tensor of one layer missing.
    let missing = llama_style(3, &[], "model.layers.1.mlp.up_proj.weight");
    assert_eq!(summary_of(&missing).architecture, Architecture::Unknown);
    // A tensor the scheme does not have.
    let extra = llama_style(2, &[("model.layers.0.mlp.experts.0.weight", vec![4])], "");
    assert_eq!(summary_of(&extra).architecture, Architecture::Unknown);
    // A layer number missing in between.
    let gap = llama_style(1, &[("model.layers.2.input_layernorm.weight", vec![4])], "");
    assert_eq!(summary_of(&gap).architecture, Architecture::Unknown);
    // Shapes that do not fit together.
    let wrong = llama_style(1, &[], "model.norm.weight");
    let mut wrong_bytes = wrong;
    wrong_bytes
        .add_raw("model.norm.weight", Dtype::Bf16, vec![5], vec![0; 10])
        .unwrap();
    assert_eq!(summary_of(&wrong_bytes).architecture, Architecture::Unknown);
    // Legacy EasyLabs names.
    let mut legacy = WeightsBuilder::new();
    legacy
        .add_f32("0.weight", vec![16, 48], &[0.0; 768])
        .unwrap();
    assert_eq!(summary_of(&legacy).architecture, Architecture::Unknown);
    // No tensors at all.
    assert_eq!(
        summary_of(&WeightsBuilder::new()).architecture,
        Architecture::Unknown
    );
}

#[test]
fn the_summary_serializes_for_the_interface() {
    let summary = summary_of(&llama_style(1, &[], ""));
    let json = serde_json::to_value(&summary).unwrap();
    assert_eq!(json["architecture"]["kind"], "llama_style_decoder");
    assert_eq!(json["by_dtype"][0]["dtype"], "BF16");
    let unknown = serde_json::to_value(Architecture::Unknown).unwrap();
    assert_eq!(unknown["kind"], "unknown");
}

#[test]
fn every_optional_tensor_belongs_to_a_layer_and_fits_its_shapes() {
    // A one-layer model whose output projection is empty, with a bias for a layer 99 that
    // does not exist.
    let mut probe = WeightsBuilder::new();
    let mut add = |name: String, shape: Vec<u64>| {
        let count: u64 = shape.iter().product();
        probe.add_u8(name, shape, &vec![0; count as usize]).unwrap();
    };
    add("model.embed_tokens.weight".into(), vec![2, 1]);
    add("model.norm.weight".into(), vec![1]);
    add("model.layers.99.self_attn.k_proj.bias".into(), vec![3]);
    for part in [
        "input_layernorm",
        "post_attention_layernorm",
        "self_attn.q_proj",
        "self_attn.k_proj",
        "self_attn.v_proj",
        "self_attn.o_proj",
        "mlp.gate_proj",
        "mlp.up_proj",
        "mlp.down_proj",
    ] {
        let shape = if part.ends_with("norm") {
            vec![1]
        } else if part == "self_attn.o_proj" {
            vec![1, 0]
        } else {
            vec![1, 1]
        };
        add(format!("model.layers.0.{part}.weight"), shape);
    }
    assert_eq!(summary_of(&probe).architecture, Architecture::Unknown);

    let unknown = |extra: &[(&str, Vec<u64>)], skip: &str| {
        summary_of(&llama_style(2, extra, skip)).architecture == Architecture::Unknown
    };
    // A bias of a layer that is not there.
    assert!(unknown(
        &[("model.layers.2.self_attn.k_proj.bias", vec![2])],
        ""
    ));
    // Biases whose length is not the rows of their projection.
    assert!(unknown(
        &[("model.layers.0.self_attn.q_proj.bias", vec![3])],
        ""
    ));
    assert!(unknown(
        &[("model.layers.1.self_attn.k_proj.bias", vec![4])],
        ""
    ));
    assert!(unknown(
        &[("model.layers.0.self_attn.v_proj.bias", vec![0])],
        ""
    ));
    // Keys and values of different heights.
    let v = "model.layers.0.self_attn.v_proj.weight";
    assert!(unknown(&[(v, vec![4, 4])], v));
    // Queries that are not a whole multiple of the keys.
    let q = "model.layers.0.self_attn.q_proj.weight";
    assert!(unknown(&[(q, vec![3, 4])], q));
    // An output projection whose input is not the queries.
    let o = "model.layers.1.self_attn.o_proj.weight";
    assert!(unknown(&[(o, vec![4, 2])], o));
    assert!(unknown(&[(o, vec![4, 0])], o));
    // Layers that differ: the second has wider keys and values.
    let k = "model.layers.1.self_attn.k_proj.weight";
    let v1 = "model.layers.1.self_attn.v_proj.weight";
    let wider = llama_style_without(2, &[(k, vec![4, 4]), (v1, vec![4, 4])], &[k, v1]);
    assert_eq!(summary_of(&wider).architecture, Architecture::Unknown);
    // Norms of the heads that do not divide the rows, an empty rotary table.
    assert!(unknown(
        &[("model.layers.0.self_attn.q_norm.weight", vec![3])],
        ""
    ));
    assert!(unknown(
        &[("model.layers.0.self_attn.k_norm.weight", vec![4])],
        ""
    ));
    assert!(unknown(
        &[("model.layers.0.self_attn.rotary_emb.inv_freq", vec![0])],
        ""
    ));

    // All of them fitting together is still recognised.
    let mut fitting = Vec::new();
    for layer in 0..2 {
        let p = format!("model.layers.{layer}.self_attn");
        fitting.push((format!("{p}.q_proj.bias"), vec![4]));
        fitting.push((format!("{p}.k_proj.bias"), vec![2]));
        fitting.push((format!("{p}.v_proj.bias"), vec![2]));
        fitting.push((format!("{p}.q_norm.weight"), vec![2]));
        fitting.push((format!("{p}.k_norm.weight"), vec![2]));
        fitting.push((format!("{p}.rotary_emb.inv_freq"), vec![1]));
    }
    let fitting: Vec<(&str, Vec<u64>)> = fitting
        .iter()
        .map(|(name, shape)| (name.as_str(), shape.clone()))
        .collect();
    assert!(matches!(
        summary_of(&llama_style(2, &fitting, "")).architecture,
        Architecture::LlamaStyleDecoder { layers: 2, .. }
    ));
}
