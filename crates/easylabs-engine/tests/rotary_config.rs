//! The base and the scaling of the rotary positions, wherever a `config.json` states them:
//! each is read as stated or refused, never replaced by a default without a word.

use easylabs_engine::LlamaShape;
use serde_json::{Value, json};

/// A model of the given type with heads of 64 features and no word on its rotary positions.
fn config(model_type: &str) -> Value {
    json!({
        "model_type": model_type, "hidden_act": "silu", "hidden_size": 576,
        "intermediate_size": 1536, "num_hidden_layers": 2, "num_attention_heads": 9,
        "num_key_value_heads": 3, "vocab_size": 256, "max_position_embeddings": 2048,
        "rms_norm_eps": 1e-5, "tie_word_embeddings": true
    })
}

/// The angle by which the pair `pair` of a head of 64 features is turned at `position`.
fn angle(theta: f64, pair: i32, position: i32) -> f64 {
    f64::from(position) * theta.powf(-2.0 * f64::from(pair) / 64.0)
}

/// Newer files keep the base in `rope_parameters`, and a model built with another base
/// turns its queries and keys by other angles than it was trained with.
#[test]
fn a_base_stated_in_rope_parameters_is_read_or_refused() {
    // By hand for the pair 16, whose exponent is 2 * 16 / 64 = 0.5, at position 1000:
    // 1000 / sqrt(1e5) = 3.1623 with the stated base, 1000 / sqrt(1e4) = 10 with the default.
    assert!((angle(100_000.0, 16, 1000) - 3.1623).abs() < 1e-4);
    assert!((angle(10_000.0, 16, 1000) - 10.0).abs() < 1e-9);
    for model_type in ["llama", "qwen2"] {
        let mut config = config(model_type);
        config["rope_parameters"] = json!({ "rope_type": "default", "rope_theta": 100_000.0 });
        if let Ok(shape) = LlamaShape::from_config(&config) {
            let turned = angle(shape.theta, 16, 1000);
            assert!(
                (turned - 3.1623).abs() < 1e-4,
                "{model_type}: built with the base {} instead of 100000, so the pair 16 is \
                 turned by {turned} instead of 3.1623 at position 1000",
                shape.theta
            );
        }
    }
}

/// A scaled rotation is not built, so it is refused under its newer name as under
/// `rope_scaling`.
#[test]
fn a_scaling_stated_in_rope_parameters_is_refused() {
    for parameters in [
        json!({ "rope_type": "llama3", "rope_theta": 500_000.0, "factor": 8.0,
                "low_freq_factor": 1.0, "high_freq_factor": 4.0,
                "original_max_position_embeddings": 8192 }),
        json!({ "rope_type": "linear", "rope_theta": 10_000.0, "factor": 2.0 }),
    ] {
        let mut config = config("llama");
        // The base is stated at the top level too, so only the scaling can be the reason.
        config["rope_theta"] = parameters["rope_theta"].clone();
        config["rope_parameters"] = parameters.clone();
        let built = LlamaShape::from_config(&config);
        assert!(built.is_err(), "{parameters} was built as {built:?}");
    }
}

/// Two places that state different bases leave open which one the model was trained with.
#[test]
fn two_different_bases_are_refused() {
    let mut config = config("llama");
    config["rope_theta"] = json!(10_000.0);
    config["rope_parameters"] = json!({ "rope_type": "default", "rope_theta": 100_000.0 });
    let built = LlamaShape::from_config(&config);
    assert!(built.is_err(), "built as {built:?}");
}

/// The older form and a file that states the same base twice stay readable.
#[test]
fn a_base_stated_at_the_top_level_is_read() {
    let mut config = config("llama");
    config["rope_theta"] = json!(100_000.0);
    assert_eq!(LlamaShape::from_config(&config).unwrap().theta, 100_000.0);
    config["rope_parameters"] = json!({ "rope_type": "default", "rope_theta": 100_000.0 });
    assert_eq!(LlamaShape::from_config(&config).unwrap().theta, 100_000.0);
}

/// What may stand in `rope_parameters` beside the base is known: a setting nobody computes is
/// refused by its name, and a description that says nothing about a scaling states none.
#[test]
fn only_settings_that_are_computed_may_stand_beside_the_base() {
    let built = |parameters: Value| {
        let mut config = config("qwen2");
        config["rope_parameters"] = parameters;
        LlamaShape::from_config(&config)
    };
    for plain in [
        json!({ "rope_theta": 500_000.0 }),
        json!({ "type": "default", "rope_theta": 500_000.0 }),
        json!({ "rope_type": "default", "rope_theta": 500_000.0, "factor": null }),
    ] {
        assert_eq!(built(plain.clone()).unwrap().theta, 500_000.0, "{plain}");
    }
    for (parameters, named) in [
        (
            json!({ "rope_type": "default", "rope_theta": 500_000.0, "partial_rotary_factor": 0.5 }),
            "partial_rotary_factor",
        ),
        (
            json!({ "rope_type": "yarn", "rope_theta": 500_000.0 }),
            "yarn",
        ),
        (
            json!({ "rope_type": "default", "rope_theta": -1.0 }),
            "rope_theta",
        ),
        (
            json!({ "rope_type": "default", "rope_theta": "many" }),
            "rope_theta",
        ),
        (
            json!({ "full_attention": { "rope_type": "default", "rope_theta": 500_000.0 } }),
            "full_attention",
        ),
        (json!([500_000.0]), "rope_parameters"),
    ] {
        let refused = built(parameters.clone()).unwrap_err().to_string();
        assert!(refused.contains(named), "{parameters}: {refused}");
    }
}

/// A file that states no base anywhere means the default of the format.
#[test]
fn a_file_without_a_base_means_the_default_of_the_format() {
    for parameters in [Value::Null, json!({ "rope_type": "default" })] {
        let mut config = config("llama");
        config["rope_parameters"] = parameters;
        assert_eq!(LlamaShape::from_config(&config).unwrap().theta, 10_000.0);
    }
}
