//! The numbers of one choice: from the logits of one position to the distribution the
//! next token is drawn from.
//!
//! Everything is computed in `f64` and in log-probabilities, measured from the best token,
//! so that no exponential leaves the range of the numbers and no division by zero occurs.
//! The rules the result keeps are listed in tests/distribution_rules.rs.

use crate::{
    DecodeError, ParamRange,
    fixed::{Fixed, parts},
    sum::CarefulSum,
    top_p,
};
use std::cmp::Ordering;

/// The settings of the filter chain.
///
/// The filters always run in this order, each on what the one before kept:
///
/// 1. **Repetition penalty**: the chance of every token in the history is divided by
///    `repetition_penalty`: its logit, measured from the best logit, is lowered by
///    `ln(repetition_penalty)`, whatever its sign. A token counts once, however often it
///    occurs. Measuring from the best logit first means that adding the same number to
///    every logit changes nothing. As the temperature comes after it, the chance of a seen
///    token ends up divided by `repetition_penalty^(1 / temperature)`. Two tokens that are
///    both seen, or both unseen, keep the ratio of their chances exactly: the penalty is
///    never added to a logit and taken off again, so it cannot swallow a small difference
///    of two logits, whatever the temperature.
/// 2. **Temperature**: the logits are divided by `temperature`. `0` means greedy: the token
///    with the highest logit after the penalty is chosen, the other filters change nothing
///    (the best token survives each of them), and no random number is drawn. Above 0, the
///    weight of a token, its logit after penalty and temperature measured from the best
///    one, is the `f64` number the division gives: the distance of the logit from the top
///    of its group (seen or unseen) and the distance of that group from the best, each
///    divided by `temperature`, then added. Its last digit is not promised: dividing the
///    sum once would be as right and may differ there. Two exceptions keep its meaning: a
///    weight that would overflow to minus infinity is the lowest finite number instead,
///    and one that would round to 0 although the logit lies below the best is the
///    negative number closest to 0. So every finite logit has a finite weight, 0 for the
///    best tokens and below 0 for the others, and only a logit of minus infinity rules a
///    token out.
/// 3. **Top-k**: only the `top_k` tokens with the highest logits stay; `0` keeps all, as
///    does a `top_k` larger than the vocabulary.
/// 4. **Top-p**: the tokens are taken from the most likely down until their shares add up
///    to `top_p` of the whole; the token that reaches it stays, and no other. `1` keeps
///    all. "Add up to" is decided on the exact shares `e^w` of the weights `w` after
///    penalty and temperature (each weight is the `f64` number those steps give), however
///    small a share is and however close the sum lies to the border; an exact tie counts
///    as reached. Where the sum differs from the border by less than about `2^-88` of its
///    terms, which the calculation cannot tell apart from a tie, the token is kept.
/// 5. **Min-p**: only tokens whose share is at least `min_p` times the share of the best
///    token stay: whose weight `w` has `e^w >= min_p`, decided on the exact share `e^w` as
///    top-p is, however close it lies to `min_p`. `0` keeps all; `1` keeps exactly the
///    tokens as likely as the best one, those of weight 0. A share below `min_p` but closer
///    to it than `2^-80` of it, which the calculation cannot tell apart from `min_p`, may
///    stay.
///
/// The ranking of greedy choice, top-k and top-p orders the tokens by their weight after
/// penalty and temperature; equal weights by their logit as given, then by the lower id.
/// Weights of tokens in different groups (seen, unseen) that differ by less than `f64`
/// can tell count as equal; their shares are then equal too. Where two such weights differ
/// only in their last digit, the rounding of the calculation above decides their order. A
/// token whose logit is minus infinity is never a candidate. The draw walks the shares of
/// the candidates in the order of their ids.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SamplerSettings {
    /// The repetition penalty, above 0; 1 is off.
    pub repetition_penalty: f64,
    /// The temperature, 0 or more; 0 is greedy, 1 leaves the logits as they are.
    pub temperature: f64,
    /// The number of best tokens top-k keeps; 0 is off.
    pub top_k: usize,
    /// The share top-p keeps, above 0 and at most 1; 1 is off.
    pub top_p: f64,
    /// The share of the best token min-p asks for, from 0 to 1; 0 is off.
    pub min_p: f64,
}

impl Default for SamplerSettings {
    /// Plain sampling from the softmax of the logits: every filter is off.
    fn default() -> Self {
        Self {
            repetition_penalty: 1.0,
            temperature: 1.0,
            top_k: 0,
            top_p: 1.0,
            min_p: 0.0,
        }
    }
}

impl SamplerSettings {
    /// Always the most likely token: temperature 0, every other filter off.
    pub fn greedy() -> Self {
        Self {
            temperature: 0.0,
            ..Self::default()
        }
    }

    /// Checks every setting against its [`ParamRange`]. `top_k` needs no check: every
    /// `usize` is a whole number of 0 or more, and one at least the size of the vocabulary
    /// keeps all; the bound of [`ParamRange::TOP_K`] is that of the block parameter.
    pub fn check(&self) -> Result<(), DecodeError> {
        ParamRange::REPETITION_PENALTY.check(self.repetition_penalty)?;
        ParamRange::TEMPERATURE.check(self.temperature)?;
        ParamRange::TOP_P.check(self.top_p)?;
        ParamRange::MIN_P.check(self.min_p)
    }

    /// Whether a choice with these settings draws a random number. Only a temperature of 0
    /// does not.
    pub fn needs_random(&self) -> bool {
        self.temperature > 0.0
    }

    /// The distribution the next token is drawn from, given the logits of one position
    /// and the tokens seen so far.
    ///
    /// Refused are settings outside their range, an empty vocabulary, a logit that is not
    /// a number or is plus infinity, logits that are all minus infinity, and a history
    /// with an id outside the vocabulary.
    pub fn distribution(
        &self,
        logits: &[f32],
        history: &[u32],
    ) -> Result<TokenDistribution, DecodeError> {
        self.check()?;
        let logits = checked_scores(logits)?;
        let weights = Weights::new(&logits, history, self.repetition_penalty)?;
        let order = |left: &(u32, f64), right: &(u32, f64)| rank_order(&logits, left, right);
        if self.temperature == 0.0 {
            return Ok(TokenDistribution::single(weights.best(&logits)));
        }

        // Log-weights after the temperature, measured from the best token: the best one has
        // exactly 0 and the rest are 0 or below. The distance to the top of the token's own
        // group and the distance of that group from the best are divided by the temperature
        // apart, before they are added, so a penalty shared by two tokens cancels exactly.
        let mut ranked = weights.after_temperature(self.temperature);
        ranked.sort_by(order);

        if self.top_k > 0 {
            ranked.truncate(self.top_k);
        }
        if self.top_p < 1.0 {
            // Decided on the exact shares e^w of these weights; see the module top_p.
            let weights: Vec<f64> = ranked.iter().map(|(_, weight)| *weight).collect();
            ranked.truncate(top_p::kept(&weights, self.top_p).max(1));
        }
        if self.min_p >= 1.0 {
            // e^w >= 1 holds exactly for the weights 0, those of the best tokens.
            ranked.retain(|(_, weight)| *weight >= 0.0);
        } else if self.min_p > 0.0 {
            // Decided on the exact shares e^w; see the module top_p.
            ranked.retain(|(_, weight)| top_p::reaches_floor(*weight, self.min_p));
        }
        Ok(TokenDistribution::from_ranked(&ranked))
    }
}
/// The order of the ranking: higher weight first, then higher logit as given, then lower
/// id. Weights and logits are never NaN here; minus zero and zero are equal.
fn rank_order(logits: &[f64], left: &(u32, f64), right: &(u32, f64)) -> Ordering {
    let logit = |id: u32| {
        logits
            .get(id as usize)
            .copied()
            .unwrap_or(f64::NEG_INFINITY)
    };
    right
        .1
        .partial_cmp(&left.1)
        .unwrap_or(Ordering::Equal)
        .then(
            logit(right.0)
                .partial_cmp(&logit(left.0))
                .unwrap_or(Ordering::Equal),
        )
        .then(left.0.cmp(&right.0))
}

/// `ln(1 + sum of exp(w))` over the weights `w` of every token but one best token, whose
/// weight is 0: the normaliser of the shares, for the filter chain and [`log_softmax`]
/// alike. The terms are summed apart from the 1 of the best token, with compensation, and
/// added with `ln_1p`, so that tiny shares are not lost against it.
fn log_total(rest: impl Iterator<Item = f64>) -> f64 {
    let mut sum = CarefulSum::default();
    for weight in rest {
        sum.add(weight.exp());
    }
    sum.value().ln_1p()
}

/// The weights of the tokens before the temperature, the logits after the penalty, kept in
/// two parts so that the penalty never has to be added to a logit and taken off again.
///
/// The tokens fall into two groups, those in the history and the others; within a group
/// every token carries the same penalty. A token's weight, measured from the best token, is
/// its distance from the top logit of its group plus the distance of that group from the
/// best one. The first part is the difference of two logits and holds whatever separates
/// two tokens of one group, however small next to the penalty; the second part is 0 for the
/// group of the best token.
struct Weights {
    /// For each token that can be chosen: its id, whether it was seen, and its logit minus
    /// the top logit of its group.
    tokens: Vec<(u32, bool, f64)>,
    /// The distance of the unseen and of the seen group from the best token, 0 or below.
    offsets: [f64; 2],
    /// The id of the top token of the unseen and of the seen group, if the group has one.
    tops: [Option<u32>; 2],
    /// The penalised weight of the seen top minus that of the unseen top.
    seen_ahead: f64,
}

impl Weights {
    fn new(logits: &[f64], history: &[u32], penalty: f64) -> Result<Self, DecodeError> {
        let mut seen = vec![false; logits.len()];
        for id in history {
            let Some(already) = seen.get_mut(*id as usize) else {
                return Err(DecodeError::History {
                    reason: format!(
                        "it holds the token {id}, the vocabulary has {} tokens",
                        logits.len()
                    ),
                });
            };
            *already = true;
        }
        // A penalty of 1 changes nothing: every token is in one group.
        if penalty == 1.0 {
            seen.fill(false);
        }
        let mut tops: [Option<u32>; 2] = [None, None];
        for (id, logit) in logits.iter().enumerate() {
            let group = usize::from(seen[id]);
            let better = match tops[group] {
                None => logit.is_finite(),
                Some(top) => *logit > logits[top as usize],
            };
            if better {
                tops[group] = Some(id as u32);
            }
        }
        let top_logit = |group: usize| tops[group].map(|id| logits[id as usize]);
        // How far the seen group lies above the unseen one after the penalty.
        let seen_ahead = match (top_logit(0), top_logit(1)) {
            (Some(unseen), Some(seen)) => (seen - unseen) - penalty.ln(),
            _ => 0.0,
        };
        let offsets = if seen_ahead > 0.0 {
            [-seen_ahead, 0.0]
        } else {
            [0.0, seen_ahead]
        };
        let tokens = logits
            .iter()
            .enumerate()
            .filter(|(_, logit)| logit.is_finite())
            .filter_map(|(id, logit)| {
                let group = usize::from(seen[id]);
                let top = top_logit(group)?;
                Some((id as u32, seen[id], logit - top))
            })
            .collect();
        Ok(Self {
            tokens,
            offsets,
            tops,
            seen_ahead,
        })
    }

    /// The token greedy choice takes: the top of the group that lies ahead after the
    /// penalty; of two groups level, the token with the higher logit as given, then the
    /// lower id.
    fn best(&self, logits: &[f64]) -> u32 {
        match self.tops {
            [Some(unseen), Some(seen)] => {
                if self.seen_ahead > 0.0 {
                    seen
                } else if self.seen_ahead < 0.0 {
                    unseen
                } else {
                    let (a, b) = (logits[unseen as usize], logits[seen as usize]);
                    if b > a || (b == a && seen < unseen) {
                        seen
                    } else {
                        unseen
                    }
                }
            }
            [Some(only), None] | [None, Some(only)] => only,
            // A distribution always has a token that can be chosen; the checks of the
            // logits made sure of it.
            [None, None] => 0,
        }
    }

    /// The weight of every token after the temperature, measured from the best token.
    fn after_temperature(&self, temperature: f64) -> Vec<(u32, f64)> {
        self.tokens
            .iter()
            .map(|(id, seen, distance)| {
                let offset = self.offsets[usize::from(*seen)];
                (*id, weight_after(*distance, offset, temperature))
            })
            .collect()
    }
}

/// The weight of a token after a temperature above 0: its distance from the top of its
/// group and the distance of the group from the best, both 0 or below and finite, each
/// divided by the temperature, then added.
///
/// The `f64` number this gives, with two exceptions that keep its meaning: a sum that
/// overflows becomes the lowest finite number, not minus infinity, so that only a logit of
/// minus infinity rules a token out; and a sum that underflows to 0 although a distance is
/// not 0 becomes the negative number closest to 0, so that only the best tokens weigh 0.
fn weight_after(distance: f64, offset: f64, temperature: f64) -> f64 {
    let weight = distance / temperature + offset / temperature;
    if weight == f64::NEG_INFINITY {
        f64::MIN
    } else if weight == 0.0 && (distance != 0.0 || offset != 0.0) {
        -f64::from_bits(1)
    } else {
        weight
    }
}

/// The logits as `f64`, after the checks every use of logits shares.
pub(crate) fn checked_scores(logits: &[f32]) -> Result<Vec<f64>, DecodeError> {
    if logits.is_empty() {
        return Err(DecodeError::EmptyVocabulary);
    }
    let countable = u32::MAX as usize;
    if logits.len() > countable {
        return Err(DecodeError::VocabularyTooLarge {
            size: logits.len(),
            limit: countable,
            reason: "are told apart as 32-bit numbers",
        });
    }
    if let Some((id, value)) = logits
        .iter()
        .enumerate()
        .find(|(_, value)| value.is_nan() || **value == f32::INFINITY)
    {
        return Err(DecodeError::NotANumber { id, value: *value });
    }
    if logits.iter().all(|value| *value == f32::NEG_INFINITY) {
        return Err(DecodeError::NoPossibleToken);
    }
    Ok(logits.iter().map(|value| f64::from(*value)).collect())
}

/// The id and score of the highest finite score; the first one of equal scores.
pub(crate) fn best_of(scores: &[f64]) -> Option<(u32, f64)> {
    let mut best: Option<(u32, f64)> = None;
    for (id, score) in scores.iter().enumerate() {
        if score.is_finite() && best.is_none_or(|(_, top)| *score > top) {
            best = Some((id as u32, *score));
        }
    }
    best
}

/// The log-probabilities of the softmax of `logits`, computed in `f64` without leaving its
/// range: a token with the logit minus infinity gets minus infinity. The normaliser is the
/// one of the filter chain, so the shares are as close to the exact ones as those of the
/// candidates of [`SamplerSettings::distribution`] with every filter off.
///
/// The logits are checked as [`SamplerSettings::distribution`] checks them.
pub fn log_softmax(logits: &[f32]) -> Result<Vec<f64>, DecodeError> {
    let scores = checked_scores(logits)?;
    let (best, top) = best_of(&scores).ok_or(DecodeError::NoPossibleToken)?;
    let total = log_total(
        scores
            .iter()
            .enumerate()
            .filter(|(id, _)| *id != best as usize)
            .map(|(_, score)| score - top),
    );
    // The distance to the best logit is taken first, so that a huge common offset of all
    // logits cannot swallow the small normaliser.
    Ok(scores.iter().map(|score| (score - top) - total).collect())
}

/// A token that can be chosen, with its share.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    /// The token id.
    pub id: u32,
    /// The share of the token, above 0; the shares of all candidates add up to 1.
    pub probability: f64,
    /// The natural logarithm of the share.
    pub log_probability: f64,
}

/// The candidates of one choice and their shares, ordered by id.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenDistribution {
    candidates: Vec<Candidate>,
}

impl TokenDistribution {
    /// A distribution in which one token is certain.
    fn single(id: u32) -> Self {
        Self {
            candidates: vec![Candidate {
                id,
                probability: 1.0,
                log_probability: 0.0,
            }],
        }
    }

    /// The candidates of a ranking whose first weight is 0, normalised, without the
    /// tokens whose share is too small for `f64`.
    fn from_ranked(ranked: &[(u32, f64)]) -> Self {
        let total = log_total(ranked.iter().skip(1).map(|(_, weight)| *weight));
        let mut candidates: Vec<Candidate> = ranked
            .iter()
            .map(|(id, weight)| {
                let log_probability = weight - total;
                Candidate {
                    id: *id,
                    probability: log_probability.exp(),
                    log_probability,
                }
            })
            .filter(|candidate| candidate.probability > 0.0)
            .collect();
        candidates.sort_by_key(|candidate| candidate.id);
        Self { candidates }
    }

    /// The candidates, ordered by id. There is always at least one.
    pub fn candidates(&self) -> &[Candidate] {
        &self.candidates
    }

    /// The share of the token `id`; 0 for a token that is not a candidate.
    pub fn probability(&self, id: u32) -> f64 {
        self.candidates
            .binary_search_by_key(&id, |candidate| candidate.id)
            .ok()
            .and_then(|index| self.candidates.get(index))
            .map_or(0.0, |candidate| candidate.probability)
    }

    /// The token a random number from `[0, 1)` picks: the candidates are laid out in the
    /// order of their ids, each over a length equal to its share, and the number points
    /// into one of them.
    ///
    /// With `S_i` the exact sum of the shares of the first `i` candidates and `S` that of
    /// all, the number `u` picks the candidate `i` with `S_(i-1) <= u * S < S_i`, decided
    /// exactly: a border that `u * S` meets belongs to the candidate that starts there.
    ///
    /// A finite number outside `[0, 1)` is moved to the nearest end; 1 or more picks the
    /// last candidate. A number that is not finite is refused.
    pub fn choose(&self, uniform: f32) -> Result<u32, DecodeError> {
        if !uniform.is_finite() {
            return Err(DecodeError::RandomNumber { value: uniform });
        }
        let last = self.candidates.len().checked_sub(1);
        let last = last.ok_or(DecodeError::NoPossibleToken)?;
        let uniform = f64::from(uniform.clamp(0.0, 1.0));
        let index = if uniform >= 1.0 {
            last
        } else {
            quick_pick(&self.candidates, uniform)
                .unwrap_or_else(|| exact_pick(&self.candidates, uniform))
        };
        Ok(self.candidates[index].id)
    }
}

/// The candidate `uniform` (in `[0, 1)`) picks, found on sums in `f64`, if their rounding
/// cannot have changed it: the first candidate whose prefix sum lies above `uniform` times
/// the whole, with both of its ends farther from that point than the rounding can move
/// them.
///
/// A sum of up to `n` shares in `f64` lies within `1.01 n 2^-53` of the whole of the exact
/// one (as `n 2^-53` stays below 0.01), the product with `uniform` adds a rounding of
/// `2^-53` of itself and, below the normal range, of the smallest float; the margin is
/// twice all of that.
fn quick_pick(candidates: &[Candidate], uniform: f64) -> Option<usize> {
    const UNIT: f64 = f64::EPSILON / 2.0;
    let total: f64 = candidates
        .iter()
        .map(|candidate| candidate.probability)
        .sum();
    let target = uniform * total;
    let sums = 1.02 * candidates.len() as f64 * UNIT * total;
    let margin = 2.0 * (2.0 * sums + UNIT * target + f64::from_bits(1));
    let mut before = 0.0;
    for (index, candidate) in candidates.iter().enumerate() {
        let after = before + candidate.probability;
        if after > target {
            let starts_below = index == 0 || target - before > margin;
            return (starts_below && after - target > margin).then_some(index);
        }
        before = after;
    }
    None
}

/// The candidate `uniform` (in `[0, 1)`) picks, decided on exact sums: the first one whose
/// prefix sum lies above `uniform` times the whole, the last one if none does.
fn exact_pick(candidates: &[Candidate], uniform: f64) -> usize {
    let (u_mantissa, u_exponent) = parts(uniform.abs());
    let mut difference = Fixed::default();
    for candidate in candidates {
        let (mantissa, exponent) = parts(candidate.probability);
        difference.add_product(
            u128::from(mantissa),
            u_mantissa,
            true,
            exponent + u_exponent,
        );
    }
    for (index, candidate) in candidates.iter().enumerate() {
        let (mantissa, exponent) = parts(candidate.probability);
        difference.add_product(u128::from(mantissa), 1, false, exponent);
        // The difference only grows: it is 0 at most once before it is above 0.
        if !difference.is_negative() && !difference.is_zero() {
            return index;
        }
    }
    candidates.len() - 1
}
