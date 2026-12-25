//! A number EasyLabs writes into one of its JSON files comes back to the bit when the file
//! is read again: the losses and learning rates of the event log, and the parameters of a
//! graph and of a recipe, whose fingerprints therefore stay the same as well.

use easylabs_ir::{Event, EventLog, Graph, JsonFile, ParamValue, Recipe, SCHEMA_VERSION};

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
fn the_numbers_of_the_test_cover_the_edges_of_the_format() {
    let numbers = numbers();
    assert_eq!(numbers.len(), COUNT);
    assert!(numbers.iter().all(|value| value.is_finite()));
    assert!(numbers.iter().filter(|value| value.is_subnormal()).count() > 3_000);
    assert!(numbers.iter().filter(|value| value.abs() > 1e300).count() > 3_000);
    assert!(numbers.contains(&f64::MAX) && numbers.contains(&f64::from_bits(1)));
}

#[test]
fn every_number_of_an_event_comes_back_to_the_bit() {
    let numbers = numbers();
    let mut changed = Vec::new();
    let mut log = Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    }
    .to_line()
    .unwrap();
    for (index, &loss) in numbers.iter().enumerate() {
        let learning_rate = numbers[(index + 1) % COUNT];
        let step = index as u64 + 1;
        let line = Event::Step {
            step,
            loss,
            learning_rate,
        }
        .to_line()
        .unwrap();
        match Event::from_line(&line).unwrap() {
            Event::Step {
                loss: read,
                learning_rate: rate,
                ..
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
        let finished = Event::Finished { step, loss }.to_line().unwrap();
        match Event::from_line(&finished).unwrap() {
            Event::Finished { loss: read, .. } if read.to_bits() != loss.to_bits() => {
                changed.push((loss, read));
            }
            _ => {}
        }
        log.push_str(&line);
    }
    assert_same("a line of the event log", &changed);
    // The reader of a whole log gives the same numbers.
    let parsed = EventLog::parse(log.as_bytes()).unwrap();
    let read: Vec<f64> = parsed
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Step { loss, .. } => Some(*loss),
            _ => None,
        })
        .collect();
    assert_eq!(read.len(), COUNT);
    let changed: Vec<(f64, f64)> = numbers
        .iter()
        .zip(&read)
        .filter(|(written, read)| written.to_bits() != read.to_bits())
        .map(|(written, read)| (*written, *read))
        .collect();
    assert_same("the event log", &changed);
}

const GRAPH: &str = r#"{
  "schema_version": 1,
  "name": "tiny",
  "nodes": [
    { "id": "ids", "block": "std.input_ids", "params": { "vocab": 4, "context": 2 } },
    { "id": "emb", "block": "std.embedding", "inputs": { "x": { "node": "ids", "port": "out" } },
      "params": { "vocab": 4, "width": 2 } }
  ],
  "outputs": [{ "node": "emb", "port": "out" }]
}"#;

const RECIPE: &str = r#"{
  "schema_version": 1,
  "graph": "graphs/main.json",
  "data": "data/tiny.json",
  "loss": { "id": "std.cross_entropy" },
  "optimizer": { "id": "std.adamw" },
  "schedule": { "id": "std.constant", "params": { "lr": 0.02 } },
  "steps": 3,
  "batch": 2,
  "seed": 7,
  "device": "cpu",
  "checkpoint_every": 1
}"#;

fn float(value: Option<&ParamValue>) -> f64 {
    match value {
        Some(ParamValue::Float(number)) => *number,
        other => panic!("not a number with a fraction: {other:?}"),
    }
}

#[test]
fn every_parameter_of_a_graph_comes_back_to_the_bit_with_the_same_fingerprint() {
    let mut graph = Graph::from_json(GRAPH.as_bytes()).unwrap();
    let mut changed = Vec::new();
    let mut other_fingerprints = 0;
    for value in numbers() {
        graph.nodes[1]
            .params
            .insert("scale".to_owned(), ParamValue::Float(value));
        let written = graph.fingerprint().unwrap();
        let back = Graph::from_json(&graph.to_json().unwrap()).unwrap();
        let read = float(back.nodes[1].params.get("scale"));
        if read.to_bits() != value.to_bits() {
            changed.push((value, read));
        }
        if back.fingerprint().unwrap() != written {
            other_fingerprints += 1;
        }
    }
    assert_same("a parameter of a graph", &changed);
    assert_eq!(other_fingerprints, 0, "fingerprints changed by reading");
}

#[test]
fn every_parameter_of_a_recipe_comes_back_to_the_bit_with_the_same_fingerprint() {
    let mut recipe = Recipe::from_json(RECIPE.as_bytes()).unwrap();
    let mut changed = Vec::new();
    let mut other_fingerprints = 0;
    for value in numbers() {
        recipe
            .schedule
            .params
            .insert("lr".to_owned(), ParamValue::Float(value));
        let written = recipe.fingerprint().unwrap();
        let back = Recipe::from_json(&recipe.to_json().unwrap()).unwrap();
        let read = float(back.schedule.params.get("lr"));
        if read.to_bits() != value.to_bits() {
            changed.push((value, read));
        }
        if back.fingerprint().unwrap() != written {
            other_fingerprints += 1;
        }
    }
    assert_same("a parameter of a recipe", &changed);
    assert_eq!(other_fingerprints, 0, "fingerprints changed by reading");
}
