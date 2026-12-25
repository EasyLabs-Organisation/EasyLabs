//! Reading sample data and taking batches from it.

use easylabs_api::{HostValues, TARGET};
use easylabs_std::{Batches, IDS, SampleData};
use std::collections::BTreeSet;

fn data(lines: usize) -> SampleData {
    let text: String = (0..lines)
        .map(|line| format!("{{\"ids\":[{line},1],\"target\":[1,{line}]}}\n"))
        .collect();
    SampleData::from_json_lines(text.as_bytes()).unwrap()
}

fn ids(batch: &easylabs_api::Batch) -> Vec<i64> {
    match batch[IDS].values() {
        HostValues::I64(values) => values.clone(),
        HostValues::F32(_) => panic!("token ids are whole numbers"),
    }
}

#[test]
fn sample_data_is_read_line_by_line() {
    let data = SampleData::from_json_lines(
        b"{\"ids\":[0,1,2],\"target\":[1,2,3]}\r\n{\"ids\":[4,5,6],\"target\":[5,6,0]}",
    )
    .unwrap();
    assert_eq!(data.len(), 2);
    assert!(!data.is_empty());
    assert_eq!(data.positions(), 3);
    assert_eq!(data.largest_id(), 6);
    assert_eq!(data.largest_target(), 6);
    assert_eq!(data.examples()[1].target, [5, 6, 0]);
}

#[test]
fn a_line_that_is_not_an_example_is_refused_with_its_number() {
    let cases: [(&[u8], usize, &str); 8] = [
        (b"", 1, "holds no example"),
        (b"{\"ids\":[1],\"target\":[1]}\n\n", 2, "is not an example"),
        (
            b"{\"ids\":[1],\"target\":[1],\"extra\":1}",
            1,
            "unknown field",
        ),
        (b"{\"ids\":[],\"target\":[]}", 1, "has no positions"),
        (b"{\"ids\":[1,2],\"target\":[1]}", 1, "2 ids but 1 targets"),
        (b"{\"ids\":[1],\"target\":[-3]}", 1, "negative id -3"),
        (
            b"{\"ids\":[1,2],\"target\":[1,2]}\n{\"ids\":[1],\"target\":[1]}",
            2,
            "has 1 positions, the first line has 2",
        ),
        (b"\xff", 1, "not UTF-8"),
    ];
    for (bytes, line, words) in cases {
        let error = SampleData::from_json_lines(bytes).unwrap_err();
        assert_eq!(error.code(), "EL-STD-007", "{error}");
        let message = error.to_string();
        assert!(message.starts_with(&format!("line {line} ")), "{message}");
        assert!(message.contains(words), "{message}");
    }
}

#[test]
fn a_batch_holds_the_asked_examples_as_ids_and_targets() {
    let data = data(5);
    let batch = data.batch(&[3, 0]).unwrap();
    assert_eq!(batch[IDS].shape(), &[2, 2]);
    assert_eq!(batch[TARGET].shape(), &[2, 2]);
    assert_eq!(ids(&batch), [3, 1, 0, 1]);
    let error = data.batch(&[5]).unwrap_err();
    assert_eq!(error.code(), "EL-STD-008");
}

#[test]
fn every_pass_over_the_data_takes_every_example_once() {
    let data = data(10);
    let batches = Batches::new(&data, 5, 17).unwrap();
    let mut passes = Vec::new();
    for pass in 0..3 {
        let mut seen: Vec<i64> = Vec::new();
        for step in 0..2 {
            let batch = batches.batch(pass * 2 + step).unwrap();
            seen.extend(ids(&batch).iter().step_by(2));
        }
        let unique: BTreeSet<i64> = seen.iter().copied().collect();
        assert_eq!(unique.len(), 10, "pass {pass}: {seen:?}");
        passes.push(seen);
    }
    assert_ne!(passes[0], passes[1], "every pass is shuffled anew");
}

#[test]
fn the_batch_of_a_step_depends_on_seed_and_step_only() {
    let data = data(7);
    let batches = Batches::new(&data, 3, 5).unwrap();
    let again = Batches::new(&data, 3, 5).unwrap();
    for step in [0, 1, 2, 9, 4, 1] {
        assert_eq!(batches.batch(step).unwrap(), again.batch(step).unwrap());
    }
    // A batch may reach across the end of a pass into the next one.
    assert_eq!(ids(&batches.batch(2).unwrap()).len(), 6);
    let other = Batches::new(&data, 3, 6).unwrap();
    let differs = (0..5).any(|step| batches.batch(step).unwrap() != other.batch(step).unwrap());
    assert!(differs, "another seed gives another order");
    assert_eq!(Batches::new(&data, 0, 5).unwrap_err().code(), "EL-STD-008");
    assert_eq!(batches.batch(u64::MAX).unwrap_err().code(), "EL-STD-008");
}

#[test]
fn a_batch_too_large_to_hold_is_an_error_and_never_a_panic() {
    let data = data(96);
    // The first two sizes cannot even be counted in bytes; the last can, but no program can
    // reach that much (2^46 examples of 2 positions are 1 PiB of ids). A smaller one will not
    // do: some systems promise more memory than they have and end the program that uses it.
    for size in [usize::MAX, 1 << 60, 1 << 46] {
        let outcome = std::panic::catch_unwind(|| match Batches::new(&data, size, 17) {
            Err(error) => error,
            Ok(batches) => batches.batch(0).unwrap_err(),
        });
        let error = outcome.unwrap_or_else(|_| panic!("size {size}: a panic instead of an error"));
        assert_eq!(error.code(), "EL-STD-008", "size {size}: {error}");
    }
    // A batch larger than the data is still fine: it reaches into the next pass.
    let batches = Batches::new(&data, 200, 17).unwrap();
    assert_eq!(ids(&batches.batch(1).unwrap()).len(), 400);
}
