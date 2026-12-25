//! The pane Inspector: the node chosen on the canvas, with what its block does, its settings,
//! its problems, what it reads (changeable without the canvas) and, for a formula or a script,
//! its source. With no node chosen: the graph as a whole and its problems.

use super::block_hints::hints;
use super::forms::{block_summary, block_title, form_message, param_summary, param_title};
use super::gaps::Gap;
use super::graph_pane::checklist_ui;
use super::look::{
    self, Icon, caption, card, heading, icon_button, icon_side, one_row, quiet, tag, tag_key,
};
use super::session::{CheckResult, Session};
use super::widgets::{ParamRow, fold_header, param_row};
use super::{DesignArea, Open, expert};
use crate::UiTexts;
use crate::areas::size::grouped;
use crate::areas::{AreaContext, ShellRequest};
use easylabs_api::BlockSpec;
use easylabs_egui_kit::page::button_row;
use easylabs_egui_kit::{
    CardContent, FieldState as KitFieldState, FieldView, Icon as KitIcon, Severity, Sign,
    message_card, param_field, primary_button, status_line, theme,
};
use easylabs_graph_model::{
    EditLabel, EditorCommand, Focus, MergeKey, RecordedEdit, WireEnd, can_connect,
};
use easylabs_graph_view::{BlockTag, ShapeNotation, shape_text};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, NodeId, ParamValue, PortRef};
use easylabs_theme::Role;
use easylabs_workbench::{
    ActionId, Area, DesignView, FieldEdit, FieldState, FixAction, PaneKind, ParamField, ParamForm,
    Problem, SourceView,
};
use egui::{Button, Id, Label, RichText, ScrollArea, TextStyle, Ui, UiBuilder};
use std::collections::{BTreeMap, HashSet};

/// The form of the parameters of one node, as it was made from the node.
struct NodeForm {
    node: NodeId,
    /// The block as it was then: another program may change its parameters and its source.
    spec: BlockSpec,
    /// The language its numbers are written and read in.
    language: Language,
    params: BTreeMap<String, ParamValue>,
    form: ParamForm,
}

/// What the inspector keeps between frames.
#[derive(Default)]
pub struct Inspector {
    /// Whether the first field takes the focus in the next frame.
    pub focus_first: bool,
    /// Whether the name field takes the focus in the next frame.
    pub rename: bool,
    form: Option<NodeForm>,
    /// The name being typed for the node, if it was changed.
    name: Option<(NodeId, String)>,
    /// Counts the focus of fields, so that typing in one field is one step of the history.
    focus_count: u64,
    /// The variant the person was asked about whether it may go with its files.
    asked_discard: Option<BlockId>,
    /// That question was not shown yet: its safe answer takes the keyboard.
    question_is_new: bool,
    /// Its safe answer was given: the button that asked takes the keyboard back.
    question_is_over: bool,
}

/// What the person did in the inspector in this frame.
#[derive(Default)]
struct Asked {
    edits: Vec<RecordedEdit>,
    /// Parameters to set: node, name, value (`None`: the default), focus of the field.
    params: Vec<(NodeId, String, Option<ParamValue>, u64)>,
    inspect: Option<NodeId>,
    /// The graph as a whole, with all of its problems.
    overview: bool,
    focus: Option<Focus>,
    variant: bool,
    use_variant: Option<(NodeId, BlockId)>,
    /// The file of the block of the node, in an editor.
    open_source: bool,
    library: bool,
    /// The block to show in the library.
    show_block: Option<BlockId>,
    dismiss_offer: bool,
    discard_variant: Option<(NodeId, BlockId)>,
    rename: Option<(NodeId, String)>,
    /// A command of the canvas for one node.
    command: Option<(NodeId, EditorCommand)>,
}

impl DesignArea {
    /// Draws the pane Inspector.
    pub(super) fn inspector_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        if !matches!(self.open, Open::Ready(_)) {
            ui.add_space(theme(ui).metrics().gap_s);
            quiet(ui, &texts.text("design.inspector.no_graph"));
            return;
        }
        let expert = expert(ctx);
        let making_variant = self.work.variant.is_some();
        let on_canvas = self.space.view == DesignView::Flat;
        let offer = self.offer.clone();
        let mut asked = Asked::default();
        let Open::Ready(session) = &mut self.open else {
            return;
        };
        let inspector = &mut self.inspector;
        ScrollArea::vertical()
            .id_salt("design_inspector")
            .auto_shrink([false, false])
            .show(ui, |ui| match session.inspected.clone() {
                Some(node) if session.doc.contains(&node) => node_ui(
                    ui,
                    session,
                    inspector,
                    &node,
                    expert,
                    making_variant,
                    offer.as_ref(),
                    ctx,
                    &mut asked,
                ),
                _ => graph_overview_ui(ui, session, on_canvas, ctx, &mut asked),
            });
        self.apply_asked(asked, ui, ctx);
    }

    /// Does what was asked in the inspector.
    fn apply_asked(&mut self, asked: Asked, ui: &Ui, ctx: &mut AreaContext<'_>) {
        for entry in asked.edits {
            self.commit(entry, ctx);
        }
        for (node, name, value, focus) in asked.params {
            let Some(session) = self.session() else {
                break;
            };
            if let Ok(edit) = session.doc.plan_set_param(&node, &name, value) {
                let entry = RecordedEdit {
                    edit,
                    label: EditLabel::SetParam { name: name.clone() },
                    merge: Some(MergeKey::Param { node, name, focus }),
                };
                self.commit(entry, ctx);
            }
        }
        if let Some((node, name)) = asked.rename {
            self.rename(&node, &name, ctx);
        }
        if let Some(session) = self.session_mut() {
            if let Some(node) = asked.inspect {
                session.inspected = Some(node.clone());
                session.state.focus = Focus::Node(node.clone());
                let graph = session.doc.graph().name.clone();
                easylabs_graph_view::jump_to_node(ui.ctx(), &graph, node);
                // The button leads to the graph, which another pane may cover.
                ctx.request(ShellRequest::ShowPane(PaneKind::Graph));
            }
            if asked.overview {
                session.show_overview();
            }
            if let Some(focus) = asked.focus {
                session.state.focus = focus;
                self.keyboard_to_graph(ui.ctx());
            }
        }
        if let Some((node, command)) = asked.command {
            if let Some(session) = self.session_mut() {
                session.state.selection.set([node.clone()]);
                session.state.focus = Focus::Node(node);
            }
            self.run_command(command, ui.ctx(), ctx);
        }
        if asked.variant {
            self.make_variant(ctx);
        }
        if asked.open_source {
            self.open_source(ctx);
        }
        if let Some((node, block)) = asked.use_variant {
            self.use_variant(&node, &block, ctx);
        }
        if asked.dismiss_offer {
            self.offer = None;
        }
        if let Some((node, block)) = asked.discard_variant {
            self.discard_variant(node, block, ctx);
        }
        if asked.library {
            ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Library)));
        }
        if let Some(block) = asked.show_block {
            ctx.request(ShellRequest::ShowBlock { block });
        }
    }

    /// Renames `node` to `name`.
    fn rename(&mut self, node: &NodeId, name: &str, ctx: &mut AreaContext<'_>) {
        let Some(limits) = ctx
            .state
            .project
            .as_ref()
            .map(|project| project.info.limits.graph)
        else {
            return;
        };
        let Some(session) = self.session() else {
            return;
        };
        let to = NodeId::new(name.trim());
        match session.doc.plan_rename(node, &to, &limits) {
            Ok(edit) => {
                let entry = RecordedEdit {
                    edit,
                    label: EditLabel::RenameNode,
                    merge: None,
                };
                if self.commit(entry, ctx)
                    && let Some(session) = self.session_mut()
                {
                    session.inspected = Some(to);
                    self.inspector.name = None;
                }
            }
            Err(error) => {
                let presented = easylabs_workbench::present_edit_error(&error);
                let shown = look::render(&presented, ctx.texts.language());
                ctx.request(ShellRequest::Announce(shown.what));
            }
        }
    }

    /// Lets `node` run the variant `block` instead of its block.
    fn use_variant(&mut self, node: &NodeId, block: &BlockId, ctx: &mut AreaContext<'_>) {
        let Some(session) = self.session() else {
            return;
        };
        let Some(params) = session.doc.node(node).map(|found| found.params.clone()) else {
            return;
        };
        match session
            .doc
            .plan_replace_block(node, block.clone(), params, &session.catalog)
        {
            Ok(edit) => {
                let entry = RecordedEdit {
                    edit,
                    label: EditLabel::ReplaceBlock,
                    merge: None,
                };
                if self.commit(entry, ctx) {
                    self.offer = None;
                }
            }
            Err(error) => {
                let presented = easylabs_workbench::present_edit_error(&error);
                let shown = look::render(&presented, ctx.texts.language());
                ctx.request(ShellRequest::Announce(shown.what));
            }
        }
    }
}

/// A part of the inspector that opens and closes below its header.
fn fold<R>(
    ui: &mut Ui,
    key: &str,
    title: &str,
    note: &str,
    open: bool,
    add: impl FnOnce(&mut Ui) -> R,
) {
    let id = ui.scope_id().with(("design_fold", key));
    if fold_header(ui, id, title, note, open) {
        ui.push_id(("design_fold_body", key), |ui| {
            add(ui);
        });
        ui.add_space(theme(ui).metrics().gap_s);
    }
}

/// The title of the block and beside it what can be done to its node. In a pane too narrow for
/// both the buttons have a row of their own.
fn head_ui(
    ui: &mut Ui,
    title: &str,
    node: &NodeId,
    inspector: &mut Inspector,
    texts: &UiTexts,
    asked: &mut Asked,
) {
    let size = theme(ui).fonts().heading;
    let line = RichText::new(title).strong().size(size);
    let line = one_row(ui, line, TextStyle::Heading).size().x;
    let gap = ui.spacing().item_spacing.x;
    let buttons = 3.0 * icon_side(ui) + 2.0 * gap;
    if line + gap + buttons <= ui.available_width() {
        ui.horizontal(|ui| {
            heading(ui, title);
            ui.add_space((ui.available_width() - buttons).max(0.0));
            node_buttons(ui, node, inspector, texts, asked);
        });
    } else {
        heading(ui, title);
        ui.horizontal(|ui| node_buttons(ui, node, inspector, texts, asked));
    }
}

/// What can be done to the node as a whole, as pictures with a name.
fn node_buttons(
    ui: &mut Ui,
    node: &NodeId,
    inspector: &mut Inspector,
    texts: &UiTexts,
    asked: &mut Asked,
) {
    let mut button = |icon: KitIcon, key: &str, hint: Option<&str>| {
        icon_button(ui, Icon::Kit(icon), true, false, &texts.text(key), hint).clicked()
    };
    let hint = texts.text("design.inspector.name_hint");
    if button(KitIcon::Rename, "design.inspector.rename", Some(&hint)) {
        inspector.rename = true;
    }
    if button(KitIcon::Copy, "design.inspector.duplicate", None) {
        asked.command = Some((node.clone(), EditorCommand::Duplicate));
    }
    if button(KitIcon::Delete, "design.inspector.delete", None) {
        asked.command = Some((node.clone(), EditorCommand::Delete));
    }
}

/// The inspector of one node.
#[allow(clippy::too_many_arguments)]
fn node_ui(
    ui: &mut Ui,
    session: &mut Session,
    inspector: &mut Inspector,
    node: &NodeId,
    expert: bool,
    making_variant: bool,
    offer: Option<&(NodeId, BlockId)>,
    ctx: &AreaContext<'_>,
    asked: &mut Asked,
) {
    let texts = ctx.texts;
    let language = texts.language();
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let Some(found) = session.doc.node(node).cloned() else {
        return;
    };
    let block = session.blocks.get(&found.block).cloned();
    let title = block.as_ref().map_or_else(
        || look::safe(found.block.as_str()),
        |b| block_title(b, language),
    );
    ui.add_space(metrics.gap_xs);
    head_ui(ui, &title, node, inspector, texts, asked);
    let kind = block
        .as_ref()
        .map(|block| BlockTag::of_source(&block.spec.source));
    ui.horizontal_wrapped(|ui| {
        let id = RichText::new(look::safe(found.id.as_str()))
            .small()
            .monospace()
            .color(kit.color(Role::TextMuted));
        // The canvas cuts a long one; here it stands as a whole.
        ui.add(Label::new(id).wrap());
        // Most blocks are built in; only a formula or a script says what it is.
        if let Some(kind) = kind.filter(|kind| *kind != BlockTag::Rust) {
            tag(ui, &texts.text(tag_key(kind)));
        }
    });
    match &block {
        Some(block) => quiet(ui, &block_summary(block, language)),
        None => quiet(
            ui,
            &texts.format(
                "design.inspector.unknown_block",
                &[("block", &look::safe(found.block.as_str()))],
            ),
        ),
    }
    // The name in the graph: a field only while it is being changed.
    let start_renaming = std::mem::take(&mut inspector.rename);
    if start_renaming {
        inspector.name = Some((node.clone(), found.id.to_string()));
    }
    if let Some((owner, typed)) = &inspector.name
        && owner == node
    {
        ui.add_space(metrics.gap_s);
        let mut name = typed.clone();
        let field = param_field(
            ui,
            &mut name,
            &FieldView {
                label: &texts.text("design.inspector.name"),
                summary: &texts.text("design.inspector.name_hint"),
                hint: "",
                state: KitFieldState::Set,
            },
        );
        if start_renaming {
            field.response.request_focus();
        }
        if field.changed {
            inspector.name = Some((node.clone(), name.clone()));
        }
        if field.committed {
            inspector.name = None;
            if name.trim() != found.id.as_str() && !name.trim().is_empty() {
                asked.rename = Some((node.clone(), name));
            }
        }
    }
    // Variant offer.
    if let Some((owner, variant)) = offer
        && owner == node
    {
        ui.add_space(metrics.gap_s);
        // Only a variant no node runs can go; the core looks at the saved graphs itself.
        let unused = session
            .doc
            .graph()
            .nodes
            .iter()
            .all(|n| n.block != *variant);
        card(ui, |ui| {
            let name = look::safe(variant.as_str());
            if unused && inspector.asked_discard.as_ref() == Some(variant) {
                // Its files may hold changes made in an editor: they never go with one click.
                // The question stands alone, so that no answer can be taken for one to the
                // offer.
                let question =
                    texts.format("design.inspector.discard_question", &[("block", &name)]);
                status_line(ui, Sign::Attention, &question);
                ui.horizontal_wrapped(|ui| {
                    // The safe answer comes first and has the keyboard, as in every question.
                    let keep = ui.button(texts.text("design.inspector.discard_no"));
                    if std::mem::take(&mut inspector.question_is_new) {
                        keep.request_focus();
                    }
                    if keep.clicked() {
                        inspector.asked_discard = None;
                        inspector.question_is_over = true;
                    }
                    if ui
                        .button(texts.text("design.inspector.discard_yes"))
                        .clicked()
                    {
                        inspector.asked_discard = None;
                        asked.discard_variant = Some((node.clone(), variant.clone()));
                    }
                });
                return;
            }
            let offered = texts.format("design.inspector.variant_offer", &[("block", &name)]);
            ui.add(Label::new(offered).wrap());
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, &texts.text("design.inspector.use_variant")).clicked() {
                    asked.use_variant = Some((node.clone(), variant.clone()));
                }
                if ui.button(texts.text("design.dismiss")).clicked() {
                    asked.dismiss_offer = true;
                }
                let discard = Button::new(texts.text("design.inspector.discard_variant"));
                let discard = ui.add_enabled(unused, discard);
                if std::mem::take(&mut inspector.question_is_over) {
                    discard.request_focus();
                }
                if discard.clicked() {
                    inspector.asked_discard = Some(variant.clone());
                    inspector.question_is_new = true;
                }
            });
        });
    }
    let Some(block) = block else {
        problems_ui(ui, session, Some(node), ctx, asked);
        return;
    };
    // The form, made again when the node changed from outside (undo, another node), when its
    // block was changed, and in another language.
    let fresh = inspector.form.as_ref().is_none_or(|form| {
        form.node != *node
            || form.params != found.params
            || form.spec != block.spec
            || form.language != language
    });
    if fresh {
        inspector.form = Some(NodeForm {
            node: node.clone(),
            spec: block.spec.clone(),
            language,
            params: found.params.clone(),
            form: ParamForm::new(&block.spec, &found.params, language)
                .with_limits(&session.project.limits.graph),
        });
    }
    let Some(node_form) = inspector.form.as_mut() else {
        return;
    };
    let focus_first = std::mem::take(&mut inspector.focus_first);
    let names = |fields: &[ParamField]| -> Vec<String> {
        fields.iter().map(|field| field.name.clone()).collect()
    };
    let (main, advanced) = (names(&node_form.form.main), names(&node_form.form.advanced));
    ui.add_space(metrics.gap_s);
    if main.is_empty() && advanced.is_empty() {
        quiet(ui, &texts.text("design.inspector.no_main"));
    }
    for (index, name) in main.iter().enumerate() {
        let focus = focus_first && index == 0;
        let count = inspector.focus_count;
        if field_ui(ui, node_form, name, &block, node, focus, count, ctx, asked) {
            inspector.focus_count += 1;
        }
    }
    for hint in hints(&found, session.doc.graph()) {
        status_line(ui, hint.sign, &texts.msg(&hint.text));
    }
    // Below the fields, so that none of them moves while a value is typed.
    problems_ui(ui, session, Some(node), ctx, asked);
    ui.add_space(metrics.gap_s);
    ui.separator();
    caption(ui, &texts.text("design.inspector.inputs"), None);
    connections_ui(ui, session, node, ctx, asked);
    ui.add_space(metrics.gap_s);
    if !advanced.is_empty() {
        let title = texts.text("design.inspector.step_advanced");
        fold(ui, "advanced", &title, "", expert, |ui| {
            for name in &advanced {
                let count = inspector.focus_count;
                if field_ui(ui, node_form, name, &block, node, false, count, ctx, asked) {
                    inspector.focus_count += 1;
                }
            }
        });
    }
    // A built-in block brings no source to read or to copy.
    let source = match &node_form.form.source {
        SourceView::Native { .. } => None,
        SourceView::Formula(text) => Some((text, "design.inspector.source_formula_note")),
        SourceView::Script(text) => Some((text, "design.inspector.source_script_note")),
    };
    if let Some((source, note)) = source {
        let title = texts.text("design.inspector.step_source");
        fold(ui, "source", &title, &texts.text(note), expert, |ui| {
            // The file of a block of the project can be changed itself, not only a copy of it.
            let own = block.file.is_some();
            source_preview(ui, source, own, texts);
            button_row(ui, |ui| {
                if own {
                    let open = ui.button(texts.text("design.source.open_editor"));
                    asked.open_source |= open.clicked();
                }
                let label = texts.text(if making_variant {
                    "design.inspector.variant_making"
                } else {
                    "design.inspector.variant"
                });
                let hint = texts.text("design.inspector.variant_hint");
                let make = ui
                    .add_enabled(!making_variant, Button::new(label))
                    .on_hover_text(hint.as_str())
                    .on_disabled_hover_text(hint.as_str());
                asked.variant |= make.clicked();
            });
        });
    }
    details_ui(ui, session, node, expert, texts);
}

/// One field of the form.
#[allow(clippy::too_many_arguments)]
fn field_ui(
    ui: &mut Ui,
    node_form: &mut NodeForm,
    name: &str,
    block: &easylabs_workbench::BlockInfo,
    node: &NodeId,
    focus: bool,
    focus_count: u64,
    ctx: &AreaContext<'_>,
    asked: &mut Asked,
) -> bool {
    let texts = ctx.texts;
    let language = texts.language();
    let Some(field) = node_form
        .form
        .main
        .iter()
        .chain(node_form.form.advanced.iter())
        .find(|field| field.name == name)
        .cloned()
    else {
        return false;
    };
    let summary = param_summary(block, name, &field.summary, language);
    let message = match &field.state {
        FieldState::Invalid(message) => Some(form_message(message, language)),
        _ => None,
    };
    let hint = field.default_text.clone().unwrap_or_default();
    let title = param_title(&block.spec.id, name, texts);
    let less = texts.format("design.inspector.less", &[("name", &title)]);
    let more = texts.format("design.inspector.more", &[("name", &title)]);
    let mut text = field.text.clone();
    // What is typed brings lines in above the field, such as a problem the graph has for a
    // moment. An id that counts them would change, and the field would lose the keyboard.
    let id = Id::unique("easylabs.design.param").with((node.as_str(), name));
    let response = ui
        .scope_builder(UiBuilder::new().scope_id(id), |ui| {
            param_row(
                ui,
                &mut text,
                &ParamRow {
                    name,
                    show_name: expert(ctx),
                    title: &title,
                    summary: &summary,
                    kind: field.kind,
                    default: &hint,
                    set: field.state == FieldState::Set,
                    refused: message.as_deref(),
                    less: &less,
                    more: &more,
                },
            )
        })
        .inner;
    if focus {
        response.response.request_focus();
    }
    if response.changed {
        let value = match node_form.form.edit(name, &text) {
            FieldEdit::Set(value) => Some(Some(value)),
            FieldEdit::Reset => Some(None),
            FieldEdit::Invalid(_) => None,
        };
        if let Some(value) = value {
            node_form.params = node_form.form.values().clone();
            asked
                .params
                .push((node.clone(), name.to_owned(), value, focus_count));
        }
    }
    if response.committed {
        node_form.form.finish_edit();
    }
    response.committed
}

/// The source of a formula or a script, read-only, and where it can be changed: a block of the
/// project's `own` in an editor, any other only as a copy.
fn source_preview(ui: &mut Ui, source: &str, own: bool, texts: &UiTexts) {
    let kit = theme(ui);
    egui::Frame::new()
        .fill(kit.color(Role::InsetBg))
        .corner_radius(kit.corner(kit.metrics().radius_s))
        .inner_margin(kit.margin(kit.metrics().gap_s))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for line in source.lines().take(40) {
                ui.add(Label::new(RichText::new(look::safe(line)).monospace().small()).wrap());
            }
        });
    let note = if own {
        "design.source.own"
    } else {
        "design.inspector.source_readonly"
    };
    quiet(ui, &texts.text(note));
}

/// How many problems stand in the inspector at once. The ones to solve first come first, and
/// their cards are high.
pub(super) const PROBLEMS_AT_ONCE: usize = 5;

/// The open problems at `shown`, or of the whole graph with none, each as a card. Of many only
/// the first stand there; a line below them says how many others there are, and shows them. Below
/// those of a node a link leads to all of them, if there are more.
fn problems_ui(
    ui: &mut Ui,
    session: &Session,
    shown: Option<&NodeId>,
    ctx: &AreaContext<'_>,
    asked: &mut Asked,
) {
    let texts = ctx.texts;
    let problems = session.problems_at(shown);
    if problems.is_empty() {
        return;
    }
    ui.add_space(theme(ui).metrics().gap_s);
    let title = texts.text("design.inspector.problems");
    caption(ui, &title, Some(problems.len()));
    let mut cards = |ui: &mut Ui, problems: &[(&Problem, Option<&Gap>)]| {
        for (problem, gap) in problems {
            problem_card(ui, session, problem, *gap, shown, ctx, asked);
        }
    };
    // In the place of a single card the line would save no room.
    if problems.len() <= PROBLEMS_AT_ONCE + 1 {
        cards(ui, &problems);
    } else {
        let (first, others) = problems.split_at(PROBLEMS_AT_ONCE);
        cards(ui, first);
        let count = others.len().to_string();
        let title = texts.format("design.inspector.other_problems", &[("count", &count)]);
        fold(ui, "other_problems", &title, "", false, |ui| {
            cards(ui, others)
        });
    }
    let all = session.open_problems().count();
    if all > problems.len() {
        let count = all.to_string();
        let link = texts.format("design.inspector.all_problems", &[("count", &count)]);
        if ui.link(link).clicked() {
            asked.overview = true;
            // The link is gone then, so the keyboard goes on at the canvas.
            asked.focus = Some(Focus::None);
        }
    }
}

/// A problem as a card, its actions done in place. What the node lacks takes one sentence and a
/// button that fills it in, or what to do where EasyLabs has nothing to fill in; how the check
/// says it stands with the technical details. `shown` is the node on screen, to which no button
/// has to lead.
fn problem_card(
    ui: &mut Ui,
    session: &Session,
    problem: &Problem,
    gap: Option<&Gap>,
    shown: Option<&NodeId>,
    ctx: &AreaContext<'_>,
    asked: &mut Asked,
) {
    let texts = ctx.texts;
    let said = look::render(&problem.presentation, texts.language());
    let filling = gap.and_then(|gap| session.filling(gap, texts));
    let offered: Vec<(String, &FixAction)> = said
        .actions
        .into_iter()
        .zip(&problem.presentation.actions)
        .filter(|(_, action)| match action {
            FixAction::FocusNode(node) => shown != Some(node),
            FixAction::FocusPort(port) => gap.is_none() && shown != Some(port.node()),
            _ => gap.is_none(),
        })
        .collect();
    let labels = filling.iter().map(|(label, _)| label);
    let labels = labels.chain(offered.iter().map(|(label, _)| label));
    let message = look::safe(&problem.failure.message);
    let mut content = CardContent {
        severity: Severity::Error,
        title: said.what.clone(),
        what: String::new(),
        why: said.why,
        fix: said.fix,
        code: problem.presentation.code.clone(),
        technical: message,
        actions: labels.cloned().collect(),
    };
    if let Some(gap) = gap {
        content.title = gap.sentence(session, texts);
        if filling.is_some() {
            content.fix.clear();
        }
        let why = std::mem::take(&mut content.why);
        content.technical = format!("{}\n{why}\n{}", said.what, content.technical);
    }
    let chosen = ui
        .push_id(("design_problem", problem.index), |ui| {
            message_card(ui, &content)
        })
        .inner;
    let Some(mut index) = chosen else {
        return;
    };
    if let Some((_, entry)) = filling {
        if index == 0 {
            asked.edits.push(entry);
            return;
        }
        index -= 1;
    }
    match offered.get(index).map(|(_, action)| *action) {
        Some(FixAction::FocusNode(node)) => {
            asked.inspect = Some(node.clone());
            asked.focus = Some(Focus::Node(node.clone()));
        }
        Some(FixAction::FocusPort(port)) => {
            asked.inspect = Some(port.node().clone());
            asked.focus = Some(Focus::Port(port.clone()));
        }
        Some(FixAction::CreateVariant(_)) => asked.variant = true,
        Some(FixAction::ShowBlock(block)) => asked.show_block = Some(block.clone()),
        Some(FixAction::OpenSettings(_)) => asked.library = true,
        _ => {}
    }
}

/// One line per input: what it is connected to, changeable with a list.
fn connections_ui(
    ui: &mut Ui,
    session: &Session,
    node: &NodeId,
    ctx: &AreaContext<'_>,
    asked: &mut Asked,
) {
    let texts = ctx.texts;
    let Some(found) = session.doc.node(node) else {
        return;
    };
    let ports = session.catalog.ports_of(found, session.doc.graph());
    if ports.inputs.is_empty() {
        quiet(ui, &texts.text("design.inspector.no_inputs"));
        return;
    }
    // Every output of another node, for the lists.
    let outputs: Vec<PortRef> = session
        .doc
        .graph()
        .nodes
        .iter()
        .filter(|other| other.id != *node)
        .flat_map(|other| {
            let ports = session.catalog.ports_of(other, session.doc.graph());
            ports
                .outputs
                .iter()
                .map(|port| PortRef {
                    node: other.id.clone(),
                    port: port.clone(),
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let shared = session.shared_titles();
    for input in &ports.inputs {
        if input.from_batch {
            ui.add(
                Label::new(texts.format(
                    "design.inspector.from_data",
                    &[("input", &look::safe(&input.name))],
                ))
                .wrap(),
            );
            continue;
        }
        let end = WireEnd::Input {
            node: node.clone(),
            input: input.name.clone(),
        };
        let current = found.inputs.get(&input.name).cloned();
        let shown = current.as_ref().map_or_else(
            || texts.text("design.inspector.not_connected"),
            |from| output_label(session, &shared, from),
        );
        let mut chosen = current.clone();
        let label = texts.format(
            "design.inspector.input",
            &[("input", &look::safe(&input.name))],
        );
        // Wrapping: in a narrow pane the choice goes below its name and is not cut off.
        ui.horizontal_wrapped(|ui| {
            ui.add(Label::new(&label).selectable(false));
            let combo =
                egui::ComboBox::from_id_salt(("design_input", node.as_str(), input.name.as_str()))
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut chosen,
                            None,
                            texts.text("design.inspector.not_connected"),
                        );
                        for output in &outputs {
                            if can_connect(&session.doc, &session.catalog, output, &end).is_ok() {
                                ui.selectable_value(
                                    &mut chosen,
                                    Some(output.clone()),
                                    output_label(session, &shared, output),
                                );
                            }
                        }
                    });
            easylabs_egui_kit::a11y::name(ui.ctx(), combo.response.id, &label, None);
        });
        if chosen != current {
            let planned = match &chosen {
                Some(from) => session
                    .doc
                    .plan_connect(from.clone(), end.clone())
                    .map(|edit| (edit, EditLabel::Connect)),
                None => session
                    .doc
                    .plan_disconnect(&end)
                    .map(|edit| (edit, EditLabel::Disconnect)),
            };
            if let Ok((edit, label)) = planned {
                asked.edits.push(RecordedEdit {
                    edit,
                    label,
                    merge: None,
                });
            }
        }
    }
}

/// An output as people read it: what its node is called on the canvas, and the name of the output
/// only where the block has several. `shared` are the titles several nodes have.
fn output_label(session: &Session, shared: &HashSet<&str>, output: &PortRef) -> String {
    let label = session.name_among(shared, &output.node);
    let several = session.doc.node(&output.node).is_some_and(|node| {
        let ports = session.catalog.ports_of(node, session.doc.graph());
        ports.outputs.len() > 1
    });
    if several {
        format!("{label}: {}", look::safe(&output.port))
    } else {
        label
    }
}

/// What the last check worked out about the node, below a line that says how many parameters it
/// has and opens to the shapes of what it gets and gives. Not every core works that out: after a
/// check that said nothing of any node the part is left out, since the next one would not bring
/// what it promises.
fn details_ui(ui: &mut Ui, session: &Session, node: &NodeId, open: bool, texts: &UiTexts) {
    let check = session.check.as_ref();
    if check.is_some_and(CheckResult::says_no_details) {
        return;
    }
    let Some(found) = session.doc.node(node) else {
        return;
    };
    let shape = |port: &PortRef| {
        let known = check.and_then(|check| check.annotations.shape_of(port));
        known.map_or_else(
            || texts.text("design.inspector.shape_unknown"),
            |shape| shape_text(shape, ShapeNotation::ShapeOnly),
        )
    };
    let ports = session.catalog.ports_of(found, session.doc.graph());
    // An open input is a problem and stands with those; the numbers of a batch come without a
    // connection.
    let gets = ports.inputs.iter().filter_map(|input| {
        let from = found.inputs.get(&input.name)?;
        let name = look::safe(&input.name);
        let name = texts.format("design.inspector.input", &[("input", &name)]);
        Some(format!("{name}: {}", shape(from)))
    });
    let gives = ports.outputs.iter().map(|output| {
        let port = PortRef {
            node: node.clone(),
            port: output.clone(),
        };
        let name = look::safe(output);
        let name = texts.format("design.inspector.output", &[("output", &name)]);
        format!("{name}: {}", shape(&port))
    });
    let counted = check.and_then(|check| check.node_parameters.get(node));
    let note = counted.map_or_else(String::new, |count| parameters_text(*count, texts));
    let title = texts.text("design.inspector.details");
    fold(ui, "details", &title, &note, open, |ui| {
        for line in gets.chain(gives) {
            ui.add(Label::new(line).wrap());
        }
    });
}

/// How many parameters a block or a model has.
fn parameters_text(count: u64, texts: &UiTexts) -> String {
    let count = grouped(count, texts.language());
    texts.format("design.inspector.parameters", &[("count", &count)])
}

/// The graph as a whole, when no node is chosen. `on_canvas` says that the canvas is shown,
/// which guides through the first steps by itself while the graph is empty.
fn graph_overview_ui(
    ui: &mut Ui,
    session: &mut Session,
    on_canvas: bool,
    ctx: &AreaContext<'_>,
    asked: &mut Asked,
) {
    let texts = ctx.texts;
    let kit = theme(ui);
    let metrics = *kit.metrics();
    ui.add_space(metrics.gap_xs);
    heading(ui, &texts.text("design.inspector.model"));
    let nodes = session.doc.graph().nodes.len();
    // Without the box of the output, which looks like one more block: whoever counts the boxes
    // would find another number.
    if expert(ctx) {
        let blocks = texts.format("design.inspector.blocks", &[("nodes", &nodes.to_string())]);
        quiet(ui, &blocks);
    }
    // The number of the last check stays while the next one is under way.
    let counted = session.check.as_ref();
    if let Some(count) = counted.and_then(|check| check.parameter_count) {
        quiet(ui, &parameters_text(count, texts));
    }
    ui.add_space(metrics.gap_s);
    let checklist = session.checklist();
    let shown_already = on_canvas && nodes == 0;
    if !checklist.done() && !shown_already {
        card(ui, |ui| {
            ui.add(
                Label::new(RichText::new(texts.text("design.inspector.first_steps")).strong())
                    .wrap(),
            );
            checklist_ui(ui, checklist, ctx);
        });
        ui.add_space(metrics.gap_s);
    }
    problems_ui(ui, session, None, ctx, asked);
    ui.add_space(metrics.gap_m);
    quiet(ui, &texts.text("design.inspector.choose"));
}
