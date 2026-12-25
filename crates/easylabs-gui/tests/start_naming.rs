//! The question before a project is made: it proposes a name, says where the project goes,
//! takes another name or place, and goes away without a trace when nobody wants it.

mod common;
mod start_support;

use common::{
    FixedFolder, PATIENCE, WIDE, create_project_in, fake_core, press, project_folder,
    scratch_folder, services,
};
use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::{App, CoreTemplates, FileDialogs, PromptFileDialogs, TemplateSource};
use easylabs_i18n::Language;
use easylabs_workbench::{Core as _, Dialog, FakeCore};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2, ViewportCommand, ViewportEvent, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use start_support::{
    DialogThatHearsCancels, click, create_from, enabled, english, idle, projects_folder, shown,
    shown_containing, start_with,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NAME: &str = "Name of the project";

/// A window on Start with the template "Tiny network" of `core` and the dialogs `files`.
fn window(
    scratch: &Path,
    core: &Arc<FakeCore>,
    files: Arc<dyn FileDialogs>,
) -> Harness<'static, App> {
    english(scratch, |_| {});
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let services = services(core.clone(), scratch).with_files(files);
    start_with(services, Some(source), WIDE)
}

/// The question about a project from "Tiny network", in a window whose dialogs choose the
/// folder "project" of the test.
fn asked(test: &str) -> (Harness<'static, App>, PathBuf) {
    let scratch = scratch_folder(test);
    let files = Arc::new(FixedFolder(project_folder(&scratch)));
    let mut harness = window(&scratch, &fake_core(Duration::ZERO), files);
    click(&mut harness, &create_from("Tiny network"));
    (harness, scratch)
}

fn question_shown(harness: &Harness<'_, App>) -> bool {
    harness
        .query_by_role_and_label(Role::Dialog, "New project from “Tiny network”")
        .is_some()
}

/// What the field for the name holds.
fn name_shown(harness: &Harness<'_, App>) -> String {
    harness
        .get_by_role_and_label(Role::TextInput, NAME)
        .value()
        .unwrap_or_default()
}

/// Types `text` where the keyboard is.
fn types(harness: &mut Harness<'_, App>, text: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, NAME)
        .type_text(text);
    harness.run();
}

/// Clicks beside the question, where the second click on the button that opened it lands.
fn click_beside(harness: &mut Harness<'_, App>) {
    let place = harness.ctx.content_rect().left_top() + vec2(8.0, 8.0);
    harness.hover_at(place);
    harness.run();
    harness.drag_at(place);
    harness.run();
    harness.drop_at(place);
    harness.run();
}

/// The folder and the name of the open project.
fn made(harness: &Harness<'_, App>) -> Option<(PathBuf, String)> {
    let project = harness.state().state().project.as_ref()?;
    Some((project.info.folder.clone(), project.info.file.name.clone()))
}

#[test]
fn the_question_proposes_a_name_and_says_where_the_project_goes() {
    let (harness, scratch) = asked("naming-proposes");
    assert!(question_shown(&harness));
    assert_eq!(name_shown(&harness), "Tiny network");
    let folder = projects_folder(&scratch).join("Tiny network");
    assert!(shown(&harness, &format!("Folder: {}", folder.display())));
    assert_named(&harness);
    assert!(
        made(&harness).is_none(),
        "nothing is made before the answer"
    );
    assert!(!projects_folder(&scratch).exists());
}

/// The title of a template may say what its model learns. A project needs no more than the name
/// that comes first in it.
#[test]
fn a_long_title_proposes_a_short_name() {
    for (title, short) in [
        ("Tiny network: which letter comes next?", "Tiny network"),
        ("Four experts (mixture of experts)", "Four experts"),
    ] {
        let scratch = scratch_folder("naming-short");
        let mut templates = fake_core(Duration::ZERO).templates().expect("templates");
        let mut template = templates.remove(0);
        template.title.en = title.to_owned();
        let core = Arc::new(FakeCore::builder().template(template).build());
        let files = Arc::new(FixedFolder(project_folder(&scratch)));
        let mut harness = window(&scratch, &core, files);
        click(&mut harness, &create_from(title));
        let question = format!("New project from “{title}”");
        assert!(
            harness
                .query_by_role_and_label(Role::Dialog, &question)
                .is_some(),
            "the question names the whole template"
        );
        assert_eq!(name_shown(&harness), short);
        click(&mut harness, "Create");
        let folder = projects_folder(&scratch).join(short);
        assert_eq!(made(&harness), Some((folder, short.to_owned())));
    }
}

/// The proposed name is marked: whoever wants another one types it, and Enter makes the
/// project.
#[test]
fn another_name_is_typed_at_once() {
    let (mut harness, scratch) = asked("naming-types");
    types(&mut harness, "My first model");
    assert_eq!(name_shown(&harness), "My first model");
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    let folder = projects_folder(&scratch).join("My first model");
    assert_eq!(made(&harness), Some((folder, "My first model".to_owned())));
    assert!(!question_shown(&harness));
}

/// A name holds what the person likes; its folder only what every system takes.
#[test]
fn the_folder_of_a_name_is_shown_as_it_will_be_called() {
    let (mut harness, scratch) = asked("naming-folder");
    types(&mut harness, "Cats: big/small?");
    let folder = projects_folder(&scratch).join("Cats- big-small");
    assert!(shown(&harness, &format!("Folder: {}", folder.display())));
    click(&mut harness, "Create");
    assert_eq!(
        made(&harness),
        Some((folder, "Cats: big/small?".to_owned()))
    );
}

#[test]
fn a_name_that_is_taken_gets_a_number_and_the_question_says_so() {
    let scratch = scratch_folder("naming-taken");
    let projects = projects_folder(&scratch);
    std::fs::create_dir_all(projects.join("Tiny network")).unwrap();
    std::fs::create_dir_all(projects.join("My model")).unwrap();
    let files = Arc::new(FixedFolder(project_folder(&scratch)));
    let mut harness = window(&scratch, &fake_core(Duration::ZERO), files);
    click(&mut harness, &create_from("Tiny network"));
    assert_eq!(name_shown(&harness), "Tiny network 2", "a free name");
    assert!(!shown_containing(&harness, "of this name already"));
    // Windows does not tell capital letters from small ones.
    types(&mut harness, "my MODEL");
    assert!(shown(
        &harness,
        "There is a folder of this name already. The project is then called “my MODEL 2”."
    ));
    click(&mut harness, "Create");
    assert_eq!(
        made(&harness),
        Some((projects.join("my MODEL 2"), "my MODEL 2".to_owned()))
    );
}

#[test]
fn without_a_name_nothing_is_made() {
    let (mut harness, _) = asked("naming-empty");
    harness.key_press(Key::Backspace);
    harness.run();
    assert_eq!(name_shown(&harness), "");
    assert!(shown(&harness, "Give the project a name."));
    assert!(!enabled(&harness, "Create"));
    types(&mut harness, "   ");
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    assert!(question_shown(&harness), "the question waits for a name");
    assert!(made(&harness).is_none());
}

/// Enter takes the keyboard from a field. Without a name there is nothing it could end.
#[test]
fn enter_without_a_name_leaves_the_keyboard_in_the_field() {
    let (mut harness, _) = asked("naming-enter-empty");
    harness.key_press(Key::Backspace);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    types(&mut harness, "Now");
    assert_eq!(name_shown(&harness), "Now");
}

/// Enter on the button opens the question. While the key is held down it repeats itself, now in
/// the field: that is no answer.
#[test]
fn enter_held_down_since_before_the_question_makes_nothing() {
    let scratch = scratch_folder("naming-held");
    let files = Arc::new(FixedFolder(project_folder(&scratch)));
    let mut harness = window(&scratch, &fake_core(Duration::ZERO), files);
    press(&mut harness, Modifiers::CTRL, Key::N);
    for _ in 0..3 {
        harness.key_down(Key::Enter);
        harness.run();
        assert!(question_shown(&harness), "nobody answered it yet");
    }
    harness.key_up(Key::Enter);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    assert!(made(&harness).is_some(), "pressed again, it is an answer");
}

/// Many people click every button twice, and the second click lands beside the question the
/// first one opened. It neither closes the question nor takes the keyboard from the name.
#[test]
fn a_click_beside_the_question_leaves_it_as_it_is() {
    let (mut harness, _) = asked("naming-beside");
    click_beside(&mut harness);
    assert!(question_shown(&harness));
    types(&mut harness, "My model");
    assert_eq!(name_shown(&harness), "My model", "it was still marked");
    click_beside(&mut harness);
    assert!(question_shown(&harness));
    types(&mut harness, " again");
    assert_eq!(name_shown(&harness), "My model again", "a typed name stays");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!question_shown(&harness), "Escape closes it");
}

/// Whoever works with the keyboard alone goes on where they were.
#[test]
fn a_cancel_gives_the_keyboard_back_to_the_template() {
    let (mut harness, _) = asked("naming-focus-back");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!question_shown(&harness));
    assert!(
        harness
            .get_by_role_and_label(Role::Button, &create_from("Tiny network"))
            .is_focused()
    );
}

/// A place chosen for one project is for this one alone.
#[test]
fn the_next_project_goes_to_the_usual_folder_again() {
    let (mut harness, scratch) = asked("naming-elsewhere");
    click(&mut harness, "Another folder…");
    let elsewhere = project_folder(&scratch).join("Tiny network");
    let line = format!("Folder: {}", elsewhere.display());
    assert!(shown(&harness, &line));
    assert_eq!(name_shown(&harness), "Tiny network", "the name stays");
    click(&mut harness, "Create");
    let folder = |harness: &Harness<'_, App>| made(harness).map(|(folder, _)| folder);
    assert_eq!(folder(&harness), Some(elsewhere));
    press(&mut harness, Modifiers::CTRL, Key::Num1);
    click(&mut harness, &create_from("Tiny network"));
    click(&mut harness, "Create");
    let usual = projects_folder(&scratch).join("Tiny network");
    assert_eq!(folder(&harness), Some(usual));
}

/// After the dialog for another place, Enter makes the project there, without a way back to
/// the name first.
#[test]
fn after_another_place_the_keyboard_is_in_the_name_again() {
    let (mut harness, scratch) = asked("naming-place-enter");
    click(&mut harness, "Another folder…");
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    let folder = project_folder(&scratch).join("Tiny network");
    assert_eq!(made(&harness).map(|(folder, _)| folder), Some(folder));
}

#[test]
fn escape_and_cancel_make_nothing() {
    let (mut harness, scratch) = asked("naming-cancel");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!question_shown(&harness));
    click(&mut harness, &create_from("Tiny network"));
    click(&mut harness, "Cancel");
    assert!(!question_shown(&harness));
    idle(&mut harness);
    assert!(made(&harness).is_none());
    assert!(!projects_folder(&scratch).exists());
}

/// The answer that changes nothing stands first, the one that makes the project at the end.
#[test]
fn cancel_stands_before_create() {
    let (harness, _) = asked("naming-order");
    let question = harness.get_by_role_and_label(Role::Dialog, "New project from “Tiny network”");
    let cancel = question
        .get_by_role_and_label(Role::Button, "Cancel")
        .rect();
    let make = question
        .get_by_role_and_label(Role::Button, "Create")
        .rect();
    assert!(
        cancel.right() <= make.left() || cancel.bottom() <= make.top(),
        "{cancel:?} {make:?}"
    );
}

/// Nobody answers a dialog whose question is gone.
#[test]
fn cancelling_the_question_withdraws_the_dialog_for_another_place() {
    let scratch = scratch_folder("naming-withdraw");
    let files = Arc::new(DialogThatHearsCancels);
    let mut harness = window(&scratch, &fake_core(Duration::ZERO), files);
    click(&mut harness, &create_from("Tiny network"));
    // The window does not come to rest while the dialog is open, so nothing waits for that.
    harness
        .get_by_role_and_label(Role::Button, "Another folder…")
        .click();
    harness.run();
    assert!(harness.state().is_busy(), "the dialog is open");
    assert!(
        !enabled(&harness, "Another folder…"),
        "one dialog at a time"
    );
    harness
        .get_by_role_and_label(Role::Dialog, "New project from “Tiny network”")
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    idle(&mut harness);
    assert!(!question_shown(&harness));
    assert!(made(&harness).is_none());
}

/// Presses "Another folder…" and waits until the window asks for the path itself.
fn ask_for_the_path(harness: &mut Harness<'_, App>) {
    harness
        .get_by_role_and_label(Role::Button, "Another folder…")
        .click();
    let started = Instant::now();
    while harness
        .query_by_role_and_label(Role::Button, "Open")
        .is_none()
    {
        harness.step();
        assert!(started.elapsed() < PATIENCE, "the window asks for the path");
        std::thread::sleep(Duration::from_millis(1));
    }
    harness.run();
}

/// Without dialogs of the system the window asks for the path itself, over the question that
/// waits for it.
#[test]
fn the_place_can_be_typed_where_the_system_has_no_dialogs() {
    let scratch = scratch_folder("naming-typed-place");
    let work = project_folder(&scratch);
    std::fs::create_dir_all(&work).unwrap();
    let files = Arc::new(PromptFileDialogs::default());
    let mut harness = window(&scratch, &fake_core(Duration::ZERO), files);
    click(&mut harness, &create_from("Tiny network"));
    ask_for_the_path(&mut harness);
    let field = harness.get_by(|node| node.role() == Role::TextInput && node.is_focused());
    field.type_text(&work.display().to_string());
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    let folder = work.join("Tiny network");
    assert!(shown(&harness, &format!("Folder: {}", folder.display())));
    click(&mut harness, "Create");
    assert_eq!(made(&harness).map(|(folder, _)| folder), Some(folder));
}

/// The question for the path keeps what is typed after a click beside it, too, and the one
/// below it stays when it is cancelled.
#[test]
fn a_click_beside_the_question_for_a_path_leaves_it_as_it_is() {
    let scratch = scratch_folder("naming-path-beside");
    let files = Arc::new(PromptFileDialogs::default());
    let mut harness = window(&scratch, &fake_core(Duration::ZERO), files);
    click(&mut harness, &create_from("Tiny network"));
    ask_for_the_path(&mut harness);
    for (typed, whole) in [("some", "some"), ("where", "somewhere")] {
        let field = harness.get_by(|node| node.role() == Role::TextInput && node.is_focused());
        field.type_text(typed);
        harness.run();
        click_beside(&mut harness);
        let field = harness.get_by(|node| node.role() == Role::TextInput && node.is_focused());
        assert_eq!(field.value().as_deref(), Some(whole));
    }
    harness.key_press(Key::Escape);
    harness.run();
    idle(&mut harness);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Open")
            .is_none()
    );
    assert!(question_shown(&harness));
}

/// The question comes first, but it holds nothing that could be lost: closing the window
/// closes it.
#[test]
fn shortcuts_wait_for_the_question_and_closing_the_window_does_not() {
    let (mut harness, _) = asked("naming-shortcuts");
    press(&mut harness, Modifiers::CTRL, Key::K);
    assert!(!harness.state().state().dialogs.contains(&Dialog::Palette));
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    assert!(question_shown(&harness));

    let viewports = &mut harness.input_mut().viewports;
    let events = &mut viewports.entry(ViewportId::ROOT).or_default().events;
    events.push(ViewportEvent::Close);
    harness.step();
    let output = harness.output().viewport_output.get(&ViewportId::ROOT);
    let commands = output.map(|viewport| viewport.commands.clone());
    assert!(
        !commands
            .unwrap_or_default()
            .contains(&ViewportCommand::CancelClose)
    );
}

#[test]
fn the_question_fits_into_a_small_window() {
    let scratch = scratch_folder("naming-small");
    english(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    let size = vec2(480.0, 360.0);
    let mut harness = start_with(services(core, &scratch), Some(source), size);
    click(&mut harness, &create_from("Tiny network"));
    let window = harness.ctx.content_rect();
    for label in ["Create", "Cancel", "Another folder…"] {
        let button = harness.get_by_role_and_label(Role::Button, label).rect();
        assert!(window.contains_rect(button), "{label}: {button:?}");
    }
}

/// The folder all projects go to is made with the first project, not before; a project that
/// is there already is no reason to refuse a new one.
#[test]
fn a_second_project_from_the_same_template_stands_beside_the_first() {
    let scratch = scratch_folder("naming-second");
    let core = fake_core(Duration::ZERO);
    let projects = projects_folder(&scratch);
    create_project_in(&core, &projects.join("Tiny network"));
    std::fs::create_dir_all(projects.join("Tiny network")).unwrap();
    std::fs::write(projects.join("Tiny network/easylabs.toml"), "").unwrap();
    let files = Arc::new(FixedFolder(project_folder(&scratch)));
    let mut harness = window(&scratch, &core, files);
    click(&mut harness, &create_from("Tiny network"));
    click(&mut harness, "Create");
    let (folder, name) = made(&harness).expect("the project is made");
    assert_eq!(folder, projects.join("Tiny network 2"));
    assert_eq!(name, "Tiny network 2");
}

/// The sizes of window and text the question is looked at in, down to the smallest the program
/// allows.
const QUESTION_SIZES: [(Vec2, u16); 6] = [
    (vec2(800.0, 600.0), 100),
    (vec2(800.0, 600.0), 200),
    (vec2(640.0, 480.0), 100),
    (vec2(640.0, 480.0), 200),
    (vec2(480.0, 360.0), 100),
    (vec2(480.0, 360.0), 200),
];

/// The answers stay in view as they are; the name and the other place once scrolled to.
#[test]
fn the_question_can_be_answered_at_every_size_and_text_size() {
    let mut found = Vec::new();
    for (language, create, question, field, answers, other) in [
        (
            Language::En,
            "Create a project from “Tiny network”…",
            "New project from “Tiny network”",
            NAME,
            ["Create", "Cancel"],
            "Another folder…",
        ),
        (
            Language::De,
            "Projekt aus „Kleines Netz“ anlegen …",
            "Neues Projekt aus „Kleines Netz“",
            "Name des Projekts",
            ["Anlegen", "Abbrechen"],
            "Anderer Ordner …",
        ),
    ] {
        for (size, percent) in QUESTION_SIZES {
            let scratch = scratch_folder("naming-sizes");
            english(&scratch, |settings| {
                settings.language = Some(language);
                settings.appearance.text_size_percent = percent;
            });
            let core = fake_core(Duration::ZERO);
            let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
            let mut harness = start_with(services(core, &scratch), Some(source), size);
            harness
                .get_by_role_and_label(Role::Button, create)
                .scroll_to_me();
            harness.run();
            harness.get_by_role_and_label(Role::Button, create).focus();
            harness.run();
            press(&mut harness, Modifiers::NONE, Key::Enter);
            let case = format!("{language:?} {size:?} at {percent} %");
            assert!(
                harness
                    .query_by_role_and_label(Role::Dialog, question)
                    .is_some(),
                "{case}: no question"
            );
            let window = harness.ctx.content_rect().expand(0.5);
            for answer in answers {
                let rect = harness.get_by_role_and_label(Role::Button, answer).rect();
                if !window.contains_rect(rect) {
                    found.push(format!("{case}: “{answer}” at {rect:?}"));
                }
            }
            for (role, name) in [(Role::TextInput, field), (Role::Button, other)] {
                harness.get_by_role_and_label(role, name).scroll_to_me();
                harness.run();
                let rect = harness.get_by_role_and_label(role, name).rect();
                if !window.contains_rect(rect) {
                    found.push(format!("{case}: “{name}” at {rect:?} once scrolled to"));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
