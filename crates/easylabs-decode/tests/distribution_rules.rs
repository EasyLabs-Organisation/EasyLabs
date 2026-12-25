//! The rules the distribution of the next token keeps, each tried on many cases generated
//! from fixed seeds and on its edge cases one by one.
//!
//! 1. After every filter and every chain of filters the shares are finite, above 0, at
//!    most 1, and add up to 1; a token with the logit minus infinity is never a candidate.
//! 2. Greedy choice takes the token with the highest logit after the penalty. Of equal
//!    ones it takes the one with the higher logit as given, then the lower id, and so does
//!    the ranking of top-k where weights are equal.
//! 3. The repetition penalty lowers the share of a token seen before, whatever the sign of
//!    its logit, and a penalty below 1 raises it.
//! 4. The penalty changes nothing between two tokens that are both seen or both unseen:
//!    the log of the ratio of their shares stays (difference of logits) / temperature. A
//!    history that holds every token gives the distribution of an empty history.
//! 5. Adding the same number to every logit changes nothing.
//! 6. Top-p keeps the shortest run of most likely tokens whose shares reach `top_p` of
//!    the whole, measured exactly, however small the rest of the whole is.
//! 7. Min-p keeps exactly the tokens whose share is at least `min_p` times the best.
//! 8. A logit that is not a number or plus infinity is refused; minus infinity rules a
//!    single token out, and logits that are all minus infinity are refused. A history that
//!    names a token outside the vocabulary is refused, whatever the settings.

use easylabs_decode::{DecodeError, SamplerSettings, TokenDistribution, log_softmax};

/// A small generator of pseudo-random numbers (SplitMix64), so that a rule can be tried on
/// many cases from a fixed seed without a dependency.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next_u64() % (high - low + 1)
    }

    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.range(0, choices.len() as u64 - 1) as usize]
    }
}

/// Logits of many kinds: small whole numbers, ordinary numbers, near ties far below the
/// size of the logits, huge numbers, and tokens ruled out.
fn random_logits(rng: &mut Rng) -> Vec<f32> {
    let size = rng.range(1, 12) as usize;
    let kind = rng.range(0, 4);
    let mut found: Vec<f32> = (0..size)
        .map(|_| match kind {
            0 => rng.range(0, 8) as f32 - 4.0,
            1 => (rng.unit() * 100.0 - 50.0) as f32,
            2 => rng.pick(&[0.0, 1e-20, -1e-20, 2e-20, 1e-30]),
            3 => rng.pick(&[f32::MAX, f32::MIN, 1e30, -1e30, 0.0]),
            _ => rng.pick(&[1.0, 1.0 + f32::EPSILON, 1.0 - f32::EPSILON / 2.0, -3.0]),
        })
        .collect();
    if size > 1 && rng.range(0, 3) == 0 {
        let at = rng.range(0, size as u64 - 1) as usize;
        found[at] = f32::NEG_INFINITY;
    }
    found
}

fn random_history(rng: &mut Rng, size: usize) -> Vec<u32> {
    let count = rng.range(0, 2 * size as u64);
    (0..count)
        .map(|_| rng.range(0, size as u64 - 1) as u32)
        .collect()
}

fn random_settings(rng: &mut Rng) -> SamplerSettings {
    SamplerSettings {
        repetition_penalty: rng.pick(&[1.0, 1.0, 2.0, 0.5, 1.3, 1.0 + 1e-12, 100.0, 1e-3]),
        temperature: rng.pick(&[0.0, 1e-24, 1e-3, 0.7, 1.0, 3.0, 1e6]),
        top_k: rng.pick(&[0, 0, 1, 2, 5]),
        top_p: rng.pick(&[1.0, 1.0, 0.5, 0.9, 0.3, 1e-9]),
        min_p: rng.pick(&[0.0, 0.0, 0.1, 0.5, 1.0]),
    }
}

/// Checks rule 1 on one distribution.
fn check_shares(distribution: &TokenDistribution, logits: &[f32], what: &str) {
    let candidates = distribution.candidates();
    assert!(!candidates.is_empty(), "{what}");
    let mut total = 0.0;
    for (index, candidate) in candidates.iter().enumerate() {
        assert!(
            candidate.probability.is_finite()
                && candidate.probability > 0.0
                && candidate.probability <= 1.0,
            "{what}: {candidate:?}"
        );
        assert!(
            candidate.log_probability.is_finite(),
            "{what}: {candidate:?}"
        );
        assert!(
            (candidate.log_probability.exp() - candidate.probability).abs()
                <= 1e-15 * candidate.probability,
            "{what}: {candidate:?}"
        );
        assert_ne!(
            logits[candidate.id as usize],
            f32::NEG_INFINITY,
            "{what}: a ruled-out token is a candidate"
        );
        if index > 0 {
            assert!(candidates[index - 1].id < candidate.id, "{what}");
        }
        total += candidate.probability;
    }
    assert!(
        (total - 1.0).abs() <= 1e-14 * candidates.len() as f64,
        "{what}: the shares add up to {total}"
    );
}

/// The log of the penalty for each token: `ln(penalty)` for a token in the history, else 0.
fn cuts(size: usize, history: &[u32], penalty: f64) -> Vec<f64> {
    let mut seen = vec![false; size];
    for id in history {
        seen[*id as usize] = true;
    }
    seen.iter()
        .map(|seen| if *seen { penalty.ln() } else { 0.0 })
        .collect()
}

/// Whether token `i` ranks above token `j` for greedy choice, decided pair by pair: in the
/// same group of seen or unseen tokens the penalty cancels and the logits decide; across
/// the groups the difference of the logits is compared with the difference of the cuts.
fn ranks_above(logits: &[f32], cuts: &[f64], i: usize, j: usize) -> bool {
    let (li, lj) = (f64::from(logits[i]), f64::from(logits[j]));
    let weight = if cuts[i] == cuts[j] {
        li.partial_cmp(&lj).unwrap()
    } else {
        (li - lj).partial_cmp(&(cuts[i] - cuts[j])).unwrap()
    };
    match weight {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => li > lj || (li == lj && i < j),
    }
}

#[test]
fn shares_are_finite_positive_and_add_up_to_one_after_every_filter() {
    let mut rng = Rng(1);
    for case in 0..20_000 {
        let logits = random_logits(&mut rng);
        let history = random_history(&mut rng, logits.len());
        let settings = random_settings(&mut rng);
        let what = format!("case {case}: {settings:?} on {logits:?} after {history:?}");
        let distribution = settings.distribution(&logits, &history).unwrap();
        check_shares(&distribution, &logits, &what);
        if settings.temperature == 0.0 {
            assert_eq!(distribution.candidates().len(), 1, "{what}");
        }
        // Each filter alone.
        for alone in [
            SamplerSettings {
                top_k: settings.top_k,
                ..SamplerSettings::default()
            },
            SamplerSettings {
                top_p: settings.top_p,
                ..SamplerSettings::default()
            },
            SamplerSettings {
                min_p: settings.min_p,
                ..SamplerSettings::default()
            },
            SamplerSettings {
                repetition_penalty: settings.repetition_penalty,
                ..SamplerSettings::default()
            },
            SamplerSettings {
                temperature: settings.temperature,
                ..SamplerSettings::default()
            },
        ] {
            check_shares(
                &alone.distribution(&logits, &history).unwrap(),
                &logits,
                &what,
            );
        }
        let shares = log_softmax(&logits).unwrap();
        let total: f64 = shares.iter().map(|share| share.exp()).sum();
        assert!((total - 1.0).abs() <= 1e-14 * logits.len() as f64, "{what}");
    }
}

#[test]
fn greedy_takes_the_highest_logit_after_the_penalty_and_breaks_ties_by_a_fixed_rule() {
    let mut rng = Rng(2);
    for case in 0..20_000 {
        let logits = random_logits(&mut rng);
        let history = random_history(&mut rng, logits.len());
        let mut settings = random_settings(&mut rng);
        settings.temperature = 0.0;
        let cuts = cuts(logits.len(), &history, settings.repetition_penalty);
        let expected = (0..logits.len())
            .filter(|id| logits[*id] != f32::NEG_INFINITY)
            .reduce(|best, id| {
                if ranks_above(&logits, &cuts, id, best) {
                    id
                } else {
                    best
                }
            })
            .unwrap();
        let distribution = settings.distribution(&logits, &history).unwrap();
        assert_eq!(
            distribution.candidates()[0].id as usize,
            expected,
            "case {case}: {settings:?} on {logits:?} after {history:?}"
        );
    }
    // Equal logits: the lower id.
    let greedy = SamplerSettings::greedy();
    assert_eq!(
        greedy
            .distribution(&[2.0, 2.0, 2.0], &[])
            .unwrap()
            .candidates()[0]
            .id,
        0
    );
    // Equal weights after the penalty: the higher logit as given. A penalty whose logarithm
    // is a number a logit can hold exactly makes the tie exact.
    let (penalty, cut) = (1..64)
        .map(|k| f64::from(k) / 8.0)
        .map(|cut| (cut.exp(), cut))
        .find(|(penalty, cut)| penalty.ln() == *cut && f64::from(*cut as f32) == *cut)
        .unwrap();
    let tie = SamplerSettings {
        repetition_penalty: penalty,
        ..greedy
    };
    // Token 1 has the logit `cut` and is seen: its weight is cut - cut = 0, as token 0's.
    let found = tie.distribution(&[0.0, cut as f32], &[1]).unwrap();
    assert_eq!(found.candidates()[0].id, 1, "penalty {penalty}");
}

#[test]
fn the_penalty_lowers_a_seen_token_whatever_the_sign_of_its_logit() {
    let mut rng = Rng(3);
    let mut checked = 0;
    for _ in 0..20_000 {
        let logits = random_logits(&mut rng);
        if logits.len() < 2 {
            continue;
        }
        let seen = rng.range(0, logits.len() as u64 - 1) as u32;
        let penalty = rng.pick(&[2.0, 1.3, 1.0 + 1e-9, 100.0, 0.5, 0.9]);
        let temperature = rng.pick(&[1e-3, 0.7, 1.0, 3.0]);
        let plain = SamplerSettings {
            temperature,
            ..SamplerSettings::default()
        };
        let penalised = SamplerSettings {
            repetition_penalty: penalty,
            ..plain
        };
        let before = plain.distribution(&logits, &[]).unwrap().probability(seen);
        let after = penalised
            .distribution(&logits, &[seen, seen])
            .unwrap()
            .probability(seen);
        let others_possible = logits
            .iter()
            .enumerate()
            .any(|(id, logit)| id != seen as usize && *logit != f32::NEG_INFINITY);
        let what =
            format!("{logits:?}, token {seen}, penalty {penalty}, temperature {temperature}");
        if penalty > 1.0 {
            assert!(after <= before, "{what}: {before} -> {after}");
            if others_possible && before > 1e-300 && before < 0.99 {
                assert!(after < before, "{what}: {before} -> {after}");
                checked += 1;
            }
        } else {
            assert!(after >= before, "{what}: {before} -> {after}");
        }
    }
    assert!(checked > 1000, "{checked}");
    // A hard case: two equal negative logits, token 0 seen twice, penalty 2: the
    // chance of token 0 is halved once, so the shares are 1/3 and 2/3.
    let found = SamplerSettings {
        repetition_penalty: 2.0,
        ..SamplerSettings::default()
    }
    .distribution(&[-3.0, -3.0], &[0, 0])
    .unwrap();
    assert!((found.probability(0) - 1.0 / 3.0).abs() < 1e-15);
    assert!((found.probability(1) - 2.0 / 3.0).abs() < 1e-15);
}

#[test]
fn the_penalty_changes_nothing_between_two_tokens_of_the_same_group() {
    // log(p_i / p_j) = (l_i - l_j) / T for two candidates that are both seen or both
    // unseen, and (l_i - l_j - c_i + c_j) / T across the groups, with c = ln(penalty) for a
    // seen token. A hard case: logits 0 and 1e-20 at T = 1e-24, both seen with
    // penalty 2: the ratio is exp(-1e4), so token 1 is certain, as without a history.
    let mut rng = Rng(4);
    let tiny = SamplerSettings {
        repetition_penalty: 2.0,
        temperature: 1e-24,
        ..SamplerSettings::default()
    };
    for history in [&[][..], &[0, 1][..]] {
        let found = tiny.distribution(&[0.0, 1e-20], history).unwrap();
        assert_eq!(found.probability(1), 1.0, "history {history:?}");
        assert_eq!(found.probability(0), 0.0, "history {history:?}");
    }
    let mut compared = 0;
    for case in 0..20_000 {
        let logits = random_logits(&mut rng);
        let history = random_history(&mut rng, logits.len());
        let mut settings = random_settings(&mut rng);
        if settings.temperature == 0.0 {
            settings.temperature = 1.0;
        }
        let what = format!("case {case}: {settings:?} on {logits:?} after {history:?}");
        // A history of every token is the same as none.
        let every: Vec<u32> = (0..logits.len() as u32).collect();
        assert_eq!(
            settings.distribution(&logits, &every).unwrap(),
            settings.distribution(&logits, &[]).unwrap(),
            "{what}"
        );
        let cuts = cuts(logits.len(), &history, settings.repetition_penalty);
        let distribution = settings.distribution(&logits, &history).unwrap();
        let candidates = distribution.candidates();
        for first in candidates {
            for second in candidates {
                let (i, j) = (first.id as usize, second.id as usize);
                let expected = (f64::from(logits[i]) - f64::from(logits[j])) / settings.temperature
                    - (cuts[i] - cuts[j]) / settings.temperature;
                let found = first.log_probability - second.log_probability;
                assert!(
                    (found - expected).abs() <= 1e-9 * (1.0 + expected.abs()),
                    "{what}: tokens {i} and {j}: {found} against {expected}"
                );
                compared += 1;
            }
        }
    }
    assert!(compared > 50_000, "{compared}");
}

#[test]
fn adding_one_number_to_every_logit_changes_nothing() {
    // Whole logits from -8 to 8 plus a power of two up to 2^20: every sum is exact in f32.
    let mut rng = Rng(5);
    for case in 0..5000 {
        let size = rng.range(1, 10) as usize;
        let logits: Vec<f32> = (0..size).map(|_| rng.range(0, 16) as f32 - 8.0).collect();
        let shift = rng.pick(&[1.0, -1.0]) * 2_f32.powi(rng.range(0, 20) as i32);
        let moved: Vec<f32> = logits.iter().map(|logit| logit + shift).collect();
        let history = random_history(&mut rng, size);
        let settings = random_settings(&mut rng);
        assert_eq!(
            settings.distribution(&moved, &history).unwrap(),
            settings.distribution(&logits, &history).unwrap(),
            "case {case}: {settings:?} on {logits:?} + {shift} after {history:?}"
        );
    }
}

#[test]
fn top_p_is_measured_exactly_however_small_the_rest_is() {
    // m tokens with the logit 0 (share 1 each) and r tokens with the logit -L (share e^-L
    // each, far below the rounding of m). With p = j/m, 0 < j < m, the border is
    // p * (m + r e^-L) = j + j r e^-L / m, strictly above j: j tokens fall short by a hair,
    // so j + 1 tokens stay. The smallest such case is m = 2, r = 1, L = 40, p = 1/2.
    let mut rng = Rng(6);
    for case in 0..5000 {
        let m = rng.pick(&[2_u32, 4, 8, 16]);
        let r = rng.range(1, 6) as usize;
        let depth = rng.range(37, 80) as f32;
        let j = rng.range(1, u64::from(m) - 1) as u32;
        let mut logits = vec![0.0_f32; m as usize];
        logits.extend(std::iter::repeat_n(-depth, r));
        let settings = SamplerSettings {
            top_p: f64::from(j) / f64::from(m),
            ..SamplerSettings::default()
        };
        let found = settings.distribution(&logits, &[]).unwrap();
        let kept: Vec<u32> = found.candidates().iter().map(|c| c.id).collect();
        assert_eq!(
            kept,
            (0..=j).collect::<Vec<_>>(),
            "case {case}: m {m}, r {r}, L {depth}, p {j}/{m}"
        );
    }
    // With p a hair above 1/2 the same two stay, each with half.
    let found = SamplerSettings {
        top_p: 0.5_f64.next_up(),
        ..SamplerSettings::default()
    }
    .distribution(&[0.0, 0.0, -40.0], &[])
    .unwrap();
    assert_eq!(found.candidates().len(), 2);
}

#[test]
fn top_p_keeps_the_shortest_run_that_reaches_the_border() {
    // On ordinary logits the set is checked against a plain calculation, away from the
    // border by a margin far above the rounding.
    let mut rng = Rng(7);
    let mut checked = 0;
    for _ in 0..20_000 {
        let size = rng.range(2, 12) as usize;
        let logits: Vec<f32> = (0..size)
            .map(|_| (rng.unit() * 10.0 - 5.0) as f32)
            .collect();
        let top_p: f64 = rng.pick(&[0.1, 0.3, 0.5, 0.7, 0.9, 0.99]);
        let mut order: Vec<usize> = (0..size).collect();
        order.sort_by(|a, b| logits[*b].partial_cmp(&logits[*a]).unwrap().then(a.cmp(b)));
        let best = f64::from(logits[order[0]]);
        let shares: Vec<f64> = order
            .iter()
            .map(|id| (f64::from(logits[*id]) - best).exp())
            .collect();
        let whole: f64 = shares.iter().sum();
        let mut sum = 0.0;
        let mut expected = Vec::new();
        let mut near_border = false;
        for (id, share) in order.iter().zip(&shares) {
            sum += share;
            expected.push(*id as u32);
            near_border |= (sum - top_p * whole).abs() < 1e-9 * whole;
            if sum >= top_p * whole {
                break;
            }
        }
        if near_border {
            continue;
        }
        expected.sort_unstable();
        let found = SamplerSettings {
            top_p,
            ..SamplerSettings::default()
        }
        .distribution(&logits, &[])
        .unwrap();
        let kept: Vec<u32> = found.candidates().iter().map(|c| c.id).collect();
        assert_eq!(kept, expected, "{logits:?}, top_p {top_p}");
        checked += 1;
    }
    assert!(checked > 15_000, "{checked}");
}

#[test]
fn min_p_keeps_exactly_the_tokens_at_or_above_its_share_of_the_best() {
    let mut rng = Rng(8);
    for _ in 0..20_000 {
        let size = rng.range(1, 12) as usize;
        let logits: Vec<f32> = (0..size)
            .map(|_| (rng.unit() * 10.0 - 5.0) as f32)
            .collect();
        let min_p: f64 = rng.pick(&[0.01, 0.1, 0.3, 0.5, 0.9]);
        let best = logits.iter().copied().fold(f32::MIN, f32::max);
        let border = min_p.ln();
        let mut expected = Vec::new();
        let mut near_border = false;
        for (id, logit) in logits.iter().enumerate() {
            let weight = f64::from(*logit) - f64::from(best);
            near_border |= (weight - border).abs() < 1e-12;
            if weight >= border {
                expected.push(id as u32);
            }
        }
        if near_border {
            continue;
        }
        let found = SamplerSettings {
            min_p,
            ..SamplerSettings::default()
        }
        .distribution(&logits, &[])
        .unwrap();
        let kept: Vec<u32> = found.candidates().iter().map(|c| c.id).collect();
        assert_eq!(kept, expected, "{logits:?}, min_p {min_p}");
    }
}

#[test]
fn minus_infinity_rules_out_one_token_and_other_non_numbers_are_refused() {
    let settings = SamplerSettings::default();
    let found = settings
        .distribution(&[0.0, f32::NEG_INFINITY], &[])
        .unwrap();
    assert_eq!(found.candidates().len(), 1);
    assert_eq!(found.probability(0), 1.0);
    assert_eq!(
        settings.distribution(&[f32::NEG_INFINITY; 2], &[]),
        Err(DecodeError::NoPossibleToken)
    );
    for bad in [f32::NAN, f32::INFINITY, -f32::NAN] {
        assert!(matches!(
            settings.distribution(&[0.0, bad], &[]),
            Err(DecodeError::NotANumber { id: 1, .. })
        ));
        assert!(matches!(
            log_softmax(&[0.0, bad]),
            Err(DecodeError::NotANumber { id: 1, .. })
        ));
    }
    // A masked token stays out under every setting, also when it is the only one seen.
    let mut rng = Rng(9);
    for _ in 0..2000 {
        let settings = random_settings(&mut rng);
        let found = settings
            .distribution(&[1.0, f32::NEG_INFINITY, 0.5], &[1, 1, 0])
            .unwrap();
        assert_eq!(found.probability(1), 0.0, "{settings:?}");
    }
}

#[test]
fn a_history_that_names_a_token_outside_the_vocabulary_is_refused_under_every_setting() {
    let refused = |settings: &SamplerSettings, logits: &[f32], history: &[u32]| {
        matches!(
            settings.distribution(logits, history),
            Err(DecodeError::History { .. })
        )
    };
    let logits = [1.0, f32::NEG_INFINITY, 0.5];
    let mut rng = Rng(23);
    for _ in 0..500 {
        // Every setting, a penalty of 1 included, under which the history changes nothing.
        let settings = random_settings(&mut rng);
        for history in [&[3][..], &[0, 3], &[2, 1, 0, 3], &[u32::MAX], &[3, 3]] {
            assert!(
                refused(&settings, &logits, history),
                "{settings:?} after {history:?}"
            );
        }
        // The largest id the vocabulary holds is fine, also when it is ruled out.
        assert!(
            settings.distribution(&logits, &[2, 1, 0]).is_ok(),
            "{settings:?}"
        );
    }
    // A vocabulary of one token: only the id 0 is in it.
    let settings = SamplerSettings::default();
    assert!(refused(&settings, &[0.0], &[1]));
    assert!(refused(&settings, &[0.0], &[0, 1]));
    assert_eq!(
        settings
            .distribution(&[0.0], &[0, 0])
            .map(|found| found.probability(0)),
        Ok(1.0)
    );
}

#[test]
fn equal_weights_rank_by_the_higher_logit_as_given_then_by_the_lower_id() {
    let ids = |found: TokenDistribution| -> Vec<u32> {
        found
            .candidates()
            .iter()
            .map(|candidate| candidate.id)
            .collect()
    };
    // Distances below what the largest temperature can show: both weights are the negative
    // number closest to 0, the higher logit ranks first, and top-k 2 keeps it next to the
    // best token.
    let tiny = f32::from_bits(1);
    let level = SamplerSettings {
        temperature: f64::MAX,
        top_k: 2,
        ..SamplerSettings::default()
    };
    for (logits, kept) in [
        ([0.0, -tiny, -2.0 * tiny], [0, 1]),
        ([0.0, -2.0 * tiny, -tiny], [0, 2]),
        ([-tiny, -2.0 * tiny, 0.0], [0, 2]),
        ([-2.0 * tiny, -tiny, 0.0], [1, 2]),
    ] {
        assert_eq!(
            ids(level.distribution(&logits, &[]).unwrap()),
            kept,
            "{logits:?}"
        );
    }
    // Groups level after the penalty: a penalty e^k whose logarithm is exactly k puts a
    // seen token with logit k next to an unseen one with logit 0. The higher logit as
    // given ranks first, for greedy choice and for top-k alike.
    let exact: Vec<f32> = [
        -1.0_f32, -0.5, -2.0, -0.25, -0.75, -1.5, -3.0, -4.0, -0.125, -5.0,
    ]
    .into_iter()
    .flat_map(|k| [k, -k])
    .filter(|k| f64::from(*k).exp().ln() == f64::from(*k))
    .collect();
    assert!(exact.iter().any(|k| *k < 0.0), "{exact:?}");
    assert!(exact.iter().any(|k| *k > 0.0), "{exact:?}");
    for k in exact {
        let penalty = f64::from(k).exp();
        // The unseen token wins where k is below 0, the seen one where it is above.
        let first = |seen: u32, unseen: u32| if k < 0.0 { unseen } else { seen };
        for (temperature, top_k) in [(0.0, 0), (1.0, 1), (0.5, 1)] {
            let settings = SamplerSettings {
                repetition_penalty: penalty,
                temperature,
                top_k,
                ..SamplerSettings::default()
            };
            let what = format!("k {k}, T {temperature}");
            let found = ids(settings.distribution(&[0.0, k], &[1]).unwrap());
            assert_eq!(found, [first(1, 0)], "{what}");
            let found = ids(settings.distribution(&[k, 0.0], &[0]).unwrap());
            assert_eq!(found, [first(0, 1)], "{what}");
        }
    }
}
