//! The sizes and settings of a model built like Llama that the description of an export
//! records come back to the bit when the description is read again, as reading an export
//! reads them.

use easylabs_weights::LlamaFacts;

/// How many numbers each test writes and reads.
const COUNT: usize = 20_000;

/// The next number of a fixed sequence (SplitMix64), so that every run checks the same
/// numbers.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// `COUNT` finite numbers: the edges of the format, then in turn any bit pattern, a value
/// like a loss, a subnormal number, a very large number and a value like a learning rate.
fn numbers() -> Vec<f64> {
    let mut out = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.1,
        0.2,
        0.1 + 0.2,
        1.0 / 3.0,
        2.0 / 3.0,
        std::f64::consts::PI,
        std::f64::consts::E,
        f64::EPSILON,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        f64::MAX,
        f64::MIN,
        f64::from_bits(1),
        -f64::from_bits(1),
        f64::from_bits(0x000F_FFFF_FFFF_FFFF),
        f64::from_bits(0x0010_0000_0000_0001),
        9_007_199_254_740_992.0,
        9_007_199_254_740_994.0,
        1e15,
        1e16,
        1e17,
        1e22,
        1e23,
        1e-22,
        1e-23,
        1e300,
        1e-300,
        2.225_073_858_507_201e-308,
    ];
    let mut state = 0x0123_4567_89AB_CDEF;
    while out.len() < COUNT {
        let bits = next(&mut state);
        let value = match out.len() % 5 {
            0 => f64::from_bits(bits),
            1 => (bits >> 11) as f64 / (1_u64 << 53) as f64 * 10.0,
            2 => f64::from_bits(bits & 0x800F_FFFF_FFFF_FFFF),
            3 => f64::from_bits(
                (bits & 0x800F_FFFF_FFFF_FFFF) | ((0x7E0 + ((bits >> 52) & 0x1F)) << 52),
            ),
            _ => f64::from_bits(
                (bits & 0x800F_FFFF_FFFF_FFFF) | ((0x3F0 + ((bits >> 40) & 0x1F)) << 52),
            ),
        };
        if value.is_finite() {
            out.push(value);
        }
    }
    out
}

/// Fails, naming how many and which numbers came back changed.
fn assert_same(what: &str, changed: &[(f64, f64)]) {
    assert!(
        changed.is_empty(),
        "{what}: {} of {COUNT} numbers came back changed, for example {:?}",
        changed.len(),
        changed
            .iter()
            .take(5)
            .map(|(written, read)| format!("{written:e} -> {read:e}"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn every_number_of_the_description_of_an_export_comes_back_to_the_bit() {
    let numbers = numbers();
    let mut changed = Vec::new();
    for (index, &theta) in numbers.iter().enumerate() {
        let epsilon = numbers[(index + 1) % COUNT];
        let facts = LlamaFacts {
            vocab: 256,
            width: 64,
            layers: 2,
            heads: 4,
            kv_heads: 2,
            hidden: 128,
            context: 32,
            theta,
            epsilon,
            tied: true,
            attention_bias: false,
        };
        // Written as the export writes its description, read as reading an export does.
        let bytes = serde_json::to_vec_pretty(&facts).unwrap();
        let value = easylabs_ir::parse(&bytes).unwrap();
        let back: LlamaFacts = serde_json::from_value(value).unwrap();
        for (written, read) in [(theta, back.theta), (epsilon, back.epsilon)] {
            if written.to_bits() != read.to_bits() {
                changed.push((written, read));
            }
        }
    }
    assert_same("the description of an export", &changed);
}
