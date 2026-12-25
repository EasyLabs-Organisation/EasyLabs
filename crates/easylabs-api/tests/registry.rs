//! The registry: registering, finding and building blocks.

mod common;

use common::{add_block, constant_block, mse_block, registry, scale_block, values};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, InputSpec, OutputSpec, ParamKind,
    ParamSpec, Registry, RegistryError, UseError,
};
use easylabs_ir::{BlockId, BlockUse, ParamValue};

fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: values(params),
    }
}

/// `scale_block` with a changed description.
fn scale_with(change: impl FnOnce(&mut BlockSpec)) -> Block {
    let mut block = scale_block();
    change(&mut block.spec);
    block
}

fn invalid_reason(block: Block) -> String {
    match Registry::new().register(block) {
        Err(RegistryError::InvalidSpec { reason, .. }) => reason,
        other => panic!("expected an invalid description, got {other:?}"),
    }
}

#[test]
fn a_registered_block_is_found_and_listed_by_id() {
    let registry = registry();
    assert_eq!(registry.len(), 9);
    assert!(!registry.is_empty());
    let scale = registry.get(&BlockId::new("test.scale")).unwrap();
    assert_eq!(scale.spec.kind, BlockKind::Layer);
    assert_eq!(scale.spec.title, "Scale");
    assert!(registry.get(&BlockId::new("test.missing")).is_none());

    let ids: Vec<&str> = registry.specs().map(|spec| spec.id.as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted, "the list is ordered by id");
    assert_eq!(registry.blocks().count(), 9);
}

#[test]
fn a_second_block_with_the_same_id_is_refused() {
    let mut registry = Registry::new();
    registry.register(scale_block()).unwrap();
    let second = scale_with(|spec| spec.title = "Another scale".to_owned());

    let error = registry.register(second).unwrap_err();

    assert_eq!(
        error,
        RegistryError::Duplicate {
            block: BlockId::new("test.scale")
        }
    );
    assert_eq!(error.code(), "EL-API-201");
    assert_eq!(
        error.to_string(),
        "the block \"test.scale\" is registered already"
    );
    assert_eq!(registry.len(), 1);
    let kept = registry.get(&BlockId::new("test.scale")).unwrap();
    assert_eq!(kept.spec.title, "Scale", "the first block stays");
}

#[test]
fn a_description_of_another_kind_than_the_factory_is_refused() {
    let mut block = mse_block();
    block.spec.kind = BlockKind::Metric;

    let error = Registry::new().register(block).unwrap_err();

    assert_eq!(
        error,
        RegistryError::KindMismatch {
            block: BlockId::new("test.mse"),
            described: BlockKind::Metric,
            built: BlockKind::Loss,
        }
    );
    assert_eq!(error.code(), "EL-API-203");
}

#[test]
fn a_data_step_cannot_be_registered_because_nothing_builds_one() {
    let mut block = mse_block();
    block.spec.kind = BlockKind::DataStep;
    let error = Registry::new().register(block).unwrap_err();
    assert_eq!(error.code(), "EL-API-203");
    assert!(
        error
            .to_string()
            .contains("described as the kind \"data step\"")
    );
}

#[test]
fn a_description_that_breaks_a_rule_is_refused() {
    let reason = invalid_reason(scale_with(|spec| spec.id = BlockId::new("1scale")));
    assert!(
        reason.contains("the id \"1scale\" is not an identifier"),
        "{reason}"
    );

    let reason = invalid_reason(scale_with(|spec| spec.title = "  ".to_owned()));
    assert_eq!(reason, "the title is empty");

    let reason = invalid_reason(scale_with(|spec| spec.summary = String::new()));
    assert_eq!(reason, "the summary is empty");

    let reason = invalid_reason(scale_with(|spec| {
        let width = ParamSpec::required("width", ParamKind::Int, "Again.");
        spec.params.push(width);
    }));
    assert_eq!(reason, "the parameter \"width\" is listed twice");

    let reason = invalid_reason(scale_with(|spec| {
        spec.params[1].default = Some(ParamValue::Text("none".to_owned()));
    }));
    assert_eq!(
        reason,
        "the default of the parameter \"offset\" is of the kind \"text\", the parameter is of the kind \"float\""
    );

    let reason = invalid_reason(scale_with(|spec| spec.params[0].name = "wi dth".to_owned()));
    assert!(
        reason.contains("the parameter name \"wi dth\" is not an identifier"),
        "{reason}"
    );

    let reason = invalid_reason(scale_with(|spec| {
        spec.inputs.push(InputSpec::wired("x", "Again."));
    }));
    assert_eq!(reason, "the input \"x\" is listed twice");

    let reason = invalid_reason(scale_with(|spec| {
        spec.outputs.push(OutputSpec::new("out", "Again."));
    }));
    assert_eq!(reason, "the output \"out\" is listed twice");

    let reason = invalid_reason(scale_with(|spec| spec.outputs.clear()));
    assert_eq!(reason, "a layer needs at least one output");

    let mut loss = mse_block();
    loss.spec.outputs.push(OutputSpec::new("out", "A port."));
    let reason = invalid_reason(loss);
    assert_eq!(
        reason,
        "a block of the kind \"loss\" has no inputs or outputs of its own; only a layer lists ports"
    );
}

#[test]
fn a_whole_number_default_is_accepted_for_a_float_parameter() {
    let block = scale_with(|spec| spec.params[1].default = Some(ParamValue::Int(2)));
    let mut registry = Registry::new();
    registry.register(block).unwrap();
    let scale = registry.get(&BlockId::new("test.scale")).unwrap();
    let params = scale
        .spec
        .resolve_params(&values(&[("width", ParamValue::Int(4))]))
        .unwrap();
    assert_eq!(params.float("offset"), Ok(2.0));
}

#[test]
fn the_blocks_of_a_recipe_are_built_by_kind() {
    let registry = registry();
    assert!(registry.loss(&block_use("test.mse", &[])).is_ok());
    assert!(registry.metric(&block_use("test.mean_abs", &[])).is_ok());
    assert!(registry.optimizer(&block_use("test.momentum", &[])).is_ok());
    assert!(registry.sampler(&block_use("test.greedy", &[])).is_ok());
    let rate = [("rate", ParamValue::Float(0.5))];
    assert!(
        registry
            .schedule(&block_use("test.constant", &rate))
            .is_ok()
    );
}

#[test]
fn an_unknown_block_is_reported_by_id() {
    let error = registry()
        .loss(&block_use("test.missing", &[]))
        .err()
        .unwrap();
    assert_eq!(
        error,
        UseError::UnknownBlock {
            block: BlockId::new("test.missing")
        }
    );
    assert_eq!(error.code(), "EL-API-211");
    assert_eq!(error.to_string(), "the block \"test.missing\" is not known");
}

#[test]
fn a_block_of_the_wrong_kind_is_refused() {
    let error = registry()
        .loss(&block_use("test.momentum", &[]))
        .err()
        .unwrap();
    assert_eq!(
        error,
        UseError::WrongKind {
            block: BlockId::new("test.momentum"),
            expected: BlockKind::Loss,
            found: BlockKind::Optimizer,
        }
    );
    assert_eq!(error.code(), "EL-API-212");
    assert_eq!(
        error.to_string(),
        "the block \"test.momentum\" is of the kind \"optimizer\", but the kind \"loss\" is needed here"
    );
}

#[test]
fn parameters_are_checked_against_the_description() {
    let registry = registry();
    let optimizer = |params: &[(&str, ParamValue)]| {
        registry
            .optimizer(&block_use("test.momentum", params))
            .err()
            .unwrap()
    };

    let error = optimizer(&[("nesterov", ParamValue::Bool(true))]);
    assert_eq!(error.code(), "EL-API-213");
    assert_eq!(
        error.to_string(),
        "the block \"test.momentum\" has no parameter \"nesterov\""
    );

    let error = optimizer(&[("momentum", ParamValue::Text("high".to_owned()))]);
    assert_eq!(
        error,
        UseError::ParamType {
            block: BlockId::new("test.momentum"),
            param: "momentum".to_owned(),
            expected: ParamKind::Float,
            found: "text",
        }
    );
    assert_eq!(error.code(), "EL-API-215");
    assert_eq!(
        error.to_string(),
        "the parameter \"momentum\" of the block \"test.momentum\" holds a value of the kind \"text\", \
         but the kind \"float\" is needed"
    );

    let error = registry
        .schedule(&block_use("test.constant", &[]))
        .err()
        .unwrap();
    assert_eq!(error.code(), "EL-API-214");
    assert_eq!(
        error.to_string(),
        "the block \"test.constant\" needs the parameter \"rate\""
    );
}

#[test]
fn a_whole_number_is_accepted_for_a_float_parameter_but_not_the_reverse() {
    let registry = registry();
    let whole = [("rate", ParamValue::Int(1))];
    assert!(
        registry
            .schedule(&block_use("test.constant", &whole))
            .is_ok()
    );

    let scale = registry.get(&BlockId::new("test.scale")).unwrap();
    let error = scale
        .build_layer(&values(&[("width", ParamValue::Float(4.0))]))
        .err()
        .unwrap();
    assert_eq!(error.code(), "EL-API-215");
    assert!(
        error
            .to_string()
            .contains("holds a value of the kind \"float\", but the kind \"int\" is needed")
    );

    // 2^53 + 1 has no exact f64, so it is not silently rounded.
    let inexact = [("rate", ParamValue::Int((1 << 53) + 1))];
    let error = registry
        .schedule(&block_use("test.constant", &inexact))
        .err()
        .unwrap();
    assert_eq!(error.code(), "EL-API-215");
}

#[test]
fn values_a_block_cannot_be_built_with_are_refused_by_the_block() {
    let registry = registry();
    let error = registry
        .optimizer(&block_use(
            "test.momentum",
            &[("momentum", ParamValue::Float(1.5))],
        ))
        .err()
        .unwrap();
    assert_eq!(error.code(), "EL-API-216");
    assert_eq!(
        error.to_string(),
        "the block \"test.momentum\" cannot be built: the parameter \"momentum\" is 1.5, a \
         number from 0 up to 1 is needed"
    );

    let scale = registry.get(&BlockId::new("test.scale")).unwrap();
    let error = scale
        .build_layer(&values(&[("width", ParamValue::Int(0))]))
        .err()
        .unwrap();
    let UseError::Rejected { source, .. } = error else {
        panic!("expected a rejection");
    };
    assert_eq!(
        source,
        BlockError::Param {
            param: "width".to_owned(),
            reason: "is 0, a whole number of at least 1 is needed".to_owned(),
        }
    );
}

#[test]
fn resolved_parameters_hold_defaults_and_typed_values() {
    let spec = scale_block().spec;
    let params = spec
        .resolve_params(&values(&[("width", ParamValue::Int(8))]))
        .unwrap();
    assert_eq!(params.int("width"), Ok(8));
    assert_eq!(params.size("width"), Ok(8));
    assert_eq!(params.float("offset"), Ok(0.0));
    assert_eq!(params.get("offset"), Some(&ParamValue::Float(0.0)));
    assert_eq!(params.get("missing"), None);
    let names: Vec<&str> = params.iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["offset", "width"]);

    // Asking for a parameter the block did not declare, or as another kind, is the
    // block's own mistake and is reported as such.
    assert_eq!(params.bool("width").unwrap_err().code(), "EL-API-101");
    assert_eq!(params.text("missing").unwrap_err().code(), "EL-API-101");
    assert_eq!(
        params.float("width").unwrap_err().to_string(),
        "the parameter \"width\" is not declared as a parameter of the kind \"float\" of this block"
    );
}

#[test]
fn every_kind_of_factory_states_its_kind() {
    let kinds = [
        (add_block().factory, BlockKind::Layer),
        (mse_block().factory, BlockKind::Loss),
        (constant_block().factory, BlockKind::Schedule),
    ];
    for (factory, kind) in kinds {
        assert_eq!(factory.kind(), kind);
        assert_eq!(format!("{factory:?}"), format!("BlockFactory({kind})"));
    }
    let boxed = BlockFactory::Loss(Box::new(|_| Ok(Box::new(common::MeanSquaredError))));
    assert_eq!(boxed.kind(), BlockKind::Loss);
}
