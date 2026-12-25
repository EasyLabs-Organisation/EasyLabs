//! Random numbers and initial values come from a distribution that holds numbers, and
//! are finite.

use easylabs_api::{Distribution, Generator, Init, Ops, ParamDecl, ParamGroup, RefOps};

fn declared(init: Init) -> ParamDecl {
    ParamDecl {
        name: "weight".to_owned(),
        shape: vec![1000],
        init,
        group: ParamGroup::Weight,
    }
}

#[test]
fn initial_values_from_a_distribution_without_numbers_are_refused() {
    for init in [
        Init::Constant(f32::NAN),
        Init::Constant(f32::INFINITY),
        Init::Uniform { bound: -1.0 },
        Init::Uniform { bound: 0.0 },
        Init::Uniform {
            bound: f32::INFINITY,
        },
        Init::Uniform { bound: f32::NAN },
        Init::Normal { deviation: -1.0 },
        Init::Normal {
            deviation: f32::NAN,
        },
        Init::Normal {
            deviation: f32::INFINITY,
        },
    ] {
        let error = declared(init).initial_values(0, "l/weight").unwrap_err();
        assert_eq!(error.code(), "EL-API-104", "{init:?}: {error}");
    }
}

#[test]
fn initial_values_that_leave_the_range_of_f32_are_refused() {
    // A deviation of f32::MAX: every draw beyond one deviation is infinite.
    let error = declared(Init::Normal {
        deviation: f32::MAX,
    })
    .initial_values(0, "l/weight")
    .unwrap_err();
    assert_eq!(error.code(), "EL-API-104", "{error}");
}

#[test]
fn sound_initial_values_are_drawn_as_before() {
    for init in [
        Init::Constant(0.5),
        Init::Uniform { bound: 0.1 },
        Init::Normal { deviation: 0.02 },
        Init::Normal { deviation: 0.0 },
    ] {
        let values = declared(init).initial_values(3, "l/weight").unwrap();
        assert_eq!(values.len(), 1000);
        assert!(values.iter().all(|value| value.is_finite()), "{init:?}");
    }
}

#[test]
fn random_numbers_that_leave_the_range_of_f32_are_refused() {
    let mut ops = RefOps::new(0);
    let wide = Distribution::Normal {
        mean: 3.0e38,
        deviation: 1.0e38,
    };
    let error = ops.random(wide, &[1000]).unwrap_err();
    assert_eq!(error.code(), "EL-API-006", "{error}");
}

#[test]
fn uniform_numbers_stay_inside_a_range_too_wide_and_one_too_narrow_for_f32() {
    // The width of [-2e38, 2e38) is infinite in f32; [1, 1 + 2^-23) holds 1 only.
    let mut generator = Generator::new(0);
    let first = generator.uniform(-2.0e38, 2.0e38);
    assert!(
        first.is_finite() && (-2.0e38..2.0e38).contains(&first),
        "{first}"
    );
    let mut generator = Generator::new(0);
    assert_eq!(generator.uniform(1.0, 1.0f32.next_up()), 1.0);
}
