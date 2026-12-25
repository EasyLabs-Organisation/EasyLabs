//! The panes Source and Outline.
//!
//! Source shows where the behaviour of the chosen block comes from: a formula or a script
//! as text (read only for blocks of EasyLabs), or a note for a block built into the
//! program; from there a variant can be made, and the file of a block of the project
//! opened in an editor. Outline (for experts) lists the nodes in the order of the graph
//! with their problems; choosing one goes there on the canvas.

use super::forms::block_title;
use super::look::{self, caption, heading, quiet, tag, tag_key};
use super::{DesignArea, Open};
use crate::areas::{AreaContext, ShellRequest};
use easylabs_api::Source;
use easylabs_egui_kit::theme;
use easylabs_graph_model::Focus;
use easylabs_graph_view::{BlockTag, jump_to_node};
use easylabs_ir::NodeId;
use easylabs_theme::Role;
use easylabs_workbench::PaneKind;
use egui::{Label, RichText, ScrollArea, Ui};
use std::path::Path;

impl DesignArea {
    /// Draws the pane Source.
    pub(super) fn source_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let language = texts.language();
        let Open::Ready(session) = &self.open else {
            quiet(ui, &texts.text("design.inspector.no_graph"));
            return;
        };
        let block = session
            .inspected
            .as_ref()
            .and_then(|node| session.block_of(node))
            .cloned();
        let Some(block) = block else {
            ui.add_space(theme(ui).metrics().gap_s);
            quiet(ui, &texts.text("design.source.choose"));
            return;
        };
        let making = self.work.variant.is_some();
        let mut variant = false;
        let mut open_source = false;
        ScrollArea::vertical()
            .id_salt("design_source")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    tag(
                        ui,
                        &texts.text(tag_key(BlockTag::of_source(&block.spec.source))),
                    );
                    ui.add(
                        Label::new(
                            RichText::new(look::safe(block.spec.id.as_str()))
                                .small()
                                .monospace(),
                        )
                        .truncate(),
                    );
                });
                heading(ui, &block_title(&block, language));
                let kit = theme(ui);
                match &block.spec.source {
                    Source::Formula(text) | Source::Script(text) => {
                        egui::Frame::new()
                            .fill(kit.color(Role::InsetBg))
                            .corner_radius(kit.corner(kit.metrics().radius_s))
                            .inner_margin(kit.margin(kit.metrics().gap_s))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                for line in text.lines() {
                                    ui.add(
                                        Label::new(RichText::new(look::safe(line)).monospace())
                                            .wrap(),
                                    );
                                }
                            });
                        let own = block.file.is_some();
                        quiet(
                            ui,
                            &texts.text(if own {
                                "design.source.own"
                            } else {
                                "design.source.readonly"
                            }),
                        );
                        if own {
                            let label = texts.text("design.source.open_editor");
                            open_source = ui.button(label).clicked();
                        }
                    }
                    Source::Native => quiet(ui, &texts.text("design.inspector.source_native")),
                }
                ui.add_space(kit.metrics().gap_s);
                let label = if making {
                    texts.text("design.inspector.variant_making")
                } else {
                    texts.text("design.inspector.variant")
                };
                // Without a source there is nothing to copy; the note above says so.
                let copyable = block.spec.source != Source::Native;
                let hint = texts.text("design.inspector.variant_hint");
                variant = ui
                    .add_enabled(!making && copyable, egui::Button::new(label))
                    .on_hover_text(hint.as_str())
                    .on_disabled_hover_text(hint.as_str())
                    .clicked();
                quiet(ui, &texts.text("design.source.variant_where"));
            });
        if variant {
            self.make_variant(ctx);
        }
        if open_source {
            self.open_source(ctx);
        }
    }

    /// The file of the block of the chosen node, if the block belongs to the project, with the
    /// folder of the project before it.
    fn own_source(&self) -> Option<(&Path, &Path)> {
        let session = self.session()?;
        let block = session.block_of(session.inspected.as_ref()?)?;
        Some((session.project.folder.as_path(), block.file.as_deref()?))
    }

    /// Whether the source of the block of the chosen node can be changed.
    pub(super) fn has_own_source(&self) -> bool {
        self.own_source().is_some()
    }

    /// Opens the source of the block of the chosen node in an editor; `false` if the block does
    /// not belong to the project.
    pub(super) fn open_source(&mut self, ctx: &mut AreaContext<'_>) -> bool {
        let Some((folder, file)) = self.own_source() else {
            return false;
        };
        let (folder, file) = (folder.to_path_buf(), file.to_path_buf());
        self.work
            .open_in_editor(ctx.tasks, &ctx.services.opener, folder, file);
        let opening = ctx.texts.text("design.source.opening");
        ctx.request(ShellRequest::Announce(opening));
        true
    }

    /// Draws the pane Outline: the nodes in the order of the graph.
    pub(super) fn outline_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let language = texts.language();
        let Open::Ready(session) = &self.open else {
            quiet(ui, &texts.text("design.inspector.no_graph"));
            return;
        };
        let check = session.current_check();
        let mut chosen: Option<NodeId> = None;
        let graph = session.doc.graph();
        ScrollArea::vertical()
            .id_salt("design_outline")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                caption(
                    ui,
                    &texts.text("design.outline.title"),
                    Some(graph.nodes.len()),
                );
                if graph.nodes.is_empty() {
                    quiet(ui, &texts.text("design.outline.empty"));
                }
                for node in &graph.nodes {
                    let title = session.blocks.get(&node.block).map_or_else(
                        || look::safe(node.block.as_str()),
                        |b| block_title(b, language),
                    );
                    let problems = check.map_or(0, |check| {
                        check.annotations.problems_of_node(&node.id).len()
                    });
                    let mut line = format!("{}  {}", look::safe(node.id.as_str()), title);
                    if problems > 0 {
                        line.push_str(&texts.format(
                            "design.outline.problems",
                            &[("count", &problems.to_string())],
                        ));
                    }
                    let selected = session.inspected.as_ref() == Some(&node.id);
                    if ui.selectable_label(selected, line).clicked() {
                        chosen = Some(node.id.clone());
                    }
                    let inputs = node.inputs.len();
                    if inputs > 0 {
                        ui.add(
                            Label::new(
                                RichText::new(texts.format(
                                    "design.outline.inputs",
                                    &[("count", &inputs.to_string())],
                                ))
                                .small()
                                .weak(),
                            )
                            .selectable(false),
                        );
                    }
                }
            });
        if let Some(node) = chosen
            && let Some(session) = self.session_mut()
        {
            session.inspected = Some(node.clone());
            session.state.focus = Focus::Node(node.clone());
            let name = session.doc.graph().name.clone();
            jump_to_node(ui.ctx(), &name, node);
            self.keyboard_to_graph(ui.ctx());
            ctx.request(ShellRequest::ShowPane(PaneKind::Graph));
        }
    }
}
