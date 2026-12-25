//! `std.moe_router` and `std.moe_scale`: a mixture of experts.
//!
//! The router scores the experts for every position and turns the scores into weights;
//! `std.moe_scale` multiplies the output of one expert by its weight. The scaled outputs
//! are added with `std.add`. A graph names every input of a block in advance, so a block
//! cannot take a number of expert outputs that depends on a parameter; one small block
//! per expert can, and keeps every expert a node of its own that a graph view shows.
//!
//! Every expert is computed for every position, also where its weight is zero: the weights
//! decide what counts, not what is computed. Skipping the experts that are not kept would
//! need operations that pick rows by a computed choice and put them back.

use super::{
    causal::{finite_part, mark_broken},
    example,
    reference::{self, Answer, Bound},
    shapes::{
        INPUT, OUTPUT, float_input, refused, single_output, starting_scale, width, with_width,
    },
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Comparison, Forward, HostTensor, Init,
    InputSpec, Layer, Ops, OutputSpec, ParamDecl, ParamGroup, ParamKind, ParamSpec, Params,
    PortTypes, TensorHandle, Tensors,
};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The most experts a router takes: up to here every rank of an expert, counted in `f32`,
/// is exact.
const MOST_EXPERTS: usize = 1 << 24;

/// The name of the input of `std.moe_scale` that takes the weights of the router.
const WEIGHTS: &str = "weights";

/// Scores `experts` experts for every position and turns the scores into weights.
///
/// For the features `x` of a position the scores (logits) are `z = x W` with the matrix
/// `W` of `[width, experts]`, without bias. Of the scores the router keeps the `top_k`
/// largest; of equal scores the expert with the lower number comes first. The weights are
///
/// `w_i = exp(z_i) / sum over the kept j of exp(z_j)` for a kept expert `i`, 0 for the others
///
/// (`renormalize`, the default), or, with `renormalize` switched off,
///
/// `w_i = exp(z_i) / sum over all j of exp(z_j)` for a kept expert `i`, 0 for the others.
///
/// With `top_k` equal to `experts` both are the softmax of the scores.
///
/// Exactly `top_k` weights of a position are above zero, unless the score of a kept expert
/// lies so far below the best one that its weight is below the smallest `f32` number: by
/// more than about 103, or about 87 on a device that sets numbers below the normal range
/// to zero, as a graphics card may. Then it is 0, as its exact value rounds. So which
/// experts were kept cannot be read from the weights being above zero.
///
/// # Gradients
///
/// Which experts are kept is a choice, not a smooth function: no gradient flows through it,
/// and the choice changes only when the scores cross each other. With `renormalize` the
/// weights are the softmax of the kept scores alone: the gradient reaches the scores of the
/// kept experts and their columns of `W`, the score of an expert that is not kept gets
/// exactly zero. With `top_k = 1` the one weight is always exactly 1, so `W` gets no
/// gradient at all and the router does not learn; switch `renormalize` off for that case.
/// Without `renormalize` the weight of a kept expert is its share of all experts, so the
/// scores of the others get a gradient as well, through the sum below the fraction.
///
/// # Numbers out of range
///
/// The largest score is subtracted before `exp`, so every finite score gives finite
/// weights, also near `f32::MAX`. The gradient with respect to `x` is taken with every
/// row of `W` scaled into `[-1, 1]` (see [`scores`]): equal columns give exactly zero,
/// also near `f32::MAX`, and the gradient is infinite only where its exact value lies
/// beyond `f32::MAX`. A position whose features or scores are not all finite (infinity or
/// NaN, also a score that overflowed) gets NaN as every weight. Such numbers are replaced
/// by zero before they enter a product, so that no other position, and no gradient of
/// `W`, sees them.
struct MoeRouter {
    experts: usize,
    top_k: usize,
    renormalize: bool,
}

impl MoeRouter {
    fn build(params: &Params) -> Result<Self, BlockError> {
        let experts = params.size("experts")?;
        if experts > MOST_EXPERTS {
            return Err(BlockError::Param {
                param: "experts".to_owned(),
                reason: format!(
                    "is {experts}, at most {MOST_EXPERTS} experts can be ranked exactly"
                ),
            });
        }
        let top_k = params.size("top_k")?;
        if top_k > experts {
            return Err(BlockError::Param {
                param: "top_k".to_owned(),
                reason: format!(
                    "is {top_k}, but the number of experts is {experts}; a router keeps at \
                     most all of its experts"
                ),
            });
        }
        Ok(Self {
            experts,
            top_k,
            renormalize: params.bool("renormalize")?,
        })
    }

    /// Per line of `scores` `[rows, experts]`, which `top_k` experts are kept: the expert
    /// `i` is kept if fewer than `top_k` experts come before it, that is, have a larger
    /// score, or the same score and a lower number. The scores have to be finite; the
    /// result holds truth values and carries no gradient.
    fn chosen(&self, ops: &mut dyn Ops, scores: TensorHandle) -> Result<TensorHandle, BlockError> {
        let rows = ops.shape(scores)?.first().copied().unwrap_or(1);
        let experts = self.experts;
        let own = ops.reshape(scores, &[rows, experts, 1])?;
        let other = ops.reshape(scores, &[rows, 1, experts])?;
        // [rows, i, j]: whether the expert j comes before the expert i.
        let larger = ops.compare(Comparison::Greater, other, own)?;
        let level = ops.compare(Comparison::Equal, other, own)?;
        let numbers = (0..experts)
            .map(i64::try_from)
            .collect::<Result<Vec<i64>, _>>()
            .map_err(|_| BlockError::Param {
                param: "experts".to_owned(),
                reason: format!("is {experts}, too many to number"),
            })?;
        let mine = ops.tensor_i64(&[1, experts, 1], &numbers)?;
        let theirs = ops.tensor_i64(&[1, 1, experts], &numbers)?;
        let lower = ops.compare(Comparison::Greater, mine, theirs)?;
        let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
        let ahead = ops.where_(larger, one, zero)?;
        let tied = ops.where_(level, one, zero)?;
        let tied_ahead = ops.where_(lower, tied, zero)?;
        let before = ops.add(ahead, tied_ahead)?;
        let rank = ops.sum_axis(before, 2)?;
        let rank = ops.reshape(rank, &[rows, experts])?;
        // The count is a whole number below 2^24, exact in f32: rank < top_k.
        let bound = ops.scalar(self.top_k as f32)?;
        Ok(ops.compare(Comparison::Greater, bound, rank)?)
    }

    /// The weights the definition gives, with the bound of their rounding: the scores
    /// `z = x W` of every position, the `top_k` largest of them, of equal ones the first, and
    /// the softmax of those, or of all where the weights are not scaled to add up to 1.
    fn expected(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Result<Vec<Bound>, BlockError> {
        let (shape, input) = reference::floats(inputs, INPUT)?;
        let (_, width) = reference::lines(shape, input.len())?;
        let experts = self.experts;
        let (weight, _) = reference::product_params(params, "weight", None, width, experts)?;
        let scores = reference::affine(&reference::exact(input), width, weight, experts, None);
        let mut weights = Vec::with_capacity(scores.len());
        for line in scores.chunks(experts) {
            let Some(kept) = self.kept(line) else {
                weights.extend(line.iter().map(|_| Bound::unbounded()));
                continue;
            };
            let counts = |expert: usize| kept[expert] || !self.renormalize;
            for (expert, share) in reference::softmax(line, counts).into_iter().enumerate() {
                weights.push(if kept[expert] {
                    share
                } else {
                    Bound::exact(0.0)
                });
            }
        }
        Ok(weights)
    }

    /// Which experts of a line of scores are kept; `None` where the rounding of the scores
    /// decides that, because one that is kept and one that is not lie closer to each other
    /// than their bounds.
    fn kept(&self, line: &[Bound]) -> Option<Vec<bool>> {
        let mut order: Vec<usize> = (0..line.len()).collect();
        // The sort keeps the order of equal scores: the lower number first.
        order.sort_by(|one, other| line[*other].value.total_cmp(&line[*one].value));
        let (chosen, left) = order.split_at(self.top_k.min(order.len()));
        let lowest = chosen
            .iter()
            .map(|expert| line[*expert].value - line[*expert].error)
            .fold(f64::INFINITY, f64::min);
        let decided = left
            .iter()
            .all(|expert| line[*expert].value + line[*expert].error < lowest);
        decided.then(|| {
            (0..line.len())
                .map(|expert| chosen.contains(&expert))
                .collect()
        })
    }
}

impl Layer for MoeRouter {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 1)?;
        width(INPUT, input)?;
        Ok(single_output(with_width(input, self.experts)))
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        let width = width(INPUT, float_input(inputs, INPUT, 1)?)?;
        Ok(vec![ParamDecl {
            name: "weight".to_owned(),
            shape: vec![width, self.experts],
            init: Init::Uniform {
                bound: starting_scale(width),
            },
            group: ParamGroup::Weight,
        }])
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get(INPUT)?;
        let shape = ops.shape(input)?;
        let Some((&width, leading)) = shape.split_last() else {
            return Err(refused(INPUT, "has no axis, at least one is needed"));
        };
        let rows: usize = leading.iter().product();
        let folded = ops.reshape(input, &[rows, width])?;
        let (folded, input_broken) = finite_part(ops, folded)?;
        let scores = ops.router_scores(folded, call.params.get("weight")?)?;
        let (scores, score_broken) = finite_part(ops, scores)?;

        let plain = ops.detach(scores)?;
        let top = ops.max_axis(plain, 1)?;
        let shifted = ops.sub(scores, top)?;
        let raised = ops.exp(shifted)?;
        let weights = if self.top_k < self.experts {
            let chosen = self.chosen(ops, plain)?;
            let zero = ops.scalar(0.0)?;
            let kept = ops.where_(chosen, raised, zero)?;
            // The largest score is always kept and adds exp(0) = 1: no total is below 1.
            let total = match self.renormalize {
                true => ops.sum_axis(kept, 1)?,
                false => ops.sum_axis(raised, 1)?,
            };
            ops.div(kept, total)?
        } else {
            let total = ops.sum_axis(raised, 1)?;
            ops.div(raised, total)?
        };
        let broken = ops.maximum(input_broken, score_broken)?;
        let weights = mark_broken(ops, weights, broken)?;
        let mut result_shape = leading.to_vec();
        result_shape.push(self.experts);
        Ok(Tensors::one(OUTPUT, ops.reshape(weights, &result_shape)?))
    }

    /// The scores, the choice and the shares of every position once more, in `f64`. Where
    /// the rounding of the scores decides which experts are kept, the reference does not
    /// judge.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        reference::answer(OUTPUT, self.expected(inputs, params))
    }
}

/// Multiplies the output `x` of one expert by its weight: the entry `expert` (counted from
/// 1) of the last axis of `weights`, for every position.
///
/// An expert whose weight is exactly zero does not take part: its contribution is zero
/// whatever it gives, even infinity or NaN. Its output then gets no gradient, and the
/// weight gets the derivative of the product, the expert's output, where that is finite.
/// Elsewhere a position whose output or weight is not finite gets NaN in every feature,
/// and no gradient flows through it: neither to the expert nor to the router, so that a
/// later position never reaches the gradient of an earlier one or of a shared parameter.
struct MoeScale {
    expert: usize,
}

impl MoeScale {
    /// Checks that `weights` has the leading axes of `x` and a last axis of a length that
    /// holds `expert`.
    fn check(&self, x: &TensorType, weights: &TensorType) -> Result<(), BlockError> {
        let (Some((_, x_leading)), Some((last, weights_leading))) =
            (x.shape.split_last(), weights.shape.split_last())
        else {
            return Err(refused(WEIGHTS, "has no axis, at least one is needed"));
        };
        if x_leading != weights_leading {
            return Err(refused(
                WEIGHTS,
                format!(
                    "has the type {weights}, which does not fit the expert output {x}: both \
                     need the same axes before the last"
                ),
            ));
        }
        match last {
            Dim::Fixed(experts) if *experts >= self.expert => Ok(()),
            Dim::Fixed(experts) => Err(BlockError::Param {
                param: "expert".to_owned(),
                reason: format!(
                    "is {}, but the weights hold {experts} experts; it counts from 1 up to the \
                     number of experts",
                    self.expert
                ),
            }),
            Dim::Symbol(_) => Err(refused(
                WEIGHTS,
                format!(
                    "has the type {weights}, its last axis needs a fixed length: the number \
                     of experts"
                ),
            )),
        }
    }
}

/// The type of a tensor of `F32` numbers of `shape`, for the check of a call.
fn fixed(shape: &[usize]) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: shape.iter().map(|&length| Dim::Fixed(length)).collect(),
    }
}

impl Layer for MoeScale {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let x = float_input(inputs, INPUT, 1)?;
        let weights = float_input(inputs, WEIGHTS, 1)?;
        self.check(x, weights)?;
        Ok(single_output(x.clone()))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let x = call.inputs.get(INPUT)?;
        let weights = call.inputs.get(WEIGHTS)?;
        let weights_shape = ops.shape(weights)?;
        self.check(&fixed(&ops.shape(x)?), &fixed(&weights_shape))?;
        let last = weights_shape.len().saturating_sub(1);
        let weight = ops.slice(weights, last, self.expert - 1, 1)?;
        // Both factors enter the product with their numbers that are not finite replaced
        // by zero, so that a zero gradient at a position stays zero on the way back. Where
        // the weight is zero the product is zero, whatever the expert gives; elsewhere a
        // number that is not finite makes the position NaN, at the very end.
        let (sound, x_broken) = finite_part(ops, x)?;
        let (weight, weight_broken) = finite_part(ops, weight)?;
        let zero = ops.scalar(0.0)?;
        let plain = ops.detach(weight)?;
        let unused = ops.compare(Comparison::Equal, plain, zero)?;
        let x_counts = ops.where_(unused, zero, x_broken)?;
        let broken = ops.maximum(x_counts, weight_broken)?;
        let product = ops.mul(sound, weight)?;
        Ok(Tensors::one(OUTPUT, mark_broken(ops, product, broken)?))
    }

    /// Every number of the expert times its weight at that position, in `f64`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (shape, x) = reference::floats(inputs, INPUT)?;
            let (_, width) = reference::lines(shape, x.len())?;
            let (weights_shape, weights) = reference::floats(inputs, WEIGHTS)?;
            let (_, experts) = reference::lines(weights_shape, weights.len())?;
            self.check(&fixed(shape), &fixed(weights_shape))?;
            Ok(x.iter()
                .enumerate()
                .map(|(place, value)| {
                    let weight = weights[place / width * experts + self.expert - 1];
                    Bound::exact(*value).mul(Bound::exact(weight))
                })
                .collect())
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let router = BlockSpec {
        params: vec![
            ParamSpec::required(
                "experts",
                ParamKind::Int,
                "How many experts the router chooses among.",
            ),
            ParamSpec::required(
                "top_k",
                ParamKind::Int,
                "How many experts each position uses, from 1 up to the number of experts. \
                 As many as there are experts gives a soft mix of all of them.",
            ),
            ParamSpec::optional(
                "renormalize",
                ParamKind::Bool,
                ParamValue::Bool(true),
                "Whether the weights of the chosen experts are scaled to add up to 1. \
                 Switch it off for top_k = 1, or the router does not learn.",
            )
            .advanced(),
        ],
        inputs: vec![InputSpec::wired(INPUT, "Features, one row per position.")],
        outputs: vec![OutputSpec::new(
            OUTPUT,
            "One weight per expert and position: 0 for an expert that is not chosen.",
        )],
        ..BlockSpec::native(
            "std.moe_router",
            BlockKind::Layer,
            "Expert router",
            "Decides for every position how much each expert counts in a mixture of \
             experts: it scores the experts, keeps the top_k best and turns their scores \
             into weights. Feed each expert's output with these weights into an expert \
             weight block and add the results.",
        )
    };
    let scale = BlockSpec {
        params: vec![ParamSpec::required(
            "expert",
            ParamKind::Int,
            "Which expert this is, counted from 1: which weight of the router it takes.",
        )],
        inputs: vec![
            InputSpec::wired(INPUT, "The output of one expert, one row per position."),
            InputSpec::wired(
                WEIGHTS,
                "The weights of the router, with the same axes before the last.",
            ),
        ],
        outputs: vec![OutputSpec::new(
            OUTPUT,
            "The expert's output times its weight, same shape.",
        )],
        ..BlockSpec::native(
            "std.moe_scale",
            BlockKind::Layer,
            "Expert weight",
            "Multiplies the output of one expert by the weight the router gave it at every \
             position. An expert with weight 0 adds nothing.",
        )
    };
    vec![
        Block {
            spec: router,
            example: example::case(
                &[
                    ("experts", ParamValue::Int(4)),
                    ("top_k", ParamValue::Int(2)),
                ],
                &[(INPUT, example::features(5))],
            ),
            factory: BlockFactory::layer(|params| Ok(Box::new(MoeRouter::build(params)?))),
        },
        Block {
            spec: scale,
            example: example::case(
                &[("expert", ParamValue::Int(2))],
                &[
                    (INPUT, example::features(4)),
                    (WEIGHTS, example::features(3)),
                ],
            ),
            factory: BlockFactory::layer(|params| {
                Ok(Box::new(MoeScale {
                    expert: params.size("expert")?,
                }))
            }),
        },
    ]
}
