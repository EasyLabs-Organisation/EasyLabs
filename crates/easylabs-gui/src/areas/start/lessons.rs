//! The list of lessons on the overview: which are open, how far the person is and which comes
//! next. One that is still locked is only a quiet line. Below it, folded away, the folder of own
//! lessons.

use super::Act;
use super::learning::{Learning, State};
use super::store::{OwnLessons, Ready};
use super::text::{strong, visible, visible_line};
use super::view::{card, note};
use crate::{AreaContext, UiTexts};
use easylabs_egui_kit::{
    ActionButton, Icon, Severity, ViewState, a11y, badge, message_card, page, quiet_button,
    state_view, theme,
};
use easylabs_learn::{Catalog, Language, Lesson, LessonStatus, Origin};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{Button, Label, RichText, Ui};
use std::collections::BTreeMap;

/// The level of every lesson: 1 for a lesson without prerequisites, else one more than its
/// highest prerequisite.
pub fn levels(catalog: &Catalog) -> BTreeMap<String, usize> {
    let mut levels: BTreeMap<String, usize> = BTreeMap::new();
    // The catalog refuses circles; the bound only guards the loop.
    for _ in 0..=catalog.lessons().len() {
        let mut changed = false;
        for lesson in catalog.lessons() {
            let level = 1 + lesson
                .requires
                .iter()
                .map(|id| levels.get(id).copied().unwrap_or(0))
                .max()
                .unwrap_or(0);
            if levels.get(&lesson.id) != Some(&level) {
                levels.insert(lesson.id.clone(), level);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    levels
}

/// The title of `lesson` in `language`; a lesson from the own folder comes from outside
/// EasyLabs, so its hidden characters are written out.
pub fn title_of(lesson: &Lesson, language: Language) -> String {
    let title = lesson.title.get(language);
    match lesson.origin {
        Origin::BuiltIn => title.to_owned(),
        Origin::Own => visible_line(title),
    }
}

/// The title of `lesson` with its number, by which other lessons and the hints of the window
/// name it; an own lesson has none.
pub fn numbered_title(catalog: &Catalog, lesson: &Lesson, texts: &UiTexts) -> String {
    let title = title_of(lesson, texts.language());
    let number = catalog
        .lessons()
        .iter()
        .filter(|known| known.origin == Origin::BuiltIn)
        .position(|known| known.id == lesson.id);
    match number {
        Some(index) => texts.format(
            "lessons.numbered",
            &[
                ("number", (index + 1).to_string().as_str()),
                ("title", title.as_str()),
            ],
        ),
        None => title,
    }
}

/// The titles of the lessons `lesson` still waits for, quoted and joined.
pub fn missing_titles(ready: &Ready, lesson: &Lesson, texts: &UiTexts) -> String {
    let language = texts.language();
    ready
        .catalog
        .missing_prerequisites(lesson, &ready.progress)
        .iter()
        .map(|required| {
            let title = title_of(required, language);
            texts.format("lessons.quoted", &[("title", title.as_str())])
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The places of `lesson` that this build has not built, by name, or empty: the steps there
/// are a preview, and the first step of the lesson says so.
pub fn absent_places(lesson: &Lesson, ctx: &AreaContext<'_>) -> String {
    lesson
        .missing_places(|place| ctx.built.has(place))
        .into_iter()
        .filter_map(|place| place.text_key().map(|key| ctx.texts.text(key)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The lesson the person began and has not finished, the first of the list, with the steps
/// done and all its steps.
pub fn begun(ready: &Ready) -> Option<(&Lesson, usize, usize)> {
    ready
        .catalog
        .lessons()
        .iter()
        .find_map(|lesson| match ready.progress.status(lesson) {
            LessonStatus::InProgress { done, total } => Some((lesson, done, total)),
            _ => None,
        })
}

/// Draws the section of lessons, then the fold of own lessons. With `lead`, opening the
/// lesson that comes next is the main action of the page.
pub fn lessons_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    learning: &Learning,
    lead: bool,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let State::Ready(ready) = &learning.state else {
        let title = texts.text("lessons.title");
        page::section(ui, "start.lessons", &title, None, |ui| {
            not_ready_ui(ui, ctx, learning);
        });
        return;
    };
    let lessons = ready.catalog.lessons();
    let done = lessons
        .iter()
        .filter(|lesson| ready.progress.is_completed(lesson))
        .count();
    let summary = texts.format(
        "lessons.summary",
        &[
            ("done", done.to_string().as_str()),
            ("total", lessons.len().to_string().as_str()),
        ],
    );
    let title = format!("{} · {summary}", texts.text("lessons.title"));
    let hint = texts.text("lessons.hint");
    page::section(ui, "start.lessons", &title, Some(&hint), |ui| {
        list_ui(ui, ctx, ready, lead, acts);
    });
    // Only few write lessons themselves. Whoever does finds theirs at once.
    let used = ready.own_folder.is_some() || ready.own_folder_fault.is_some();
    let title = texts.text("own_lessons.title");
    page::fold(ui, "start.own_lessons", &title, used, |ui| {
        own_ui(ui, ctx, learning, ready, acts);
    });
    ui.add_space(theme(ui).metrics().gap_m);
}

/// The lessons while they are being read, or why they could not be.
fn not_ready_ui(ui: &mut Ui, ctx: &AreaContext<'_>, learning: &Learning) {
    let texts = ctx.texts;
    match &learning.state {
        State::NotAsked | State::Loading(_) => {
            let label = texts.text("lessons.loading");
            state_view(
                ui,
                ViewState::Loading {
                    label: &label,
                    progress: None,
                    cancel: false,
                },
            );
        }
        State::Failed(error) => {
            let content = card(
                Severity::Error,
                texts.text("lessons.failed_title"),
                texts.text("lessons.failed_what"),
                texts.text("lessons.failed_fix"),
                error.code(),
                error.to_string(),
                Vec::new(),
            );
            message_card(ui, &content);
        }
        State::Ready(_) => {}
    }
}

/// The list of the lessons and the way to the glossary.
fn list_ui(ui: &mut Ui, ctx: &AreaContext<'_>, ready: &Ready, lead: bool, acts: &mut Vec<Act>) {
    let texts = ctx.texts;
    let next = ready
        .catalog
        .next_lesson(&ready.progress)
        .map(|lesson| lesson.id.clone());
    if next.is_none() {
        note(ui, &texts.text("lessons.all_done"), "");
    }
    let levels = levels(&ready.catalog);
    let open = ready.catalog.lessons().iter();
    let open = open.filter(|lesson| !ready.catalog.is_locked(&lesson.id, &ready.progress));
    let choice = open.count() > 1;
    for (index, lesson) in ready.catalog.lessons().iter().enumerate() {
        if index > 0 {
            ui.add_space(theme(ui).metrics().gap_s);
        }
        let recommended = next.as_deref() == Some(lesson.id.as_str());
        let level = levels.get(&lesson.id).copied().unwrap_or(1);
        ui.push_id(("lesson", &lesson.id), |ui| {
            let place = RowPlace {
                level,
                recommended,
                marked: choice && recommended,
                lead: lead && recommended,
            };
            lesson_row(ui, ctx, ready, lesson, place, acts);
        });
    }
    ui.add_space(theme(ui).metrics().gap_s);
    if quiet_button(ui, Icon::Question, &texts.text("lessons.glossary")).clicked() {
        acts.push(Act::OpenGlossary {
            entry: None,
            back: None,
        });
    }
}

/// How a lesson stands in the list.
#[derive(Clone, Copy)]
struct RowPlace {
    level: usize,
    /// Whether it is the one that comes next.
    recommended: bool,
    /// Whether a mark says so to the eye: it helps only where there is another one to open.
    marked: bool,
    /// Whether opening it is the main action of the page.
    lead: bool,
}

/// The faults of the files of the progress, and what became of putting them aside; nothing
/// while the lessons are not read.
pub fn faults_ui(ui: &mut Ui, ctx: &AreaContext<'_>, learning: &Learning, acts: &mut Vec<Act>) {
    let texts = ctx.texts;
    let Some(ready) = learning.ready() else {
        return;
    };
    // As much room as below a section of the page.
    let gap = theme(ui).metrics().gap_m;
    let mut faults: Vec<(String, String)> = Vec::new();
    if let Some(error) = &ready.progress_fault {
        faults.push((error.code().to_owned(), error.to_string()));
    }
    if let Some(error) = &ready.by_hand_fault {
        faults.push((error.code().to_owned(), error.to_string()));
    }
    if !faults.is_empty() {
        let code = faults
            .first()
            .map(|(code, _)| code.clone())
            .unwrap_or_default();
        let technical = faults
            .iter()
            .map(|(code, message)| format!("{code}: {message}"))
            .collect::<Vec<_>>()
            .join("\n");
        let content = card(
            Severity::Warning,
            texts.text("progress.damaged_title"),
            texts.text("progress.damaged_what"),
            texts.text("progress.damaged_fix"),
            &code,
            technical,
            vec![texts.text("progress.set_aside")],
        );
        if ui.push_id("damaged", |ui| message_card(ui, &content)).inner == Some(0) {
            acts.push(Act::SetAside);
        }
        ui.add_space(gap);
    }
    for name in &learning.put_aside {
        let text = texts.format("progress.set_aside_done", &[("file", name.as_str())]);
        ui.add(Label::new(RichText::new(text).weak()).wrap());
    }
    if let Some((code, _)) = learning.save_faults.first() {
        let technical = learning
            .save_faults
            .iter()
            .map(|(code, message)| format!("{code}: {message}"))
            .collect::<Vec<_>>()
            .join("\n");
        let content = card(
            Severity::Warning,
            texts.text("progress.not_saved_title"),
            texts.text("progress.not_saved_what"),
            texts.text("progress.not_saved_fix"),
            code,
            technical,
            Vec::new(),
        );
        ui.push_id("not_saved", |ui| message_card(ui, &content));
        ui.add_space(gap);
    }
}

/// How `lesson` stands, in words, and what of it the list has a line for. That a lesson was not
/// begun goes without saying, and why those of EasyLabs are locked stands above all of them.
fn status_of(ctx: &AreaContext<'_>, ready: &Ready, lesson: &Lesson) -> (String, Option<String>) {
    let texts = ctx.texts;
    let missing = missing_titles(ready, lesson, texts);
    if !missing.is_empty() {
        let locked = texts.format("lessons.locked", &[("lessons", missing.as_str())]);
        let line = (lesson.origin == Origin::Own).then(|| locked.clone());
        return (locked, line);
    }
    let status = ready.progress.status(lesson);
    let begun = !matches!(status, LessonStatus::NotStarted);
    let state = match status {
        LessonStatus::NotStarted => texts.text("lessons.new"),
        LessonStatus::InProgress { done, total } => texts.format(
            "lessons.begun",
            &[
                ("done", done.to_string().as_str()),
                ("total", total.to_string().as_str()),
            ],
        ),
        LessonStatus::Completed { open: 0 } => texts.text("lessons.done"),
        LessonStatus::Completed { open } => {
            texts.format("lessons.done_open", &[("open", open.to_string().as_str())])
        }
    };
    let line = begun.then(|| state.clone());
    (state, line)
}

/// One lesson of the list.
fn lesson_row(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    ready: &Ready,
    lesson: &Lesson,
    place: RowPlace,
    acts: &mut Vec<Act>,
) {
    let RowPlace {
        level,
        recommended,
        marked,
        lead,
    } = place;
    let texts = ctx.texts;
    let quiet = theme(ui).color(Role::TextMuted);
    let title = title_of(lesson, texts.language());
    let (status, line) = status_of(ctx, ready, lesson);
    let level = texts.format("lessons.level", &[("level", level.to_string().as_str())]);
    let locked = ready.catalog.is_locked(&lesson.id, &ready.progress);
    let own = lesson.origin == Origin::Own;
    let mut marks = Vec::new();
    if recommended {
        marks.push(texts.text("lessons.recommended"));
    }
    if own {
        marks.push(texts.text("lessons.own"));
    }
    let description = [marks.join(" · "), level, status.clone()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    a11y::named_scope(ui, A11yRole::ListItem, &title, Some(&description), |ui| {
        let numbered = numbered_title(&ready.catalog, lesson, texts);
        let chips = |ui: &mut Ui| {
            if marked {
                badge(ui, &texts.text("lessons.recommended"), Role::Accent);
            }
            if own {
                badge(ui, &texts.text("lessons.own"), Role::Info);
            }
        };
        if locked {
            // Nothing to press: a button that does nothing would only be in the way.
            page::text_row(ui, |ui| {
                let numbered = RichText::new(numbered).color(quiet);
                ui.add(Label::new(numbered).wrap()).on_hover_text(&status);
                chips(ui);
            });
        } else {
            page::button_row(ui, |ui| {
                ui.add(Label::new(strong(numbered)).wrap());
                chips(ui);
                if open_button(ui, ready, lesson, &title, lead, texts) {
                    acts.push(Act::OpenLesson(lesson.id.clone()));
                }
            });
        }
        if let Some(line) = line {
            ui.add(Label::new(RichText::new(line).small().color(quiet)).wrap());
        }
    });
}

/// The button that opens `lesson`, called `title`; `true` when it was pressed. A short word is
/// enough beside the title; assistive technology hears the whole sentence.
fn open_button(
    ui: &mut Ui,
    ready: &Ready,
    lesson: &Lesson,
    title: &str,
    lead: bool,
    texts: &UiTexts,
) -> bool {
    let begun = matches!(
        ready.progress.status(lesson),
        LessonStatus::InProgress { .. }
    );
    let (sentence, short) = if begun {
        ("lessons.continue", "lessons.continue_short")
    } else {
        ("lessons.open", "lessons.open_short")
    };
    let button = ActionButton::new(&texts.text(short));
    let button = if lead { button.primary() } else { button };
    let button = ui.add(button);
    let sentence = texts.format(sentence, &[("title", title)]);
    a11y::name(ui.ctx(), button.id, &sentence, None);
    button.clicked()
}

/// The folder of own lessons: which, choose another, read again, stop using it, and every
/// file that was refused, each on its own.
fn own_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    learning: &Learning,
    ready: &Ready,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    match &ready.own_folder {
        None => {
            ui.add(Label::new(texts.text("own_lessons.none")).wrap());
        }
        Some(folder) => {
            let shown = visible_line(&folder.display().to_string());
            let text = texts.format("own_lessons.folder", &[("folder", shown.as_str())]);
            ui.add(Label::new(text).wrap());
        }
    }
    if let Some(error) = &ready.own_folder_fault {
        let content = card(
            Severity::Warning,
            texts.text("own_lessons.setting_failed_title"),
            texts.text("own_lessons.setting_failed_what"),
            texts.text("own_lessons.setting_failed_fix"),
            error.code(),
            error.to_string(),
            Vec::new(),
        );
        ui.push_id("own_setting", |ui| message_card(ui, &content));
    }
    let busy = learning.reading_own();
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!busy, Button::new(texts.text("own_lessons.choose")))
            .clicked()
        {
            acts.push(Act::ChooseOwnFolder);
        }
        if ready.own_folder.is_some() {
            if ui
                .add_enabled(!busy, Button::new(texts.text("own_lessons.reload")))
                .clicked()
            {
                acts.push(Act::ReadOwnAgain);
            }
            if ui
                .add_enabled(!busy, Button::new(texts.text("own_lessons.remove")))
                .clicked()
            {
                acts.push(Act::StopOwnFolder);
            }
        }
    });
    if busy {
        ui.add(Label::new(RichText::new(texts.text("own_lessons.loading")).weak()).wrap());
    }
    match &ready.own {
        OwnLessons::NoFolder => {}
        OwnLessons::Failed(error) => {
            let folder = ready
                .own_folder
                .as_ref()
                .map(|folder| visible_line(&folder.display().to_string()))
                .unwrap_or_default();
            let content = card(
                Severity::Warning,
                texts.text("own_lessons.folder_failed_title"),
                texts.format(
                    "own_lessons.folder_failed_what",
                    &[("folder", folder.as_str())],
                ),
                texts.text("own_lessons.folder_failed_fix"),
                error.code(),
                error.to_string(),
                Vec::new(),
            );
            ui.push_id("own_folder_failed", |ui| message_card(ui, &content));
        }
        OwnLessons::Read(report) => {
            let count = report.added.len().to_string();
            let text = texts.format("own_lessons.loaded", &[("count", count.as_str())]);
            ui.add(Label::new(RichText::new(text).weak()).wrap());
            for refused in &report.refused {
                let file = visible_line(&refused.file);
                let content = card(
                    Severity::Warning,
                    texts.format("own_lessons.refused_title", &[("file", file.as_str())]),
                    texts.text("own_lessons.refused_what"),
                    texts.text("own_lessons.refused_fix"),
                    refused.error.code(),
                    visible(&refused.error.to_string()),
                    Vec::new(),
                );
                ui.push_id(("refused", &refused.file), |ui| message_card(ui, &content));
            }
        }
    }
}
