//! The losses and learning rates that cross the line protocol between the core and a
//! worker arrive to the bit: the events a worker sends, which the core writes into the
//! event log, and the loss of the checkpoint a run continues from.

use easylabs_core::protocol::{ResumeFrom, WorkerMessage, decode_line, encode_line};
use easylabs_ir::Event;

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
fn every_number_of_the_line_protocol_arrives_to_the_bit() {
    let numbers = numbers();
    let mut changed = Vec::new();
    for (index, &loss) in numbers.iter().enumerate() {
        let learning_rate = numbers[(index + 1) % COUNT];
        let message = WorkerMessage::Event {
            event: Event::Step {
                step: index as u64 + 1,
                loss,
                learning_rate,
            },
        };
        let line = encode_line(&message).unwrap();
        match decode_line::<WorkerMessage>(line.trim_end().as_bytes()).unwrap() {
            WorkerMessage::Event {
                event:
                    Event::Step {
                        loss: read,
                        learning_rate: rate,
                        ..
                    },
            } => {
                if read.to_bits() != loss.to_bits() {
                    changed.push((loss, read));
                }
                if rate.to_bits() != learning_rate.to_bits() {
                    changed.push((learning_rate, rate));
                }
            }
            other => panic!("{other:?}"),
        }
        let resume = ResumeFrom {
            step: 1,
            file: "checkpoints/step1.safetensors".to_owned(),
            sha256: "0".repeat(64),
            loss: Some(loss),
            reference: None,
        };
        let line = encode_line(&resume).unwrap();
        let back: ResumeFrom = decode_line(line.trim_end().as_bytes()).unwrap();
        match back.loss {
            Some(read) if read.to_bits() == loss.to_bits() => {}
            Some(read) => changed.push((loss, read)),
            None => panic!("the loss is gone"),
        }
    }
    assert_same("the line protocol", &changed);
}
