//! The rotary position embedding over the whole range of its base and of the positions:
//! every base it takes gives finite angles, every other is refused when the block is
//! built, and the angles of every pair stay within the rounding of 32-bit numbers, the
//! way published models compute them, of the exact angles. The positions are 32-bit
//! numbers too: a sequence with a position they do not hold exactly is refused.

mod common;

use common::{tensor_ops::engine_ops, values};
use easylabs_api::{BlockError, Forward, Generator, Ops, PortTypes, Tensors, UseError};
use easylabs_engine::{LlamaShape, standard_registry};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};

/// Builds the layer `id` with `params`, or returns why it cannot be built.
fn built(id: &str, params: &[(&str, ParamValue)]) -> Result<(), UseError> {
    let registry = standard_registry().unwrap();
    registry
        .get(&id.into())
        .unwrap()
        .build_layer(&values(params))
        .map(|_| ())
}

/// The output of `std.rope` with one head of `width` features on `input`, `[1, length,
/// width]`.
fn rotated(ops: &mut dyn Ops, theta: f64, length: usize, width: usize, input: &[f32]) -> Vec<f32> {
    let registry = standard_registry().unwrap();
    let mut layer = registry
        .get(&"std.rope".into())
        .unwrap()
        .build_layer(&values(&[
            ("heads", ParamValue::Int(1)),
            ("theta", ParamValue::Float(theta)),
        ]))
        .unwrap();
    let mut inputs = Tensors::new();
    inputs.insert("x", ops.tensor_f32(&[1, length, width], input).unwrap());
    let params = Tensors::new();
    let call = Forward {
        inputs: &inputs,
        params: &params,
        training: false,
    };
    let output = layer.forward(ops, &call).unwrap().get("out").unwrap();
    ops.read(output).unwrap()
}

/// The exact angle of the pair `pair` of a head of `width` features at `position`.
fn exact_angle(theta: f64, width: usize, pair: usize, position: usize) -> f64 {
    position as f64 * theta.powf(-2.0 * pair as f64 / width as f64)
}

/// How far, relative to its size, an angle moves because the exponent `2 pair / width` is
/// rounded to 32 bits, as published models compute it: the angle is `theta^(-exponent)`
/// times the position, so a change `d` of the exponent scales it by `theta^(-d)`, by at
/// most `ln(theta) |d|` and a little more. Zero for a width that is a power of two.
fn exponent_drift(theta: f64, width: usize, pair: usize) -> f64 {
    let exact = 2.0 * pair as f64 / width as f64;
    let rounded = f64::from((2 * pair) as f32 / width as f32);
    let moved = theta.ln() * (rounded - exact).abs();
    moved * moved.exp()
}

/// The bases that give an angle that is not a finite number, or no rotation at all.
fn refused_bases() -> Vec<f64> {
    vec![
        0.0,
        -0.0,
        -1.0,
        -1e4,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e-45,
        1e-40,
        1e-39,
        f64::from(f32::MIN_POSITIVE),
        1e-30,
        1e-5,
        0.5,
        0.999_999,
        // Not finite as 32-bit numbers.
        1e39,
        1e300,
        f64::MAX,
    ]
}

/// The bases that are taken: from 1 up to the largest 32-bit number.
fn taken_bases() -> Vec<f64> {
    vec![
        1.0,
        1.000_001,
        2.0,
        16.0,
        10_000.0,
        100_000.0,
        500_000.0,
        1_000_000.0,
        1e10,
        1e20,
        1e30,
        f64::from(f32::MAX),
    ]
}

#[test]
fn every_base_gives_finite_angles_or_is_refused_when_the_block_is_built() {
    for theta in refused_bases() {
        let rope = built(
            "std.rope",
            &[
                ("heads", ParamValue::Int(1)),
                ("theta", ParamValue::Float(theta)),
            ],
        );
        let grouped = built(
            "std.grouped_attention",
            &[
                ("heads", ParamValue::Int(2)),
                ("kv_heads", ParamValue::Int(1)),
                ("theta", ParamValue::Float(theta)),
            ],
        );
        for (block, result) in [("std.rope", rope), ("std.grouped_attention", grouped)] {
            match result {
                Err(UseError::Rejected {
                    source: BlockError::Param { param, reason },
                    ..
                }) => {
                    assert_eq!(param, "theta", "{block} theta {theta}: {reason}");
                }
                other => panic!("{block} theta {theta}: {other:?}"),
            }
        }
        let shape = LlamaShape {
            theta,
            ..LlamaShape::smollm2_135m()
        };
        assert!(shape.check().is_err(), "theta {theta}");
    }

    let mut ops = engine_ops(0);
    let length = 64;
    for theta in taken_bases() {
        for width in [2, 4, 6, 8, 30, 64, 128] {
            let mut generator = Generator::for_name(3, &format!("{theta} {width}"));
            let input: Vec<f32> = (0..length * width)
                .map(|_| generator.uniform(-1.0, 1.0))
                .collect();
            let found = rotated(ops.as_mut(), theta, length, width, &input);
            let half = width / 2;
            for position in 0..length {
                let row = position * width;
                for pair in 0..half {
                    let angle = exact_angle(theta, width, pair, position);
                    let (sine, cosine) = angle.sin_cos();
                    let (a, b) = (
                        f64::from(input[row + pair]),
                        f64::from(input[row + pair + half]),
                    );
                    let expected = [a * cosine - b * sine, a * sine + b * cosine];
                    let got = [found[row + pair], found[row + pair + half]];
                    // The angle as 32-bit numbers compute it is off by at most three
                    // roundings of its size, the base by one rounding, and by the drift
                    // of its rounded exponent; the cosine, the sine, both products and
                    // their sum add a rounding each.
                    let drift = exponent_drift(theta, width, pair);
                    let tolerance = angle * (4.0 * 2f64.powi(-24) + drift) * (a.abs() + b.abs())
                        + 8.0 * 2f64.powi(-24);
                    for (value, expected) in got.iter().zip(expected) {
                        assert!(
                            value.is_finite() && (f64::from(*value) - expected).abs() <= tolerance,
                            "theta {theta}, width {width}, position {position}, pair {pair}: \
                             {value} instead of {expected}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn the_angles_of_every_pair_stay_within_the_rounding_of_32_bit_numbers() {
    let mut ops = engine_ops(0);
    // A pair (1, 0) turned by an angle becomes (cos, sin) of that angle.
    let cases = [
        (10_000.0, 64, 8_192),
        (100_000.0, 64, 8_192),
        (500_000.0, 128, 8_192),
        (1_000_000.0, 128, 8_192),
        (1_000_000.0, 64, 131_072),
        // A width that is no power of two: the exponent 2i / width is rounded as well.
        (10_000_000.0, 30, 16_384),
    ];
    for (theta, width, length) in cases {
        let half = width / 2;
        let mut input = Vec::with_capacity(length * width);
        for _ in 0..length {
            input.extend(std::iter::repeat_n(1.0_f32, half));
            input.extend(std::iter::repeat_n(0.0_f32, half));
        }
        let found = rotated(ops.as_mut(), theta, length, width, &input);
        let mut first_pair = 0.0_f64;
        let mut later_pairs = (0.0_f64, 0, 0);
        for position in 0..length {
            let row = position * width;
            for pair in 0..half {
                let angle = exact_angle(theta, width, pair, position);
                let (sine, cosine) = angle.sin_cos();
                let error = (f64::from(found[row + pair]) - cosine)
                    .abs()
                    .max((f64::from(found[row + pair + half]) - sine).abs());
                // Three roundings of the angle: the power, its inverse and the product with
                // the position; the drift of the rounded exponent, nothing for a width that
                // is a power of two; then one rounding of the cosine or the sine.
                let drift = exponent_drift(theta, width, pair);
                let bound = angle * (3.0 * 2f64.powi(-24) + drift) + 2f64.powi(-24);
                assert!(
                    error <= bound,
                    "theta {theta}, width {width}, position {position}, pair {pair}: off by \
                     {error:e}, more than {bound:e}"
                );
                if pair == 0 {
                    first_pair = first_pair.max(error);
                } else if error > later_pairs.0 {
                    later_pairs = (error, position, pair);
                }
            }
        }
        println!(
            "theta {theta}, width {width}, {length} positions: the first pair is off by at \
             most {first_pair:e}, the others by at most {:e} (position {}, pair {})",
            later_pairs.0, later_pairs.1, later_pairs.2
        );
        // The first pair turns by the position itself, which a 32-bit number holds exactly
        // up to 2^24: only the cosine and the sine are rounded.
        assert!(first_pair <= 2f64.powi(-24), "{first_pair:e}");
        // The other pairs turn by angles that 32-bit numbers round: the drift is there and
        // is measured, not hidden. It grows with the position.
        assert!(later_pairs.0 > 1e-5, "{later_pairs:?}");
    }
}

#[test]
fn a_sequence_with_positions_a_32_bit_number_does_not_hold_exactly_is_refused() {
    // 2^24 + 1 positions end with the position 2^24, the last whole number a 32-bit number
    // holds exactly; one more, and the positions 2^24 and 2^24 + 1 would be turned alike.
    let typed = |length: usize| {
        PortTypes::from([(
            "x".to_owned(),
            TensorType {
                dtype: DType::F32,
                shape: vec![Dim::Fixed(1), Dim::Fixed(length), Dim::Fixed(8)],
            },
        )])
    };
    assert_eq!(16_777_216_f32 as usize, 16_777_216);
    assert_eq!(16_777_217_f32 as usize, 16_777_216);
    let registry = standard_registry().unwrap();
    let uses = [
        ("std.rope", vec![("heads", ParamValue::Int(2))]),
        (
            "std.grouped_attention",
            vec![
                ("heads", ParamValue::Int(2)),
                ("kv_heads", ParamValue::Int(1)),
            ],
        ),
    ];
    for (id, params) in uses {
        let layer = registry
            .get(&id.into())
            .unwrap()
            .build_layer(&values(&params))
            .unwrap();
        layer
            .infer(&typed(16_777_217))
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        let error = layer.infer(&typed(16_777_218)).unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("has 16777218 positions"),
            "{id}: {message}"
        );
        assert!(
            message.contains("at most 16777217 positions are taken"),
            "{id}: {message}"
        );
    }
    // Without the rotation the attention takes any length.
    let plain = registry
        .get(&"std.grouped_attention".into())
        .unwrap()
        .build_layer(&values(&[
            ("heads", ParamValue::Int(2)),
            ("kv_heads", ParamValue::Int(1)),
            ("rope", ParamValue::Bool(false)),
        ]))
        .unwrap();
    plain.infer(&typed(16_777_218)).unwrap();
}
