//! Decisions of the filter chain and of the draw that must not depend on rounding, each
//! checked against an independent calculation in high precision (tests/reference):
//!
//! 1. After any temperature above 0, every finite logit keeps a finite weight, and only
//!    the best tokens weigh 0: a division that overflows never rules a token out, and one
//!    that underflows never makes a token as likely as the best.
//! 2. Min-p keeps a token exactly when `e^w >= min_p` for its weight `w`; a share below
//!    `min_p`, but closer to it than `2^-80` of it, may stay.
//! 3. The shares of the chain and of `log_softmax` lie within `(4 + ln n + |l|) 2^-52` of
//!    the exact ones, relatively, plus the smallest float (`n` tokens, `l` the logarithm
//!    shown); their exact sum lies within `(4 + 2 ln n) 2^-52 + n 2^-1073` of 1.
//! 4. The draw picks the candidate whose part of the line holds `u` times the whole,
//!    decided exactly: a border that the point meets belongs to the candidate starting
//!    there.

mod reference;

use easylabs_decode::{DecodeError, SamplerSettings, TokenDistribution, log_softmax};
use reference::Big;
use std::cmp::Ordering;
use std::collections::HashMap;

/// A small generator of pseudo-random numbers (SplitMix64).
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }

    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len() as u64) as usize]
    }
}

fn ids(distribution: &TokenDistribution) -> Vec<u32> {
    distribution.candidates().iter().map(|c| c.id).collect()
}

/// The smallest positive `f32`.
const TINY_F32: f32 = f32::from_bits(1);
/// The smallest positive `f64`.
const TINY: f64 = f64::from_bits(1);

#[test]
fn an_overflowing_or_underflowing_temperature_keeps_the_meaning_of_the_weights() {
    let distances: [f32; 8] = [
        -TINY_F32,
        -f32::MIN_POSITIVE,
        -1e-30,
        -1.0,
        -2.0,
        -1e10,
        -1e30,
        f32::MIN,
    ];
    let temperatures: [f64; 11] = [
        TINY,
        1e-320,
        1e-309,
        1e-308,
        1e-300,
        1e-10,
        1.0,
        1e10,
        1e300,
        1.7e308,
        f64::MAX,
    ];
    let (mut peaks, mut best_only) = (0, 0);
    for x in distances {
        for temperature in temperatures {
            // Two peaks and a token below them. The share of that token is above 0 at every
            // temperature, so one peak never reaches half of the whole, and both stay.
            for at in 0..3 {
                let mut logits = [0.0_f32; 3];
                logits[at] = x;
                let peak_ids: Vec<u32> = (0..3).filter(|id| *id != at as u32).collect();
                for (history, penalty) in [
                    (vec![], 1.0),
                    (vec![at as u32], 2.0),
                    (vec![at as u32], 1e300),
                ] {
                    let settings = SamplerSettings {
                        temperature,
                        top_p: 0.5,
                        repetition_penalty: penalty,
                        ..SamplerSettings::default()
                    };
                    let found = ids(&settings.distribution(&logits, &history).unwrap());
                    for peak in &peak_ids {
                        assert!(
                            found.contains(peak),
                            "{logits:?} {history:?} {settings:?}: {found:?}"
                        );
                    }
                    peaks += 1;
                }
            }
            // Min-p 1 keeps exactly the best tokens after the penalty, however close the
            // others lie and whatever the temperature does to their distance.
            for at in 0..2 {
                let mut logits = [0.0_f32; 2];
                logits[at] = x;
                let other = 1 - at;
                // (history, penalty, the best token): ln 2 and ln 1e300 lie far from every
                // distance here, so the best one is clear. A penalty of 1/2 raises the seen
                // token by ln 2, one of 2 lowers it by as much.
                let lowered_best = if f64::from(x) > -std::f64::consts::LN_2 {
                    at
                } else {
                    other
                };
                let far_best = if f64::from(x) > -690.0 { at } else { other };
                let cases = [
                    (vec![], 1.0, other),
                    (vec![at as u32], 2.0, other),
                    (vec![at as u32], 1e300, other),
                    (vec![at as u32], 0.5, lowered_best),
                    (vec![other as u32], 2.0, lowered_best),
                    (vec![other as u32], 1e300, far_best),
                ];
                for (history, penalty, best) in cases {
                    let settings = SamplerSettings {
                        temperature,
                        min_p: 1.0,
                        repetition_penalty: penalty,
                        ..SamplerSettings::default()
                    };
                    let found = ids(&settings.distribution(&logits, &history).unwrap());
                    assert_eq!(found, [best as u32], "{logits:?} {history:?} {settings:?}");
                    best_only += 1;
                }
            }
        }
    }
    assert_eq!((peaks, best_only), (8 * 11 * 9, 8 * 11 * 12));
    // A token of minus infinity is ruled out: one peak then holds exactly half the whole,
    // and an exact tie reaches the border.
    for temperature in temperatures {
        let settings = SamplerSettings {
            temperature,
            top_p: 0.5,
            ..SamplerSettings::default()
        };
        let found = settings
            .distribution(&[0.0, f32::NEG_INFINITY, 0.0], &[])
            .unwrap();
        assert_eq!(ids(&found), [0], "{temperature:e}");
    }
    // Cases that were once decided wrongly, one by one.
    let settings = |temperature: f64| SamplerSettings {
        temperature,
        top_p: 0.5,
        ..SamplerSettings::default()
    };
    for (middle, temperature) in [(-2.0, 1e-308), (-1.0, 1e-309), (-2.0, 1e-300)] {
        let found = settings(temperature)
            .distribution(&[0.0, middle, 0.0], &[])
            .unwrap();
        assert_eq!(ids(&found), [0, 2], "{middle} {temperature:e}");
        assert_eq!(found.probability(0), 0.5);
        assert_eq!(found.probability(2), 0.5);
    }
    let found = SamplerSettings {
        temperature: f64::MAX,
        min_p: 1.0,
        ..SamplerSettings::default()
    }
    // The smallest step below 0 there is.
    .distribution(&[0.0, -f32::from_bits(1)], &[])
    .unwrap();
    assert_eq!(ids(&found), [0]);
}

/// Whether min-p may keep a token of share `share` (exact, from the reference), and whether
/// it must: `(may, must)`.
fn min_p_rule(share: &Big, min_p: f64) -> (bool, bool) {
    let floor = Big::from_f64(min_p);
    let must = share.cmp(&floor) != Ordering::Less;
    // (1 - 2^-80) * floor
    let band = floor.sub(&floor.clone().shifted(-80));
    let may = share.cmp(&band) != Ordering::Less;
    (may, must)
}

/// A logit `x` and a temperature `T` whose quotient `x / T` is exactly `weight`, below 0.
fn logit_and_temperature_for(weight: f64) -> (f32, f64) {
    for x in [-1.0_f32, -3.0, -5.0, -7.0, -11.0, -13.0] {
        let near = f64::from(x) / weight;
        for step in -16_i64..=16 {
            let temperature = f64::from_bits(near.to_bits().wrapping_add_signed(step));
            if f64::from(x) / temperature == weight {
                return (x, temperature);
            }
        }
    }
    panic!("no logit and temperature give the weight {weight:e}");
}

/// The floats around `value`, `steps` to either side, that lie in (0, 1).
fn around(value: f64, steps: usize) -> Vec<f64> {
    let mut out = vec![value];
    let (mut up, mut down) = (value, value);
    for _ in 0..steps {
        up = up.next_up();
        down = down.next_down();
        out.push(up);
        out.push(down);
    }
    out.retain(|p| *p > 0.0 && *p < 1.0);
    out
}

#[test]
fn min_p_keeps_a_token_exactly_when_its_share_reaches_the_floor() {
    // A case at the border: min_p is the float just above e^-1, so the token at -1 goes;
    // one float lower it stays. 6627126856707896 / 2^54 is the float.
    let e_inverse = 6_627_126_856_707_896.0 / 2f64.powi(54);
    assert_eq!(e_inverse, 0.367_879_441_171_442_33);
    for (min_p, expected) in [
        (e_inverse, vec![0]),
        (e_inverse.next_up(), vec![0]),
        (e_inverse.next_down(), vec![0, 1]),
    ] {
        let settings = SamplerSettings {
            min_p,
            ..SamplerSettings::default()
        };
        let found = ids(&settings.distribution(&[0.0, -1.0], &[]).unwrap());
        assert_eq!(found, expected, "{min_p:e}");
    }

    // Weights whose share a quick estimate of `e^w` puts two floats too high, found by
    // comparing it with the float exponential: a floor between the share and that estimate
    // has to drop the token, which a decision on the estimate alone would keep.
    for bits in [
        0xc085_2685_4b18_7db0_u64,
        0xc081_77bb_bcc0_d730,
        0xc07f_0b19_88c1_3ae0,
    ] {
        let weight = f64::from_bits(bits);
        let (x, temperature) = logit_and_temperature_for(weight);
        let share = reference::exp(&Big::from_f64(weight));
        let mut decided = 0;
        for min_p in around(share.to_f64(), 3) {
            let settings = SamplerSettings {
                temperature,
                min_p,
                ..SamplerSettings::default()
            };
            let stays = ids(&settings.distribution(&[0.0, x], &[]).unwrap()).contains(&1);
            let (may, must) = min_p_rule(&share, min_p);
            assert!(
                may || !stays,
                "w {weight:e}, min_p {min_p:e}: below the floor"
            );
            assert!(
                !must || stays,
                "w {weight:e}, min_p {min_p:e}: reaches the floor"
            );
            decided += usize::from(must || !may);
        }
        assert_eq!(decided, 7, "w {weight:e}");
    }

    let mut rng = Rng(0x6d69_6e70);
    let temperatures = [1.0, 0.5, 0.7, 3.0, 1e-3, 1e3, 1e-30, 1e30];
    let (mut kept, mut dropped, mut close, mut in_band) = (0, 0, 0, 0);
    for case in 0..1500 {
        let temperature = rng.pick(&temperatures);
        // A weight between -740 and 0, of every size, as the division gives it.
        let target = match case % 4 {
            0 => -rng.unit() * 740.0,
            1 => -(2f64.powf(-rng.unit() * 70.0)),
            2 => -rng.unit() * 2.0,
            _ => -(2f64.powf(-rng.unit() * 1100.0)),
        };
        let x = (target * temperature) as f32;
        let weight = f64::from(x) / temperature;
        if !(weight < 0.0 && weight > -740.0) {
            continue;
        }
        let share = reference::exp(&Big::from_f64(weight));
        let near = share.to_f64();
        let mut floors = around(near, 3);
        floors.push(rng.unit());
        floors.push(2f64.powf(-rng.unit() * 1070.0));
        for min_p in floors {
            if !(min_p > 0.0 && min_p < 1.0) {
                continue;
            }
            let settings = SamplerSettings {
                temperature,
                min_p,
                ..SamplerSettings::default()
            };
            let found = ids(&settings.distribution(&[0.0, x], &[]).unwrap());
            let stays = found.contains(&1);
            let (may, must) = min_p_rule(&share, min_p);
            let what = format!("x {x:e}, T {temperature:e}, w {weight:e}, min_p {min_p:e}");
            if must {
                assert!(stays, "{what}: the share reaches the floor");
                kept += 1;
            } else if !may {
                assert!(!stays, "{what}: the share lies below the floor");
                dropped += 1;
            } else {
                in_band += 1;
            }
            if (min_p - near).abs() <= 4.0 * f64::EPSILON * near {
                close += 1;
            }
        }
    }
    assert!(kept > 2500 && dropped > 2500, "{kept} {dropped}");
    assert!(close > 6000, "{close}");
    assert_eq!(in_band, 0);

    // Floors below the normal floats: a token is checked where its share is large enough
    // to show as a float.
    let mut checked = 0;
    for x in [
        -740.0_f32, -743.5, -744.0, -744.4, -744.5, -745.0, -746.0, -760.0,
    ] {
        let share = reference::exp(&Big::from_f64(f64::from(x)));
        for k in 1..=8_u32 {
            let min_p = TINY * f64::from(k);
            let settings = SamplerSettings {
                min_p,
                ..SamplerSettings::default()
            };
            let found = ids(&settings.distribution(&[0.0, x], &[]).unwrap());
            let (may, must) = min_p_rule(&share, min_p);
            if !may {
                assert!(!found.contains(&1), "{x} {k}");
            } else if must && share.cmp(&Big::from_f64(1.5 * TINY)) == Ordering::Greater {
                assert!(found.contains(&1), "{x} {k}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 64);
}

/// The shares of the tokens, exactly: `e^(logit - best)`, and their sum. Each distinct
/// logit is raised once.
fn exact_shares(logits: &[f32]) -> (Vec<Big>, Big) {
    let best = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let best = Big::from_f64(f64::from(best));
    let mut raised: HashMap<u32, Big> = HashMap::new();
    let shares: Vec<Big> = logits
        .iter()
        .map(|logit| {
            if *logit == f32::NEG_INFINITY {
                Big::zero()
            } else {
                raised
                    .entry(logit.to_bits())
                    .or_insert_with(|| reference::exp(&Big::from_f64(f64::from(*logit)).sub(&best)))
                    .clone()
            }
        })
        .collect();
    let whole = shares.iter().fold(Big::zero(), |sum, share| sum.add(share));
    (shares, whole)
}

/// `|p - share / whole| <= factor * 2^-52 * share / whole + 2^-1074`, checked as
/// `|p * whole - share| <= factor * 2^-52 * share + 2^-1074 * whole`.
fn within(p: f64, share: &Big, whole: &Big, factor: f64) -> bool {
    let error = Big::from_f64(p).mul(whole).sub(share).abs();
    let bound = Big::from_f64(factor * 2f64.powi(-52))
        .mul(share)
        .add(&Big::from_f64(TINY).mul(whole));
    error.cmp(&bound) != Ordering::Greater
}

fn check_normalised(logits: &[f32], what: &str) {
    let (shares, whole) = exact_shares(logits);
    let n = logits.len() as f64;
    let sum_bound = (4.0 + 2.0 * n.ln()) * 2f64.powi(-52) + n * 2f64.powi(-1073);
    let sum_is_near_one = |sum: &Big| {
        let gap = sum.sub(&Big::from_u64(1)).abs();
        gap.cmp(&Big::from_f64(sum_bound)) != Ordering::Greater
    };
    // The chain with every filter off.
    let distribution = SamplerSettings::default()
        .distribution(logits, &[])
        .unwrap();
    let mut sum = Big::zero();
    for candidate in distribution.candidates() {
        let share = &shares[candidate.id as usize];
        let factor = 4.0 + n.ln() + candidate.log_probability.abs();
        assert!(
            within(candidate.probability, share, &whole, factor),
            "{what}: {candidate:?}"
        );
        sum = sum.add(&Big::from_f64(candidate.probability));
    }
    assert!(
        sum_is_near_one(&sum),
        "{what}: the shares add up to {}",
        sum.to_f64()
    );
    // A token whose exact share is large enough to show as a float is a candidate.
    for (id, share) in shares.iter().enumerate() {
        if !share.is_zero() && reference::ratio(share, &whole) > 2f64.powi(-1070) {
            assert!(
                distribution.probability(id as u32) > 0.0,
                "{what}: {id} is missing"
            );
        }
    }
    // log_softmax: its logarithms are turned into shares here, which rounds once more, so
    // the bound grows by one.
    let logs = log_softmax(logits).unwrap();
    let mut sum = Big::zero();
    for (id, log) in logs.iter().enumerate() {
        if logits[id] == f32::NEG_INFINITY {
            assert_eq!(*log, f64::NEG_INFINITY, "{what}");
            continue;
        }
        let p = log.exp();
        let factor = 5.0 + n.ln() + log.abs();
        assert!(within(p, &shares[id], &whole, factor), "{what}: {id} {log}");
        sum = sum.add(&Big::from_f64(p));
    }
    // One rounding of the exponential per share, at most 2^-53 of the sum, comes on top.
    let gap = sum.sub(&Big::from_u64(1)).abs();
    let bound = sum_bound + 2f64.powi(-53);
    assert!(
        gap.cmp(&Big::from_f64(bound)) != Ordering::Greater,
        "{what}: log_softmax adds up to {}",
        sum.to_f64()
    );
}

#[test]
fn the_shares_of_the_chain_and_of_log_softmax_keep_their_bound() {
    // A half and many shares far below its last digit: summed plainly they vanish one by
    // one against the half, and the whole is off by 2^-44 of itself.
    let mut logits = vec![0.0_f32, -std::f32::consts::LN_2];
    logits.extend(std::iter::repeat_n(-41.588_83_f32, 1 << 14));
    check_normalised(&logits, "a half and 2^14 tiny shares");

    let mut rng = Rng(0x6e6f_726d);
    for case in 0..400 {
        let size = 1 + rng.below(40) as usize;
        let logits: Vec<f32> = (0..size)
            .map(|_| match rng.below(6) {
                0 => -(rng.unit() * 800.0) as f32,
                1 => (rng.unit() * 20.0 - 10.0) as f32,
                2 => -(2f64.powf(-rng.unit() * 140.0)) as f32,
                3 => rng.pick(&[0.0, -1.0, -40.0, -745.0, f32::NEG_INFINITY]),
                4 => (rng.unit() * 2000.0 - 1000.0) as f32,
                _ => (rng.unit() * 2.0) as f32,
            })
            .collect();
        if logits.iter().all(|logit| *logit == f32::NEG_INFINITY) {
            continue;
        }
        check_normalised(&logits, &format!("case {case}: {logits:?}"));
    }
}

/// The index of the candidate the draw must pick for `u` (in `[0, 1)`): the first whose
/// exact prefix sum lies above `u` times the exact whole; the last if none does.
fn expected_pick(probabilities: &[f64], u: f32) -> usize {
    let whole = probabilities
        .iter()
        .fold(Big::zero(), |sum, p| sum.add(&Big::from_f64(*p)));
    let point = Big::from_f64(f64::from(u)).mul(&whole);
    let mut prefix = Big::zero();
    for (index, p) in probabilities.iter().enumerate() {
        prefix = prefix.add(&Big::from_f64(*p));
        if prefix.cmp(&point) == Ordering::Greater {
            return index;
        }
    }
    probabilities.len() - 1
}

/// The `f32` numbers at and next to the borders of the candidates, `S_i / S`.
fn points_at_borders(probabilities: &[f64]) -> Vec<f32> {
    let whole = probabilities
        .iter()
        .fold(Big::zero(), |sum, p| sum.add(&Big::from_f64(*p)));
    let mut prefix = Big::zero();
    let mut points = vec![0.0, -0.0];
    for p in probabilities {
        prefix = prefix.add(&Big::from_f64(*p));
        let border = reference::ratio(&prefix, &whole) as f32;
        points.extend([border, border.next_up(), border.next_down()]);
    }
    points.retain(|u| (0.0..1.0).contains(u));
    points
}

fn check_draws(distribution: &TokenDistribution, extra: &[f32], what: &str) -> usize {
    let candidates = distribution.candidates();
    let probabilities: Vec<f64> = candidates.iter().map(|c| c.probability).collect();
    let mut points = points_at_borders(&probabilities);
    points.extend_from_slice(extra);
    for u in &points {
        let index = expected_pick(&probabilities, *u);
        assert_eq!(
            distribution.choose(*u),
            Ok(candidates[index].id),
            "{what}: u {u:e}, shares {probabilities:?}"
        );
    }
    points.len()
}

#[test]
fn the_draw_picks_the_candidate_whose_part_holds_the_point_exactly() {
    let settings = SamplerSettings::default();
    // Points at the border of a part: n equal shares, half way; and a narrow middle part.
    for size in (2..=32).step_by(2) {
        let distribution = settings.distribution(&vec![0.0; size], &[]).unwrap();
        assert_eq!(
            distribution.choose(0.5),
            Ok(size as u32 / 2),
            "{size} tokens"
        );
    }
    let distribution = settings.distribution(&[0.0, -50.0, 0.0], &[]).unwrap();
    assert_eq!(distribution.choose(0.5), Ok(1));

    // Ends, numbers outside [0, 1) and numbers that are not finite.
    let distribution = settings.distribution(&[0.0, -1.0, 0.5], &[]).unwrap();
    for (u, id) in [
        (0.0, 0),
        (-0.0, 0),
        (-1.0, 0),
        (f32::MIN, 0),
        (TINY_F32, 0),
        (1.0, 2),
        (2.0, 2),
        (f32::MAX, 2),
        (1.0_f32.next_down(), 2),
    ] {
        assert_eq!(distribution.choose(u), Ok(id), "u {u:e}");
    }
    for u in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(matches!(
            distribution.choose(u),
            Err(DecodeError::RandomNumber { .. })
        ));
    }
    // A share below the normal floats first: 0 picks it, the smallest positive f32 does not.
    let distribution = settings.distribution(&[-744.0, 0.0], &[]).unwrap();
    assert!(distribution.probability(0) > 0.0);
    assert_eq!(distribution.choose(0.0), Ok(0));
    assert_eq!(distribution.choose(TINY_F32), Ok(1));

    let mut rng = Rng(0x6472_6177);
    let mut points = 0;
    // Equal shares, where many borders are met exactly by an f32.
    for size in 1..=64_usize {
        let distribution = settings.distribution(&vec![0.0; size], &[]).unwrap();
        let exact: Vec<f32> = (0..=size).map(|k| k as f32 / size as f32).collect();
        points += check_draws(&distribution, &exact, &format!("{size} equal"));
    }
    // Shares of every size, through the filters.
    for case in 0..300 {
        let size = 1 + rng.below(24) as usize;
        let logits: Vec<f32> = (0..size)
            .map(|_| match rng.below(4) {
                0 => -(rng.unit() * 760.0) as f32,
                1 => (rng.unit() * 6.0 - 3.0) as f32,
                2 => rng.pick(&[0.0, -1.0, -50.0, -744.0]),
                _ => -(2f64.powf(-rng.unit() * 60.0)) as f32,
            })
            .collect();
        let settings = SamplerSettings {
            temperature: rng.pick(&[1.0, 0.5, 2.0, 1e-3]),
            top_p: rng.pick(&[1.0, 0.9, 0.5]),
            min_p: rng.pick(&[0.0, 1e-300, 0.01]),
            ..SamplerSettings::default()
        };
        let distribution = settings.distribution(&logits, &[]).unwrap();
        let random: Vec<f32> = (0..8).map(|_| rng.unit() as f32).collect();
        points += check_draws(&distribution, &random, &format!("case {case}: {logits:?}"));
    }
    assert!(points > 10_000, "{points}");
}
