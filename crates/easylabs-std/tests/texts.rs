//! The explanations of the blocks: every block and every parameter the registry knows has
//! text in English and German, and no text describes a block, port, parameter or value
//! that does not exist.

mod common;

use common::{library, registry};
use easylabs_api::{Block, BlockKind, PortTypes};
use easylabs_ir::{DType, Language};
use easylabs_std::BlockText;
use std::collections::BTreeSet;

const LANGUAGES: [Language; 2] = [Language::En, Language::De];

fn filled(text: &str) -> bool {
    !text.trim().is_empty()
}

#[test]
fn every_block_and_parameter_of_the_registry_has_text_in_both_languages() {
    let library = library();
    let registry = registry();
    assert!(registry.len() >= 17, "{} blocks", registry.len());
    for spec in registry.specs() {
        let id = spec.id.as_str();
        for language in LANGUAGES {
            let text = library
                .block_text(id, language)
                .unwrap_or_else(|| panic!("{id} has no text in {language:?}"));
            for (part, value) in [
                ("title", &text.title),
                ("beginner", &text.beginner),
                ("advanced", &text.advanced),
                ("formula", &text.formula),
            ] {
                assert!(filled(value), "{id} ({language:?}): {part} is empty");
            }
            assert!(
                !text.mistakes.is_empty(),
                "{id} ({language:?}): no mistakes"
            );
            assert!(text.mistakes.iter().all(|mistake| filled(mistake)), "{id}");
            for port in text.inputs.iter().chain(&text.outputs) {
                assert!(
                    filled(&port.text) && filled(&port.shape),
                    "{id}.{}",
                    port.name
                );
            }
            for param in &spec.params {
                let found = library
                    .param_text(id, &param.name, language)
                    .unwrap_or_else(|| panic!("{id}.{} has no text in {language:?}", param.name));
                assert!(filled(&found.text), "{id}.{}", param.name);
                assert!(filled(&found.typical), "{id}.{}", param.name);
                assert!(!found.typical_values.is_empty(), "{id}.{}", param.name);
            }
        }
    }
}

/// The names of the ports a block of `kind` receives and gives out, where it has no ports
/// of its own: what its trait hands it and what it returns.
fn implied_ports(block: &Block) -> (Vec<String>, Vec<String>) {
    let inputs = block.example.inputs.keys().cloned().collect();
    let output = match block.spec.kind {
        BlockKind::Loss => "loss",
        BlockKind::Optimizer => "parameter",
        BlockKind::Schedule => "learning_rate",
        other => panic!("{}: no texts for the kind {other} yet", block.spec.id),
    };
    (inputs, vec![output.to_owned()])
}

/// The element type of every output of a layer, from its own shape check on the types of
/// its example.
fn layer_output_types(block: &Block) -> PortTypes {
    let layer = block.build_layer(&block.example.params).unwrap();
    let inputs: PortTypes = block
        .example
        .inputs
        .iter()
        .map(|(name, input)| (name.clone(), input.tensor_type.clone()))
        .collect();
    layer.infer(&inputs).unwrap()
}

fn names(ports: &[easylabs_std::PortText]) -> Vec<String> {
    ports.iter().map(|port| port.name.clone()).collect()
}

#[test]
fn no_text_describes_what_does_not_exist() {
    let library = library();
    let registry = registry();
    for language in LANGUAGES {
        let texts = library.block_texts(language);
        let ids: BTreeSet<&str> = texts.iter().map(|text| text.id.as_str()).collect();
        assert_eq!(
            ids.len(),
            texts.len(),
            "{language:?}: a block is described twice"
        );
        for text in texts {
            let id = &text.id;
            let block = registry
                .get(&id.as_str().into())
                .unwrap_or_else(|| panic!("{language:?}: {id} is not a block"));
            let spec = &block.spec;
            assert_eq!(text.kind, spec.kind.to_string(), "{id}");

            let described: Vec<&str> = text.params.iter().map(|p| p.name.as_str()).collect();
            let declared: Vec<&str> = spec.params.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(described, declared, "{id}: parameters");

            let (inputs, outputs) = match spec.kind {
                BlockKind::Layer => (
                    spec.inputs.iter().map(|input| input.name.clone()).collect(),
                    spec.outputs
                        .iter()
                        .map(|output| output.name.clone())
                        .collect(),
                ),
                _ => implied_ports(block),
            };
            let mut described_inputs = names(&text.inputs);
            let mut expected_inputs: Vec<String> = inputs;
            described_inputs.sort();
            expected_inputs.sort();
            assert_eq!(described_inputs, expected_inputs, "{id}: inputs");
            assert_eq!(names(&text.outputs), outputs, "{id}: outputs");

            for port in &text.inputs {
                let example = &block.example.inputs[&port.name];
                assert_eq!(port.dtype, example.tensor_type.dtype, "{id}.{}", port.name);
            }
            if spec.kind == BlockKind::Layer {
                let inferred = layer_output_types(block);
                for port in &text.outputs {
                    assert_eq!(port.dtype, inferred[&port.name].dtype, "{id}.{}", port.name);
                }
            } else {
                assert_eq!(text.outputs[0].dtype, DType::F32, "{id}");
            }
        }
    }
}

#[test]
fn both_languages_describe_the_same_things() {
    let library = library();
    let (english, german) = (
        library.block_texts(Language::En),
        library.block_texts(Language::De),
    );
    assert_eq!(english.len(), german.len());
    for (en, de) in english.iter().zip(german) {
        assert_eq!(en.id, de.id);
        assert_eq!(en.kind, de.kind, "{}", en.id);
        assert_eq!(en.formula, de.formula, "{}", en.id);
        assert_ne!(en.beginner, de.beginner, "{}: not translated", en.id);
        assert_ne!(en.advanced, de.advanced, "{}: not translated", en.id);
        let ports = |text: &BlockText| -> Vec<(String, DType, String)> {
            text.inputs
                .iter()
                .chain(&text.outputs)
                .map(|port| (port.name.clone(), port.dtype, port.shape.clone()))
                .collect()
        };
        assert_eq!(ports(en), ports(de), "{}", en.id);
        let params = |text: &BlockText| -> Vec<(String, String)> {
            text.params
                .iter()
                .map(|param| (param.name.clone(), format!("{:?}", param.typical_values)))
                .collect()
        };
        assert_eq!(params(en), params(de), "{}", en.id);
    }
}

#[test]
fn every_typical_value_is_accepted_by_its_block() {
    let library = library();
    let registry = registry();
    for text in library.block_texts(Language::En) {
        let block = registry.get(&text.id.as_str().into()).unwrap();
        for param in &text.params {
            let spec = block.spec.param(&param.name).unwrap();
            for value in &param.typical_values {
                assert!(
                    spec.kind.convert(value).is_some(),
                    "{}.{}: {value:?} is not of the kind {}",
                    text.id,
                    param.name,
                    spec.kind
                );
                let mut params = block.example.params.clone();
                params.insert(param.name.clone(), value.clone());
                let built = match block.spec.kind {
                    BlockKind::Layer => block.build_layer(&params).map(drop),
                    BlockKind::Loss => block.build_loss(&params).map(drop),
                    BlockKind::Optimizer => block.build_optimizer(&params).map(drop),
                    BlockKind::Schedule => block.build_schedule(&params).map(drop),
                    other => panic!("{}: kind {other}", text.id),
                };
                built.unwrap_or_else(|e| panic!("{}.{} = {value:?}: {e}", text.id, param.name));
            }
        }
    }
}

#[test]
fn a_text_is_found_in_the_language_that_is_asked_for() {
    let library = library();
    let english = library.block_text("std.linear", Language::En).unwrap();
    let german = library.block_text("std.linear", Language::De).unwrap();
    assert_eq!(english.id, "std.linear");
    assert_ne!(english.beginner, german.beginner);
    let width = library
        .param_text("std.linear", "width", Language::De)
        .unwrap();
    assert_eq!(width.name, "width");
    assert!(library.block_text("std.unknown", Language::En).is_none());
    assert!(
        library
            .param_text("std.linear", "unknown", Language::En)
            .is_none()
    );
    assert!(
        library
            .param_text("std.unknown", "width", Language::En)
            .is_none()
    );
}
