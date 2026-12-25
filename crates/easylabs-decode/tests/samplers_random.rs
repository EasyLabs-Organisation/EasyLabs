//! Random choices through the `Sampler` trait on the reference operations: frequencies
//! over many draws, repetition with the seed, and only valid token ids for every seed and
//! every draw, not just the first.

mod common;

use common::{ln, repeated, sample_rows};
use easylabs_api::{Generator, Ops, RefOps, Sampler};
use easylabs_decode::{ChainSampler, HISTORY_KEY, SamplerSettings};

fn off() -> SamplerSettings {
    SamplerSettings::default()
}

/// Draws `draws` tokens from one row and counts how often each id came up.
fn frequencies(settings: SamplerSettings, row: &[f32], draws: usize, seed: u64) -> Vec<f64> {
    let mut sampler = ChainSampler::new(settings).unwrap();
    let chosen = sample_rows(&mut sampler, &repeated(row, draws), seed);
    let mut counts = vec![0usize; row.len()];
    for id in chosen {
        counts[id as usize] += 1;
    }
    counts
        .into_iter()
        .map(|count| count as f64 / draws as f64)
        .collect()
}

/// Holds every observed share to its expectation within five standard deviations of a
/// share over `draws` independent draws, sqrt(p (1 - p) / draws). For a sound generator a
/// single share leaves that band with a chance below 6e-7; a share that is off by a
/// systematic error of one percent point or more is caught at 40 000 draws, where five
/// deviations are at most 0.0125. An expected share of 0 has to be observed as exactly 0.
fn assert_shares(found: &[f64], expected: &[f64], draws: usize) {
    for (id, (found, expected)) in found.iter().zip(expected).enumerate() {
        let deviation = (expected * (1.0 - expected) / draws as f64).sqrt();
        let tolerance = 5.0 * deviation;
        assert!(
            (found - expected).abs() <= tolerance,
            "id {id}: share {found}, expected {expected} within {tolerance} (all: {found:?})"
        );
    }
}

const DRAWS: usize = 40_000;

#[test]
fn plain_sampling_follows_the_softmax() {
    let row = [ln(0.5), ln(0.3), ln(0.15), ln(0.05)];
    let found = frequencies(off(), &row, DRAWS, 7);
    assert_shares(&found, &[0.5, 0.3, 0.15, 0.05], DRAWS);
}

#[test]
fn filtered_sampling_follows_the_filtered_distribution() {
    let row = [ln(0.5), ln(0.3), ln(0.15), ln(0.05)];
    // Top-k 2: 0.5 and 0.3 scaled to 0.625 and 0.375.
    let top_k = SamplerSettings { top_k: 2, ..off() };
    assert_shares(
        &frequencies(top_k, &row, DRAWS, 11),
        &[0.625, 0.375, 0.0, 0.0],
        DRAWS,
    );
    // Top-p 0.9: 0.5 + 0.3 + 0.15 = 0.95 reaches it; scaled by 1/0.95.
    let top_p = SamplerSettings {
        top_p: 0.9,
        ..off()
    };
    assert_shares(
        &frequencies(top_p, &row, DRAWS, 12),
        &[0.5 / 0.95, 0.3 / 0.95, 0.15 / 0.95, 0.0],
        DRAWS,
    );
    // Min-p 0.25: a share of at least 0.125 stays; 0.5, 0.3 and 0.15 scaled by 1/0.95.
    let min_p = SamplerSettings {
        min_p: 0.25,
        ..off()
    };
    assert_shares(
        &frequencies(min_p, &row, DRAWS, 13),
        &[0.5 / 0.95, 0.3 / 0.95, 0.15 / 0.95, 0.0],
        DRAWS,
    );
    // Temperature 0.5 squares the shares: 0.25, 0.09, 0.0225, 0.0025 over their sum 0.365.
    let cold = SamplerSettings {
        temperature: 0.5,
        ..off()
    };
    let sum = 0.25 + 0.09 + 0.0225 + 0.0025;
    assert_shares(
        &frequencies(cold, &row, DRAWS, 14),
        &[0.25 / sum, 0.09 / sum, 0.0225 / sum, 0.0025 / sum],
        DRAWS,
    );
}

#[test]
fn the_same_seed_gives_the_same_tokens_and_another_seed_other_tokens() {
    let row = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let rows = repeated(&row, 200);
    let draw = |seed| {
        let mut sampler = ChainSampler::new(off()).unwrap();
        sample_rows(&mut sampler, &rows, seed)
    };
    assert_eq!(draw(3), draw(3));
    assert_ne!(draw(3), draw(4));
}

#[test]
fn consecutive_calls_continue_the_random_stream_and_repeat_as_a_whole() {
    let run = |seed| {
        let mut ops = RefOps::new(seed);
        let mut sampler = ChainSampler::new(off()).unwrap();
        let mut chosen = Vec::new();
        for _ in 0..50 {
            ops.end_step();
            let logits = ops.tensor_f32(&[4], &[0.0; 4]).unwrap();
            let token = sampler.sample(&mut ops, logits).unwrap();
            chosen.push(ops.item(token).unwrap());
        }
        chosen
    };
    let first = run(21);
    assert_eq!(first, run(21));
    // Fifty draws from four equal tokens that all come out the same would mean that the
    // stream does not move on.
    assert!(first.iter().any(|token| *token != first[0]));
}

/// Random logits with about a quarter of the tokens masked, at least one left per row.
fn random_rows(generator: &mut Generator, rows: usize, vocab: usize) -> Vec<Vec<f32>> {
    (0..rows)
        .map(|_| {
            let mut row: Vec<f32> = (0..vocab)
                .map(|_| {
                    if generator.unit() < 0.25 {
                        f32::NEG_INFINITY
                    } else {
                        generator.uniform(-8.0, 8.0)
                    }
                })
                .collect();
            let keep = (generator.next_u64() % vocab as u64) as usize;
            row[keep] = generator.uniform(-8.0, 8.0);
            row
        })
        .collect()
}

#[test]
fn every_draw_for_every_seed_is_a_valid_candidate() {
    let variants = [
        off(),
        SamplerSettings::greedy(),
        SamplerSettings { top_k: 3, ..off() },
        SamplerSettings {
            top_p: 0.6,
            ..off()
        },
        SamplerSettings {
            min_p: 0.2,
            ..off()
        },
        SamplerSettings {
            temperature: 1e-6,
            ..off()
        },
        SamplerSettings {
            temperature: 50.0,
            ..off()
        },
        SamplerSettings {
            repetition_penalty: 1.8,
            temperature: 0.7,
            top_k: 5,
            top_p: 0.95,
            min_p: 0.05,
        },
    ];
    let vocab = 9;
    let history = [1u32, 4, 4, 8];
    let mut checked = 0usize;
    for seed in 0..60u64 {
        let mut generator = Generator::for_name(seed, "rows");
        let rows = random_rows(&mut generator, 32, vocab);
        for settings in variants {
            // A history belongs to one sequence, so each row is a choice of its own, all with
            // the same history and the same random numbers of the seed.
            let mut ops = RefOps::new(seed);
            let recorded = ops
                .tensor_i64(&[history.len()], &history.map(i64::from))
                .unwrap();
            ops.set_state(HISTORY_KEY, recorded).unwrap();
            let mut sampler = ChainSampler::new(settings).unwrap();
            let mut chosen = Vec::with_capacity(rows.len());
            for row in &rows {
                let logits = ops.tensor_f32(&[1, vocab], row).unwrap();
                let one = sampler.sample(&mut ops, logits).unwrap();
                chosen.extend(ops.read(one).unwrap());
            }
            for (row, id) in rows.iter().zip(&chosen) {
                assert!(
                    id.fract() == 0.0 && *id >= 0.0 && (*id as usize) < vocab,
                    "{id}"
                );
                let id = *id as u32;
                assert!(
                    row[id as usize].is_finite(),
                    "seed {seed}: masked token {id}"
                );
                let distribution = settings.distribution(row, &history).unwrap();
                assert!(
                    distribution.probability(id) > 0.0,
                    "seed {seed}, {settings:?}: token {id} is no candidate"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 60 * variants.len() * 32);
}
