//! A block that another area wants in the next run, such as one the person wrote: it goes into
//! the recipe, and its place there comes into view.

use super::kind::uses_slot;
use super::spot::Spot;
use super::state::{Setup, TrainState};
use crate::areas::block_names::shown_id;
use crate::areas::design::block_title;
use crate::{AreaContext, ShellRequest};
use easylabs_ir::{BlockId, BlockUse};
use easylabs_workbench::{
    Acceptance, BlockInfo, BlockSlot, LearningRate, PaneKind, learning_rate, with_learning_rate,
};
use std::collections::BTreeMap;
use std::time::Duration;

impl Setup {
    /// Puts the block `id` into `slot`, as one step for undo. The learning rate stays when another
    /// schedule that takes one is chosen, and the block that is in use already keeps its settings.
    pub(super) fn use_block(&mut self, slot: BlockSlot, id: &BlockId, blocks: &[BlockInfo]) {
        let current = self.form.block(slot);
        if current.id == *id {
            return;
        }
        let mut chosen = BlockUse {
            id: id.clone(),
            params: BTreeMap::new(),
        };
        if slot == BlockSlot::Schedule
            && learning_rate(&chosen, blocks) != LearningRate::Unknown
            && let Some(rate) = learning_rate(current, blocks).value()
        {
            chosen = with_learning_rate(&chosen, rate);
        }
        self.form.set_block(slot, chosen);
    }
}

impl TrainState {
    /// The person wants to train with `block`. It goes into the recipe as soon as that and the
    /// blocks of the project are read.
    pub(super) fn use_in_training(&mut self, block: &BlockId, ctx: &mut AreaContext<'_>) {
        self.wanted_block = Some(block.clone());
        ctx.request(ShellRequest::ShowPane(PaneKind::RecipeForm));
        ctx.request(ShellRequest::WakeAfter(Duration::ZERO));
    }

    /// Puts the block that is wanted into the recipe and shows it there, or says why no run learns
    /// with it.
    pub(super) fn follow_wanted_block(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(setup) = self.setup.as_mut().filter(|_| !ctx.blocks.is_empty()) else {
            return;
        };
        let Some(id) = self.wanted_block.take() else {
            return;
        };
        let block = ctx.blocks.iter().find(|block| block.spec.id == id);
        let name = block.map_or_else(
            || shown_id(&id),
            |block| block_title(block, ctx.texts.language()),
        );
        let usable = block.filter(|block| matches!(block.acceptance, Acceptance::Passed { .. }));
        let slot = usable.and_then(|block| {
            let mut slots = BlockSlot::ALL.into_iter();
            slots.find(|slot| slot.kind() == block.spec.kind)
        });
        let line = match (usable, slot) {
            (None, _) => "train.announce.block_unusable",
            (Some(_), None) => "train.announce.block_of_graphs",
            (Some(_), Some(slot)) if !uses_slot(setup.form.recipe(), slot) => {
                self.show.ask(Spot::Kind);
                "train.announce.block_beside_pairs"
            }
            (Some(block), Some(slot)) => {
                setup.use_block(slot, &id, ctx.blocks);
                self.show.ask(Spot::Block(slot));
                if block.refuses_tokens {
                    "train_loss.blocked"
                } else {
                    "train.announce.block_taken"
                }
            }
        };
        ctx.request(ShellRequest::Announce(
            ctx.texts.format(line, &[("block", &name)]),
        ));
    }

    /// The blocks of the project were not read: whether a run can learn with the one that is
    /// wanted is not known.
    pub(super) fn drop_wanted_block(&mut self, ctx: &mut AreaContext<'_>) {
        if let Some(id) = self.wanted_block.take() {
            let line = "train.announce.block_unusable";
            let line = ctx.texts.format(line, &[("block", &shown_id(&id))]);
            ctx.request(ShellRequest::Announce(line));
        }
    }
}
