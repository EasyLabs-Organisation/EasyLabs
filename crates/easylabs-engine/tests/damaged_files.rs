//! Checkpoints and adapter files damaged at random: each is refused and changes nothing, or
//! the session holds exactly what the damaged file says.

mod common;

use common::{
    Scratch, Setup, Task, checked,
    llama_small::{self, random_weights, small},
    lora::spec,
    mlp, read, saved_bytes, train, with_edited_header,
};
use easylabs_api::Session;
use easylabs_engine::LlamaShape;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

/// SplitMix64: small, and the same numbers on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound.max(1) as u64).unwrap()
    }
}

/// The header as JSON, the entry of EasyLabs in it parsed too, and the data behind it.
fn parts(bytes: &[u8]) -> (Value, &[u8]) {
    let length = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    let mut header: Value = serde_json::from_slice(&bytes[8..8 + length]).unwrap();
    let entry = header["__metadata__"]["easylabs"]
        .as_str()
        .unwrap()
        .to_owned();
    header["__metadata__"]["easylabs"] = serde_json::from_str(&entry).unwrap();
    (header, &bytes[8 + length..])
}

fn damage_bytes(bytes: &mut Vec<u8>, rng: &mut Rng) {
    let header = usize::try_from(u64::from_le_bytes(bytes[..8].try_into().unwrap())).unwrap();
    // Half of the damages hit the header, which decides how the data is read.
    let within = if rng.below(2) == 0 {
        8 + header
    } else {
        bytes.len()
    };
    let at = rng.below(within);
    match rng.below(5) {
        0 => bytes[at] ^= 1 << rng.below(8),
        1 => bytes[at] = b"0123456789\"{}[],:-e"[rng.below(19)],
        2 => bytes.truncate(at),
        3 => bytes.extend_from_slice(&[0; 4]),
        _ => {
            bytes.remove(at);
        }
    }
}

fn damage_value(value: &mut Value, rng: &mut Rng) {
    let len = match value {
        Value::Object(map) => map.len(),
        Value::Array(items) => items.len(),
        _ => 0,
    };
    if len > 0 && rng.below(12) > 0 {
        let index = rng.below(len);
        let inner = match value {
            Value::Object(map) => map.iter_mut().nth(index).map(|(_, inner)| inner),
            Value::Array(items) => items.get_mut(index),
            _ => None,
        };
        return damage_value(inner.unwrap(), rng);
    }
    let odd = [
        Value::Null,
        json!(true),
        json!(-1),
        json!(0),
        json!(1),
        json!(u64::MAX),
        json!(0.5),
        json!(1e300),
        json!(""),
        json!("F32"),
        json!("F64"),
        json!([]),
        json!([0, 0]),
        json!([u64::MAX, u64::MAX]),
        json!({}),
    ];
    *value = odd[rng.below(odd.len())].clone();
}

fn damaged(good: &[u8], rng: &mut Rng) -> Vec<u8> {
    if rng.below(2) == 0 {
        let mut bytes = good.to_vec();
        damage_bytes(&mut bytes, rng);
        return bytes;
    }
    with_edited_header(good, |header, entry| {
        if rng.below(2) == 0 {
            damage_value(entry, rng);
        } else {
            let names: Vec<String> = header
                .as_object()
                .unwrap()
                .keys()
                .filter(|name| *name != "__metadata__")
                .cloned()
                .collect();
            let name = &names[rng.below(names.len())];
            damage_value(&mut header[name.as_str()], rng);
        }
    })
}

#[test]
fn a_damaged_checkpoint_is_refused_or_restored_as_it_stands() {
    let scratch = Scratch::new("damaged-checkpoint");
    let setup = Setup::new(mlp()).with_adamw();
    let mut session = setup.cpu();
    let mut task = Task::new(setup.seed);
    train(session.as_mut(), &mut task, 2);
    let good = saved_bytes(session.as_ref(), &scratch, "good");
    let mut now = good.clone();
    let mut rng = Rng(20_261_221);
    let (mut taken, mut codes) = (0, BTreeSet::new());
    for round in 0..600 {
        let bytes = damaged(&good, &mut rng);
        let path = scratch.file(&format!("damaged-{round}"));
        fs::write(&path, &bytes).unwrap();
        match session.load(checked(&path)) {
            Err(error) => {
                assert_eq!(error.code(), "EL-API-405", "round {round}: {error}");
                let text = error.to_string();
                let cause = text.rfind("(EL-").map(|at| text[at..].to_owned());
                codes.insert(cause.unwrap_or_else(|| text.clone()));
                if round % 25 == 0 {
                    let after = saved_bytes(session.as_ref(), &scratch, &format!("after-{round}"));
                    assert!(after == now, "round {round} changed the session: {text}");
                }
            }
            Ok(_) => {
                taken += 1;
                now = saved_bytes(session.as_ref(), &scratch, &format!("taken-{round}"));
                assert!(
                    parts(&now) == parts(&bytes),
                    "round {round}: read otherwise"
                );
            }
        }
        fs::remove_file(&path).unwrap();
    }
    println!("{taken} of 600 taken; {codes:?}");
    assert!(taken > 50, "{taken}");
    assert!(codes.len() >= 5, "{codes:?}");
}

fn session_of(shape: &LlamaShape) -> Box<dyn Session> {
    let mut session = llama_small::setup(shape).with_adamw().cpu();
    let (_, mut weights) = random_weights(shape, 21);
    session
        .load_weights(&mut weights, &shape.weight_plan())
        .unwrap();
    session
}

#[test]
fn a_damaged_adapter_file_is_refused_or_restored_as_it_stands() {
    let scratch = Scratch::new("damaged-adapter");
    let shape = small(true, false, 2);
    let lora = spec(4, 8.0, &["l*_attn/query", "l*_mlp/down", "embed/weight"]);
    let mut original = session_of(&shape);
    original.adapt(&lora).unwrap();
    train(original.as_mut(), &mut Task::new(22), 2);
    let path = scratch.file("good");
    original.save_adapter(&path).unwrap();
    let good = read(&path);
    let mut rng = Rng(77);
    let mut session = session_of(&shape);
    let (mut taken, mut codes) = (0, BTreeSet::new());
    for round in 0..300 {
        let bytes = damaged(&good, &mut rng);
        let path = scratch.file(&format!("damaged-{round}"));
        fs::write(&path, &bytes).unwrap();
        match session.load_adapter(checked(&path), &lora) {
            Err(error) => {
                assert_eq!(error.code(), "EL-API-405", "round {round}: {error}");
                let text = error.to_string();
                let cause = text.rfind("(EL-").map(|at| text[at..].to_owned());
                codes.insert(cause.unwrap_or_else(|| text.clone()));
                assert_eq!(
                    session.parameter_count().unwrap().frozen,
                    0,
                    "round {round}"
                );
            }
            Ok(_) => {
                taken += 1;
                let again = scratch.file(&format!("taken-{round}"));
                session.save_adapter(&again).unwrap();
                assert!(
                    parts(&read(&again)) == parts(&bytes),
                    "round {round}: read otherwise"
                );
                session = session_of(&shape);
            }
        }
    }
    println!("{taken} of 300 taken; {codes:?}");
    assert!(taken > 20, "{taken}");
    assert!(codes.len() >= 4, "{codes:?}");
}
