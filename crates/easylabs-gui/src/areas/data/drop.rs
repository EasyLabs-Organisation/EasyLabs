//! A text file dragged onto the window: while it hovers, a veil says what letting go does, and
//! dropping it adds it. On the area Data it becomes a dataset there; from every other area it
//! also goes into the recipe of the area Train. The buttons that choose a file stay for the
//! keyboard, for screen readers and for systems without dragging.

use super::safe_text::own_name;
use super::{DATA_ENDINGS, DataArea};
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::theme;
use easylabs_theme::Role;
use easylabs_workbench::{ActionId, Area};
use egui::{Direction, Id, Label, Layout, Order, RichText, Shape, Stroke, UiBuilder};
use std::path::{Path, PathBuf};

/// How much of the veil hides the window below it.
const VEIL: f32 = 0.94;

/// The one text file among `paths`, or the key of the reason why none is added.
fn one_text_file(paths: &[&Path]) -> Result<PathBuf, &'static str> {
    let [path] = paths else {
        return Err("data.drop.one");
    };
    let text_file = path.extension().is_some_and(|ending| {
        DATA_ENDINGS
            .iter()
            .any(|known| ending.eq_ignore_ascii_case(known))
    });
    if text_file {
        Ok(path.to_path_buf())
    } else {
        Err("data.drop.wrong")
    }
}

/// What the veil says while `files` hover over the window.
fn hover_text(files: &[egui::HoveredFile], texts: &UiTexts) -> String {
    let paths: Vec<&Path> = files
        .iter()
        .filter_map(|file| file.path.as_deref())
        .collect();
    // A system that names no path says only how many files there are.
    if paths.is_empty() && files.len() == 1 {
        return texts.text("data.drop.release_any");
    }
    match one_text_file(&paths) {
        Ok(file) => texts.format("data.drop.release", &[("file", &own_name(&file))]),
        Err(why) => texts.text(why),
    }
}

/// A quiet surface over the whole window with `text` in its middle. Nothing below it moves.
fn veil(window: &egui::Context, text: &str) {
    let rect = window.content_rect();
    egui::Area::new(Id::unique("easylabs.data.drop"))
        .order(Order::Foreground)
        .interactable(false)
        .fixed_pos(rect.min)
        .show(window, |ui| {
            let kit = theme(ui);
            let metrics = *kit.metrics();
            let painter = ui.painter();
            painter.rect_filled(rect, 0.0, kit.color(Role::RaisedBg).gamma_multiply(VEIL));
            let frame = rect.shrink(metrics.gap_l);
            let corners = [
                frame.left_top(),
                frame.right_top(),
                frame.right_bottom(),
                frame.left_bottom(),
                frame.left_top(),
            ];
            let stroke = Stroke::new(metrics.strong_stroke, kit.color(Role::Accent));
            painter.extend(Shape::dashed_line(
                &corners,
                stroke,
                metrics.gap_m,
                metrics.gap_s,
            ));
            let middle = UiBuilder::new()
                .max_rect(frame.shrink(metrics.gap_l))
                .layout(Layout::centered_and_justified(Direction::TopDown));
            ui.scope_builder(middle, |ui| {
                ui.add(Label::new(RichText::new(text).heading()).wrap());
            });
        });
}

impl DataArea {
    /// Looks at files that are dragged over the window or dropped on it.
    pub(super) fn drop_ui(&self, window: &egui::Context, ctx: &mut AreaContext<'_>) {
        let (hovered, dropped) = window.input(|input| {
            (
                input.raw.hovered_files.clone(),
                input.raw.dropped_files.clone(),
            )
        });
        if hovered.is_empty() && dropped.is_empty() {
            return;
        }
        // The settings, the palette or a question come first: nothing is taken in behind them.
        let behind = !ctx.state.dialogs.is_empty();
        let missing = match &ctx.state.project {
            None => Some("data.drop.no_project"),
            Some(open) if open.info.profile.profile().is_none() => Some("data.drop.read_only"),
            Some(_) => None,
        };
        if !hovered.is_empty() && !behind && missing.is_none() && self.source.available() {
            veil(window, &hover_text(&hovered, ctx.texts));
        }
        if dropped.is_empty() {
            return;
        }
        let paths: Vec<&Path> = dropped.iter().map(|file| file.path()).collect();
        let file = match missing {
            Some(why) => Err(why),
            None => one_text_file(&paths),
        };
        let why = match file {
            Ok(_) if behind => "data.drop.behind",
            Ok(file) if ctx.state.area == Area::Data => {
                ctx.request(ShellRequest::AddData { file });
                return;
            }
            Ok(file) => {
                ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Train)));
                ctx.request(ShellRequest::AddTextToTrain { file: Some(file) });
                return;
            }
            Err(why) => why,
        };
        ctx.request(ShellRequest::Announce(ctx.texts.text(why)));
    }
}
