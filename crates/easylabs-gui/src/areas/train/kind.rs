//! The kind of a training: as usual, with an adapter (LoRA), or on preference pairs (DPO).
//!
//! The kind is not kept anywhere: it is what the recipe says ([`Kind::of`]), so undo, redo
//! and a recipe read from a file need no care. A kind is offered once its file says so
//! ([`kind_lora::OFFERED`], [`kind_dpo::OFFERED`]); while only the usual kind is offered,
//! there is no choice and nothing is drawn.

use super::parts::TrainPart;
use super::recipe::later_choice;
use super::spot::Spot;
use super::state::TrainState;
use super::{kind_dpo, kind_lora};
use crate::AreaContext;
use easylabs_egui_kit::page;
use easylabs_ir::Recipe;
use easylabs_workbench::BlockSlot;
use egui::Ui;

/// The kind of a training.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Every number of the model learns.
    Plain,
    /// The model stays as it is; an adapter learns.
    Lora,
    /// The model learns from preference pairs, with or without an adapter.
    Dpo,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Plain, Self::Lora, Self::Dpo];

    /// The kind of training `recipe` asks for.
    pub(super) fn of(recipe: &Recipe) -> Self {
        if recipe.preference.is_some() {
            Self::Dpo
        } else if recipe.adapter.is_some() {
            Self::Lora
        } else {
            Self::Plain
        }
    }

    /// Whether the window offers this kind.
    fn is_offered(self) -> bool {
        match self {
            Self::Plain => true,
            Self::Lora => kind_lora::OFFERED,
            Self::Dpo => kind_dpo::OFFERED,
        }
    }

    /// The keys of its name and of the sentence that explains it.
    fn keys(self) -> (&'static str, &'static str) {
        match self {
            Self::Plain => ("train_kind.plain", "train_kind.plain_hint"),
            Self::Lora => ("train_kind.lora", "train_kind.lora_hint"),
            Self::Dpo => ("train_kind.dpo", "train_kind.dpo_hint"),
        }
    }
}

/// Whether a training of the kind of `recipe` uses the block in `slot`: preference pairs
/// bring their own loss.
pub(super) fn uses_slot(recipe: &Recipe, slot: BlockSlot) -> bool {
    slot != BlockSlot::Loss || Kind::of(recipe) != Kind::Dpo
}

/// Makes `recipe` one that trains as usual, without an adapter and without preference pairs.
pub(super) fn train_plainly(recipe: &mut Recipe) {
    recipe.adapter = None;
    recipe.preference = None;
}

/// Makes `recipe` one of the kind `kind`, with careful values.
fn change_to(recipe: &mut Recipe, kind: Kind, ctx: &AreaContext<'_>) {
    train_plainly(recipe);
    match kind {
        Kind::Plain => {}
        Kind::Lora => kind_lora::choose(recipe, ctx),
        Kind::Dpo => kind_dpo::choose(recipe, ctx),
    }
}

/// Draws the choice of the kind and the settings of the kind chosen.
pub(super) fn kind_ui(ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
    let Some(current) = state
        .setup
        .as_ref()
        .map(|setup| Kind::of(setup.form.recipe()))
    else {
        return;
    };
    // A kind that is not offered still shows when the recipe file asks for it.
    let shown: Vec<Kind> = Kind::ALL
        .into_iter()
        .filter(|kind| kind.is_offered() || *kind == current)
        .collect();
    let offers_a_choice = Kind::ALL
        .into_iter()
        .filter(|kind| kind.is_offered())
        .count()
        > 1;
    if offers_a_choice {
        let texts = ctx.texts;
        let explain = ctx.settings.workspace.explanations;
        let mut wanted = current;
        let kind = texts.text(current.keys().0);
        let now = texts.format("train_kind.now", &[("kind", &kind)]);
        let asks = current != Kind::Plain;
        let show = &state.show;
        let is_wanted = show.spot() == Some(Spot::Kind);
        later_choice(ui, "kind", (&now, None), asks, is_wanted, |ui| {
            for kind in shown {
                let (name, hint) = kind.keys();
                let choice = ui.radio_value(&mut wanted, kind, texts.text(name));
                if kind == current {
                    show.at(Spot::Kind, ui, &choice);
                }
                if explain {
                    page::hint(ui, &texts.text(hint));
                }
            }
        });
        if wanted != current
            && let Some(setup) = &mut state.setup
        {
            setup.form.adjust(|recipe| change_to(recipe, wanted, ctx));
        }
    }
    let adapter = state
        .setup
        .as_ref()
        .is_some_and(|setup| setup.form.recipe().adapter.is_some());
    state.with_parts(|parts, state| {
        if current == Kind::Dpo {
            parts.dpo.recipe_ui(ui, state, ctx);
        }
        if adapter {
            parts.lora.recipe_ui(ui, state, ctx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{BlockId, BlockUse, DeviceChoice, LoraSpec, PreferenceSpec, SCHEMA_VERSION};
    use std::collections::BTreeMap;

    fn recipe() -> Recipe {
        let block = |id: &str| BlockUse {
            id: BlockId::new(id),
            params: BTreeMap::new(),
        };
        Recipe {
            schema_version: SCHEMA_VERSION,
            graph: "graphs/main.json".to_owned(),
            data: "data/tiny.json".to_owned(),
            loss: block("std.cross_entropy"),
            optimizer: block("std.sgd"),
            schedule: block("std.constant"),
            steps: 1,
            batch: 1,
            seed: 1,
            device: DeviceChoice::Cpu,
            checkpoint_every: 1,
            start: None,
            adapter: None,
            preference: None,
        }
    }

    #[test]
    fn the_kind_is_what_the_recipe_says() {
        let mut recipe = recipe();
        assert_eq!(Kind::of(&recipe), Kind::Plain);
        recipe.adapter = Some(LoraSpec {
            rank: 8,
            alpha: 16.0,
            targets: Vec::new(),
        });
        assert_eq!(Kind::of(&recipe), Kind::Lora);
        assert!(uses_slot(&recipe, BlockSlot::Loss));
        recipe.preference = Some(PreferenceSpec { beta: 0.1 });
        assert_eq!(Kind::of(&recipe), Kind::Dpo, "an adapter does not hide it");
        assert!(!uses_slot(&recipe, BlockSlot::Loss));
        assert!(uses_slot(&recipe, BlockSlot::Optimizer));
    }
}
