//! Own lessons: a folder chosen in the area, its lessons marked as own and shown with their
//! hidden characters written out, a broken file shown on its own while every other lesson
//! stays, and the folder kept over a restart.

mod common;
mod start_support;

use common::{FixedFolder, WIDE, fake_core, scratch_folder, services};
use easylabs_gui::App;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use start_support::{
    DialogThatHearsCancels, cancel_the_task_shown, click, description_of, english, pointer, shown,
    shown_containing, start_with,
};
use std::sync::Arc;
use std::time::Duration;

/// Opens the part of the page with the own lessons: it is folded away until there is a folder.
fn unfold(harness: &mut Harness<'_, App>) {
    assert!(!shown_containing(harness, "No folder chosen."));
    pointer(harness, Role::DisclosureTriangle, "Own lessons");
}

/// An own lesson with one step of each kind; its title holds a character without width.
fn own_lesson() -> String {
    r#"schema_version = 1
id = "my-own"
requires = []

[title]
en = "My\u200Blesson"
de = "Meine\u200BLektion"

[goal]
en = "Try an own lesson."
de = "Eine eigene Lektion ausprobieren."

[needs]
en = "Nothing."
de = "Nichts."

[[outcomes]]
en = "write a lesson"
de = "eine Lektion schreiben"

[[steps]]
id = "read"
kind = "explain"

[steps.text]
en = "Own text with a hidden\u2060joiner."
de = "Eigener Text mit verstecktem\u2060Verbinder."

[[steps]]
id = "train"
kind = "task"
place = "train"

[steps.text]
en = "Start a run."
de = "Starte einen Lauf."

[steps.condition]
kind = "runs_finished"
at_least = 1

[[steps]]
id = "quiz"
kind = "question"
correct_answers = 1

[steps.text]
en = "Which is right?"
de = "Was stimmt?"

[[steps.answers]]
correct = true

[steps.answers.text]
en = "This one."
de = "Diese."

[steps.answers.reason]
en = "Because."
de = "Weil."

[[steps.answers]]
correct = false

[steps.answers.text]
en = "That one."
de = "Jene."

[steps.answers.reason]
en = "Because not."
de = "Weil nicht."
"#
    .to_owned()
}

#[test]
fn own_lessons_are_marked_and_a_broken_one_is_shown_on_its_own() {
    let scratch = scratch_folder("own-lessons");
    let folder = scratch.join("my lessons");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a-good.toml"), own_lesson()).unwrap();
    std::fs::write(
        folder.join("b-broken.toml"),
        "schema_version = 1\nid = \"x\"\n",
    )
    .unwrap();
    english(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch)
        .with_files(Arc::new(FixedFolder(folder.clone())));
    let mut harness = start_with(services.clone(), None, WIDE);
    unfold(&mut harness);
    assert!(shown_containing(&harness, "No folder chosen."));
    click(&mut harness, "Choose a folder…");
    assert!(shown(&harness, "Own lessons read: 1"));
    assert!(shown(&harness, "b-broken.toml was not read"));
    assert!(shown(&harness, "Lessons · 0 of 7 done"));
    let own = description_of(&harness, "My[U+200B]lesson");
    assert!(own.contains("Own lesson"), "{own}");
    let built_in = description_of(&harness, "Train your first model");
    assert!(!built_in.contains("Own lesson"), "{built_in}");
    assert!(!shown_containing(&harness, "\u{200b}"));

    click(&mut harness, "Open “My[U+200B]lesson”");
    assert!(shown_containing(
        &harness,
        "This lesson comes from your own folder."
    ));
    assert!(shown_containing(&harness, "hidden[U+2060]joiner"));
    drop(harness);

    // Whoever has own lessons finds the folder without unfolding anything.
    let again = start_with(services, None, WIDE);
    assert!(shown(&again, "Own lessons read: 1"));
    let shown_folder = format!("Folder: {}", folder.display());
    assert!(shown(&again, &shown_folder), "{shown_folder}");
}

#[test]
fn a_folder_that_holds_too_many_files_keeps_the_built_in_lessons() {
    let scratch = scratch_folder("own-too-many");
    let folder = scratch.join("crowded");
    std::fs::create_dir_all(&folder).unwrap();
    for number in 0..3 {
        std::fs::write(folder.join(format!("{number}.toml")), own_lesson()).unwrap();
    }
    english(&scratch, |_| {});
    let services =
        services(fake_core(Duration::ZERO), &scratch).with_files(Arc::new(FixedFolder(folder)));
    let area = easylabs_gui::StartArea::new().with_limits(easylabs_learn::LearnLimits {
        max_file_bytes: 1 << 20,
        max_files: 2,
        max_steps: 64,
        max_answers: 8,
        max_list_entries: 64,
        max_text_bytes: 16_000,
        max_identifier_bytes: 64,
    });
    let areas = easylabs_gui::Areas::standard().with(Box::new(area));
    let mut harness = common::harness_with(services, areas, WIDE);
    start_support::idle(&mut harness);
    unfold(&mut harness);
    click(&mut harness, "Choose a folder…");
    assert!(shown(
        &harness,
        "The folder of own lessons could not be read"
    ));
    assert!(shown(&harness, "Lessons · 0 of 6 done"));
    click(&mut harness, "Stop using this folder");
    assert!(shown_containing(&harness, "No folder chosen."));
}

#[test]
fn cancelling_the_choice_of_the_folder_stops_waiting_for_the_dialog() {
    let scratch = scratch_folder("own-lessons-cancel");
    english(&scratch, |_| {});
    let services =
        services(fake_core(Duration::ZERO), &scratch).with_files(Arc::new(DialogThatHearsCancels));
    let mut harness = start_with(services, None, WIDE);
    unfold(&mut harness);
    let choose = "Choose a folder…";
    harness
        .get_by_role_and_label(Role::Button, choose)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, choose).click();
    cancel_the_task_shown(&mut harness);
    assert!(shown_containing(&harness, "No folder chosen."));
}
