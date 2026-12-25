//! The samplers as blocks: registered, described, built from parameters and accepted by
//! `check_block`.

mod common;

use common::{block_use, registry, sample_rows};
use easylabs_api::{
    BlockKind, CheckSettings, GradientCheck, Ops, OpsError, RefOps, Registry, check_block,
};
use easylabs_decode::{HISTORY_KEY, block_ids, register_samplers, sampler_blocks};
use easylabs_ir::{BlockId, ParamValue};

const ALL: [&str; 7] = [
    block_ids::GREEDY,
    block_ids::TEMPERATURE,
    block_ids::TOP_K,
    block_ids::TOP_P,
    block_ids::MIN_P,
    block_ids::REPETITION_PENALTY,
    block_ids::CHAIN,
];

#[test]
fn every_sampler_is_registered_once_and_described() {
    let registry = registry();
    assert_eq!(registry.len(), ALL.len());
    for id in ALL {
        let block = registry.get(&BlockId::new(id)).unwrap();
        assert_eq!(block.spec.kind, BlockKind::Sampler, "{id}");
        for param in &block.spec.params {
            assert!(
                param.default.is_some(),
                "{id}: {} has no default",
                param.name
            );
            assert!(
                param.summary.contains("Range"),
                "{id}: the summary of {} states no range: {}",
                param.name,
                param.summary
            );
        }
    }
    let mut twice = registry;
    assert_eq!(
        register_samplers(&mut twice).unwrap_err().code(),
        "EL-API-201"
    );
    assert_eq!(sampler_blocks().len(), ALL.len());
}

#[test]
fn every_sampler_passes_its_acceptance_check() {
    let registry = registry();
    let settings = CheckSettings {
        points: 25,
        ..CheckSettings::default()
    };
    for id in ALL {
        let block = registry.get(&BlockId::new(id)).unwrap();
        let mut make_ops =
            |seed| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(RefOps::new(seed))) };
        let report = check_block(block, &mut make_ops, &settings)
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(report.gradient, GradientCheck::NotApplicable, "{id}");
    }
}

#[test]
fn parameters_outside_their_range_are_refused_when_the_block_is_built() {
    let registry = registry();
    let refused = [
        (
            block_ids::TEMPERATURE,
            "temperature",
            ParamValue::Float(-0.5),
        ),
        (block_ids::TOP_K, "top_k", ParamValue::Int(-1)),
        (block_ids::TOP_P, "top_p", ParamValue::Float(0.0)),
        (block_ids::TOP_P, "top_p", ParamValue::Float(1.01)),
        (block_ids::MIN_P, "min_p", ParamValue::Float(2.0)),
        (
            block_ids::REPETITION_PENALTY,
            "penalty",
            ParamValue::Float(0.0),
        ),
        (block_ids::CHAIN, "temperature", ParamValue::Float(f64::NAN)),
    ];
    for (id, param, value) in refused {
        let error = registry
            .sampler(&block_use(id, &[(param, value.clone())]))
            .err()
            .unwrap_or_else(|| panic!("{id} accepted {param} = {value:?}"));
        assert_eq!(error.code(), "EL-API-216", "{id}");
        assert!(error.to_string().contains(param), "{error}");
    }
    let unknown = registry
        .sampler(&block_use(
            block_ids::GREEDY,
            &[("top_k", ParamValue::Int(3))],
        ))
        .err()
        .unwrap();
    assert_eq!(unknown.code(), "EL-API-213");
}

#[test]
fn a_block_built_from_parameters_samples_like_its_settings() {
    let registry = registry();
    // Top-k 1 and temperature 0 both always take the best token.
    for (id, params) in [
        (block_ids::GREEDY, vec![]),
        (block_ids::TOP_K, vec![("top_k", ParamValue::Int(1))]),
        (block_ids::CHAIN, vec![("temperature", ParamValue::Int(0))]),
        (
            block_ids::TEMPERATURE,
            vec![("temperature", ParamValue::Float(0.0))],
        ),
    ] {
        let mut sampler = registry.sampler(&block_use(id, &params)).unwrap();
        let rows = vec![vec![0.0, 3.0, 1.0], vec![2.0, -1.0, 2.0]];
        assert_eq!(sample_rows(sampler.as_mut(), &rows, 5), [1, 0], "{id}");
    }
}

#[test]
fn the_repetition_penalty_block_reads_the_history_from_the_state() {
    let registry: Registry = registry();
    let mut sampler = registry
        .sampler(&block_use(
            block_ids::REPETITION_PENALTY,
            &[
                ("penalty", ParamValue::Float(2.0)),
                ("temperature", ParamValue::Float(0.0)),
            ],
        ))
        .unwrap();
    let mut ops = RefOps::new(0);
    // Without a history nothing is penalised: token 0 with logit 1 wins.
    let logits = ops.tensor_f32(&[2], &[1.0, 0.9]).unwrap();
    let chosen = sampler.sample(&mut ops, logits).unwrap();
    assert_eq!(ops.item(chosen).unwrap(), 0.0);
    // With token 0 in the history its logit falls by ln 2 to 0.307, below 0.9.
    let history = ops.tensor_i64(&[1], &[0]).unwrap();
    ops.set_state(HISTORY_KEY, history).unwrap();
    let chosen = sampler.sample(&mut ops, logits).unwrap();
    assert_eq!(ops.item(chosen).unwrap(), 1.0);
    // A history that names a token outside the vocabulary is refused.
    let wrong = ops.tensor_i64(&[1], &[7]).unwrap();
    ops.set_state(HISTORY_KEY, wrong).unwrap();
    let error = sampler.sample(&mut ops, logits).unwrap_err();
    assert!(error.to_string().contains("EL-DECODE-006"), "{error}");
}
