//! The area Library, "Computer": the detection as a background task with the time
//! limit of the settings, every device with its verdict and reasons, what is unknown shown
//! as unknown, the recommended device, nothing about what a run computes on, and the
//! settings kept across a restart. No name of the computer or of the user is shown.

mod common;
mod library_support;

use common::{WIDE, harness_with, home, save_settings, scratch_folder};
use easylabs_devices::{
    Backend, GraphicsKind, Inventory, ProbeError, ProbeKind, ProbeOutcome, ProbeReport, Vendor,
};
use easylabs_egui_kit::testing::{assert_named, region_rect};
use easylabs_gui::areas::{Detector, LibraryArea};
use easylabs_gui::{Areas, UiTexts};
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, Arrangement, TaskContext};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{Lab, all_labels, click, press_on, settle, shows, wait_for_text};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The first words of the page once the computer is known.
const ANSWER: &str = "Your computer can train";

/// What stands beside a graphics card that nobody has seen compute correctly.
const UNTRIED: &str = "Nobody has tried EasyLabs with such a graphics card yet.";

fn open_computer(lab: &Lab) -> egui_kittest::Harness<'static, easylabs_gui::App> {
    open_computer_with(lab, |_| {})
}

fn open_computer_with(
    lab: &Lab,
    change: impl FnOnce(&mut AppSettings),
) -> egui_kittest::Harness<'static, easylabs_gui::App> {
    let mut harness = lab.open_with(WIDE, change);
    click(&mut harness, "Computer");
    wait_for_text(&mut harness, ANSWER);
    settle(&mut harness);
    harness
}

/// The answer comes first, each device has a line, and the recommended one is open already. What
/// is technical waits in a closed fold, and there is no code and no id to stumble over.
#[test]
fn the_page_answers_first_and_opens_the_recommended_device() {
    let lab = Lab::new(scratch_folder("library-machine-simple"));
    let mut harness = open_computer(&lab);
    library_support::expect(
        &harness,
        "Your computer can train. Larger models are often faster with Test Graphics.",
    );
    for row in [
        "Processor Test CPU · usable",
        "Main memory: 16.0 GB",
        "Test Graphics · usable",
        "Test NPU · not usable",
    ] {
        assert!(
            harness.query_by_role_and_label(Role::Button, row).is_some(),
            "{row}: {:?}",
            all_labels(&harness)
        );
    }
    harness.get_by_role_and_label(Role::Heading, "Test Graphics");
    library_support::expect(&harness, "EasyLabs can compute on it.");
    library_support::expect(&harness, "Kind: graphics built into the processor");
    library_support::expect(&harness, "Memory: unknown");
    for technical in ["gpu0", "acc0", "EL-DEVICES-", "Vulkan", "Recommended:"] {
        assert!(!shows(&harness, technical), "{technical}");
    }
    assert!(!shows(&harness, UNTRIED), "somebody has tried such a card");
    click(&mut harness, "More about this device");
    library_support::expect(&harness, "Vulkan: yes");
    library_support::expect(&harness, "Maker: Intel");

    click(&mut harness, "Test NPU · ");
    library_support::expect(&harness, "EasyLabs cannot compute on it.");
    library_support::expect(
        &harness,
        "EasyLabs has no way to compute on this kind of device yet.",
    );
    assert!(!shows(&harness, "EL-DEVICES-"));
    assert_named(&harness);
}

/// Most people have a card nobody has tried yet. That is no reason not to use it, but it stands
/// there openly, with a way out, and not in a fold.
#[test]
fn a_card_nobody_has_tried_says_so_openly() {
    let mut lab = Lab::new(scratch_folder("library-machine-untried"));
    let mut inventory = library_support::fixed_inventory();
    inventory.graphics[0].name = "Other Graphics".to_owned();
    inventory.graphics[0].vendor = Vendor::Nvidia;
    inventory.graphics[0].kind = GraphicsKind::Discrete;
    lab.detector = Arc::new(library_support::FixedDetector {
        inventory,
        limits: std::sync::Mutex::new(Vec::new()),
    });
    let harness = open_computer(&lab);
    library_support::expect(&harness, "Other Graphics · usable");
    library_support::expect(&harness, "EasyLabs can compute on it.");
    library_support::expect(&harness, UNTRIED);
    assert!(!shows(&harness, "EL-DEVICES-"));
}

#[test]
fn experts_see_every_device_with_its_verdict_its_codes_and_what_is_unknown() {
    let lab = Lab::new(scratch_folder("library-machine"));
    let mut harness = open_computer_with(&lab, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    assert_eq!(
        *lab.detector.limits.lock().unwrap(),
        [Duration::from_secs(20)]
    );
    for row in [
        "Processor Test CPU · usable",
        "Main memory: 16.0 GB (reported by the operating system)",
        "gpu0: Test Graphics · usable",
        "acc0: Test NPU · not usable",
    ] {
        assert!(shows(&harness, row), "{row}");
    }
    library_support::expect(
        &harness,
        "Recommended: gpu0: Test Graphics through Vulkan (built-in graphics come next)",
    );
    // The folds are open.
    library_support::expect(
        &harness,
        "Check of the graphics card through OpenGL: did not finish within 20,000 ms (EL-DEVICES-211)",
    );

    click(&mut harness, "gpu0: Test Graphics · ");
    library_support::expect(&harness, "Memory: unknown");
    library_support::expect(&harness, "Vulkan: yes");
    library_support::expect(&harness, "DirectX 12: no");
    library_support::expect(
        &harness,
        "training through it gave wrong results. (EL-DEVICES-201)",
    );

    click(&mut harness, "acc0: Test NPU · ");
    library_support::expect(&harness, "Neural processing unit (NPU)");
    library_support::expect(
        &harness,
        "EasyLabs has no way to compute on this kind of device yet. (EL-DEVICES-208)",
    );

    click(&mut harness, "Processor Test CPU · ");
    library_support::expect(&harness, "Instruction sets: avx2");
    library_support::expect(&harness, "Checked: avx2, avx512f");
    assert_named(&harness);

    for variable in ["USERNAME", "COMPUTERNAME", "USER", "HOSTNAME"] {
        if let Some(value) = std::env::var_os(variable).and_then(|value| value.into_string().ok())
            && value.len() > 2
        {
            assert!(
                all_labels(&harness)
                    .iter()
                    .all(|label| !label.contains(&value)),
                "{variable} shows up in the window"
            );
        }
    }
}

/// In a narrow window the list and the details are tabs. A device brings its details to the front,
/// and whoever chose it with a key goes on there.
#[test]
fn in_a_narrow_window_a_device_brings_its_details_to_the_front() {
    let lab = Lab::new(scratch_folder("library-machine-narrow"));
    let mut harness = open_computer(&lab);
    harness.set_size(vec2(640.0, 700.0));
    library_support::calm(&mut harness);
    assert!(
        region_rect(&harness, "Details").is_none(),
        "the list is in front"
    );
    press_on(&mut harness, "Test Graphics · ", Key::Enter);
    assert!(region_rect(&harness, "Details").is_some());
    library_support::expect(&harness, "Memory: unknown");
    let title = harness.get_by_role_and_label(Role::Heading, "Test Graphics");
    assert!(title.is_focused(), "the keyboard goes on at the details");
}

/// A run takes the kind of device its recipe names, so the page says where that is chosen, by
/// the names of the window, and neither says nor offers what a run uses.
#[test]
fn the_page_says_where_the_device_of_a_run_is_chosen_and_not_what_a_run_uses() {
    for (language, section, answer, claims) in [
        (
            Language::En,
            "Computer",
            ANSWER,
            ["for runs", "as recommended"],
        ),
        (
            Language::De,
            "Rechner",
            "Dein Rechner kann trainieren",
            ["ür Läufe", "wie empfohlen"],
        ),
    ] {
        let lab = Lab::new(scratch_folder(&format!("library-no-choice-{language:?}")));
        save_settings(&lab.scratch, |settings| settings.language = Some(language));
        let areas = Areas::standard().with(Box::new(LibraryArea::new(lab.detector.clone())));
        let mut harness = harness_with(lab.services(), areas, WIDE);
        harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
        library_support::calm(&mut harness);
        click(&mut harness, section);
        wait_for_text(&mut harness, answer);
        settle(&mut harness);

        let texts = UiTexts::new(language).unwrap();
        let (train, device) = (texts.text("area.train"), texts.text("train.device.title"));
        let sentence = match language {
            Language::En => {
                format!("You choose in {train}, under “{device}”, whether a run computes on")
            }
            Language::De => format!("rechnet, wählst du in {train} unter „{device}“."),
        };
        library_support::expect(&harness, &sentence);

        for row in ["Test CPU · ", "Test Graphics · ", "Test NPU · "] {
            click(&mut harness, row);
            for label in all_labels(&harness) {
                for claim in claims {
                    assert!(!label.contains(claim), "{row}: {label}");
                }
            }
        }
    }
}

/// The settings of the area hold at the next start too, while the computer is looked at anew:
/// another card may stand in the place of the one from before.
#[test]
fn a_setting_is_kept_across_a_restart_and_the_devices_are_not() {
    let mut lab = Lab::new(scratch_folder("library-restart"));
    let file = LibraryArea::settings_file(&home(&lab.scratch));
    let marked = |harness: &egui_kittest::Harness<'static, easylabs_gui::App>, name: &str| {
        let button = harness.get_by_role_and_label(Role::Button, name);
        button.accesskit_node().toggled() == Some(Toggled::True)
    };
    let mut harness = open_computer(&lab);
    click(&mut harness, "Settings of the library");
    assert!(marked(&harness, "Learning") && !marked(&harness, "Standard"));
    press_on(&mut harness, "Standard", Key::Enter);
    wait_for_file(&mut harness, &file, "\"standard\"");
    drop(harness);

    let mut inventory = library_support::fixed_inventory();
    inventory.graphics[0].name = "Other Graphics".to_owned();
    inventory.graphics[0].device_id = 7;
    lab.detector = std::sync::Arc::new(library_support::FixedDetector {
        inventory,
        limits: std::sync::Mutex::new(Vec::new()),
    });
    let mut harness = open_computer(&lab);
    click(&mut harness, "Settings of the library");
    assert!(marked(&harness, "Standard") && !marked(&harness, "Learning"));
    library_support::expect(&harness, "often faster with Other Graphics.");
    assert!(
        !shows(&harness, "Test Graphics"),
        "{:?}",
        all_labels(&harness)
    );
}

#[test]
fn the_time_limit_of_the_detection_is_a_setting() {
    let lab = Lab::new(scratch_folder("library-limit"));
    let file = LibraryArea::settings_file(&home(&lab.scratch));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "{\"schema_version\":1,\"limits_profile\":\"learning\",\"detect_seconds\":7,\"comfortable_percent\":80}",
    )
    .unwrap();
    let mut harness = open_computer(&lab);
    assert_eq!(
        *lab.detector.limits.lock().unwrap(),
        [Duration::from_secs(7)]
    );
    press_on(&mut harness, "Detect again", Key::Enter);
    settle(&mut harness);
    assert_eq!(
        lab.detector.limits.lock().unwrap().len(),
        2,
        "detected again on request"
    );
}

/// Without its graphics drivers a computer still has a processor and memory. One line says what
/// helps; why each driver is missing stands in a fold, in the language of the window.
#[test]
fn a_check_that_failed_says_what_happened_and_what_helps() {
    let program = || "easylabs-gui.exe".to_owned();
    let failed = |backend, error| ProbeReport {
        probe: ProbeKind::Graphics { backend },
        outcome: ProbeOutcome::Failed { error },
        elapsed_ms: 0,
    };
    let mut inventory = library_support::fixed_inventory();
    inventory.graphics.clear();
    inventory.probes = vec![
        failed(
            Backend::Vulkan,
            ProbeError::Exit {
                program: program(),
                status: "exit code: 0xc0000005".to_owned(),
                detail: String::new(),
            },
        ),
        failed(Backend::Dx12, ProbeError::Deadline { program: program() }),
    ];
    for (language, section, first, fold, sentences) in [
        (
            Language::En,
            "Computer",
            [
                "Processor Test CPU · usable",
                "Main memory: 16.0 GB",
                "If you have one, a newer driver often helps. Then click “Detect again”.",
            ],
            "Checks that did not finish",
            [
                "Check of the graphics card through Vulkan: failed (EL-DEVICES-104). The helper program “easylabs-gui.exe” ended with an error (exit code: 0xc0000005). Update the graphics driver",
                "Check of the graphics card through DirectX 12: failed (EL-DEVICES-108). The helper program “easylabs-gui.exe” did not answer in time and was stopped. Let EasyLabs look",
            ],
        ),
        (
            Language::De,
            "Rechner",
            [
                "Prozessor Test CPU · nutzbar",
                "Arbeitsspeicher: 16,0 GB",
                "Hast du eine, hilft oft ein neuer Treiber. Klicke danach auf „Neu erkennen“.",
            ],
            "Prüfungen, die nicht fertig wurden",
            [
                "Prüfung der Grafikkarte über Vulkan: gescheitert (EL-DEVICES-104). Das Hilfsprogramm „easylabs-gui.exe“ endete mit einem Fehler (exit code: 0xc0000005). Aktualisiere den Grafiktreiber",
                "Prüfung der Grafikkarte über DirectX 12: gescheitert (EL-DEVICES-108). Das Hilfsprogramm „easylabs-gui.exe“ hat nicht rechtzeitig geantwortet und wurde beendet. Lass EasyLabs",
            ],
        ),
    ] {
        let mut lab = Lab::new(scratch_folder(&format!("library-failed-{language:?}")));
        lab.detector = Arc::new(library_support::FixedDetector {
            inventory: inventory.clone(),
            limits: std::sync::Mutex::new(Vec::new()),
        });
        save_settings(&lab.scratch, |settings| settings.language = Some(language));
        let areas = Areas::standard().with(Box::new(LibraryArea::new(lab.detector.clone())));
        let mut harness = harness_with(lab.services(), areas, WIDE);
        harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
        library_support::calm(&mut harness);
        click(&mut harness, section);
        settle(&mut harness);
        let [processor, memory, hint] = first;
        for row in [processor, memory] {
            assert!(
                harness.query_by_role_and_label(Role::Button, row).is_some(),
                "{row}: {:?}",
                all_labels(&harness)
            );
        }
        library_support::expect(&harness, hint);
        assert!(!shows(&harness, "EL-DEVICES-"), "the fold is closed");
        click(&mut harness, fold);
        for sentence in sentences {
            library_support::expect(&harness, sentence);
        }
        // What the program itself says stays there for a report.
        library_support::expect(&harness, "was stopped at the time limit");
        assert!(!shows(&harness, "[missing"), "{:?}", all_labels(&harness));
    }
}

/// A detection that goes on until somebody stops it.
struct Endless;

impl Detector for Endless {
    fn detect(&self, _limit: Duration, task: &TaskContext) -> Option<Inventory> {
        while !task.is_cancelled() {
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

/// A detection that goes on for as long as the test holds it.
#[derive(Default)]
struct Held(AtomicBool);

impl Detector for Held {
    fn detect(&self, _limit: Duration, task: &TaskContext) -> Option<Inventory> {
        while self.0.load(Ordering::SeqCst) {
            if task.is_cancelled() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Some(library_support::fixed_inventory())
    }
}

/// The button is gone while the computer is looked at. Whoever pressed it with the keyboard goes on
/// there afterwards, and not at the top of the window, also if they stopped it.
#[test]
fn after_a_detection_the_keyboard_is_at_its_button_again() {
    let lab = Lab::new(scratch_folder("library-detect-keyboard"));
    save_settings(&lab.scratch, |_| {});
    let held = Arc::new(Held::default());
    let detector: Arc<dyn Detector> = held.clone();
    let areas = Areas::standard().with(Box::new(LibraryArea::new(detector)));
    let mut harness = harness_with(lab.services(), areas, WIDE);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    library_support::calm(&mut harness);
    click(&mut harness, "Computer");
    wait_for_text(&mut harness, ANSWER);
    settle(&mut harness);
    for stopped in [false, true] {
        held.0.store(true, Ordering::SeqCst);
        press_on(&mut harness, "Detect again", Key::Enter);
        wait_for_text(&mut harness, "Detecting this computer (at most 20 s)");
        let button = harness.query_by_role_and_label(Role::Button, "Detect again");
        assert!(button.is_none(), "it is gone");
        if stopped {
            // The one beside the progress stands above the one in the status bar.
            harness
                .query_all_by_role_and_label(Role::Button, "Cancel")
                .min_by(|one, other| one.rect().top().total_cmp(&other.rect().top()))
                .expect("a detection can be stopped")
                .focus();
            library_support::calm(&mut harness);
            harness.key_press(Key::Enter);
        } else {
            held.0.store(false, Ordering::SeqCst);
        }
        library_support::calm(&mut harness);
        settle(&mut harness);
        library_support::calm(&mut harness);
        let button = harness.get_by_role_and_label(Role::Button, "Detect again");
        assert!(button.is_focused(), "stopped: {stopped}");
    }
}

/// There are two buttons for it, one beside the progress and one in the status bar.
#[test]
fn a_detection_can_be_stopped_and_says_nothing_about_the_computer_then() {
    let lab = Lab::new(scratch_folder("library-stop-detecting"));
    save_settings(&lab.scratch, |_| {});
    let areas = Areas::standard().with(Box::new(LibraryArea::new(Arc::new(Endless))));
    let mut harness = harness_with(lab.services(), areas, WIDE);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    library_support::calm(&mut harness);
    for (start, button) in [("Computer", 0), ("Detect again", 1)] {
        click(&mut harness, start);
        wait_for_text(&mut harness, "Detecting this computer (at most 20 s)");
        harness
            .query_all_by_role_and_label(Role::Button, "Cancel")
            .nth(button)
            .unwrap_or_else(|| panic!("no button {button}: {:?}", all_labels(&harness)))
            .click();
        library_support::calm(&mut harness);
        settle(&mut harness);
        wait_for_text(&mut harness, "This computer has not been detected yet");
        assert!(!shows(&harness, "The detection failed"));
        assert!(!shows(&harness, ANSWER));
    }
}

#[test]
fn a_damaged_settings_file_is_named_and_left_alone() {
    let lab = Lab::new(scratch_folder("library-bad-settings"));
    let file = LibraryArea::settings_file(&home(&lab.scratch));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "{\"what\": 1}").unwrap();
    let mut harness = open_computer(&lab);
    library_support::expect(
        &harness,
        "There is a problem with the settings of the library",
    );
    library_support::expect(&harness, "The settings of the library could not be read.");
    let details = library_support::technical_details(&mut harness);
    assert!(details.contains("unknown key"), "{details}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "{\"what\": 1}",
        "the file is left as it is"
    );
}

/// Waits until the settings file of the area holds `text`.
#[track_caller]
fn wait_for_file(
    harness: &mut egui_kittest::Harness<'static, easylabs_gui::App>,
    file: &std::path::Path,
    text: &str,
) {
    let started = std::time::Instant::now();
    loop {
        settle(harness);
        if std::fs::read_to_string(file).is_ok_and(|saved| saved.contains(text)) {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the settings file never held {text}: {:?}",
            std::fs::read_to_string(file)
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_bounds_follow_a_profile_and_free_needs_a_confirmation_first() {
    let lab = Lab::new(scratch_folder("library-profile"));
    let file = LibraryArea::settings_file(&home(&lab.scratch));
    let mut harness = open_computer(&lab);
    click(&mut harness, "Settings of the library");
    press_on(&mut harness, "Standard", Key::Enter);
    wait_for_file(&mut harness, &file, "\"standard\"");

    harness.get_by_label("Free").scroll_to_me();
    library_support::calm(&mut harness);
    harness.get_by_label("Free").click();
    library_support::calm(&mut harness);
    settle(&mut harness);
    // The question stays until it is answered, and nothing is saved before.
    for _ in 0..3 {
        library_support::calm(&mut harness);
        library_support::expect(&harness, "I understand: with “Free”");
    }
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("\"standard\""),
        "Free is not saved before it is confirmed"
    );
    click(&mut harness, "I understand: with “Free”");
    wait_for_file(&mut harness, &file, "\"free\"");
    assert!(!shows(&harness, "I understand: with “Free”"));

    drop(harness);
    let mut harness = open_computer(&lab);
    click(&mut harness, "Settings of the library");
    assert!(
        !shows(&harness, "I understand: with “Free”"),
        "a confirmed Free is not asked about again"
    );
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"free\""));
}

/// Without graphics that can be used the answer speaks of the processor. A check of the graphics
/// did not finish, so a line says what helps, and there is no choice of a device to speak of.
#[test]
fn without_usable_graphics_the_answer_is_the_processor() {
    let mut lab = Lab::new(scratch_folder("library-processor-only"));
    let mut inventory = library_support::fixed_inventory();
    inventory.graphics.clear();
    lab.detector = std::sync::Arc::new(library_support::FixedDetector {
        inventory,
        limits: std::sync::Mutex::new(Vec::new()),
    });
    let harness = open_computer(&lab);
    library_support::expect(&harness, "Your computer can train, with the processor.");
    assert!(!shows(&harness, "often faster with"));
    library_support::expect(&harness, "The search for a graphics card did not finish.");
    assert!(!shows(&harness, "You choose in Train"));
    harness.get_by_role_and_label(Role::Heading, "Processor Test CPU");
}
