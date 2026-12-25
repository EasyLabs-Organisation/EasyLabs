//! A parameter holds the number that was stated, exactly, and a number with a fraction
//! is finite.

mod common;

use common::{registry, scale_block, values};
use easylabs_api::{ParamKind, Registry, RegistryError, UseError};
use easylabs_ir::{BlockId, ParamValue};

fn resolve(rate: ParamValue) -> Result<f64, UseError> {
    let registry = registry();
    let spec = &registry.get(&BlockId::new("test.constant")).unwrap().spec;
    let params = spec.resolve_params(&values(&[("rate", rate)]))?;
    Ok(params.float("rate").unwrap())
}

#[test]
fn a_whole_number_without_an_exact_f64_is_not_taken_for_a_float() {
    // i64::MAX becomes 2^63 as f64; turned back, it saturates to i64::MAX again.
    let error = resolve(ParamValue::Int(i64::MAX)).unwrap_err();
    assert_eq!(error.code(), "EL-API-215", "{error}");
    assert_eq!(ParamKind::Float.convert(&ParamValue::Int(i64::MAX)), None);
    assert_eq!(
        ParamKind::Float.convert(&ParamValue::Int(i64::MAX - 1)),
        None
    );
    // -2^63 and 2^62 have an exact f64.
    assert_eq!(
        resolve(ParamValue::Int(i64::MIN)),
        Ok(-9_223_372_036_854_775_808.0)
    );
    assert_eq!(
        resolve(ParamValue::Int(1 << 62)),
        Ok(4_611_686_018_427_387_904.0)
    );
}

#[test]
fn a_stated_number_that_is_not_finite_is_refused() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let error = resolve(ParamValue::Float(value)).unwrap_err();
        assert_eq!(error.code(), "EL-API-216", "{value}: {error}");
        assert!(
            error.to_string().contains("\"rate\" is"),
            "{value}: {error}"
        );
    }
}

fn refused_default(default: ParamValue) -> String {
    let mut block = scale_block();
    block.spec.params[1].default = Some(default);
    match Registry::new().register(block) {
        Err(RegistryError::InvalidSpec { reason, .. }) => reason,
        other => panic!("expected an invalid description, got {other:?}"),
    }
}

#[test]
fn a_default_that_is_not_finite_or_not_exact_is_refused() {
    for value in [f64::NAN, f64::INFINITY] {
        let reason = refused_default(ParamValue::Float(value));
        assert!(
            reason.contains("the default of the parameter \"offset\""),
            "{reason}"
        );
    }
    let reason = refused_default(ParamValue::Int(i64::MAX));
    assert!(
        reason.contains("the default of the parameter \"offset\""),
        "{reason}"
    );
}
