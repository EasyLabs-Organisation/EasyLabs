//! The fast trainer and the fast encoder against a slow, obviously correct version of the
//! same rules, on texts from a fixed seed.

mod common;

use common::{Rng, never_cancel, roomy_limits};
use easylabs_tokenizer::{BpeConfig, BpeTokenizer, Tokenizer};
use std::collections::BTreeMap;

/// The rules, written the slow way: count every adjacent pair (overlapping ones too) over all
/// texts, take the highest count (smallest pair on a tie), and replace it from the left in
/// every text; repeat until the target size or until the best count is below the minimum.
fn naive_train(
    texts: &[&str],
    merges_wanted: usize,
    min_count: usize,
) -> (Vec<[u32; 2]>, Vec<Vec<u32>>) {
    let mut segments: Vec<Vec<u32>> = texts
        .iter()
        .map(|text| text.bytes().map(u32::from).collect())
        .collect();
    let mut merges = Vec::new();
    while merges.len() < merges_wanted {
        let mut counts: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for segment in &segments {
            for pair in segment.windows(2) {
                *counts.entry((pair[0], pair[1])).or_default() += 1;
            }
        }
        let mut best: Option<((u32, u32), usize)> = None;
        for (&pair, &count) in &counts {
            if best.is_none_or(|(_, top)| count > top) {
                best = Some((pair, count));
            }
        }
        let Some(((left, right), count)) = best else {
            break;
        };
        if count < min_count {
            break;
        }
        let merged = 256 + u32::try_from(merges.len()).unwrap();
        merges.push([left, right]);
        for segment in &mut segments {
            let mut next = Vec::with_capacity(segment.len());
            let mut index = 0;
            while index < segment.len() {
                if index + 1 < segment.len()
                    && segment[index] == left
                    && segment[index + 1] == right
                {
                    next.push(merged);
                    index += 2;
                } else {
                    next.push(segment[index]);
                    index += 1;
                }
            }
            *segment = next;
        }
    }
    (merges, segments)
}

fn compare(texts: &[&str], merges_wanted: usize, min_count: u32, label: &str) {
    let (expected_merges, expected_tokens) = naive_train(texts, merges_wanted, min_count as usize);
    let config = BpeConfig {
        vocab_size: 256 + merges_wanted,
        special_tokens: Vec::new(),
        min_pair_count: min_count,
    };
    let tokenizer = BpeTokenizer::train(
        texts.iter().copied(),
        &config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap();
    assert_eq!(tokenizer.merges(), expected_merges, "{label}: merges");
    for (index, text) in texts.iter().enumerate() {
        let ids = tokenizer.encode(text);
        assert_eq!(
            ids, expected_tokens[index],
            "{label}: text {index} encodes as trained"
        );
        assert_eq!(
            tokenizer.decode(&ids).unwrap(),
            *text,
            "{label}: text {index}"
        );
    }
}

#[test]
fn a_small_alphabet_stresses_overlapping_pairs() {
    for seed in 0..40 {
        let mut rng = Rng(seed);
        let alphabet_size = 2 + rng.below(3);
        let texts: Vec<String> = (0..1 + rng.below(4))
            .map(|_| {
                let length = rng.below(80);
                (0..length)
                    .map(|_| char::from(b'a' + u8::try_from(rng.below(alphabet_size)).unwrap()))
                    .collect()
            })
            .collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        let min_count = 1 + u32::try_from(rng.below(2)).unwrap();
        compare(
            &texts,
            1 + usize::try_from(rng.below(60)).unwrap(),
            min_count,
            &format!("small alphabet, seed {seed}"),
        );
    }
}

#[test]
fn prose_from_a_fixed_seed_matches_the_slow_version() {
    for seed in 100..106 {
        let mut rng = Rng(seed);
        let text = rng.prose(300, 60, 1_500);
        // The prose is ASCII, so every byte position is a character boundary.
        let (first, second) = text.split_at(text.len() / 2);
        compare(&[first, second], 80, 2, &format!("prose, seed {seed}"));
    }
}

#[test]
fn mixed_characters_from_a_fixed_seed_match_the_slow_version() {
    for seed in 200..208 {
        let mut rng = Rng(seed);
        let texts: Vec<String> = (0..3).map(|_| rng.text(120)).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        compare(&texts, 40, 1, &format!("mixed characters, seed {seed}"));
    }
}

#[test]
fn encoding_a_new_text_follows_the_merges_in_order() {
    // Reference for encoding: apply the merges one after the other from the left.
    let mut rng = Rng(300);
    let training = rng.prose(500, 80, 3_000);
    let config = BpeConfig {
        vocab_size: 256 + 120,
        special_tokens: Vec::new(),
        min_pair_count: 1,
    };
    let tokenizer = BpeTokenizer::train(
        [training.as_str()],
        &config,
        &roomy_limits(),
        &mut never_cancel(),
    )
    .unwrap();
    for seed in 0..20 {
        let mut text_rng = Rng(1_000 + seed);
        let text = if seed % 2 == 0 {
            text_rng.text(200)
        } else {
            text_rng.prose(60, 80, 300)
        };
        let mut expected: Vec<u32> = text.bytes().map(u32::from).collect();
        for (index, pair) in tokenizer.merges().iter().enumerate() {
            let merged = 256 + u32::try_from(index).unwrap();
            let mut next = Vec::with_capacity(expected.len());
            let mut at = 0;
            while at < expected.len() {
                if at + 1 < expected.len() && expected[at] == pair[0] && expected[at + 1] == pair[1]
                {
                    next.push(merged);
                    at += 2;
                } else {
                    next.push(expected[at]);
                    at += 1;
                }
            }
            expected = next;
        }
        assert_eq!(tokenizer.encode(&text), expected, "seed {seed}");
    }
}
