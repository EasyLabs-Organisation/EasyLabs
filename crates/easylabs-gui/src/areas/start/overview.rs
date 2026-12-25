//! The overview of the area Start, the first thing a person sees of EasyLabs. It has two
//! shapes. With nothing to go on with, it says what EasyLabs is and puts one first step in
//! front, a model that learns after one click, then the lessons and the templates. With
//! projects or a lesson begun, it puts going on with them first and what is new below.

use super::acts::Act;
use super::learning::Learning;
use super::lessons::{begun, faults_ui, lessons_ui, title_of};
use super::recent::{Recent, name_of};
use super::templates::Templates;
use super::text::{strong, visible_line};
use super::view::quiet_line;
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{Sign, a11y, page, primary_button, status_line, theme};
use easylabs_workbench::project_key;
use egui::{Label, RichText, Ui};
use std::path::PathBuf;

/// How many projects the overview offers to go on with; the list beside it has them all.
const MOST_PROJECTS: usize = 3;

/// A project to go on with.
struct KnownProject {
    /// Its folder as the settings keep it.
    folder: String,
    /// Whether it is the open one.
    open: bool,
}

/// A lesson to go on with.
struct BegunLesson {
    id: String,
    title: String,
    done: usize,
    total: usize,
}

/// What the person can go on with, the newest project first.
struct GoOn {
    projects: Vec<KnownProject>,
    lesson: Option<BegunLesson>,
}

impl GoOn {
    /// What there is to go on with now. A folder that is gone is left out; the list of the
    /// recent projects says so.
    fn of(ctx: &AreaContext<'_>, learning: &Learning, recent: &Recent) -> Self {
        let open = ctx
            .state
            .project
            .as_ref()
            .map(|project| project_key(&project.info.folder));
        let others = ctx
            .recent_projects
            .iter()
            .filter(|folder| Some(*folder) != open.as_ref() && !recent.is_missing(folder))
            .map(|folder| KnownProject {
                folder: folder.clone(),
                open: false,
            });
        let projects = open
            .iter()
            .map(|folder| KnownProject {
                folder: folder.clone(),
                open: true,
            })
            .chain(others)
            .take(MOST_PROJECTS)
            .collect();
        let lesson = learning
            .ready()
            .and_then(begun)
            .map(|(lesson, done, total)| BegunLesson {
                id: lesson.id.clone(),
                title: title_of(lesson, ctx.texts.language()),
                done,
                total,
            });
        Self { projects, lesson }
    }

    fn is_empty(&self) -> bool {
        self.projects.is_empty() && self.lesson.is_none()
    }
}

/// Draws the overview.
pub fn overview_ui(
    ui: &mut Ui,
    ctx: &mut AreaContext<'_>,
    learning: &Learning,
    templates: &mut Templates,
    recent: &Recent,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let go_on = GoOn::of(ctx, learning, recent);
    if go_on.is_empty() {
        page::page_header(
            ui,
            &texts.text("start.first_title"),
            &texts.text("start.first_text"),
        );
        faults_ui(ui, ctx, learning, acts);
        if templates.offers_first_model() {
            templates.first_model_ui(ui, ctx);
            lessons_ui(ui, ctx, learning, false, acts);
            templates.list_section_ui(ui, ctx, &texts.text("templates.more_title"), false);
        } else {
            templates.list_section_ui(ui, ctx, &texts.text("templates.title"), true);
            // Without templates, a lesson is the way to begin.
            lessons_ui(ui, ctx, learning, !templates.available(), acts);
        }
        return;
    }
    page::page_header(
        ui,
        &texts.text("start.back_title"),
        &texts.text("start.back_text"),
    );
    // A progress that is not kept is said before anything is gone on with.
    faults_ui(ui, ctx, learning, acts);
    let title = texts.text("start.go_on");
    page::section(ui, "start.go_on", &title, None, |ui| {
        go_on_ui(ui, ctx, &go_on, acts);
    });
    templates.list_section_ui(ui, ctx, &texts.text("templates.title"), true);
    lessons_ui(ui, ctx, learning, false, acts);
}

/// The projects and the lesson to go on with. The first of them has the main action of the
/// page; what follows are quiet lines.
fn go_on_ui(ui: &mut Ui, ctx: &AreaContext<'_>, go_on: &GoOn, acts: &mut Vec<Act>) {
    let texts = ctx.texts;
    let gap = theme(ui).metrics().gap_s;
    for (index, project) in go_on.projects.iter().enumerate() {
        if index == 1 {
            ui.separator();
        } else if index > 1 {
            ui.add_space(gap);
        }
        let pressed = ui.push_id(("project", &project.folder), |ui| {
            project_ui(ui, texts, project, index == 0)
        });
        if pressed.inner {
            acts.push(Act::ContinueProject(PathBuf::from(&project.folder)));
        }
    }
    let Some(lesson) = &go_on.lesson else {
        return;
    };
    let label = texts.format("start.go_on_lesson", &[("title", lesson.title.as_str())]);
    let done = lesson.done.to_string();
    let total = lesson.total.to_string();
    let progress = texts.format(
        "lessons.begun",
        &[("done", done.as_str()), ("total", total.as_str())],
    );
    let pressed = if go_on.projects.is_empty() {
        let pressed = primary_button(ui, &label).clicked();
        page::hint(ui, &progress);
        pressed
    } else {
        ui.separator();
        quiet_line(ui, &label, &label, &progress, true).clicked()
    };
    if pressed {
        acts.push(Act::OpenLesson(lesson.id.clone()));
    }
}

/// A project to go on with: its name and its folder. The `newest` one has the button "Go on",
/// each other one is a quiet line. `true` when it was pressed.
fn project_ui(ui: &mut Ui, texts: &UiTexts, project: &KnownProject, newest: bool) -> bool {
    let name = name_of(&project.folder);
    let folder = visible_line(&project.folder);
    let label = texts.format("start.go_on_project", &[("name", name.as_str())]);
    if !newest {
        return quiet_line(ui, &name, &label, &folder, true).clicked();
    }
    ui.add(Label::new(strong(name)).wrap());
    ui.add(Label::new(RichText::new(folder).weak().small()).wrap());
    if project.open {
        status_line(ui, Sign::Done, &texts.text("start.open_now"));
    }
    ui.add_space(theme(ui).metrics().gap_s);
    let button = primary_button(ui, &texts.text("start.go_on"));
    // The name of the project stands above it; assistive technology hears both at once.
    a11y::name(ui.ctx(), button.id, &label, None);
    button.clicked()
}
