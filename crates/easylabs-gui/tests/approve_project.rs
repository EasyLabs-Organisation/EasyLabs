//! A project from elsewhere is open for reading only: every area says so in the same card,
//! whose button asks for the approval. The question names the folder, what the approval
//! allows and which profile will hold; it starts with the strictest profile and on the safe
//! answer. After the approval a run starts without opening the project again.

mod common;

use common::real::live_core;
use common::{
    WIDE, choose_in_project_menu, fake_core, harness, open_project, press, project_folder,
    save_settings, scratch_folder, services, services_of, settle, wait_until_idle,
};
use easylabs_egui_kit::testing::{assert_idle, region_rect};
use easylabs_gui::{App, UiTexts};
use easylabs_i18n::Language;
use easylabs_ir::SafetyProfile;
use easylabs_workbench::{
    ActionId, Area, Core, CoreFailure, CoreMethod, FakeCore, NewProject, RunState, TaskContext,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, Vec2, ViewportCommand, ViewportEvent, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CARD: &str = "This project is open for reading only.";
const CARD_HINT: &str = "You can look at everything in it.";
const CARD_BUTTON: &str = "Approve…";
const TITLE: &str = "Do you trust this project?";
const SAFE: &str = "Only look at it";
const APPROVE: &str = "Approve";
/// The title of the folded choice of a first approval before anything is chosen.
const PROFILE_FOLD: &str = "Limits: Learning";
const CHANGE_BUTTON: &str = "Change limits…";
const CHANGE: &str = "Change";
const KEEP: &str = "Change nothing";
/// The codes whose explanation leads to that button.
const CODES_OF_LIMITS: [&str; 5] = [
    "EL-CORE-139",
    "EL-CORE-149",
    "EL-CORE-151",
    "EL-CORE-152",
    "EL-WEIGHTS-042",
];

const AREAS: [(Key, Area); 6] = [
    (Key::Num1, Area::Start),
    (Key::Num2, Area::Design),
    (Key::Num3, Area::Data),
    (Key::Num4, Area::Train),
    (Key::Num5, Area::Compare),
    (Key::Num6, Area::Library),
];

fn request(folder: &Path, template: &str, profile: SafetyProfile) -> NewProject {
    NewProject {
        template: template.to_owned(),
        folder: folder.to_path_buf(),
        name: "Demo".to_owned(),
        profile,
        language: Language::En,
    }
}

/// A window with a project open that asks for `wish` and that nobody approved here.
fn from_elsewhere(
    test: &str,
    wish: SafetyProfile,
    size: Vec2,
) -> (Harness<'static, App>, Arc<FakeCore>) {
    from_elsewhere_with_text(test, wish, size, 100)
}

/// The same with the text at `percent` of its size.
fn from_elsewhere_with_text(
    test: &str,
    wish: SafetyProfile,
    size: Vec2,
    percent: u16,
) -> (Harness<'static, App>, Arc<FakeCore>) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |settings| {
        settings.appearance.text_size_percent = percent;
    });
    let core = fake_core(Duration::ZERO);
    let folder = project_folder(&scratch);
    core.create_project(&request(&folder, "tiny", wish), &TaskContext::detached())
        .unwrap();
    assert!(core.ask_for(&folder, wish));
    assert!(core.withdraw_approval(&folder));
    let mut harness = harness(services(Arc::clone(&core), &scratch), size);
    open_project(&mut harness);
    (harness, core)
}

fn shows(harness: &Harness<'_, App>, part: &str) -> bool {
    harness
        .root()
        .query_all_by(|node| {
            [node.label(), node.value()]
                .into_iter()
                .flatten()
                .any(|text| text.contains(part))
        })
        .next()
        .is_some()
}

fn has_button(harness: &Harness<'_, App>, label: &str) -> bool {
    harness
        .query_by_role_and_label(Role::Button, label)
        .is_some()
}

/// Clicks the button `label` and lets a few frames pass; the work it starts may go on.
fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .click_accesskit();
    harness.run_steps(4);
}

/// Opens the part folded away under `title` and lets a few frames pass.
fn unfold(harness: &mut Harness<'_, App>, title: &str) {
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, title)
        .click_accesskit();
    harness.run_steps(4);
}

fn profile(harness: &Harness<'_, App>) -> Option<SafetyProfile> {
    let project = harness.state().state().project.as_ref().unwrap();
    project.info.profile.profile()
}

#[test]
fn every_area_shows_the_same_card_until_the_project_is_approved() {
    let (mut harness, core) = from_elsewhere("approve-card", SafetyProfile::Learning, WIDE);
    for (key, area) in AREAS {
        press(&mut harness, Modifiers::CTRL, key);
        assert_eq!(harness.state().state().area, area);
        assert!(shows(&harness, CARD), "{area:?} says it");
        assert!(has_button(&harness, CARD_BUTTON), "{area:?} offers it");
    }
    click(&mut harness, CARD_BUTTON);
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert_eq!(core.calls(CoreMethod::TrustProject), 1);
    for (key, area) in AREAS {
        press(&mut harness, Modifiers::CTRL, key);
        assert!(!shows(&harness, CARD), "{area:?} says nothing any more");
    }
}

#[test]
fn a_project_made_here_shows_no_card() {
    let scratch = scratch_folder("approve-own");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    common::create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    assert!(!shows(&harness, CARD), "nothing is open yet");
    open_project(&mut harness);
    assert!(!shows(&harness, CARD));
}

#[test]
fn the_question_names_the_folder_and_what_it_allows_and_enter_approves_nothing() {
    let (mut harness, core) = from_elsewhere("approve-safe", SafetyProfile::Standard, WIDE);
    let folder = harness.state().state().project.as_ref().unwrap();
    let folder = folder.info.folder.display().to_string();
    for key in [Key::Enter, Key::Escape] {
        click(&mut harness, CARD_BUTTON);
        // A screen reader names the question, not only its button.
        harness.get_by_role_and_label(Role::Dialog, TITLE);
        assert!(shows(&harness, TITLE));
        assert!(shows(&harness, &folder), "the folder is named");
        assert!(shows(&harness, "may save changes in this folder"));
        assert!(shows(&harness, "executes the blocks and scripts"));
        assert!(
            harness
                .get_by_role_and_label(Role::Button, SAFE)
                .accesskit_node()
                .is_focused(),
            "the focus is on the safe answer"
        );
        press(&mut harness, Modifiers::NONE, key);
        assert!(!shows(&harness, TITLE), "{key:?} closes the question");
        assert_eq!(profile(&harness), None);
    }
    // What the project asks for is folded away with the choice.
    click(&mut harness, CARD_BUTTON);
    assert!(!shows(&harness, "asks for the profile"));
    unfold(&mut harness, PROFILE_FOLD);
    assert!(shows(&harness, "asks for the profile “Standard”"));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert_eq!(core.calls(CoreMethod::TrustProject), 0);
    assert!(shows(&harness, CARD), "the card stays");
}

#[test]
fn learning_holds_unless_another_profile_is_chosen() {
    let (mut harness, _) = from_elsewhere("approve-default", SafetyProfile::Free, WIDE);
    click(&mut harness, CARD_BUTTON);
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert_eq!(profile(&harness), Some(SafetyProfile::Learning));

    let (mut harness, _) = from_elsewhere("approve-chosen", SafetyProfile::Free, WIDE);
    click(&mut harness, CARD_BUTTON);
    unfold(&mut harness, PROFILE_FOLD);
    choose(&mut harness, "Standard");
    // The title of the fold says what is chosen.
    harness.get_by_role_and_label(Role::DisclosureTriangle, "Limits: Standard");
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert_eq!(profile(&harness), Some(SafetyProfile::Standard));
}

#[test]
fn the_choice_of_the_profile_starts_folded_and_learning_holds_without_opening_it() {
    let (mut harness, _) = from_elsewhere("approve-folded", SafetyProfile::Free, WIDE);
    click(&mut harness, CARD_BUTTON);
    let fold = harness.get_by_role_and_label(Role::DisclosureTriangle, PROFILE_FOLD);
    assert_eq!(fold.accesskit_node().data().is_expanded(), Some(false));
    assert!(
        harness
            .query_by_role_and_label(Role::RadioButton, "Standard")
            .is_none()
    );
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert_eq!(profile(&harness), Some(SafetyProfile::Learning));
}

#[test]
fn no_profile_freer_than_the_project_asks_for_is_offered() {
    for (wish, offered) in [
        (SafetyProfile::Learning, 0),
        (SafetyProfile::Standard, 2),
        (SafetyProfile::Free, 3),
    ] {
        let (mut harness, _) = from_elsewhere("approve-offered", wish, WIDE);
        // Only the question has choices of this kind while it is open.
        let before = harness.query_all_by_role(Role::RadioButton).count();
        click(&mut harness, CARD_BUTTON);
        if offered == 0 {
            // Nothing to choose: one line, and nothing folded away.
            assert!(shows(&harness, "The profile “Learning” will hold"));
            let fold = harness.query_by_role_and_label(Role::DisclosureTriangle, PROFILE_FOLD);
            assert!(fold.is_none());
        } else {
            unfold(&mut harness, PROFILE_FOLD);
        }
        let after = harness.query_all_by_role(Role::RadioButton).count();
        assert_eq!(after - before, offered, "{wish:?}");
    }
}

#[test]
fn while_the_approval_is_written_nothing_passes_it_and_the_window_stays() {
    let (mut harness, core) = from_elsewhere("approve-working", SafetyProfile::Learning, WIDE);
    core.hold(CoreMethod::TrustProject);
    click(&mut harness, CARD_BUTTON);
    click(&mut harness, APPROVE);
    assert!(shows(&harness, "The project is being approved…"));
    assert!(!has_button(&harness, APPROVE), "it is not asked for twice");
    assert!(!has_button(&harness, SAFE), "it cannot be taken back now");
    harness.key_press(Key::Escape);
    harness.run_steps(3);
    assert!(shows(&harness, TITLE), "Escape does not hide it");

    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.step();
    let commands = harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default();
    assert!(
        commands.contains(&ViewportCommand::CancelClose),
        "a write under way keeps the window open: {commands:?}"
    );

    core.release(CoreMethod::TrustProject);
    wait_until_idle(&mut harness);
    assert!(!shows(&harness, TITLE));
    assert_eq!(profile(&harness), Some(SafetyProfile::Learning));
}

#[test]
fn a_failure_is_explained_in_the_question_and_can_be_tried_again() {
    let (mut harness, core) = from_elsewhere("approve-failed", SafetyProfile::Learning, WIDE);
    let failure = CoreFailure::other("EL-TEST-001", "the settings are locked");
    core.set_failure(CoreMethod::TrustProject, Some(failure));
    click(&mut harness, CARD_BUTTON);
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert!(shows(&harness, "The project was not approved"));
    assert_eq!(profile(&harness), None);
    assert!(
        harness
            .get_by_role_and_label(Role::Button, SAFE)
            .accesskit_node()
            .is_focused(),
        "the focus is back on the safe answer"
    );

    core.set_failure(CoreMethod::TrustProject, None);
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert!(!shows(&harness, TITLE));
    assert_eq!(profile(&harness), Some(SafetyProfile::Learning));
}

/// The settings belong to the administrator since EasyLabs was started with `sudo` once: no project
/// can be approved, and the question says which one command changes that.
#[test]
fn a_settings_folder_of_another_account_comes_with_the_command_that_gives_it_back() {
    let (mut harness, core) = from_elsewhere("approve-sudo", SafetyProfile::Learning, WIDE);
    let command = "sudo chown -R \"$USER\" \"$HOME/.local/share/EasyLabs\"";
    let failure = CoreFailure::other("EL-CORE-033", "the settings belong to another account")
        .of_another_account(command);
    core.set_failure(CoreMethod::TrustProject, Some(failure));
    click(&mut harness, CARD_BUTTON);
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert!(shows(&harness, "The project was not approved"));
    assert!(shows(&harness, command));
    assert!(!shows(&harness, "[missing"));
}

#[test]
fn a_small_window_keeps_both_answers_in_view() {
    // 960 × 640 with the text at 150 % leaves this many points.
    let size = vec2(640.0, 427.0);
    let (mut harness, _) = from_elsewhere("approve-small", SafetyProfile::Free, size);
    let window = harness.ctx.content_rect();
    let card = harness
        .get_by_role_and_label(Role::Button, CARD_BUTTON)
        .rect();
    assert!(window.contains_rect(card), "{card:?} in {window:?}");
    click(&mut harness, CARD_BUTTON);
    for label in [SAFE, APPROVE] {
        let button = harness.get_by_role_and_label(Role::Button, label).rect();
        assert!(window.contains_rect(button), "{label}: {button:?}");
    }
}

fn button(harness: &Harness<'_, App>, label: &str) -> Rect {
    harness.get_by_role_and_label(Role::Button, label).rect()
}

#[test]
fn in_a_low_window_the_card_scrolls_along_with_the_content() {
    const GO: &str = "Go to Train";
    let wish = SafetyProfile::Learning;
    // With large text the header and the status bar alone fill the smallest window.
    for (percent, height) in [(100, 360.0), (200, 520.0)] {
        let size = vec2(480.0, height);
        let (mut harness, _) = from_elsewhere_with_text("approve-low", wish, size, percent);
        press(&mut harness, Modifiers::CTRL, Key::Num5);
        assert_idle(&mut harness);
        let header = region_rect(&harness, "Header").unwrap();
        let status_bar = region_rect(&harness, "Status bar").unwrap();
        let apart = |harness: &Harness<'_, App>| {
            button(harness, GO).top() - button(harness, CARD_BUTTON).bottom()
        };
        let before = apart(&harness);
        assert!(before > 0.0, "{percent} %: the content is below the card");
        for label in [GO, CARD_BUTTON] {
            harness
                .get_by_role_and_label(Role::Button, label)
                .scroll_to_me();
            harness.run();
            let place = button(&harness, label);
            assert!(
                header.bottom() <= place.top() && place.bottom() <= status_bar.top(),
                "{percent} %: {label} at {place:?}"
            );
            assert!(
                (apart(&harness) - before).abs() < 1.0,
                "{percent} %: they do not scroll together"
            );
        }
        harness
            .get_by_role_and_label(Role::Button, CARD_BUTTON)
            .click();
        harness.run();
        assert!(shows(&harness, TITLE), "{percent} %: the button works");
    }
}

#[test]
fn the_card_finds_one_place_at_every_height_and_keeps_the_keyboard() {
    let wish = SafetyProfile::Learning;
    let width = 640.0;
    let (mut harness, _) =
        from_elsewhere_with_text("approve-heights", wish, vec2(width, 900.0), 200);
    press(&mut harness, Modifiers::CTRL, Key::Num5);
    harness
        .get_by_role_and_label(Role::Button, CARD_BUTTON)
        .focus();
    harness.run();
    let mut forms = Vec::new();
    for height in (440_u16..=900).rev().step_by(20) {
        harness.set_size(vec2(width, f32::from(height)));
        harness.run();
        assert_idle(&mut harness);
        assert!(
            harness
                .get_by_role_and_label(Role::Button, CARD_BUTTON)
                .is_focused(),
            "the focus is lost at a height of {height}"
        );
        let pane = region_rect(&harness, "Run table").unwrap();
        let in_pane = button(&harness, CARD_BUTTON).top() > pane.top();
        forms.push((in_pane, !shows(&harness, CARD_HINT)));
    }
    // Above the pane with its explanation, then without it, then in the pane.
    assert_eq!(forms.first(), Some(&(false, false)));
    assert!(forms.contains(&(false, true)), "{forms:?}");
    assert_eq!(forms.last(), Some(&(true, true)));
    assert!(forms.is_sorted(), "{forms:?}");
}

fn choose(harness: &mut Harness<'_, App>, profile: &str) {
    harness
        .get_by_role_and_label(Role::RadioButton, profile)
        .click_accesskit();
    harness.run_steps(2);
}

#[test]
fn an_approval_is_changed_later_from_the_profile_in_effect() {
    let (mut harness, _) = from_elsewhere("approve-later", SafetyProfile::Standard, WIDE);
    assert!(!has_button(&harness, CHANGE_BUTTON), "the card offers it");
    click(&mut harness, CARD_BUTTON);
    click(&mut harness, APPROVE);
    wait_until_idle(&mut harness);
    assert_eq!(profile(&harness), Some(SafetyProfile::Learning));

    // Freer, but never beyond what the project asks for; then stricter again.
    for (name, chosen) in [
        ("Standard", SafetyProfile::Standard),
        ("Learning", SafetyProfile::Learning),
    ] {
        choose_in_project_menu(&mut harness, CHANGE_BUTTON);
        assert!(shows(&harness, "Change the limits?"));
        assert!(
            harness
                .query_by_role_and_label(Role::RadioButton, "Free")
                .is_none()
        );
        let unchanged = harness.get_by_role_and_label(Role::Button, CHANGE);
        assert!(
            unchanged.accesskit_node().is_disabled(),
            "the profile in effect is chosen, so there is nothing to change"
        );
        choose(&mut harness, name);
        click(&mut harness, CHANGE);
        wait_until_idle(&mut harness);
        assert_eq!(profile(&harness), Some(chosen));
    }

    choose_in_project_menu(&mut harness, CHANGE_BUTTON);
    choose(&mut harness, "Standard");
    click(&mut harness, KEEP);
    assert_eq!(profile(&harness), Some(SafetyProfile::Learning));
}

/// Nothing at the bottom of the window is about the limits while none is in the way. The menu of
/// the project, the search and the settings lead to them.
#[test]
fn the_limits_are_changed_from_the_menu_the_search_and_the_settings() {
    const QUESTION: &str = "Change the limits?";
    let scratch = scratch_folder("approve-ways");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    common::create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    open_project(&mut harness);
    assert!(!shows(&harness, PROFILE_FOLD) && !has_button(&harness, CHANGE_BUTTON));

    choose_in_project_menu(&mut harness, CHANGE_BUTTON);
    assert!(shows(&harness, QUESTION), "from the menu");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!shows(&harness, QUESTION));

    press(&mut harness, Modifiers::CTRL, Key::K);
    harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text("safety profile");
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(shows(&harness, QUESTION), "from the search");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!shows(&harness, QUESTION));

    press(&mut harness, Modifiers::CTRL, Key::Comma);
    click(&mut harness, "Show all settings");
    assert!(shows(&harness, PROFILE_FOLD), "the settings say which hold");
    click(&mut harness, CHANGE_BUTTON);
    assert!(shows(&harness, QUESTION), "from the settings");
    click(&mut harness, KEEP);
    assert!(has_button(&harness, CHANGE_BUTTON), "the settings stay");
}

/// That a project may only be read stops a person in every area, so the simple view says it at
/// the bottom of the window as well. The card has the button.
#[test]
fn a_project_for_reading_only_says_so_at_the_bottom_of_the_window() {
    let (harness, _) = from_elsewhere("approve-bottom", SafetyProfile::Learning, WIDE);
    assert!(shows(&harness, "Limits: Read only"));
    assert!(!has_button(&harness, CHANGE_BUTTON));
}

#[test]
fn a_project_made_here_goes_from_learning_to_standard_on_the_real_core() {
    let scratch = scratch_folder("approve-real-own");
    save_settings(&scratch, |_| {});
    let core: Arc<dyn Core> = live_core(&scratch);
    core.create_project(
        &request(
            &project_folder(&scratch),
            "tiny-bytes",
            SafetyProfile::Learning,
        ),
        &TaskContext::detached(),
    )
    .unwrap();
    let mut harness = harness(services_of(core, &scratch), WIDE);
    open_project(&mut harness);
    assert_eq!(profile(&harness), Some(SafetyProfile::Learning));
    choose_in_project_menu(&mut harness, CHANGE_BUTTON);
    choose(&mut harness, "Standard");
    click(&mut harness, CHANGE);
    wait_until_idle(&mut harness);
    assert_eq!(profile(&harness), Some(SafetyProfile::Standard));
}

#[test]
fn the_texts_name_the_button_that_is_there() {
    for language in [Language::En, Language::De] {
        let texts = UiTexts::new(language).unwrap();
        let button = texts.text("approve.card_button");
        let blocked = texts.text("train.blocked.read_only");
        assert!(blocked.contains(&button), "{language:?}: {blocked}");
        let refused = texts.general().explain("EL-IR-321", &[]).fix;
        assert!(refused.contains(&button), "{language:?}: {refused}");
        // The way to other limits has one name, in the menu, on the buttons and in the texts.
        let button = texts.text("approve.change_button");
        let entry = ActionId::ChangeLimits.title().render(texts.actions());
        assert_eq!(entry, button);
        for code in CODES_OF_LIMITS {
            let fix = texts.general().explain(code, &[]).fix;
            assert!(fix.contains(&button), "{language:?} {code}: {fix}");
        }
    }
}

#[test]
fn after_the_approval_a_run_starts_on_the_real_core_without_opening_the_project_again() {
    let elsewhere = scratch_folder("approve-real-maker");
    let scratch = scratch_folder("approve-real");
    save_settings(&scratch, |_| {});
    let folder = project_folder(&scratch);
    // Another user makes the project: the approval stays in the settings of that user.
    live_core(&elsewhere)
        .create_project(
            &request(&folder, "tiny-bytes", SafetyProfile::Learning),
            &TaskContext::detached(),
        )
        .unwrap();
    let core: Arc<dyn Core> = live_core(&scratch);
    let mut harness = harness(services_of(Arc::clone(&core), &scratch), WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    assert_eq!(profile(&harness), None);
    assert!(shows(&harness, CARD));

    // A run is refused as long as the project may only be read.
    press(&mut harness, Modifiers::CTRL, Key::Enter);
    assert!(core.active_jobs().is_empty());

    click(&mut harness, CARD_BUTTON);
    click(&mut harness, APPROVE);
    settle(&mut harness, "the approval is written down", |app| {
        let project = app.state().project.as_ref();
        project.is_some_and(|open| open.info.profile.profile().is_some()) && !app.is_busy()
    });
    assert!(!shows(&harness, CARD));

    press(&mut harness, Modifiers::CTRL, Key::Enter);
    let info = harness.state().state().project.as_ref().unwrap();
    let info = info.info.clone();
    let started = Instant::now();
    loop {
        harness.step();
        let runs = core.runs(&info).unwrap();
        if runs.iter().any(|run| run.state == RunState::Finished) && core.active_jobs().is_empty() {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(300),
            "gave up waiting for the run: {runs:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
