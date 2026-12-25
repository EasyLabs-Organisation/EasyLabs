//! `std.rope`: the rotary position embedding, and the rotation `std.grouped_attention`
//! applies to its queries and keys.

use super::{
    example,
    reference::{self, Answer, Bound},
    shapes::{INPUT, OUTPUT, float_input, refused, single_output, width},
};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, Forward, HostTensor, InputSpec, Layer,
    Ops, OutputSpec, ParamDecl, ParamKind, ParamSpec, Params, PortTypes, TensorHandle, Tensors,
};
use easylabs_ir::{Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The base of the angles unless a use states another one: the value of the paper that
/// introduced the rotation.
pub(super) const DEFAULT_THETA: f64 = 10_000.0;

/// The last position a sequence may have: 2^24, the last of the whole numbers a 32-bit
/// number holds exactly. After it the position itself would be rounded, to an even number
/// at first, and two neighbouring positions would be turned by the same angles.
const LAST_POSITION: usize = 1 << 24;

/// Turns pairs of features by an angle that grows with the position, so that the product
/// of a query and a key depends on how far apart their positions are.
///
/// A head of `width` features is paired as `(i, i + width / 2)` for `i < width / 2`: the
/// order of the published Llama-style models (their `rope_interleaved = false`), not the
/// pairs `(2i, 2i + 1)`. At position `p` the pair `i` is turned by the angle
/// `p * theta^(-2i / width)`:
///
/// `(a, b)` becomes `(a cos - b sin, a sin + b cos)`.
///
/// The angles are constants of the positions. They are computed in main memory in the
/// order the published models compute them in 32-bit numbers (the inverse frequency
/// `1 / theta^(2i / width)`, then its product with `p`), and their cosine and sine are
/// rounded from 64-bit numbers. So they are the same on every device; a graphics card does
/// not compute the sine of a large angle exactly.
///
/// The positions are 32-bit numbers as well, exact up to [`LAST_POSITION`]; a longer
/// sequence is refused, when the block is built for a fixed length and in any case before
/// it is turned.
///
/// Against the exact angles this order is off by up to three roundings of an `f32` of the
/// size of the angle: nothing for the first pair, whose angle is the position itself, but
/// for the others about `3e-4` at position 8 191 and `5e-3` at position 131 071 for a base
/// of `1e5` to `1e6`. Where the exponent `2i / width` itself is no 32-bit number, for a
/// width that is not a power of two, it is rounded as well, and the angle moves by up to
/// `ln(theta) * 2i / width` roundings more: about 9 for the pair 8 of heads of 30 features
/// and a base of `1e7`. The published models turn by the same rounded angles, so the
/// scores agree with theirs; the test of the range of the rotation measures this drift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Rotation {
    theta: f32,
}

impl Rotation {
    /// The rotation with the base of the parameter `param`, which has to be at least 1 and
    /// finite as an `f32`. Then every inverse frequency `theta^(-2i / width)` lies in
    /// `(0, 1]` and every angle in `[0, position]`, finite for every width and position; a
    /// base below 1 makes the inverse frequencies grow, and for a tiny one they and the
    /// angles leave the range of 32-bit numbers.
    pub fn from_param(params: &Params, param: &str) -> Result<Self, BlockError> {
        let stated = params.float(param)?;
        let theta = stated as f32;
        if !(theta.is_finite() && theta >= 1.0) {
            return Err(BlockError::Param {
                param: param.to_owned(),
                reason: format!(
                    "is {stated} ({theta} as a 32-bit number); the base of the angles has to be \
                     at least 1 and finite as a 32-bit number"
                ),
            });
        }
        Ok(Self { theta })
    }

    /// Requires heads of `width` features, which have to pair up.
    pub fn check_width(width: usize, input: &str) -> Result<(), BlockError> {
        if width.is_multiple_of(2) {
            Ok(())
        } else {
            Err(refused(
                input,
                format!("has heads of {width} features, an even number is needed to pair them"),
            ))
        }
    }

    /// Requires a sequence of `length` positions, whose every position a 32-bit number
    /// holds exactly.
    pub fn check_length(length: usize, input: &str) -> Result<(), BlockError> {
        if length <= LAST_POSITION + 1 {
            Ok(())
        } else {
            Err(refused(
                input,
                format!(
                    "has {length} positions; the angles of the rotation are computed in 32-bit \
                     numbers, which hold every position up to {LAST_POSITION} exactly but not \
                     the ones after it, so at most {} positions are taken",
                    LAST_POSITION + 1
                ),
            ))
        }
    }

    /// Requires the positions of `found`, its second axis from the end, to be ones
    /// [`Self::check_length`] takes, where their number is fixed.
    pub fn check_positions(found: &TensorType, input: &str) -> Result<(), BlockError> {
        match found.shape.iter().rev().nth(1) {
            Some(Dim::Fixed(length)) => Self::check_length(*length, input),
            _ => Ok(()),
        }
    }

    /// The cosine and the signed sine of every angle for heads of `width` features at the
    /// positions `0..length`, each as `[length, width]`, outermost axis first. The sine
    /// carries the sign of the first half of a pair: `-sin` there, `+sin` in the second
    /// half.
    pub fn tables(self, length: usize, width: usize) -> (Vec<f32>, Vec<f32>) {
        let half = width / 2;
        let inverse: Vec<f32> = (0..half)
            .map(|pair| {
                let exponent = (2 * pair) as f32 / width as f32;
                let power = f64::from(self.theta).powf(f64::from(exponent)) as f32;
                1.0 / power
            })
            .collect();
        let mut cosines = vec![0.0; length * width];
        let mut sines = vec![0.0; length * width];
        for position in 0..length {
            let row = position * width;
            for (pair, frequency) in inverse.iter().enumerate() {
                let angle = position as f32 * frequency;
                let (sine, cosine) = f64::from(angle).sin_cos();
                let (sine, cosine) = (sine as f32, cosine as f32);
                cosines[row + pair] = cosine;
                cosines[row + pair + half] = cosine;
                sines[row + pair] = -sine;
                sines[row + pair + half] = sine;
            }
        }
        (cosines, sines)
    }

    /// Turns `input`, `[.., length, width]`: the positions are the second axis from the end,
    /// the features of one head the last.
    pub fn apply(self, ops: &mut dyn Ops, input: TensorHandle) -> Result<TensorHandle, BlockError> {
        let shape = ops.shape(input)?;
        let &[.., length, width] = shape.as_slice() else {
            return Err(refused(
                INPUT,
                format!("has shape {shape:?}, two axes are needed"),
            ));
        };
        Self::check_width(width, INPUT)?;
        Self::check_length(length, INPUT)?;
        let half = width / 2;
        let (cosines, sines) = self.tables(length, width);
        let cosines = ops.tensor_f32(&[length, width], &cosines)?;
        let sines = ops.tensor_f32(&[length, width], &sines)?;
        // The partner of every feature: the second half first, then the first half.
        let partners: Vec<i64> = (half..width)
            .chain(0..half)
            .map(|feature| i64::try_from(feature).unwrap_or(i64::MAX))
            .collect();
        let partners = ops.tensor_i64(&[width], &partners)?;
        let swapped = ops.select(input, shape.len() - 1, partners)?;
        let kept = ops.mul(input, cosines)?;
        let crossed = ops.mul(swapped, sines)?;
        Ok(ops.add(kept, crossed)?)
    }

    /// What [`Self::apply`] should give for `lines` of `width` numbers, one per position of
    /// sequences of `length`, split into heads of `head_width`. Only the base is shared with
    /// it: the reference works out every angle from the definition, not from
    /// [`Self::tables`].
    pub fn expected(
        self,
        lines: &[Bound],
        width: usize,
        head_width: usize,
        length: usize,
    ) -> Vec<Bound> {
        reference::rotated(lines, width, head_width, length, self.theta)
    }
}

/// The layer `std.rope`: splits the features of every position into `heads` heads and
/// turns each of them.
struct Rope {
    heads: usize,
    rotation: Rotation,
}

impl Rope {
    fn head_width(&self, width: usize) -> Result<usize, BlockError> {
        if !width.is_multiple_of(self.heads) {
            return Err(refused(
                INPUT,
                format!(
                    "has {width} features, which cannot be split evenly among {} heads",
                    self.heads
                ),
            ));
        }
        let head_width = width / self.heads;
        Rotation::check_width(head_width, INPUT)?;
        Ok(head_width)
    }
}

impl Layer for Rope {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        let input = float_input(inputs, INPUT, 2)?;
        self.head_width(width(INPUT, input)?)?;
        Rotation::check_positions(input, INPUT)?;
        Ok(single_output(input.clone()))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        let input = call.inputs.get(INPUT)?;
        let shape = ops.shape(input)?;
        let &[.., length, width] = shape.as_slice() else {
            return Err(refused(
                INPUT,
                format!("has shape {shape:?}, two axes are needed"),
            ));
        };
        let head_width = self.head_width(width)?;
        let sequences: usize = shape[..shape.len() - 2].iter().product();
        // [sequences, length, width] -> [sequences, heads, length, head_width]
        let parted = ops.reshape(input, &[sequences, length, self.heads, head_width])?;
        let heads = ops.transpose(parted, 1, 2)?;
        let turned = self.rotation.apply(ops, heads)?;
        let joined = ops.transpose(turned, 1, 2)?;
        Ok(Tensors::one(OUTPUT, ops.reshape(joined, &shape)?))
    }

    /// Every pair of features turned by the angle of its position, in `f64`, with angles
    /// worked out from the definition: `p theta^(-2i / width)` for the pair `i` at the
    /// position `p`.
    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Answer {
        let computed = (|| {
            let (shape, input) = reference::floats(inputs, INPUT)?;
            let &[.., length, width] = shape else {
                return Err(refused(
                    INPUT,
                    format!("has shape {shape:?}, two axes are needed"),
                ));
            };
            reference::lines(shape, input.len())?;
            let head_width = self.head_width(width)?;
            let input = reference::exact(input);
            Ok(self.rotation.expected(&input, width, head_width, length))
        })();
        reference::answer(OUTPUT, computed)
    }
}

/// The parameter that sets the base of the angles.
pub(super) fn theta_param() -> ParamSpec {
    ParamSpec::optional(
        "theta",
        ParamKind::Float,
        ParamValue::Float(DEFAULT_THETA),
        "The base of the angles: the larger it is, the slower the turn of the slow pairs. \
         Published models state it as rope_theta.",
    )
    .advanced()
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    let spec = BlockSpec {
        params: vec![
            ParamSpec::required(
                "heads",
                ParamKind::Int,
                "Into how many parts the features are split; each part is turned on its own.",
            ),
            theta_param(),
        ],
        inputs: vec![InputSpec::wired(INPUT, "Features, one row per position.")],
        outputs: vec![OutputSpec::new(
            OUTPUT,
            "The features turned by an angle that grows with the position.",
        )],
        ..BlockSpec::native(
            "std.rope",
            BlockKind::Layer,
            "Rotary position",
            "Turns pairs of features by an angle that grows with the position, so that \
             attention can tell how far apart two tokens are. Used inside the attention of \
             Llama-style models.",
        )
    };
    vec![Block {
        spec,
        example: example::case(
            &[("heads", ParamValue::Int(2))],
            &[(INPUT, example::features(8))],
        ),
        factory: BlockFactory::layer(|params| {
            Ok(Box::new(Rope {
                heads: params.size("heads")?,
                rotation: Rotation::from_param(params, "theta")?,
            }))
        }),
    }]
}
