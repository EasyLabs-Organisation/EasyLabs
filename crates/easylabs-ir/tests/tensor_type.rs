//! The type of a tensor: element type and shape.

use easylabs_ir::{DType, Dim, ParamValue, TensorType};

fn token_embeddings() -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![
            Dim::Symbol("batch".into()),
            Dim::Symbol("seq".into()),
            Dim::Fixed(32),
        ],
    }
}

#[test]
fn a_tensor_type_is_written_as_names_and_sizes() {
    let json = serde_json::to_string(&token_embeddings()).unwrap();
    assert_eq!(json, r#"{"dtype":"f32","shape":["batch","seq",32]}"#);
    let back: TensorType = serde_json::from_str(&json).unwrap();
    assert_eq!(back, token_embeddings());
}

#[test]
fn every_element_type_has_its_name() {
    for (dtype, name) in [
        (DType::F32, "f32"),
        (DType::I64, "i64"),
        (DType::Bool, "bool"),
    ] {
        assert_eq!(
            serde_json::to_string(&dtype).unwrap(),
            format!("\"{name}\"")
        );
        assert_eq!(dtype.to_string(), name);
        let back: DType = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        assert_eq!(back, dtype);
    }
    assert!(serde_json::from_str::<DType>("\"f64\"").is_err());
}

#[test]
fn a_tensor_type_reads_like_a_signature() {
    assert_eq!(token_embeddings().to_string(), "f32[batch, seq, 32]");
    let scalar = TensorType {
        dtype: DType::I64,
        shape: Vec::new(),
    };
    assert_eq!(scalar.to_string(), "i64[]");
    assert_eq!(scalar.rank(), 0);
    assert_eq!(token_embeddings().rank(), 3);
}

#[test]
fn a_shape_is_fixed_only_without_symbols() {
    assert!(!token_embeddings().is_fixed());
    let fixed = TensorType {
        dtype: DType::Bool,
        shape: vec![Dim::Fixed(2), Dim::Fixed(0)],
    };
    assert!(fixed.is_fixed());
}

#[test]
fn a_dimension_that_is_neither_a_size_nor_a_name_is_refused() {
    for text in [
        "-1",
        "1.5",
        "true",
        "null",
        "[]",
        "\"\"",
        "\" batch\"",
        "\"1st\"",
        "\"a b\"",
        "99999999999999999999999999",
    ] {
        assert!(serde_json::from_str::<Dim>(text).is_err(), "{text}");
    }
    assert_eq!(serde_json::from_str::<Dim>("0").unwrap(), Dim::Fixed(0));
    assert_eq!(
        serde_json::from_str::<Dim>("\"batch_size\"").unwrap(),
        Dim::Symbol("batch_size".into())
    );
}

#[test]
fn an_unknown_field_of_a_tensor_type_is_refused() {
    let text = r#"{"dtype":"f32","shape":[],"device":"cpu"}"#;
    let error = serde_json::from_str::<TensorType>(text).unwrap_err();
    assert!(error.to_string().contains("unknown field"), "{error}");
}

#[test]
fn a_parameter_value_gives_only_the_kind_it_holds() {
    let int = ParamValue::Int(7);
    assert_eq!(int.as_int(), Some(7));
    assert_eq!(int.as_float(), None);
    assert_eq!(ParamValue::Float(0.5).as_float(), Some(0.5));
    assert_eq!(ParamValue::Float(0.5).as_int(), None);
    assert_eq!(ParamValue::Bool(true).as_bool(), Some(true));
    assert_eq!(ParamValue::Text("x".into()).as_text(), Some("x"));
    assert_eq!(ParamValue::Text("x".into()).as_bool(), None);
    assert_eq!(int.kind(), "int");
    assert_eq!(ParamValue::Float(0.5).kind(), "float");
    assert_eq!(ParamValue::Bool(true).kind(), "bool");
    assert_eq!(ParamValue::Text("x".into()).kind(), "text");
}
