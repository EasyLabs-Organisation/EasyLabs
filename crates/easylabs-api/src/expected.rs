//! What a block should give, computed independently of [`Ops`](crate::Ops).

/// Where the values of an [`Expected`] come from, and so what agreeing with them shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Basis {
    /// The source of the block itself, computed once more with more digits. A block that
    /// agrees computes what its source says, to within rounding; whether the source says
    /// what its author means is not shown, because both computations share it.
    Recomputed,
    /// A computation of what the block claims, written apart from the block, such as the
    /// definition of a loss written out once more. A block that agrees computes the number
    /// it claims.
    Independent,
}

/// The values a block should give for one call, computed by the block's reference: an
/// independent computation in `f64` on the host, such as the definition of a loss written
/// out once more. The acceptance check compares every probe with it.
///
/// `values` holds the elements in the order [`Ops::read`](crate::Ops::read) gives them.
/// `allowance` holds, per element, how far the `f32` result of the block may lie from the
/// value: the rounding the computation in `f32` may add. It has to be a finite number of
/// at least 0; an allowance as large as the value itself says nothing, and the reference
/// should refuse the call instead (see the trait methods that return it).
#[derive(Debug, Clone, PartialEq)]
pub struct Expected {
    /// The values, element by element.
    pub values: Vec<f64>,
    /// How far each element may be off.
    pub allowance: Vec<f64>,
    /// Where the values come from. The report of the check names it
    /// ([`ValueCheck`](crate::ValueCheck)).
    pub basis: Basis,
}

impl Expected {
    /// The values with one allowance for every element, from an independent computation.
    pub fn new(values: Vec<f64>, allowance: Vec<f64>) -> Self {
        Self {
            values,
            allowance,
            basis: Basis::Independent,
        }
    }

    /// A single number, such as a loss, and how far it may be off, from an independent
    /// computation.
    pub fn single(value: f64, allowance: f64) -> Self {
        Self::new(vec![value], vec![allowance])
    }

    /// Values whose rounding in `f32` is at most `relative` of their size plus
    /// `absolute`, the same for every element, from an independent computation.
    pub fn within(values: Vec<f64>, relative: f64, absolute: f64) -> Self {
        let allowance = values
            .iter()
            .map(|value| relative * value.abs() + absolute)
            .collect();
        Self::new(values, allowance)
    }

    /// The same values, which come from `basis`.
    pub fn on(self, basis: Basis) -> Self {
        Self { basis, ..self }
    }
}
