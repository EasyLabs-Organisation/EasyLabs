//! An area that asks one question of the window once a test tells it to, for what happens while
//! a question waits.

use easylabs_gui::dialogs::FreeProfileQuestion;
use easylabs_gui::{AreaContext, AreaView};
use easylabs_workbench::{Area, PaneKind};
use egui::Ui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// An area Compare that asks about the free profile once its flag is set.
pub struct Asks(pub Arc<AtomicBool>);

impl AreaView for Asks {
    fn area(&self) -> Area {
        Area::Compare
    }

    fn update(&mut self, ctx: &mut AreaContext<'_>) {
        if self.0.swap(false, Ordering::SeqCst) {
            ctx.ask_free_profile(FreeProfileQuestion {
                area: Area::Compare,
                project: "Demo".to_owned(),
                recipe: "default".to_owned(),
                resume: None,
            });
        }
    }

    fn pane_ui(&mut self, _ui: &mut Ui, _pane: PaneKind, _ctx: &mut AreaContext<'_>) {}
}
