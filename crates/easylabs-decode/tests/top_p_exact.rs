//! Top-p decided exactly on the weights after penalty and temperature.
//!
//! The rules, each checked here against an independent calculation in high precision:
//!
//! 1. Top-p keeps exactly the shortest run of tokens, in the order of the ranking
//!    (descending share, equal shares by the logit as given, then the lower id), whose
//!    shares add up to at least `top_p` of the whole. "At least" is decided on the exact
//!    shares `e^w` of the weights `w` the filter works on, however close the sum lies to
//!    the border, and however small a share is.
//! 2. The shares of the kept tokens are normalised: they add up to 1, and each one is the
//!    exact share among the kept tokens, rounded; no weight of a kept token is lost. A
//!    token whose share is too small for any `f64` is kept by the filter but cannot be a
//!    candidate.
//! 3. The filters run in the documented order: penalty, temperature, top-k, top-p, min-p.

mod reference;

use easylabs_decode::{SamplerSettings, TokenDistribution};
use reference::Big;

fn ids(distribution: &TokenDistribution) -> Vec<u32> {
    distribution.candidates().iter().map(|c| c.id).collect()
}

fn top_p(p: f64) -> SamplerSettings {
    SamplerSettings {
        top_p: p,
        ..SamplerSettings::default()
    }
}

#[test]
fn a_rest_below_the_smallest_float_still_keeps_the_second_peak() {
    // Shares 1, 1 and e^-745: half the whole is 1 + e^-745 / 2, which one share misses.
    // e^-745 rounds to the smallest positive f64, and half of that rounds to 0.
    for rest in [-745.0_f32, -740.0, -1000.0, -1e30, f32::MIN] {
        let distribution = top_p(0.5).distribution(&[0.0, 0.0, rest], &[]).unwrap();
        assert_eq!(ids(&distribution), [0, 1], "rest {rest}");
        for candidate in distribution.candidates() {
            assert_eq!(candidate.probability, 0.5, "rest {rest}");
        }
    }
}

#[test]
fn a_near_tie_below_the_rounding_of_its_share_keeps_one_token() {
    // Shares 1, e^-x with x = 1e-20 (as f32) and e^-50: one share reaches half the whole
    // because 1 - e^-x, about 1e-20, is more than e^-50, about 1.9e-22. e^-x rounds to 1.
    let distribution = top_p(0.5).distribution(&[0.0, -1e-20, -50.0], &[]).unwrap();
    assert_eq!(ids(&distribution), [0]);
    // With e^-40, about 4.2e-18, the rest outweighs the gap and both stay.
    let distribution = top_p(0.5).distribution(&[0.0, -1e-20, -40.0], &[]).unwrap();
    assert_eq!(ids(&distribution), [0, 1]);
}

/// Logits of every kind: near ties down to the smallest `f32`, shares far below the
/// smallest `f64`, and tokens ruled out. The best logit is 0, so every weight is a logit
/// divided by the temperature.
const LOGITS: [f32; 12] = [
    0.0,
    -f32::from_bits(1),
    -1e-20,
    -1.0,
    -1.000_000_1,
    -2.0,
    -40.0,
    -745.0,
    -746.0,
    -1e30,
    f32::MIN,
    f32::NEG_INFINITY,
];

/// The ids of a ranking, best first: higher weight, then the lower id (the logits as
/// given differ exactly when the weights do here).
fn ranking(weights: &[f64]) -> Vec<usize> {
    let mut ids: Vec<usize> = (0..weights.len())
        .filter(|id| weights[*id] != f64::NEG_INFINITY)
        .collect();
    ids.sort_by(|a, b| weights[*b].total_cmp(&weights[*a]).then(a.cmp(b)));
    ids
}

/// Every row of three logits from the list with 0 among them, in every order, at three
/// temperatures that divide exactly, at every p that lies at a step of the ranking or two
/// floats next to it and at some fixed p: the candidates are exactly the tokens the
/// reference keeps (a kept token whose share is below every float may be missing), their
/// shares are the exact shares among the kept tokens, and they add up to 1.
#[test]
fn the_kept_tokens_and_their_shares_match_the_reference() {
    let mut cases = 0;
    for a in LOGITS {
        for b in LOGITS {
            for c in LOGITS {
                let logits = [a, b, c];
                if !logits.contains(&0.0) {
                    continue;
                }
                for temperature in [1.0, 0.125, 8.0] {
                    let weights: Vec<f64> = logits
                        .iter()
                        .map(|logit| f64::from(*logit) / temperature)
                        .collect();
                    // Only rows whose weights the division leaves exact.
                    let exact = logits.iter().zip(&weights).all(|(logit, weight)| {
                        !logit.is_finite()
                            || Big::from_f64(*weight).cmp(
                                &Big::from_f64(f64::from(*logit))
                                    .mul(&Big::from_f64(1.0 / temperature)),
                            ) == std::cmp::Ordering::Equal
                    });
                    if !exact {
                        continue;
                    }
                    let order = ranking(&weights);
                    let ranked: Vec<f64> = order.iter().map(|id| weights[*id]).collect();
                    let mut ps = vec![1e-300, 0.25, 0.5, 0.5_f64.next_up(), 0.9];
                    for k in 1..ranked.len() {
                        let mut p = reference::border(&ranked, k).next_down().next_down();
                        for _ in 0..5 {
                            ps.push(p);
                            p = p.next_up();
                        }
                    }
                    for p in ps.into_iter().filter(|p| *p > 0.0 && *p < 1.0) {
                        let settings = SamplerSettings {
                            temperature,
                            top_p: p,
                            ..SamplerSettings::default()
                        };
                        let what = format!("{logits:?} T = {temperature} p = {p:e}");
                        let distribution = settings.distribution(&logits, &[]).unwrap();
                        let count = reference::kept(&ranked, p);
                        let kept = &order[..count];
                        let shares = reference::normalised(&ranked[..count]);
                        check(&distribution, kept, &shares, &what);
                        cases += 1;
                    }
                }
            }
        }
    }
    assert!(cases > 3_000, "{cases}");
}

/// The candidates are the kept tokens with the given exact shares.
fn check(distribution: &TokenDistribution, kept: &[usize], shares: &[f64], what: &str) {
    let candidates = distribution.candidates();
    for candidate in candidates {
        let position = kept
            .iter()
            .position(|id| *id == candidate.id as usize)
            .unwrap_or_else(|| panic!("{what}: {} is not kept", candidate.id));
        let share = shares[position];
        assert!(
            (candidate.probability - share).abs() <= share * 2f64.powi(-40) + 1e-320,
            "{what}: {} has {:e}, exactly {share:e}",
            candidate.id,
            candidate.probability
        );
    }
    for (id, share) in kept.iter().zip(shares) {
        if *share >= 2f64.powi(-1000) {
            assert!(
                candidates
                    .iter()
                    .any(|candidate| candidate.id as usize == *id),
                "{what}: {id} is kept with {share:e} but missing"
            );
        }
    }
    let total: f64 = candidates
        .iter()
        .map(|candidate| candidate.probability)
        .sum();
    assert!(
        (total - 1.0).abs() <= 1e-14,
        "{what}: the shares add up to {total}"
    );
}

/// What the documented chain gives, computed apart: weights from the exact formula
/// (`ln` of the penalties 2, 1/2 and 4 is a whole multiple of `ln 2`), then top-k, top-p,
/// min-p in this order (or with top-p and top-k swapped, to see that the order shows).
/// `None` where a weight, a border or the bound of min-p lies so close that the rounding
/// of the weights to `f64` could tip it.
fn chain(
    logits: &[f32],
    history: &[u32],
    settings: &SamplerSettings,
    swapped: bool,
) -> Option<Vec<usize>> {
    let penalty_steps: i64 = match settings.repetition_penalty {
        1.0 => 0,
        2.0 => 1,
        0.5 => -1,
        4.0 => 2,
        other => panic!("no exact logarithm for the penalty {other}"),
    };
    let shift = reference::ln2().mul(&Big::from_u64(penalty_steps.unsigned_abs()));
    let shift = if penalty_steps < 0 {
        shift.neg()
    } else {
        shift
    };
    let penalised: Vec<Big> = logits
        .iter()
        .enumerate()
        .map(|(id, logit)| {
            let logit = Big::from_f64(f64::from(*logit));
            if history.contains(&(id as u32)) {
                logit.sub(&shift)
            } else {
                logit
            }
        })
        .collect();
    let best = penalised
        .iter()
        .cloned()
        .reduce(|a, b| if a.cmp(&b).is_ge() { a } else { b })?;
    let inverse = Big::from_f64(1.0 / settings.temperature);
    let weights: Vec<f64> = penalised
        .iter()
        .map(|value| value.sub(&best).mul(&inverse).to_f64())
        .collect();
    // Ties of weights come only from equal logits in one group here, and the logit as
    // given then breaks them as the id does.
    let mut order: Vec<usize> = (0..logits.len()).collect();
    order.sort_by(|a, b| weights[*b].total_cmp(&weights[*a]).then(a.cmp(b)));
    for pair in order.windows(2) {
        let gap = weights[pair[0]] - weights[pair[1]];
        if gap != 0.0 && gap < 1e-9 {
            return None;
        }
    }
    let top_k = |order: &mut Vec<usize>| {
        if settings.top_k > 0 {
            order.truncate(settings.top_k);
        }
    };
    let top_p = |order: &mut Vec<usize>| -> Option<()> {
        if settings.top_p < 1.0 {
            let ranked: Vec<f64> = order.iter().map(|id| weights[*id]).collect();
            for k in 1..ranked.len() {
                if (reference::border(&ranked, k) - settings.top_p).abs() < 1e-9 {
                    return None;
                }
            }
            order.truncate(reference::kept(&ranked, settings.top_p));
        }
        Some(())
    };
    if swapped {
        top_p(&mut order)?;
        top_k(&mut order);
    } else {
        top_k(&mut order);
        top_p(&mut order)?;
    }
    if settings.min_p > 0.0 {
        let border = settings.min_p.ln();
        if order.iter().any(|id| (weights[*id] - border).abs() < 1e-9) {
            return None;
        }
        order.retain(|id| weights[*id] >= border);
    }
    order.sort_unstable();
    Some(order)
}

/// Rows of small whole logits with histories, through every combination of the filters:
/// the candidates are what the documented order gives, and the swapped order of top-k and
/// top-p gives something else on many of them, so the test sees the order.
#[test]
fn the_filters_run_in_the_documented_order() {
    let mut state = 0x5eed_u64;
    let mut next = move |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % below
    };
    let (mut checked, mut told_apart) = (0, 0);
    for _ in 0..160 {
        let size = 2 + next(5) as usize;
        let logits: Vec<f32> = (0..size).map(|_| next(7) as f32 - 3.0).collect();
        let history: Vec<u32> = (0..next(4)).map(|_| next(size as u64) as u32).collect();
        for penalty in [1.0, 2.0, 0.5, 4.0] {
            for temperature in [1.0, 0.5, 2.0, 0.7] {
                for top_k in [0, 1, 2, 3] {
                    for top_p in [0.3, 0.6, 0.9, 1.0] {
                        for min_p in [0.0, 0.2, 0.6] {
                            let settings = SamplerSettings {
                                repetition_penalty: penalty,
                                temperature,
                                top_k,
                                top_p,
                                min_p,
                            };
                            let Some(expected) = chain(&logits, &history, &settings, false) else {
                                continue;
                            };
                            let distribution = settings.distribution(&logits, &history).unwrap();
                            let found: Vec<usize> =
                                ids(&distribution).iter().map(|id| *id as usize).collect();
                            assert_eq!(found, expected, "{logits:?} {history:?} {settings:?}");
                            checked += 1;
                            if chain(&logits, &history, &settings, true)
                                .is_some_and(|swapped| swapped != expected)
                            {
                                told_apart += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 20_000, "{checked}");
    assert!(told_apart > 400, "{told_apart}");
}
