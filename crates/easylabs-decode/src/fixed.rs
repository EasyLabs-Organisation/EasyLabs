//! Exact sums of products of floats, for the decisions that must not depend on rounding:
//! top-p, min-p and the draw.

/// A finite `value >= 0` as `mantissa * 2^exponent`, the mantissa below 2^53.
pub(crate) fn parts(value: f64) -> (u64, i64) {
    let bits = value.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i64;
    let fraction = bits & ((1u64 << 52) - 1);
    if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), biased - 1075)
    }
}

/// A whole number of 5120 bits in two's complement, read as itself times `2^BASE`: wide
/// enough for every term of `D(k)` of top-p, which lie between `2^-4300` and `2^40`, and
/// for every product of two floats.
pub(crate) struct Fixed {
    limbs: [u64; Fixed::LIMBS],
    /// The number of pieces that lost bits below `2^BASE`; never expected.
    pub(crate) lost: u64,
}

impl Default for Fixed {
    fn default() -> Self {
        Self {
            limbs: [0; Self::LIMBS],
            lost: 0,
        }
    }
}

impl Fixed {
    const LIMBS: usize = 80;
    pub(crate) const BASE: i64 = -4800;

    /// Adds `a * b * 2^exponent`, negated if `negative`.
    pub(crate) fn add_product(&mut self, a: u128, b: u64, negative: bool, exponent: i64) {
        if a == 0 || b == 0 {
            return;
        }
        // The product as three limbs.
        let low = (a as u64 as u128) * u128::from(b);
        let high = (a >> 64) * u128::from(b) + (low >> 64);
        let mut product = [low as u64, high as u64, (high >> 64) as u64];
        let mut offset = exponent - Self::BASE;
        if offset < 0 {
            // Bits below the base: shift them out and count the loss.
            let shift = offset.unsigned_abs();
            product = shift_right(product, shift);
            self.lost += 1;
            offset = 0;
        }
        let Ok(offset) = usize::try_from(offset) else {
            self.lost += 1;
            return;
        };
        let (word, bit) = (offset / 64, (offset % 64) as u32);
        let mut shifted = [0u64; 4];
        for (index, limb) in product.iter().enumerate() {
            shifted[index] |= limb << bit;
            if bit > 0 {
                shifted[index + 1] |= limb >> (64 - bit);
            }
        }
        if word + shifted.len() > Self::LIMBS {
            // Far beyond every term; never expected.
            self.lost += 1;
            return;
        }
        let mut carry = false;
        for (index, limb) in self.limbs.iter_mut().enumerate().skip(word) {
            let piece = shifted.get(index - word).copied();
            if piece.is_none() && !carry {
                break;
            }
            let piece = piece.unwrap_or(0);
            if negative {
                let (value, first) = limb.overflowing_sub(piece);
                let (value, second) = value.overflowing_sub(u64::from(carry));
                *limb = value;
                carry = first || second;
            } else {
                let (value, first) = limb.overflowing_add(piece);
                let (value, second) = value.overflowing_add(u64::from(carry));
                *limb = value;
                carry = first || second;
            }
        }
    }

    /// Whether the number is below 0.
    pub(crate) fn is_negative(&self) -> bool {
        self.limbs[Self::LIMBS - 1] >> 63 == 1
    }

    /// Whether the number is exactly 0.
    pub(crate) fn is_zero(&self) -> bool {
        self.limbs.iter().all(|limb| *limb == 0)
    }

    /// The size of the number as `(m, e)` with `m * 2^e` at most the size, or `None` for 0.
    pub(crate) fn magnitude(&self) -> Option<(f64, i64)> {
        let mut limbs = self.limbs;
        if self.is_negative() {
            let mut carry = true;
            for limb in &mut limbs {
                let (value, overflow) = (!*limb).overflowing_add(u64::from(carry));
                *limb = value;
                carry = overflow;
            }
        }
        let top = limbs.iter().rposition(|limb| *limb != 0)?;
        let below = if top > 0 { limbs[top - 1] } else { 0 };
        let value =
            (limbs[top] as f64 * 18_446_744_073_709_551_616.0 + below as f64) * (1.0 - 1e-15);
        Some((value, 64 * (top as i64 - 1) + Self::BASE))
    }
}

/// `value` shifted right by `shift` bits.
fn shift_right(value: [u64; 3], shift: u64) -> [u64; 3] {
    let mut out = [0u64; 3];
    let (words, bits) = ((shift / 64) as usize, (shift % 64) as u32);
    for (index, slot) in out.iter_mut().enumerate() {
        let Some(source) = index.checked_add(words).filter(|source| *source < 3) else {
            continue;
        };
        *slot = value[source] >> bits;
        if bits > 0 && source + 1 < 3 {
            *slot |= value[source + 1] << (64 - bits);
        }
    }
    out
}
