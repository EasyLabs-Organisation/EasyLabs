//! The projects opened last, each a quiet line: open one again, see which folders are gone,
//! take one off the list; and below them the other projects in the folder all projects go to.
//! The list is the one the settings keep; what is in the folders is looked up in the background.

use super::text::visible_line;
use super::view::{below_button, note, quiet_line};
use crate::areas::folders::names_in;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{Icon, Sign, a11y, icon_button, page, quiet_button, status_line, theme};
use easylabs_workbench::{ActionId, LEGACY_FOLDER, Msg, TaskHandle, TaskPoll};
use egui::accesskit::Role as A11yRole;
use egui::{ScrollArea, Ui};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// What a look at the disk found.
#[derive(Default)]
struct Found {
    /// Whether the folder of each recent project is there.
    recent: BTreeMap<String, bool>,
    /// The names of everything in the folder all projects go to, as [`names_in`] gives them.
    names: BTreeSet<String>,
    /// The projects in it that are not among the recent ones, by name.
    others: Vec<PathBuf>,
    /// Whether the earlier application left its folder on this computer.
    earlier: bool,
}

/// The recent projects and the others in the folder all projects go to.
#[derive(Default)]
pub struct Recent {
    /// The list and the folder that were looked at.
    looked_at: Option<(Vec<String>, PathBuf)>,
    found: Found,
    looking: Option<TaskHandle<Found>>,
}

impl Recent {
    /// Whether the folders are being looked up.
    pub fn is_busy(&self) -> bool {
        self.looking.is_some()
    }

    /// Whether the folder of the recent project `folder` was looked up and is gone.
    pub fn is_missing(&self, folder: &str) -> bool {
        self.found.recent.get(folder) == Some(&false)
    }

    /// Whether there is no project to list, as far as it was looked up.
    pub fn is_empty(&self, ctx: &AreaContext<'_>) -> bool {
        ctx.recent_projects.is_empty() && self.found.others.is_empty()
    }

    /// The names of everything in the folder all projects go to, in small letters.
    pub fn names(&self) -> &BTreeSet<String> {
        &self.found.names
    }

    /// Whether the earlier application was on this computer, as far as it was looked up.
    pub fn had_earlier(&self) -> bool {
        self.found.earlier
    }

    /// Looks the folders up once more at the next update: another program may have changed
    /// something in them.
    pub fn look_again(&mut self) {
        self.looked_at = None;
    }

    /// Looks the folders up again when the list changed, and looks at the task.
    pub fn update(&mut self, ctx: &AreaContext<'_>) {
        if let Some(task) = &self.looking {
            match task.poll() {
                TaskPoll::Running(_) => return,
                TaskPoll::Done(Ok(found)) => self.found = found,
                TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => {}
            }
            self.looking = None;
        }
        let looked_at = self.looked_at.as_ref().is_some_and(|(recent, projects)| {
            recent.as_slice() == ctx.recent_projects && projects == ctx.projects_folder
        });
        if looked_at {
            return;
        }
        let recent = ctx.recent_projects.to_vec();
        let projects = ctx.projects_folder.to_path_buf();
        let earlier = ctx.services.legacy_folder.clone();
        self.looked_at = Some((recent.clone(), projects.clone()));
        self.looking = Some(
            ctx.tasks
                .spawn(Msg::new("task.check_recent"), false, move |_| {
                    Ok(look(recent, &projects, earlier.as_deref()))
                }),
        );
    }

    /// Draws the list.
    pub fn ui(&mut self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        open_ui(ui, ctx, self.had_earlier());
        ui.add_space(theme(ui).metrics().gap_s);
        if self.is_empty(ctx) {
            note(
                ui,
                &texts.text("recent.empty_title"),
                &texts.text("recent.empty_hint"),
            );
            return;
        }
        let others = &self.found.others;
        let mut chosen = None;
        let mut removed = None;
        ScrollArea::vertical()
            .id_salt("start.recent")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for folder in ctx.recent_projects {
                    let found = self.found.recent.get(folder).copied();
                    ui.push_id(folder, |ui| match entry(ui, ctx, folder, found) {
                        Some(Choice::Open) => chosen = Some(PathBuf::from(folder)),
                        Some(Choice::Remove) => removed = Some(folder.clone()),
                        None => {}
                    });
                }
                if !others.is_empty() {
                    chosen = others_ui(ui, ctx, others).or(chosen.take());
                }
            });
        if let Some(folder) = chosen {
            ctx.request(ShellRequest::OpenProjectAt(folder));
        }
        if let Some(folder) = removed {
            let name = name_of(&folder);
            ctx.request(ShellRequest::ForgetProject(PathBuf::from(&folder)));
            let text = ctx
                .texts
                .format("recent.removed", &[("name", name.as_str())]);
            ctx.request(ShellRequest::Announce(text));
        }
    }
}

/// Looks at the disk: which of the folders `recent` are there, what is in `projects`, and
/// whether the earlier application left its folder in `earlier`.
fn look(recent: Vec<String>, projects: &Path, earlier: Option<&Path>) -> Found {
    let real = |folder: &Path| std::fs::canonicalize(folder).ok();
    let known: BTreeSet<PathBuf> = recent
        .iter()
        .filter_map(|folder| real(Path::new(folder)))
        .collect();
    let mut others: Vec<PathBuf> = std::fs::read_dir(projects)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|folder| folder.join(easylabs_core::PROJECT_FILE).is_file())
        .filter(|folder| real(folder).is_none_or(|folder| !known.contains(&folder)))
        .collect();
    others.sort_by_key(|folder| folder.to_string_lossy().to_lowercase());
    Found {
        recent: recent
            .into_iter()
            .map(|folder| {
                let there = Path::new(&folder).is_dir();
                (folder, there)
            })
            .collect(),
        names: names_in(projects),
        others,
        earlier: earlier.is_some_and(|folder| folder.join(LEGACY_FOLDER).is_dir()),
    }
}

/// The projects in the folder all projects go to that were not opened last. All of them are in
/// that folder, so it stands above them once; the folder of the one pressed.
fn others_ui(ui: &mut Ui, ctx: &AreaContext<'_>, others: &[PathBuf]) -> Option<PathBuf> {
    let texts = ctx.texts;
    let title = texts.text("recent.others");
    let folder = visible_line(&ctx.projects_folder.to_string_lossy());
    let mut chosen = None;
    note(ui, &title, &folder);
    ui.add_space(theme(ui).metrics().gap_s);
    for folder in others {
        let name = name_of(&folder.to_string_lossy());
        ui.push_id(folder, |ui| {
            a11y::named_scope(ui, A11yRole::ListItem, &name, None, |ui| {
                let open = texts.format("recent.open", &[("name", name.as_str())]);
                if quiet_line(ui, &name, &open, "", true).clicked() {
                    chosen = Some(folder.clone());
                }
            });
        });
    }
    chosen
}

/// The button that opens a project that is on the computer already; whether it was pressed.
pub fn open_button(ui: &mut Ui, texts: &UiTexts) -> bool {
    quiet_button(ui, Icon::Folder, &texts.text("recent.open_folder")).clicked()
}

/// The ways to bring in a project that is on the computer already. They stand above the
/// recent projects or, while those are not in view, below the main pane, except in a lesson:
/// there [`open_button`] stands at the task that needs a project. A further way belongs here,
/// beside the first.
///
/// With `earlier`, the way to take a project of the earlier application over is one of them.
/// That application was never published: where it was not on the computer, a button for its
/// projects would only make people wonder. The command palette has the action everywhere, and
/// "Open project…" on a folder of such a project leads to it.
pub fn open_ui(ui: &mut Ui, ctx: &mut AreaContext<'_>, earlier: bool) {
    let texts = ctx.texts;
    page::button_row(ui, |ui| {
        if open_button(ui, texts) {
            ctx.request(ShellRequest::Run(ActionId::OpenProject));
        }
        if earlier && quiet_button(ui, Icon::Import, &texts.text("recent.take_over")).clicked() {
            ctx.request(ShellRequest::Run(ActionId::TakeOverProject));
        }
    });
}

/// What was chosen for one entry.
enum Choice {
    Open,
    Remove,
}

/// The name of a project folder for people: its last part, with hidden characters written
/// out, since a folder name comes from outside EasyLabs.
pub fn name_of(folder: &str) -> String {
    let path = Path::new(folder);
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.to_owned());
    visible_line(&name)
}

/// One recent project as a quiet line: its name opens it, small below it stands its folder and
/// whether that is gone, and the cross beside it takes it off the list.
fn entry(ui: &mut Ui, ctx: &AreaContext<'_>, folder: &str, found: Option<bool>) -> Option<Choice> {
    let texts = ctx.texts;
    let metrics = *theme(ui).metrics();
    let name = name_of(folder);
    let shown_folder = visible_line(folder);
    let status = match found {
        Some(false) => texts.text("recent.missing"),
        Some(true) => String::new(),
        None => texts.text("recent.checking"),
    };
    let gone = found == Some(false);
    let mut choice = None;
    let description = format!("{shown_folder} {status}");
    let description = Some(description.trim());
    a11y::named_scope(ui, A11yRole::ListItem, &name, description, |ui| {
        ui.horizontal_top(|ui| {
            let cross = metrics.min_interactive + ui.spacing().item_spacing.x;
            let room = ui.available_width() - cross;
            ui.vertical(|ui| {
                ui.set_width(room.max(0.0));
                let open = texts.format("recent.open", &[("name", name.as_str())]);
                if quiet_line(ui, &name, &open, &shown_folder, !gone).clicked() {
                    choice = Some(Choice::Open);
                }
                if gone {
                    below_button(ui, |ui| status_line(ui, Sign::Attention, &status));
                }
            });
            let remove = texts.format("recent.remove", &[("name", name.as_str())]);
            if icon_button(ui, Icon::Close, &remove).clicked() {
                choice = Some(Choice::Remove);
            }
        });
    });
    ui.add_space(metrics.gap_s);
    choice
}
