//! "New block…" in the area Library: a name and a click make a block of the project that is
//! checked and leads to where it is used, as far as a run that learned with a loss of one's own;
//! whoever wants none after all leaves nothing behind.

mod blocks_support;
mod common;
mod library_support;

use blocks_support::{Window, show_blocks};
use common::{
    WIDE, control, filled::filled_buttons, harness_with, open_project, project_folder,
    real::live_core, save_settings, scratch_folder, services_of, wait_until_idle,
};
use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::{App, Areas};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, SafetyProfile};
use easylabs_workbench::{
    AppSettings, Area, CoreMethod, FakeCore, NewProject, RunState, TaskContext, WbError,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{PATIENCE, all_labels, calm, click, expect, press_on, shows, wait_for_text};
use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

const NAME: &str = "Name of the block";

/// The window in English; `prepare` may change the core before the project is opened.
fn open(test: &str, prepare: impl FnOnce(&FakeCore, &Path)) -> Window {
    Window::open(test, "Blocks", |_| {}, prepare)
}

/// Whether the question about a new block is on screen.
fn asks(harness: &Harness<'static, App>) -> bool {
    harness
        .query_by_role_and_label(Role::Dialog, "New block")
        .is_some()
}

/// What the field for the name holds.
fn name_shown(harness: &Harness<'static, App>) -> String {
    harness
        .get_by_role_and_label(Role::TextInput, NAME)
        .value()
        .unwrap_or_default()
}

/// Types `text` where the keyboard is.
fn types(harness: &mut Harness<'static, App>, text: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, NAME)
        .type_text(text);
    calm(harness);
}

/// Chooses `purpose` as what the new block does.
fn choose(harness: &mut Harness<'static, App>, purpose: &str) {
    harness
        .get_by_role_and_label(Role::RadioButton, purpose)
        .click();
    calm(harness);
}

/// Clicks the button `label` and draws one frame. More is not awaited: the click may start what
/// moves on screen until it ends.
fn press_button(harness: &mut Harness<'static, App>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.step();
}

/// Steps frames until the window shows `text`, also while something moves in it, for at most
/// `patience`.
#[track_caller]
fn until_shown(harness: &mut Harness<'static, App>, patience: Duration, text: &str) {
    let started = Instant::now();
    while !shows(harness, text) {
        assert!(
            started.elapsed() < patience,
            "never shown: {text}\n{:#?}",
            all_labels(harness)
        );
        std::thread::sleep(Duration::from_millis(5));
        harness.step();
    }
}

/// Clicks the button `label` as soon as it is on and the window is at rest. Other checks of the
/// recipe may still go on when one of them has answered already, and their rows in the status bar
/// move the button when they go.
#[track_caller]
fn press_once_on(harness: &mut Harness<'static, App>, label: &str) {
    let started = Instant::now();
    while control(harness, Role::Button, label)
        .accesskit_node()
        .is_disabled()
    {
        assert!(
            started.elapsed() < RUN_PATIENCE,
            "“{label}” stays off\n{:#?}",
            all_labels(harness)
        );
        std::thread::sleep(Duration::from_millis(5));
        harness.step();
    }
    wait_until_idle(harness);
    control(harness, Role::Button, label).click();
    harness.step();
}

#[test]
fn a_new_block_is_made_with_a_name_and_a_click() {
    let mut window = open("library-new-block", |_, _| {});
    let harness = &mut window.harness;
    click(harness, "New block…");
    assert!(asks(harness));
    assert_named(harness);
    assert_eq!(filled_buttons(harness), ["Create"]);
    // The name proposed is marked: another one is typed at once.
    assert_eq!(name_shown(harness), "My loss");
    types(harness, "Focal loss");
    assert_eq!(name_shown(harness), "Focal loss");
    assert_eq!(window.core.calls(CoreMethod::CreateBlock), 0);
    harness.key_press(Key::Enter);
    wait_for_text(harness, "Focal loss · checked, ready to use");
    assert!(!asks(harness));
    expect(harness, "Of this project · 3");
    // It is chosen, and what it is for comes first.
    expect(harness, "Id: focal_loss");
    expect(harness, "Checked, you can use it.");
    assert_eq!(filled_buttons(harness), ["Use in training"]);
    expect(harness, "Open in an editor");
    assert_eq!(window.core.calls(CoreMethod::CreateBlock), 1);
}

/// The name proposed says what the block does and is none a block has, until the person types one.
#[test]
fn the_name_proposed_follows_what_the_block_does() {
    let mut window = open("library-new-block-kinds", |_, _| {});
    let harness = &mut window.harness;
    let (train, graph) = ("Use in training", "Insert into the graph");
    for (purpose, name, button) in [
        ("Loss", "My loss", train),
        ("Loss", "My loss 2", train),
        ("Layer", "My layer", graph),
        ("Learning rate schedule", "My learning rate schedule", train),
        ("Optimizer", "My optimizer", train),
    ] {
        click(harness, "New block…");
        choose(harness, purpose);
        assert_eq!(name_shown(harness), name);
        press_button(harness, "Create");
        wait_for_text(harness, &format!("{name} · checked, ready to use"));
        assert_eq!(filled_buttons(harness), [button], "{name}");
    }

    click(harness, "New block…");
    types(harness, "Mine");
    choose(harness, "Layer");
    assert_eq!(name_shown(harness), "Mine", "a typed name stays");
    // The click took the keyboard from the name, which is what the person goes on with.
    types(harness, " too");
    assert_eq!(name_shown(harness), "Mine too");
}

/// What the block does is chosen with the arrow keys as well, and they keep the keyboard.
#[test]
fn a_new_block_is_made_with_the_keyboard_alone() {
    let mut window = open("library-new-block-keys", |_, _| {});
    let harness = &mut window.harness;
    press_on(harness, "New block…", Key::Enter);
    for key in [Key::Tab, Key::ArrowDown, Key::ArrowDown] {
        harness.key_press(key);
        calm(harness);
    }
    assert_eq!(name_shown(harness), "My learning rate schedule");
    let chosen = harness.get_by_role_and_label(Role::RadioButton, "Learning rate schedule");
    assert!(chosen.is_focused());
    for key in [Key::Tab, Key::Tab, Key::Enter] {
        harness.key_press(key);
        calm(harness);
    }
    wait_for_text(harness, "My learning rate schedule · checked, ready to use");
}

#[test]
fn a_new_block_nobody_wants_is_not_made() {
    let mut window = open("library-new-block-cancel", |_, _| {});
    let harness = &mut window.harness;
    press_on(harness, "New block…", Key::Enter);
    assert!(asks(harness));
    harness.key_press(Key::Escape);
    calm(harness);
    assert!(!asks(harness));
    let button = harness.get_by_role_and_label(Role::Button, "New block…");
    assert!(button.is_focused(), "the keyboard goes on where it was");

    // Without a name there is nothing to make.
    click(harness, "New block…");
    harness.key_press(Key::Backspace);
    calm(harness);
    assert_eq!(name_shown(harness), "");
    expect(harness, "Give the block a name.");
    let create = harness.get_by_role_and_label(Role::Button, "Create");
    assert!(create.accesskit_node().is_disabled());
    harness.key_press(Key::Enter);
    calm(harness);
    assert!(asks(harness), "the question waits for a name");
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    calm(harness);
    assert!(!asks(harness));
    assert_eq!(window.core.calls(CoreMethod::CreateBlock), 0);
}

/// Many people click every button twice: the second click lands beside the question. And closing
/// the window closes the question, which holds nothing that could be lost.
#[test]
fn the_question_stays_after_a_second_click_and_does_not_hold_the_window() {
    let mut window = open("library-new-block-beside", |_, _| {});
    let harness = &mut window.harness;
    click(harness, "New block…");
    let beside = harness.ctx.content_rect().left_top() + vec2(8.0, 8.0);
    harness.hover_at(beside);
    harness.run();
    harness.drag_at(beside);
    harness.run();
    harness.drop_at(beside);
    calm(harness);
    assert!(asks(harness));
    types(harness, "Mine");
    assert_eq!(name_shown(harness), "Mine", "it was still marked");
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num2);
    calm(harness);
    assert_eq!(harness.state().state().area, Area::Library);

    let viewports = &mut harness.input_mut().viewports;
    let events = &mut viewports.entry(ViewportId::ROOT).or_default().events;
    events.push(ViewportEvent::Close);
    harness.step();
    let output = harness.output().viewport_output.get(&ViewportId::ROOT);
    let held = output.is_some_and(|viewport| {
        let commands = &viewport.commands;
        commands.contains(&ViewportCommand::CancelClose)
    });
    assert!(!held && !asks(harness));
}

/// The search leads there from every area. In a project nobody approved yet it says what comes
/// first, and there is no button either.
#[test]
fn the_search_leads_to_a_new_block() {
    for approved in [true, false] {
        let mut window = open("library-new-block-search", |core, folder| {
            assert!(approved || core.withdraw_approval(folder));
        });
        let harness = &mut window.harness;
        assert_eq!(shows(harness, "New block…"), approved);
        // Another section than the one with the blocks.
        click(harness, "Models & data");
        harness.key_press_modifiers(Modifiers::CTRL, Key::Num4);
        calm(harness);
        harness.key_press_modifiers(Modifiers::CTRL, Key::K);
        calm(harness);
        harness
            .get_by(|node| node.role() == Role::TextInput && node.is_focused())
            .type_text("new block");
        calm(harness);
        harness.key_press(Key::Enter);
        calm(harness);
        assert_eq!(harness.state().state().area, Area::Library);
        assert_eq!(asks(harness), approved);
        expect(harness, "Leaky rectifier");
        let first = "You can make a block once you approve the project.";
        assert_eq!(shows(harness, first), !approved);
    }
}

/// Checking a block takes a moment. Its place says so, and what to do if that fails.
#[test]
fn the_place_of_a_new_block_says_what_it_waits_for() {
    let mut window = open("library-new-block-waits", |_, _| {});
    let harness = &mut window.harness;
    click(harness, "New block…");
    window.core.hold(CoreMethod::Blocks);
    let failure = WbError::TooManyTasks.into();
    window.core.set_failure(CoreMethod::Blocks, Some(failure));
    press_button(harness, "Create");
    until_shown(harness, PATIENCE, "Making and checking the block…");

    window.core.release(CoreMethod::Blocks);
    until_shown(harness, PATIENCE, "The blocks are not read yet");
    window.core.set_failure(CoreMethod::Blocks, None);
    press_button(harness, "Read again");
    wait_for_text(harness, "My loss · checked, ready to use");
    expect(harness, "Id: my_loss");
}

#[test]
fn a_block_that_cannot_be_made_says_why() {
    let mut window = open("library-new-block-fails", |core, _| {
        let failure = WbError::TooManyTasks.into();
        core.set_failure(CoreMethod::CreateBlock, Some(failure));
    });
    let harness = &mut window.harness;
    click(harness, "New block…");
    press_button(harness, "Create");
    wait_for_text(harness, "The block could not be made");
    expect(harness, "Choose a block");
    assert!(!shows(harness, "My loss"));
}

/// A narrow window shows one pane at a time. What becomes of a new block is seen there at once:
/// that it can be used, with the button for that, or why there is none. After a key the keyboard
/// goes on at the name of the block.
#[test]
fn in_a_narrow_window_a_new_block_is_seen_at_once() {
    let mut window = open("library-new-block-narrow", |_, _| {});
    let harness = &mut window.harness;
    harness.set_size(vec2(640.0, 700.0));
    calm(harness);
    press_on(harness, "New block…", Key::Enter);
    harness.key_press(Key::Enter);
    wait_for_text(harness, "Checked, you can use it.");
    assert_eq!(filled_buttons(harness), ["Use in training"]);
    let title = harness.get_by_role_and_label(Role::Heading, "My loss");
    assert!(title.is_focused(), "the keyboard goes on at the details");

    // The button of the area has the same name as the tab of the list and stands before it.
    let tab = harness
        .query_all_by_role_and_label(Role::Button, "Library")
        .next_back();
    tab.expect("the tab of the list").click();
    calm(harness);
    let failure = WbError::TooManyTasks.into();
    window
        .core
        .set_failure(CoreMethod::CreateBlock, Some(failure));
    click(harness, "New block…");
    press_button(harness, "Create");
    wait_for_text(harness, "The block could not be made");
}

/// The answers are in view in every window and with every text size, the rest once scrolled to.
#[test]
fn the_question_about_a_new_block_can_be_answered_at_every_size() {
    let mut found = Vec::new();
    for (language, section, new, answers, name, purpose) in [
        (
            Language::En,
            "Blocks",
            "New block…",
            ["Create", "Cancel"],
            NAME,
            "Optimizer",
        ),
        (
            Language::De,
            "Bausteine",
            "Neuer Baustein …",
            ["Anlegen", "Abbrechen"],
            "Name des Bausteins",
            "Optimierer",
        ),
    ] {
        for percent in [100, 200] {
            let settings = |all: &mut AppSettings| {
                all.language = Some(language);
                all.appearance.text_size_percent = percent;
            };
            let mut window = Window::open("library-new-block-sizes", section, settings, |_, _| {});
            let harness = &mut window.harness;
            click(harness, new);
            for size in [vec2(800.0, 600.0), vec2(640.0, 480.0), vec2(480.0, 360.0)] {
                harness.set_size(size);
                calm(harness);
                let case = format!("{language:?} {size:?} at {percent} %");
                let view = harness.ctx.content_rect().expand(0.5);
                for answer in answers {
                    let place = harness.get_by_role_and_label(Role::Button, answer).rect();
                    if !view.contains_rect(place) {
                        found.push(format!("{case}: “{answer}” at {place:?}"));
                    }
                }
                for (role, label) in [(Role::TextInput, name), (Role::RadioButton, purpose)] {
                    harness.get_by_role_and_label(role, label).scroll_to_me();
                    calm(harness);
                    let place = harness.get_by_role_and_label(role, label).rect();
                    // With large text a purpose can take more than the room there is.
                    if !view.intersects(place) || place.width() > view.width() {
                        found.push(format!("{case}: “{label}” at {place:?}"));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// How long the window may take for what the real worker computes; only a bound for a test that
/// fails, never a reason to pass.
const RUN_PATIENCE: Duration = Duration::from_secs(300);

/// The way of a researcher, on the real core and the real worker: a name, the formula changed in
/// an editor, and a run that learned with it. Nobody makes a file by hand.
#[test]
fn a_loss_of_ones_own_is_made_changed_and_trained_with() {
    let scratch = scratch_folder("library-new-block-real");
    save_settings(&scratch, |_| {});
    let core = live_core(&scratch);
    let request = NewProject {
        template: "tiny-bytes".to_owned(),
        folder: project_folder(&scratch),
        name: "Own".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let project = core
        .create_project(&request, &TaskContext::detached())
        .unwrap();
    let services = services_of(Arc::clone(&core), &scratch);
    let mut harness = harness_with(services, Areas::standard(), WIDE);
    open_project(&mut harness);
    show_blocks(&mut harness, "Blocks");
    let none = "This project has no blocks of its own yet.";
    until_shown(&mut harness, RUN_PATIENCE, none);

    press_button(&mut harness, "New block…");
    calm(&mut harness);
    types(&mut harness, "Focal loss");
    press_button(&mut harness, "Create");
    let checked = "Focal loss · checked, ready to use";
    until_shown(&mut harness, RUN_PATIENCE, checked);
    let line = harness.state().command_line().unwrap_or_default();
    assert!(line.starts_with("easylabs make-block "), "{line}");
    for part in ["Focal loss", "--kind loss"] {
        assert!(line.contains(part), "{line}");
    }

    // What an editor saves is checked by itself.
    let source = project.folder.join("blocks/focal_loss.formula");
    let focal = "-mean(square(1 - exp(pick(log_softmax(pred), target))) \
                 * pick(log_softmax(pred), target))";
    assert!(source.is_file());
    fs::write(&source, focal).unwrap();
    until_shown(&mut harness, RUN_PATIENCE, "square(1 - exp(");
    until_shown(&mut harness, RUN_PATIENCE, checked);

    press_button(&mut harness, "Use in training");
    let taken = "The next run learns with “Focal loss”.";
    until_shown(&mut harness, RUN_PATIENCE, taken);
    assert_eq!(harness.state().state().area, Area::Train);
    until_shown(&mut harness, RUN_PATIENCE, "Suits the model.");
    press_once_on(&mut harness, "Start training");
    until_shown(&mut harness, RUN_PATIENCE, "finished after 30 steps");

    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, RunState::Finished);
    let run = core.run_detail(&project, &runs[0].run).unwrap();
    assert_eq!(run.recipe.loss.id, BlockId::new("focal_loss"));
}
