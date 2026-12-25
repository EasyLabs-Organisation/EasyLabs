//! The kit's work at the start and the end of every frame, as an egui plugin.

use crate::{a11y, focus, follow};
use egui::plugin::Plugin;
use egui::{Context, Ui};

/// Clears the per-frame focus notes at the start of a frame; at its end draws the focus ring
/// and the announcement node, and brings into view what the focus has come to.
struct KitPlugin;

impl Plugin for KitPlugin {
    fn debug_name(&self) -> &'static str {
        "easylabs_egui_kit"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        focus::begin_pass(ui.ctx());
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        focus::end_pass(ui.ctx());
        a11y::end_pass(ui.ctx());
        follow::end_pass(ui.ctx());
    }
}

/// Starts the plugin in `ctx`; egui keeps one plugin of a kind, so this is safe to repeat.
/// It runs from the next frame on.
pub(crate) fn install(ctx: &Context) {
    ctx.add_plugin(KitPlugin);
}
