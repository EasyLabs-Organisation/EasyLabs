//! A state written is checked against a running sum of the states: the cost of one write
//! does not grow with the number of states written before it. Alone in its test binary, so
//! that no other test runs beside the measurement.

mod common;

use common::*;
use easylabs_api::{BlockKind, Loss, Params, RefOps};
use easylabs_script::compile;
use std::time::{Duration, Instant};

/// How long one call takes that writes `count` new states.
fn time_to_write(count: usize) -> Duration {
    let body = format!("for i in 0..{count} {{ set_state(\"k\" + i, x); }}\n    x");
    let source = format!("fn loss(x, y) {{\n    {body}\n}}");
    let mut script = compile(&source, BlockKind::Loss, &limits())
        .expect("the script compiles")
        .instance(&Params::default())
        .expect("the instance starts");
    let mut ops = RefOps::new(0);
    let x = tensor(&mut ops, &[2, 2], &[1.0, 2.0, 3.0, 4.0]);
    let start = Instant::now();
    script.loss(&mut ops, x, x).expect("the call passes");
    start.elapsed()
}

#[test]
fn many_new_states_cost_about_as_much_per_state_as_few() {
    // The shortest call counts, because everything else a computer does only adds time. A busy
    // one gets more tries; a cost that grows with the states before it fails in all of them.
    let (mut few, mut many) = (Duration::MAX, Duration::MAX);
    for calls in 1..=60 {
        few = few.min(time_to_write(500));
        many = many.min(time_to_write(4000));
        // Eight times the states: about eight times the time with a running sum, about 64
        // times if every write cost as much again for each state before it, as copying their
        // sizes did. A cheap addition over the states before it is too small next to the
        // fixed cost of a write to show at these numbers.
        if calls >= 3 && many < few * 24 {
            return;
        }
    }
    panic!("500 states {few:?}, 4000 states {many:?}");
}
