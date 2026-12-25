//! The part "Other machines" of the settings: a machine is entered, checked, changed and
//! removed with the keyboard and the pointer, and nothing connects before "Check".

mod common;

use common::{WIDE, fake_core, harness, press, scratch_folder, services, wait_until_idle};
use easylabs_gui::{App, FileDialogs};
use easylabs_i18n::Language;
use easylabs_workbench::{
    CoreFailure, CoreMethod, FakeCore, FakeMachines, MachineCard, MachineConnection, MachineFacts,
    MachineInfo,
};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A window in which the form of a machine does not fit at once.
const LOW: Vec2 = vec2(900.0, 520.0);

fn facts() -> MachineFacts {
    MachineFacts {
        system: "Linux".to_owned(),
        architecture: "x86_64".to_owned(),
        memory_mib: 32 * 1024,
        cards: vec![MachineCard {
            name: "Card 9".to_owned(),
            memory_mib: 24 * 1024,
        }],
        silent_driver: false,
    }
}

fn attic() -> MachineConnection {
    MachineConnection {
        name: "Attic".to_owned(),
        host: "lab.example".to_owned(),
        port: MachineConnection::SSH_PORT,
        user: "anna".to_owned(),
        key_file: None,
        folder: MachineConnection::usual_folder("anna"),
    }
}

/// The settings open over a core with `machines`.
fn settings(test: &str, machines: Vec<MachineInfo>) -> (Harness<'static, App>, Arc<FakeCore>) {
    settings_in(WIDE, test, machines)
}

/// [`settings`] in a window of `size`.
fn settings_in(
    size: Vec2,
    test: &str,
    machines: Vec<MachineInfo>,
) -> (Harness<'static, App>, Arc<FakeCore>) {
    let core = fake_core(Duration::ZERO);
    core.fake_machines(|set| {
        *set = FakeMachines {
            machines: Some(machines),
            facts: Some(facts()),
            ..FakeMachines::default()
        }
    });
    let scratch = scratch_folder(test);
    common::save_settings(&scratch, |_| {});
    let mut harness = harness(services(Arc::clone(&core), &scratch), size);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    // The part about other machines stands among all settings.
    click(&mut harness, "Show all settings");
    (harness, core)
}

fn shows(harness: &Harness<'_, App>, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

#[track_caller]
fn expect(harness: &Harness<'_, App>, text: &str) {
    assert!(shows(harness, text), "nothing shows “{text}”");
}

#[track_caller]
fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, label).click();
    wait_until_idle(harness);
}

#[track_caller]
fn fill(harness: &mut Harness<'_, App>, field: &str, text: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, field)
        .scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, field)
        .focus();
    harness.run();
    harness.event(Event::Text(text.to_owned()));
    harness.run();
}

#[test]
fn a_machine_is_entered_and_checked_before_it_computes() {
    let (mut harness, core) = settings("machines-enter", Vec::new());
    expect(&harness, "No machine is entered yet.");
    click(&mut harness, "Add a machine");
    // The first field has the focus: typing goes there.
    harness.event(Event::Text("Attic".to_owned()));
    harness.run();
    fill(&mut harness, "Address", "lab.example");
    fill(&mut harness, "Account on the machine", "anna");
    click(&mut harness, "Save");
    let entered = core.fake_machines(|set| set.machines.clone()).unwrap();
    assert_eq!(entered.len(), 1);
    assert_eq!(entered[0].connection, attic());
    expect(&harness, "Not checked yet.");
    assert_eq!(core.calls(CoreMethod::CheckMachine), 0, "nothing connected");

    click(&mut harness, "Check Attic: connects to the machine");
    assert_eq!(core.calls(CoreMethod::CheckMachine), 1);
    expect(
        &harness,
        "Can compute runs: Linux, x86_64, 32.0 GB memory, Card 9 with 24.0 GB",
    );
}

/// A machine can have a card nobody can use because its driver is broken. "No graphics card"
/// alone would be a riddle then.
#[test]
fn a_machine_whose_driver_does_not_answer_says_so_and_computes_without_a_card() {
    let machine = |silent_driver| MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: attic(),
        facts: Some(MachineFacts {
            cards: Vec::new(),
            silent_driver,
            ..facts()
        }),
    };
    let sentence = "The NVIDIA driver there does not answer or finds no card";
    let (harness, _) = settings("machines-silent-driver", vec![machine(true)]);
    expect(&harness, "Can compute runs");
    expect(&harness, "no graphics card");
    expect(&harness, sentence);
    let (harness, _) = settings("machines-no-driver", vec![machine(false)]);
    expect(&harness, "no graphics card");
    assert!(!shows(&harness, sentence));
}

#[test]
fn what_is_missing_says_so_and_nothing_is_saved() {
    let (mut harness, core) = settings("machines-missing", Vec::new());
    click(&mut harness, "Add a machine");
    fill(&mut harness, "SSH port", "99999");
    expect(&harness, "A port is a whole number from 1 to 65535.");
    assert!(!shows(&harness, "This is needed to reach the machine."));
    click(&mut harness, "Save");
    expect(&harness, "This is needed to reach the machine.");
    assert_eq!(core.calls(CoreMethod::AddMachine), 0);
    click(&mut harness, "Cancel");
    assert!(!shows(&harness, "A new machine"));
}

/// Fails unless all of `rect` is seen in the settings: below their head and above their lower edge.
#[track_caller]
fn assert_seen(harness: &Harness<'_, App>, what: &str, rect: Rect) {
    let window = harness.get_by_role_and_label(Role::Window, "Settings");
    let head = window.get_by_role_and_label(Role::Button, "Close").rect();
    let window = window.rect();
    assert!(
        rect.top() >= head.bottom() && rect.bottom() <= window.bottom(),
        "{what} at {rect:?} is out of sight in {window:?}"
    );
}

/// "Save" stands below six fields, so in a low window the one it stops at is out of sight. A press
/// that seems to do nothing leaves a person without a way on.
#[test]
fn the_field_that_stops_the_saving_comes_into_view_with_the_keyboard() {
    let (mut harness, core) = settings_in(LOW, "machines-missing-low", Vec::new());
    click(&mut harness, "Add a machine");
    click(&mut harness, "Save");
    let name = harness.get_by_role_and_label(Role::TextInput, "Name of the machine");
    assert!(
        name.accesskit_node().is_focused(),
        "the name can be typed at once"
    );
    assert_seen(&harness, "the name", name.rect());
    harness.event(Event::Text("Attic".to_owned()));
    harness.run();
    fill(&mut harness, "Address", "lab.example");
    fill(&mut harness, "Account on the machine", "anna");
    fill(&mut harness, "SSH port", "ssh");
    click(&mut harness, "Save");
    let port = harness.get_by_role_and_label(Role::TextInput, "SSH port");
    assert!(
        port.accesskit_node().is_focused(),
        "the port can be typed at once"
    );
    assert_seen(&harness, "the port", port.rect());
    assert_eq!(core.calls(CoreMethod::AddMachine), 0);
}

/// Why a machine was not saved stands where the person is: at "Save", not above the machines.
#[test]
fn why_a_machine_was_not_saved_stands_at_the_button() {
    let machine = MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: attic(),
        facts: None,
    };
    let (mut harness, core) = settings_in(LOW, "machines-same-name", vec![machine]);
    click(&mut harness, "Add a machine");
    harness.event(Event::Text("Attic".to_owned()));
    harness.run();
    fill(&mut harness, "Address", "other.example");
    fill(&mut harness, "Account on the machine", "anna");
    press_held(&mut harness, &core, "Save", CoreMethod::AddMachine);
    let reason = harness.get_by_role_and_label(Role::Group, "Attic was not saved");
    assert_seen(&harness, "the reason", reason.rect());
    let save = harness.get_by_role_and_label(Role::Button, "Save");
    assert_seen(&harness, "“Save”", save.rect());
    assert!(
        save.accesskit_node().is_focused(),
        "the keyboard is at “Save” again"
    );

    // What went wrong with this machine is not said of another one.
    click(&mut harness, "Change Attic");
    let reason = harness.query_by_role_and_label(Role::Group, "Attic was not saved");
    assert!(reason.is_none(), "the reason went with its form");
}

/// While a machine is checked, the progress stands in the place of its buttons.
#[test]
fn after_a_check_the_keyboard_is_at_the_machine_again() {
    let machine = MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: attic(),
        facts: None,
    };
    let (mut harness, core) = settings("machines-check-keys", vec![machine]);
    let check = "Check Attic: connects to the machine";
    press_held(&mut harness, &core, check, CoreMethod::CheckMachine);
    expect(&harness, "Can compute runs");
    let check = harness.get_by_role_and_label(Role::Button, check);
    assert!(check.accesskit_node().is_focused());
}

/// Presses the button `label` with Enter and lets the core answer `method` only after a few
/// frames, as it is with a real machine.
#[track_caller]
fn press_held(harness: &mut Harness<'_, App>, core: &FakeCore, label: &str, method: CoreMethod) {
    let button = harness.get_by_role_and_label(Role::Button, label);
    button.scroll_to_me();
    harness.run();
    let button = harness.get_by_role_and_label(Role::Button, label);
    button.focus();
    harness.run();
    core.hold(method);
    harness.key_press(Key::Enter);
    harness.run_steps(4);
    core.release(method);
    wait_until_idle(harness);
}

#[test]
fn a_machine_that_is_not_reached_says_why_and_can_be_tried_again() {
    let machine = MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: attic(),
        facts: None,
    };
    let (mut harness, core) = settings("machines-check-fails", vec![machine]);
    let failure = CoreFailure::other("EL-REMOTE-116", "the machine is no Linux machine");
    core.set_failure(CoreMethod::CheckMachine, Some(failure));
    click(&mut harness, "Check Attic: connects to the machine");
    expect(&harness, "Attic cannot compute runs yet");
    expect(&harness, "Not checked yet.");
    core.set_failure(CoreMethod::CheckMachine, None);
    click(&mut harness, "Check Attic: connects to the machine");
    assert!(!shows(&harness, "Attic cannot compute runs yet"));
    expect(&harness, "Can compute runs");
}

#[test]
fn removing_a_machine_asks_first() {
    let machine = MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: attic(),
        facts: Some(facts()),
    };
    let (mut harness, core) = settings("machines-remove", vec![machine]);
    click(&mut harness, "Remove Attic");
    expect(&harness, "Remove Attic from the settings?");
    // The careful answer has the focus.
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert_eq!(core.calls(CoreMethod::RemoveMachine), 0);
    assert!(!shows(&harness, "Remove Attic from the settings?"));
    click(&mut harness, "Remove Attic");
    click(&mut harness, "Remove Attic");
    assert_eq!(core.calls(CoreMethod::RemoveMachine), 1);
    expect(&harness, "No machine is entered yet.");
}

#[test]
fn a_changed_machine_keeps_its_name_and_has_to_be_checked_again() {
    let machine = MachineInfo {
        id: "id-of-Attic".to_owned(),
        connection: attic(),
        facts: Some(facts()),
    };
    let (mut harness, core) = settings("machines-change", vec![machine]);
    click(&mut harness, "Change Attic");
    assert!(!shows(&harness, "Name of the machine"));
    fill(&mut harness, "SSH port", "2222");
    click(&mut harness, "Save");
    let changed = core.fake_machines(|set| set.machines.clone()).unwrap();
    let expected = MachineConnection {
        port: 2222,
        ..attic()
    };
    assert_eq!(changed[0].connection, expected);
    expect(&harness, "Not checked yet.");
}

#[test]
fn a_core_without_machines_shows_no_part_for_them() {
    let core = fake_core(Duration::ZERO);
    let scratch = scratch_folder("machines-none");
    common::save_settings(&scratch, |_| {});
    let mut harness = harness(services(core, &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    click(&mut harness, "Show all settings");
    assert!(!shows(&harness, "Other machines"));
}

/// The names and endings of the filters of a file dialog.
type Filters = Vec<(String, Vec<String>)>;

/// File dialogs that write down the filters they were asked with.
#[derive(Default)]
struct Asked(Mutex<Vec<Filters>>);

impl FileDialogs for Asked {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }

    fn pick_file(&self, _title: &str, filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        let filters = filters.iter().map(|(name, endings)| {
            let endings = endings.iter().map(|ending| (*ending).to_owned());
            ((*name).to_owned(), endings.collect())
        });
        self.0.lock().unwrap().push(filters.collect());
        None
    }
}

/// Without a filter the dialog of Windows calls its only choice "All Files" in every language.
#[test]
fn the_dialog_for_the_key_file_offers_all_files_in_the_language_of_the_window() {
    for (test, language, every, add, choose, all) in [
        (
            "machines-key-en",
            Language::En,
            "Show all settings",
            "Add a machine",
            "Choose the key file…",
            "All files",
        ),
        (
            "machines-key-de",
            Language::De,
            "Alle Einstellungen zeigen",
            "Maschine hinzufügen",
            "Schlüsseldatei wählen …",
            "Alle Dateien",
        ),
    ] {
        let core = fake_core(Duration::ZERO);
        core.fake_machines(|set| set.machines = Some(Vec::new()));
        let scratch = scratch_folder(test);
        common::save_settings(&scratch, |settings| settings.language = Some(language));
        let asked = Arc::new(Asked::default());
        let services = services(core, &scratch).with_files(asked.clone());
        let mut harness = harness(services, WIDE);
        press(&mut harness, Modifiers::CTRL, Key::Comma);
        click(&mut harness, every);
        click(&mut harness, add);
        click(&mut harness, choose);
        wait_until_idle(&mut harness);
        assert_eq!(
            *asked.0.lock().unwrap(),
            [vec![(all.to_owned(), vec!["*".to_owned()])]]
        );
    }
}
