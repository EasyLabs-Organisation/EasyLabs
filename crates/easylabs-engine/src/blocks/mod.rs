//! The standard blocks: the layers, loss, optimizers and schedules every installation has.
//!
//! Every block is written against [`Ops`](easylabs_api::Ops) alone, like a block a user
//! writes; none of them touches the library that computes.

mod attention;
mod causal;
mod embedding;
mod example;
mod gated;
mod grouped;
mod input;
mod linear;
mod loss;
mod moe;
mod norm;
mod optimizer;
mod reference;
mod rope;
mod schedule;
mod shapes;
mod simple;
mod tied;

pub(crate) use tied::check_tables;

use easylabs_api::{Block, BlockSpec, Registry, RegistryError};

/// Every standard block, file by file.
fn all() -> impl Iterator<Item = Block> {
    [
        input::blocks(),
        embedding::blocks(),
        linear::blocks(),
        attention::blocks(),
        grouped::blocks(),
        rope::blocks(),
        gated::blocks(),
        moe::blocks(),
        tied::blocks(),
        norm::blocks(),
        simple::blocks(),
        loss::blocks(),
        optimizer::blocks(),
        schedule::blocks(),
    ]
    .into_iter()
    .flatten()
}

/// Adds the standard blocks to `registry`.
///
/// Layers: `std.input_ids`, `std.embedding`, `std.position`, `std.linear`, `std.attention`,
/// `std.ffn`, `std.layernorm`, `std.rmsnorm`, `std.gelu`, `std.add`, `std.head`, and for
/// Llama-style models `std.grouped_attention`, `std.rope`, `std.swiglu`,
/// `std.tied_embedding` and `std.tied_head`, and for a mixture of experts
/// `std.moe_router` and `std.moe_scale`. Loss:
/// `std.cross_entropy`. Optimizers: `std.sgd`, `std.adamw`. Schedules: `std.constant`,
/// `std.cosine`.
///
/// Fails, without adding the rest, if one of the ids is taken.
pub fn register_standard_blocks(registry: &mut Registry) -> Result<(), RegistryError> {
    for block in all() {
        registry.register(block)?;
    }
    Ok(())
}

/// Whether `spec` is the description of one of the standard blocks, unchanged: then the
/// engine knows what the block keeps between steps.
pub(crate) fn is_standard(spec: &BlockSpec) -> bool {
    all().any(|block| block.spec == *spec)
}

/// A registry that holds the standard blocks and nothing else.
pub fn standard_registry() -> Result<Registry, RegistryError> {
    let mut registry = Registry::new();
    register_standard_blocks(&mut registry)?;
    Ok(registry)
}
