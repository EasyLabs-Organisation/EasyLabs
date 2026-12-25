//! The settings of the three blocks of a recipe (loss, optimizer, schedule), with the same
//! rows, texts and messages as the inspector of the area Design.
//!
//! A setting that is taken goes into the recipe at once; typing in one row is one step for
//! undo. A setting that is refused stays in its row with the reason, changes nothing and
//! keeps the start off. The learning rate stands here as `lr` of the schedule and among the
//! basic settings: both show the one value of the recipe.

use super::kind::uses_slot;
use super::state::Setup;
use super::text;
use crate::AreaContext;
use crate::areas::design::{ParamRow, form_message, param_row, param_summary};
use easylabs_api::ParamSpec;
use easylabs_egui_kit::{Sign, page, status_line};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, BlockUse, Limits, ParamValue, Recipe};
use easylabs_workbench::{BlockInfo, BlockSlot, FieldEdit, FieldState, ParamField, ParamForm};
use egui::Ui;
use std::collections::BTreeMap;

/// The form of the settings of one block, as it was made from the recipe.
pub(super) struct SlotForm {
    block: BlockId,
    params: BTreeMap<String, ParamValue>,
    /// The settings the block had then: an editor may change a block of the project.
    declared: Vec<ParamSpec>,
    language: Language,
    form: ParamForm,
    /// Whether a row holds a text the person typed that is refused.
    refused_text: bool,
}

impl SlotForm {
    /// Whether a row holds a text the person typed that is refused, so that the recipe does
    /// not have it.
    pub(super) fn refused_text(&self) -> bool {
        self.refused_text
    }

    /// Whether the form shows `used` as the recipe states it now, with the settings `block`
    /// has now, if it is known.
    fn shows(&self, used: &BlockUse, block: Option<&BlockInfo>) -> bool {
        self.block == used.id
            && self.params == used.params
            && block.is_none_or(|block| self.declared == block.spec.params)
    }

    /// The form of `used`, a use of `block`. What was refused in the form `before` of the
    /// same block stays in its row if the recipe still states the same there: another
    /// setting changed, not this one.
    fn new(
        block: &BlockInfo,
        used: &BlockUse,
        limits: &Limits,
        language: Language,
        before: Option<Self>,
    ) -> Self {
        let mut form =
            ParamForm::new(&block.spec, &used.params, language).with_limits(&limits.graph);
        let before = before.filter(|old| old.block == used.id && old.language == language);
        let mut refused_text = false;
        if let Some(old) = &before {
            // A setting the block does not have any more keeps nothing.
            let kept = rows(&old.form).filter(|field| block.spec.param(&field.name).is_some());
            for field in kept {
                let unchanged = old.params.get(&field.name) == used.params.get(&field.name);
                if matches!(field.state, FieldState::Invalid(_)) && unchanged {
                    let mut tried = form.clone();
                    if let FieldEdit::Invalid(_) = tried.edit(&field.name, &field.text) {
                        form = tried;
                        refused_text = old.refused_text;
                    }
                }
            }
        }
        Self {
            block: used.id.clone(),
            params: used.params.clone(),
            declared: block.spec.params.clone(),
            language,
            form,
            refused_text,
        }
    }
}

/// Every row of `form`, the main ones first.
fn rows(form: &ParamForm) -> impl Iterator<Item = &ParamField> {
    form.main.iter().chain(&form.advanced)
}

/// Whether a run would be refused for what `form` states.
fn is_refused(form: &ParamForm) -> bool {
    !form.is_valid() || !form.unknown.is_empty()
}

/// The settings of the block in `slot` of `recipe`.
fn params_mut(recipe: &mut Recipe, slot: BlockSlot) -> &mut BTreeMap<String, ParamValue> {
    match slot {
        BlockSlot::Loss => &mut recipe.loss.params,
        BlockSlot::Optimizer => &mut recipe.optimizer.params,
        BlockSlot::Schedule => &mut recipe.schedule.params,
    }
}

impl Setup {
    /// The first block of the recipe with a setting that is refused, drawn or not. Nothing is said
    /// against a block that is not among `blocks`: its settings are not known.
    pub(super) fn refused_slot(
        &self,
        blocks: &[BlockInfo],
        language: Language,
    ) -> Option<BlockSlot> {
        let recipe = self.form.recipe();
        BlockSlot::ALL
            .into_iter()
            .filter(|slot| uses_slot(recipe, *slot))
            .find(|slot| {
                let used = self.form.block(*slot);
                let block = blocks.iter().find(|block| block.spec.id == used.id);
                let kept = self.params.get(slot);
                if let Some(kept) = kept.filter(|kept| kept.shows(used, block)) {
                    return is_refused(&kept.form);
                }
                block.is_some_and(|block| {
                    is_refused(&ParamForm::new(&block.spec, &used.params, language))
                })
            })
    }
}

/// What the person did in the rows this frame.
#[derive(Default)]
struct Changes {
    /// The settings changed: the recipe takes those of the form.
    changed: bool,
    /// A text was typed, taken or not.
    typed: bool,
    /// The entry into a row ended.
    ended: bool,
    /// A setting the block does not have is to be removed.
    remove: Option<String>,
}

/// Draws the settings of the block in `slot`, those few people need behind a fold that is
/// open for an `expert`.
pub(super) fn params_ui(
    ui: &mut Ui,
    setup: &mut Setup,
    slot: BlockSlot,
    limits: &Limits,
    expert: bool,
    ctx: &AreaContext<'_>,
) {
    let texts = ctx.texts;
    let language = texts.language();
    let used = setup.form.block(slot);
    let Some(block) = ctx.blocks.iter().find(|block| block.spec.id == used.id) else {
        return;
    };
    let kept = setup.params.remove(&slot);
    let mut slot_form = match kept {
        Some(kept) if kept.shows(used, Some(block)) && kept.language == language => kept,
        before => SlotForm::new(block, used, limits, language, before),
    };
    let mut changes = Changes::default();
    ui.push_id(("train.params", slot.name()), |ui| {
        let names = |fields: &[ParamField]| -> Vec<String> {
            fields.iter().map(|field| field.name.clone()).collect()
        };
        let main = names(&slot_form.form.main);
        let advanced = names(&slot_form.form.advanced);
        for name in &main {
            row_ui(ui, &mut slot_form.form, name, block, ctx, &mut changes);
        }
        for name in &slot_form.form.unknown {
            let shown = text::visible_line(name);
            let line = texts.format("train_params.unknown", &[("name", &shown)]);
            status_line(ui, Sign::Attention, &line);
            let remove = texts.format("train_params.remove", &[("name", &shown)]);
            if ui.button(remove).clicked() {
                changes.remove = Some(name.clone());
            }
        }
        if !advanced.is_empty() {
            let label = texts.text(&format!("train.block.{}", slot.name()));
            let title = texts.format("train_params.advanced", &[("block", &label)]);
            // A refused setting is never hidden when the rows are drawn for the first time.
            let refused = slot_form
                .form
                .advanced
                .iter()
                .any(|field| matches!(field.state, FieldState::Invalid(_)));
            page::fold(ui, "advanced", &title, expert || refused, |ui| {
                for name in &advanced {
                    row_ui(ui, &mut slot_form.form, name, block, ctx, &mut changes);
                }
            });
        }
    });
    if changes.typed {
        slot_form.refused_text =
            rows(&slot_form.form).any(|field| matches!(field.state, FieldState::Invalid(_)));
    }
    let mut params = slot_form.form.values().clone();
    if let Some(name) = &changes.remove {
        params.remove(name);
        setup
            .form
            .adjust(|recipe| params_mut(recipe, slot).clone_from(&params));
        // The form is made again from the recipe in the next frame.
    } else if changes.changed {
        setup
            .form
            .adjust_on(|recipe| params_mut(recipe, slot).clone_from(&params));
        slot_form.params = params;
    }
    if changes.ended {
        setup.form.finish_edit();
    }
    setup.params.insert(slot, slot_form);
}

/// One setting as a row; what was done in it goes into `form` and `changes`.
fn row_ui(
    ui: &mut Ui,
    form: &mut ParamForm,
    name: &str,
    block: &BlockInfo,
    ctx: &AreaContext<'_>,
    changes: &mut Changes,
) {
    let texts = ctx.texts;
    let language = texts.language();
    let Some(field) = rows(form).find(|field| field.name == name).cloned() else {
        return;
    };
    let summary = param_summary(block, name, &field.summary, language);
    let refused = match &field.state {
        FieldState::Invalid(message) => Some(form_message(message, language)),
        FieldState::Default | FieldState::Set => None,
    };
    let default = field.default_text.unwrap_or_default();
    let less = texts.format("design.inspector.less", &[("name", name)]);
    let more = texts.format("design.inspector.more", &[("name", name)]);
    let mut typed = field.text;
    let row = ParamRow {
        name,
        show_name: false,
        title: name,
        summary: &summary,
        kind: field.kind,
        default: &default,
        set: field.state == FieldState::Set,
        refused: refused.as_deref(),
        less: &less,
        more: &more,
    };
    let response = ui.push_id(name, |ui| param_row(ui, &mut typed, &row)).inner;
    if response.changed {
        changes.typed = true;
        changes.changed |= !matches!(form.edit(name, &typed), FieldEdit::Invalid(_));
    }
    changes.ended |= response.committed;
}
