//! The line of the recipe that folds away what few people change: what a run starts from, the
//! kind of training, several seeds, the computer and its device, the other fields, and the limits.
//! It names what is set there to something else than usual, so that nobody has to look for it.

use super::kind::{Kind, uses_slot};
use super::recipe::SLOTS;
use super::state::TrainState;
use super::text;
use crate::AreaContext;
use crate::areas::block_names::BlockNames;
use easylabs_api::DeviceInfo;
use easylabs_egui_kit::{a11y, page, theme};
use easylabs_ir::{DeviceChoice, StartWeights};
use egui::{RichText, Ui};

impl TrainState {
    /// What the line says. A number of the recipe has no usual value, since every template brings
    /// its own; it is not named.
    pub(super) fn more_title(&self, ctx: &AreaContext<'_>) -> String {
        let set = self.set_otherwise(ctx);
        if set.is_empty() {
            return ctx.texts.text("train.recipe.more");
        }
        let set = set.join(", ");
        ctx.texts.format("train.recipe.more_with", &[("set", &set)])
    }

    /// Whether the recipe asks for a graphics card the computer of the run does not have.
    pub(super) fn misses_card(&self) -> bool {
        let recipe = self.setup.as_ref().map(|setup| setup.form.recipe());
        let wants = recipe.is_some_and(|recipe| recipe.device == DeviceChoice::Gpu);
        // On another machine the graphics cards of that machine count.
        let cards = self.parts.place.cards();
        let found = cards.or_else(|| self.devices.ready().cloned());
        let has_none = |found: Vec<DeviceInfo>| {
            let mut kinds = found.iter().map(|device| device.kind);
            kinds.all(|kind| kind != DeviceChoice::Gpu)
        };
        wants && found.is_some_and(has_none)
    }

    /// What is set to something else than usual, each in a word or two.
    fn set_otherwise(&self, ctx: &AreaContext<'_>) -> Vec<String> {
        let Some(setup) = &self.setup else {
            return Vec::new();
        };
        let texts = ctx.texts;
        let recipe = setup.form.recipe();
        let kind = match (Kind::of(recipe), &recipe.start) {
            // They always build on something, so what that is goes without saying.
            (Kind::Lora, _) => Some("train.recipe.set.lora"),
            (Kind::Dpo, _) => Some("train.recipe.set.dpo"),
            (Kind::Plain, Some(StartWeights::Run { .. })) => Some("train.recipe.set.run"),
            (Kind::Plain, Some(StartWeights::Model { .. })) => Some("train.recipe.set.model"),
            (Kind::Plain, None) => None,
        };
        let mut set: Vec<String> = kind.map(|key| texts.text(key)).into_iter().collect();
        for slot in SLOTS {
            let used = &setup.form.block(slot).id;
            let mut own = ctx.blocks.iter().filter(|block| block.is_own());
            if uses_slot(recipe, slot) && own.any(|block| block.spec.id == *used) {
                set.push(BlockNames::new([used], ctx.blocks, texts.language()).of(used));
            }
        }
        if let Some(count) = self.parts.seeds.count(recipe.seed, ctx) {
            let count = count.to_string();
            set.push(texts.format("train.recipe.set.seeds", &[("count", &count)]));
        }
        if let Some(machine) = self.parts.place.machine() {
            let machine = text::visible_line(machine);
            set.push(texts.format("train_place.on", &[("machine", &machine)]));
        }
        if recipe.device == DeviceChoice::Gpu {
            set.push(texts.text("train.recipe.set.gpu"));
        }
        set
    }
}

/// Draws the line `title` and, while it is open, what `add` draws below it. It is open from the
/// start for an `expert`, and as long as `open_now` says that something behind it has to be seen.
pub(super) fn more_fold(
    ui: &mut Ui,
    title: &str,
    expert: bool,
    open_now: bool,
    add: impl FnOnce(&mut Ui),
) {
    let shown = page::fold_header(ui, RichText::new(title).strong())
        // Each arrangement keeps what the person chose in it.
        .id_salt(("train.recipe.more", expert))
        .default_open(expert)
        .open(open_now.then_some(true))
        .show_unindented(ui, add);
    a11y::name(ui.ctx(), shown.header_response.id, title, None);
    ui.add_space(theme(ui).metrics().gap_m);
}
