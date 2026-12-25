//! The graph files of the project: which there are and which is open, another one opened or
//! made, and the questions about them. Nothing the user made is given up without asking:
//! whether the open graph may be left is decided by the machine of leaving ([`crate::saving`]),
//! as for every other way out, and a file someone else changed is replaced only when the user
//! says so.

use super::look::{self, card, heading};
use super::{DesignArea, Open};
use crate::UiTexts;
use crate::areas::{AreaContext, GraphTarget, ShellRequest};
use easylabs_egui_kit::{
    CardContent, Severity, Sign, a11y, line_field, message_card, primary_button, status_line, theme,
};
use easylabs_ir::Limits;
use easylabs_workbench::{CoreFailure, ProjectInfo};
use egui::{Button, ComboBox, Key, Ui};

/// The start and the end of the path of a graph file.
const FOLDER: &str = "graphs/";
const SUFFIX: &str = ".json";
/// The end of a name that belongs to the file with the places of the nodes.
const LAYOUT_NAME: &str = ".layout";

/// What a name is asked for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Naming {
    /// A new, empty graph.
    New,
    /// The open graph, saved under another name. If the question about a file someone else
    /// changed led here, giving up leads back to it.
    SaveAs(Option<CoreFailure>),
}

/// A question about the graph files, shown above the canvas until it is answered. There is
/// one at a time.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Ask {
    /// The file was changed by someone else, so the graph was not saved.
    Changed(CoreFailure),
    /// The name of a graph.
    Name {
        /// What for.
        naming: Naming,
        /// What is typed.
        text: String,
        /// Whether the field takes the focus in the next frame.
        focus: bool,
    },
}

/// What was chosen in the list of the graphs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Choice {
    /// Open this graph.
    Open(String),
    /// Make another one.
    New,
    /// Save the open one under another name.
    SaveAs,
}

/// The name of the graph file `path` as people read it: without folder and ending.
pub(super) fn name_of(path: &str) -> &str {
    let name = path.strip_prefix(FOLDER).unwrap_or(path);
    name.strip_suffix(SUFFIX).unwrap_or(name)
}

/// The name of the graph file `path` as the window shows it outside this area.
pub(crate) fn shown_graph_name(path: &str) -> String {
    look::safe(name_of(path))
}

/// The path of the graph called `name`, or the key of the text that says why it cannot be
/// used; `None` for no name at all.
fn path_for(
    name: &str,
    graphs: &[String],
    limits: &Limits,
) -> Option<Result<String, &'static str>> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    if easylabs_ir::check_file_identifier(name, limits.graph.max_identifier_bytes).is_err()
        || lower.ends_with(LAYOUT_NAME)
    {
        return Some(Err("design.files.name_unusable"));
    }
    // Files whose names differ only in upper and lower case are the same on Windows.
    if graphs
        .iter()
        .any(|path| name_of(path).to_ascii_lowercase() == lower)
    {
        return Some(Err("design.files.name_taken"));
    }
    Some(Ok(format!("{FOLDER}{name}{SUFFIX}")))
}

/// The list of the graphs of the project with `current` chosen, and below it what else can
/// be done; gives what was chosen in this frame. `save_as`: whether the open graph can be
/// saved under another name now; `None` if none is open.
pub(super) fn graph_list(
    ui: &mut Ui,
    texts: &UiTexts,
    graphs: &[String],
    current: &str,
    save_as: Option<bool>,
) -> Option<Choice> {
    let mut choice = None;
    let label = texts.text("design.files.list");
    let list = ComboBox::from_id_salt("design_graphs")
        .selected_text(look::safe(name_of(current)))
        .truncate()
        .show_ui(ui, |ui| {
            // A new graph is in the list from the start, not only once it is saved.
            let unlisted = (!graphs.iter().any(|path| path == current)).then_some(current);
            for path in graphs.iter().map(String::as_str).chain(unlisted) {
                let open = path == current;
                if ui
                    .selectable_label(open, look::safe(name_of(path)))
                    .clicked()
                    && !open
                {
                    choice = Some(Choice::Open(path.to_owned()));
                }
            }
            ui.separator();
            if ui.button(texts.text("design.files.new")).clicked() {
                choice = Some(Choice::New);
            }
            if let Some(possible) = save_as
                && ui
                    .add_enabled(possible, Button::new(texts.text("design.files.save_as")))
                    .clicked()
            {
                choice = Some(Choice::SaveAs);
            }
        });
    a11y::name(ui.ctx(), list.response.id, &label, None);
    choice
}

impl DesignArea {
    /// Does what was chosen in the list of the graphs.
    pub(super) fn choose_graph(&mut self, choice: Choice, ctx: &mut AreaContext<'_>) {
        match choice {
            Choice::Open(path) => self.go_to(GraphTarget::Open(path), ctx),
            Choice::New => self.ask_name(Naming::New),
            Choice::SaveAs => self.ask_name(Naming::SaveAs(None)),
        }
    }

    fn ask_name(&mut self, naming: Naming) {
        self.ask = Some(Ask::Name {
            naming,
            text: String::new(),
            focus: true,
        });
    }

    /// Asks the window to show `to` in place of the open graph. It asks about unsaved changes
    /// and waits for writes under way first, and then calls [`show`](Self::show).
    fn go_to(&mut self, to: GraphTarget, ctx: &mut AreaContext<'_>) {
        self.ask = None;
        ctx.request(ShellRequest::ShowGraph(to));
    }

    /// Closes the open graph and shows `to`. Nothing of the open one is lost by it: it is saved,
    /// or the user gave up its changes.
    pub(super) fn show(&mut self, to: GraphTarget, ctx: &mut AreaContext<'_>) {
        if ctx.state.project.is_none() {
            return;
        }
        self.next = Some(to);
        self.follow_next(ctx);
        self.tell_window(ctx);
    }

    /// Closes the open graph and shows the one asked for, once no earlier write of its file is
    /// under way. Until then the area says that it is being read; the end of the write wakes the
    /// window.
    pub(super) fn follow_next(&mut self, ctx: &mut AreaContext<'_>) {
        let Some(next) = self.next.take() else {
            return;
        };
        let Some(project) = ctx.state.project.as_ref().map(|p| p.info.clone()) else {
            return;
        };
        self.close();
        let (GraphTarget::Open(path) | GraphTarget::New(path)) = &next;
        if self.work.saving_file(&project.folder, path) {
            self.open = Open::Loading { path: path.clone() };
            self.next = Some(next);
            return;
        }
        match next {
            GraphTarget::Open(path) => self.load(&project, &path, ctx),
            GraphTarget::New(path) => self.start_empty_graph(path, ctx),
        }
    }

    /// Notes that the file `path` is there now, so that every list of graphs shows it.
    pub(super) fn note_file(path: &str, ctx: &mut AreaContext<'_>) {
        if let Some(project) = ctx.state.project.as_mut()
            && !project.info.graphs.iter().any(|known| known == path)
        {
            project.info.graphs.push(path.to_owned());
            project.info.graphs.sort();
        }
    }

    /// The list of the graphs above a state without an open graph, so that another one can
    /// be chosen when one is not read, with the question that follows.
    pub(super) fn graphs_row_ui(&mut self, ui: &mut Ui, current: &str, ctx: &mut AreaContext<'_>) {
        let graphs = graphs_of(ctx).to_vec();
        let gap = theme(ui).metrics().gap_xs;
        ui.add_space(gap);
        let choice = ui
            .horizontal(|ui| {
                ui.add_space(gap);
                graph_list(ui, ctx.texts, &graphs, current, None)
            })
            .inner;
        ui.add_space(gap);
        if let Some(choice) = choice {
            self.choose_graph(choice, ctx);
            ui.ctx().request_repaint();
        }
        self.questions_ui(ui, ctx);
    }

    /// The question about the graph files that waits, and what has to be said about the
    /// arrangement of the open graph.
    pub(super) fn questions_ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        if let Some(failure) = &self.layout_unusable {
            let content = layout_unusable_card(ctx.texts, failure);
            let answer = ui
                .push_id("design_layout_unusable", |ui| message_card(ui, &content))
                .inner;
            if answer == Some(0) {
                self.layout_unusable = None;
            }
        }
        match self.ask.clone() {
            None => {}
            Some(Ask::Changed(failure)) => self.changed_ui(ui, &failure, ctx),
            Some(Ask::Name {
                naming,
                text,
                focus,
            }) => self.name_ui(ui, naming, text, focus, ctx),
        }
    }

    /// Someone else changed the file: read theirs, replace it, or save under another name.
    fn changed_ui(&mut self, ui: &mut Ui, failure: &CoreFailure, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let Some(path) = self.session().map(|session| session.path.clone()) else {
            self.ask = None;
            return;
        };
        let title = texts.format(
            "design.files.changed_title",
            &[("name", &look::safe(name_of(&path)))],
        );
        let content = look::failure_card(
            texts,
            Severity::Warning,
            title,
            failure,
            vec![
                texts.text("design.files.save_as"),
                texts.text("design.files.reload"),
                texts.text("design.files.replace"),
            ],
        );
        match ui
            .push_id("design_ask", |ui| message_card(ui, &content))
            .inner
        {
            Some(0) => self.ask_name(Naming::SaveAs(Some(failure.clone()))),
            Some(1) => {
                // This answer gives up the changes as they are shown now. The graph is drawn to
                // the end of this frame and closed in the next one.
                self.ask = None;
                self.next = Some(GraphTarget::Open(path));
                ui.ctx().request_repaint();
            }
            Some(2) => {
                self.ask = None;
                self.replace_file(ctx);
            }
            _ => {}
        }
    }

    /// The name of a new graph, or of the open one under another name.
    fn name_ui(
        &mut self,
        ui: &mut Ui,
        naming: Naming,
        mut text: String,
        focus: bool,
        ctx: &mut AreaContext<'_>,
    ) {
        let texts = ctx.texts;
        let Some(project) = ctx.state.project.as_ref().map(|p| p.info.clone()) else {
            self.ask = None;
            return;
        };
        let (title, confirm) = match &naming {
            Naming::New => ("design.files.new_title", "design.files.create"),
            Naming::SaveAs(_) => ("design.files.save_as_title", "design.files.save_here"),
        };
        let mut done = false;
        let mut cancel = false;
        let path = ui
            .push_id("design_ask", |ui| {
                card(ui, |ui| {
                    heading(ui, &texts.text(title));
                    let field = ui.add(
                        line_field(&mut text)
                            .hint_text(texts.text("design.files.name_hint"))
                            .desired_width(280.0),
                    );
                    a11y::name(
                        ui.ctx(),
                        field.id,
                        &texts.text("design.files.name"),
                        Some(&texts.text("design.files.name_hint")),
                    );
                    if focus {
                        field.request_focus();
                    }
                    let enter =
                        field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
                    cancel = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape));
                    let path = path_for(&text, &project.graphs, &project.limits);
                    if let Some(Err(refused)) = &path {
                        status_line(ui, Sign::Problem, &texts.text(refused));
                    }
                    let path = path.and_then(Result::ok);
                    ui.add_space(theme(ui).metrics().gap_s);
                    ui.horizontal_wrapped(|ui| {
                        done = ui
                            .add_enabled_ui(path.is_some(), |ui| {
                                primary_button(ui, &texts.text(confirm))
                            })
                            .inner
                            .clicked()
                            || enter && path.is_some();
                        cancel |= ui.button(texts.text("design.files.cancel")).clicked();
                    });
                    path
                })
            })
            .inner;
        if cancel {
            self.ask = match naming {
                Naming::SaveAs(Some(failure)) => Some(Ask::Changed(failure)),
                Naming::New | Naming::SaveAs(None) => None,
            };
            return;
        }
        if done && let Some(path) = path {
            match naming {
                Naming::New => {
                    self.go_to(GraphTarget::New(path), ctx);
                    ui.ctx().request_repaint();
                }
                Naming::SaveAs(_) => self.save_as(path, &project, ctx),
            }
            return;
        }
        self.ask = Some(Ask::Name {
            naming,
            text,
            focus: false,
        });
    }

    /// Saves the open graph at `path` and goes on there; the file it came from stays as it
    /// is. While a save of the graph is under way nothing happens, and that is said.
    fn save_as(&mut self, path: String, project: &ProjectInfo, ctx: &mut AreaContext<'_>) {
        let Some(session) = self.session_mut() else {
            self.ask = None;
            return;
        };
        if session.saves.writing() {
            ctx.request(ShellRequest::Announce(
                ctx.texts.text("design.files.still_saving"),
            ));
            return;
        }
        session.move_to(path.clone());
        self.ask = None;
        self.next = None;
        self.failure = None;
        self.layout_unusable = None;
        self.store.begin_new(&project.folder, &path);
        self.save(ctx);
    }
}

/// The graphs of the open project.
pub(super) fn graphs_of<'a>(ctx: &'a AreaContext<'_>) -> &'a [String] {
    ctx.state
        .project
        .as_ref()
        .map(|project| project.info.graphs.as_slice())
        .unwrap_or_default()
}

/// Says that the file with the places of the nodes cannot be used and what becomes of it.
fn layout_unusable_card(texts: &UiTexts, failure: &CoreFailure) -> CardContent {
    let mut content = look::failure_card(
        texts,
        Severity::Info,
        texts.text("design.files.layout_title"),
        failure,
        vec![texts.text("design.dismiss")],
    );
    content.fix = texts.text("design.files.layout_fix");
    content
}

impl Open {
    /// The path of the graph that is read or could not be read, if it is that.
    pub(super) fn unread_path(&self) -> Option<&str> {
        match self {
            Self::Loading { path } | Self::Failed { path, .. } => Some(path),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{Hardware, SafetyProfile};

    #[test]
    fn a_name_becomes_the_path_of_a_file_that_is_not_there_yet() {
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 8_192 });
        let graphs = ["graphs/main.json".to_owned(), "graphs/Wide.json".to_owned()];
        let path = |name: &str| path_for(name, &graphs, &limits);
        assert_eq!(path("  "), None);
        assert_eq!(path(" second "), Some(Ok("graphs/second.json".to_owned())));
        for taken in ["main", "MAIN", "wide"] {
            assert_eq!(path(taken), Some(Err("design.files.name_taken")), "{taken}");
        }
        for unusable in [
            "a/b",
            "../main",
            "con",
            "my graph",
            "main.layout",
            "x.LAYOUT",
        ] {
            assert_eq!(
                path(unusable),
                Some(Err("design.files.name_unusable")),
                "{unusable}"
            );
        }
    }

    #[test]
    fn a_graph_is_called_as_its_file_without_folder_and_ending() {
        assert_eq!(name_of("graphs/main.json"), "main");
        assert_eq!(name_of("elsewhere.json"), "elsewhere");
    }
}
