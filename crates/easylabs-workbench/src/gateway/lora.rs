//! What a recipe trains: the numbers that change, those that stay, and the matrices an
//! adapter is added to.

/// The answer to a check of a recipe with the model it trains. Also for a recipe without an
/// adapter: then nothing is frozen and no matrix is listed.
///
/// A recipe that cannot run is a [`CoreFailure`](crate::CoreFailure) of the call instead.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecipeCheck {
    /// The numbers that train.
    pub trainable: u64,
    /// The numbers that stay as they are.
    pub frozen: u64,
    /// The matrices the adapter of the recipe is added to, in the order of the model.
    pub adapter_matrices: Vec<AdapterMatrix>,
}

impl RecipeCheck {
    /// All numbers of the model, those of the adapter included ("trains X of Y numbers").
    pub fn total(&self) -> u64 {
        self.trainable.saturating_add(self.frozen)
    }
}

/// A matrix of the model an adapter is added to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterMatrix {
    /// Its name in the model, `<node>/<name>`.
    pub parameter: String,
    /// Its inputs.
    pub rows: u64,
    /// Its outputs.
    pub cols: u64,
}

impl AdapterMatrix {
    /// The numbers an adapter of `rank` trains for this matrix: `rank · (rows + cols)`.
    pub fn trained_numbers(&self, rank: u32) -> u64 {
        u64::from(rank).saturating_mul(self.rows.saturating_add(self.cols))
    }
}
