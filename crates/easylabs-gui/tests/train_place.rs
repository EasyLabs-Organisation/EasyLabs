//! A run on another machine in the area Train: the choice in the recipe with what is sent, how
//! the run is followed, let go of and connected to again, and closing the window meanwhile.

mod common;
mod pictures_support;
mod train_support;

use common::wait_until_idle;
use easylabs_gui::UiTexts;
use easylabs_gui::areas::RunPhase;
use easylabs_i18n::{Language, Translator};
use easylabs_ir::{Event, SafetyProfile};
use easylabs_workbench::{
    CoreFailure, CoreMethod, FakeMachines, JobEnd, JobMessage, LeftThere, MachineCard,
    MachineConnection, MachineFacts, MachineInfo, MachineNews, MachineReport, MachineUse, RunId,
    RunPlace, SentFile, SentKind,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand};
use egui_kittest::kittest::Queryable as _;
use egui_kittest::{Node, SnapshotResults};
use pictures_support::{
    LOOKS, Look, NOWHERE, SIZES, assert_every_control_named, assert_inside, assert_no_raw_texts,
    resize, snap,
};
use std::path::Path;
use std::time::Duration;
use train_support::{Lab, Setup, interrupted, standard, started, step, unfolded_lab as lab};

/// How the radio button of the machine is named.
const ATTIC: &str = "Attic at anna@lab.example";

fn machine(name: &str, checked: bool) -> MachineInfo {
    MachineInfo {
        id: format!("id-of-{name}"),
        connection: MachineConnection {
            name: name.to_owned(),
            host: "lab.example".to_owned(),
            port: MachineConnection::SSH_PORT,
            user: "anna".to_owned(),
            key_file: None,
            folder: MachineConnection::usual_folder("anna"),
        },
        facts: checked.then(|| MachineFacts {
            system: "Linux".to_owned(),
            architecture: "x86_64".to_owned(),
            memory_mib: 32 * 1024,
            cards: vec![MachineCard {
                name: "Card 9".to_owned(),
                memory_mib: 24 * 1024,
            }],
            silent_driver: false,
        }),
    }
}

fn file(kind: SentKind, file: &str, bytes: u64) -> SentFile {
    SentFile {
        kind,
        file: file.to_owned(),
        bytes,
    }
}

fn machines() -> FakeMachines {
    FakeMachines {
        machines: Some(vec![machine("Attic", true), machine("Cellar", false)]),
        files: Some(vec![
            file(SentKind::Worker, "", 40 * 1024 * 1024),
            file(SentKind::Run, "recipes/train.json", 1024),
            file(SentKind::Data, "data/tiny.json", 512),
            file(SentKind::Data, "data/tiny.bin", 3 * 1024),
        ]),
        ..FakeMachines::default()
    }
}

fn with_machines() -> Setup {
    Setup {
        core: Some(Box::new(|builder| builder.fake_machines(machines()))),
        ..Setup::default()
    }
}

#[track_caller]
fn choose(lab: &mut Lab, radio: &str) {
    lab.harness
        .get_by_role_and_label(Role::RadioButton, radio)
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::RadioButton, radio)
        .click();
    wait_until_idle(&mut lab.harness);
}

fn news(news: MachineNews) -> JobMessage {
    JobMessage::Machine(MachineReport::News(news))
}

/// Starts a run on "Attic" that has done two steps.
fn on_attic(test: &str) -> Lab {
    let mut lab = lab(test, with_machines(), standard);
    choose(&mut lab, ATTIC);
    lab.click("Start training");
    lab.send(
        0,
        vec![
            news(MachineNews::Computing),
            started("run-1", 0),
            step(1, 2.0),
            step(2, 1.5),
        ],
    );
    lab
}

#[test]
fn a_run_computes_here_unless_another_machine_is_chosen() {
    let mut lab = lab("place-here", with_machines(), standard);
    lab.expect("Where to compute");
    lab.click("Start training");
    assert_eq!(lab.calls().starts.len(), 1);
    assert!(lab.calls().machines.is_empty());
    assert_eq!(lab.source.core.calls(CoreMethod::FilesToSend), 0);
}

/// The machines stand among all settings only; the way there from here shows them all the same.
#[test]
fn setting_up_machines_from_here_shows_them_without_a_further_click() {
    let mut lab = lab("place-set-up", with_machines(), standard);
    assert!(!lab.shows("Other machines"));
    lab.click("Set up machines…");
    lab.expect("Other machines");
}

#[test]
fn a_core_without_machines_offers_no_choice() {
    let lab = lab("place-none", Setup::default(), standard);
    assert!(!lab.shows("Where to compute"));
}

#[test]
fn the_window_says_what_is_sent_and_where_to_before_the_start() {
    let mut lab = lab("place-sends", with_machines(), standard);
    choose(&mut lab, ATTIC);
    lab.expect("More settings: on Attic");
    lab.expect("The start sends 4 files (40.0 MB) to Attic at anna@lab.example.");
    lab.expect("The part of EasyLabs that computes there: 40.0 MB");
    lab.expect("Recipe, graph and blocks: 1 file, 1.0 KB");
    lab.expect("The dataset: 2 files, 3.5 KB");
    lab.expect("Nothing is sent and nothing connects before you start.");
    lab.expect("the limits, checksums and names of the run");
    assert!(lab.calls().starts.is_empty());
    lab.click("Start training");
    assert_eq!(lab.calls().machines, ["Attic"]);
    // The start says what was shown, so that nothing else is sent.
    let calls = lab.calls();
    assert_eq!(calls.agreed[0].files.len(), 4);
    assert_eq!(calls.agreed[0].connection, "id-of-Attic");
}

#[test]
fn a_machine_that_was_not_checked_cannot_be_chosen() {
    let mut lab = lab("place-unchecked", with_machines(), standard);
    choose(&mut lab, "Cellar at anna@lab.example");
    lab.click("Start training");
    assert!(lab.calls().machines.is_empty(), "the run computes here");
}

#[test]
fn a_start_waits_until_it_is_known_what_it_sends() {
    let mut lab = lab("place-unknown", with_machines(), standard);
    let failure = CoreFailure::other("EL-REMOTE-117", "the program for other machines is missing");
    lab.source
        .core
        .set_failure(CoreMethod::FilesToSend, Some(failure));
    choose(&mut lab, ATTIC);
    lab.expect("It is not known what the start would send");
    common::press(&mut lab.harness, egui::Modifiers::CTRL, egui::Key::Enter);
    assert!(lab.calls().starts.is_empty());
    lab.source.core.set_failure(CoreMethod::FilesToSend, None);
    lab.click("Look it up again");
    lab.click("Start training");
    assert_eq!(lab.calls().machines, ["Attic"]);
}

#[test]
fn the_free_profile_is_confirmed_for_the_other_machine() {
    let setup = Setup {
        profile: SafetyProfile::Free,
        ..with_machines()
    };
    let mut lab = lab("place-free", setup, standard);
    choose(&mut lab, ATTIC);
    lab.click("Start training");
    lab.expect("This run computes on Attic.");
    assert!(lab.calls().machines.is_empty());
    lab.click("Yes, train without limits");
    assert_eq!(lab.calls().machines, ["Attic"]);
    assert!(lab.calls().starts[0].1.is_some());
}

#[test]
fn the_window_says_what_the_machine_does_and_uses() {
    let mut lab = on_attic("place-news");
    lab.expect("Computing on Attic, connected.");
    lab.expect("run-1 · running · on Attic");
    let uses = MachineUse {
        cpu_percent: Some(80),
        memory_used_mib: 2048,
        memory_total_mib: 32 * 1024,
        cards_used_mib: 0,
        cards_total_mib: 0,
        cards_percent: None,
    };
    lab.send(0, vec![JobMessage::Machine(MachineReport::Use(uses))]);
    lab.expect("processor 80 % · memory 2.0 GB of 32.0 GB");
    lab.send(0, vec![news(MachineNews::Reconnecting { attempt: 2 })]);
    lab.expect("it may be going on there. Connecting again, attempt 2.");
    // While the connection is gone, silence of the run means nothing.
    lab.clock.advance(3_600_000);
    lab.harness.run();
    assert!(!lab.shows("No sign of life from the run"));
}

#[test]
fn a_run_that_is_let_go_of_goes_on_there_and_is_connected_to_again() {
    let mut lab = on_attic("place-let-go");
    lab.click("Disconnect, keep computing");
    assert_eq!(lab.calls().leaves.len(), 1);
    assert!(lab.calls().cancels.is_empty(), "the run was not stopped");
    lab.expect("There is no connection to the run on the other machine");
    lab.expect("run-1 · without a connection · on Attic");
    lab.expect("This run may still be computing on Attic.");
    assert!(!lab.shows("The run stopped with an error"));

    lab.click("Connect to run-1");
    assert_eq!(lab.calls().reconnects, [RunId::new("run-1")]);
    assert!(lab.calls().resumes.is_empty());
    lab.send(
        1,
        vec![
            news(MachineNews::Computing),
            step(3, 1.0),
            JobMessage::Event(Event::Finished { step: 3, loss: 1.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    wait_until_idle(&mut lab.harness);
    lab.expect(" to 1.000");
}

/// The area Train with "run-0" in the list, which went on without a connection on "Attic". It is
/// not on screen: a newer run stands there.
fn listed_on_attic(test: &str) -> Lab {
    let lab = lab(test, with_machines(), |core, recipe| {
        let (mut there, log) = interrupted("run-0", 40);
        there.resumable = false;
        there.place = Some(RunPlace {
            machine: Some("Attic".to_owned()),
            left: LeftThere::Run,
        });
        let (newer, newer_log) = interrupted("run-new", 3);
        standard(core, recipe)
            .with_run(there, log, Some(200))
            .with_run(newer, newer_log, Some(10))
    });
    lab.expect("Run run-new: ");
    assert!(!lab.shows("Run run-0: "));
    lab
}

/// Connected to from the list, as after a night, with nothing of the run on screen: the window
/// knows how many steps it has in all and what came before.
#[test]
fn a_run_connected_to_from_the_list_goes_on_from_what_is_here_of_it() {
    let mut lab = listed_on_attic("place-from-list");
    lab.click("Connect to run-0");
    lab.send(0, vec![news(MachineNews::Computing), step(41, 0.5)]);
    lab.expect("Step 41 of 200");
    lab.expect("Loss 0.5000, ");
    lab.expect("At the start it was 2.000");
}

/// The connection can stand before the log here is read to its end. What the machine reports
/// waits for that, so that nothing of either is lost.
#[test]
fn what_a_machine_reports_is_shown_after_what_is_here_of_the_run() {
    let mut lab = listed_on_attic("place-log-first");
    lab.source.hold_logs();
    lab.harness
        .get_by_role_and_label(Role::Button, "Connect to run-0")
        .click();
    let since = std::time::Instant::now();
    while lab.source.jobs() == 0 {
        assert!(since.elapsed() < common::PATIENCE, "nothing was connected");
        lab.harness.step();
        std::thread::sleep(Duration::from_millis(1));
    }
    lab.source.send(0, news(MachineNews::Computing));
    lab.source.send(0, step(41, 0.5));
    lab.harness.step();
    lab.harness.step();
    assert!(!lab.shows("Step 41"));
    lab.source.let_logs_go();
    wait_until_idle(&mut lab.harness);
    lab.expect("Step 41 of 200");
    lab.expect("Loss 0.5000, ");
    lab.expect("At the start it was 2.000");
}

/// The run failed on this computer, and its newest checkpoint may be on the machine only. The
/// window offers to continue it after connecting, not before, and does not take another run for
/// it that could go on.
#[test]
fn a_run_with_files_on_a_machine_is_connected_to_before_it_goes_on() {
    let mut lab = lab("place-files", with_machines(), |core, recipe| {
        let (mut there, mut log) = interrupted("run-0", 40);
        there.phase = RunPhase::Failed;
        there.resumable = false;
        there.place = Some(RunPlace {
            machine: Some("Attic".to_owned()),
            left: LeftThere::Files,
        });
        log.events.push(Event::Failed {
            step: 40,
            code: "EL-REMOTE-053".to_owned(),
            message: "the disk is full".to_owned(),
        });
        let (other, other_log) = interrupted("run-1", 5);
        standard(core, recipe)
            .with_run(there, log, Some(200))
            .with_run(other, other_log, Some(10))
    });
    lab.harness
        .get_by_label_contains("run-0 · failed · files are still elsewhere")
        .click();
    wait_until_idle(&mut lab.harness);
    lab.expect("Files of this run may still lie on Attic.");
    lab.expect("Connect to it first, or go on without the machine.");
    assert!(!lab.shows("Continue from the checkpoint"));
    let resume = lab
        .harness
        .query_by_role_and_label(Role::Button, "Continue");
    assert!(resume.is_none(), "the core refuses to continue it now");

    common::press(&mut lab.harness, egui::Modifiers::CTRL, egui::Key::K);
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text("Resume run");
    lab.harness.run();
    common::press(&mut lab.harness, egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(lab.calls().reconnects, [RunId::new("run-0")]);
    assert!(lab.calls().resumes.is_empty(), "no other run goes on");
}

/// The run was stopped on the machine, which has more of it. What comes after connecting goes on
/// in the view, and the end is the one the machine reports.
#[test]
fn what_a_machine_has_of_a_run_that_failed_here_is_shown_after_connecting() {
    let mut lab = on_attic("place-after-failure");
    let failure = CoreFailure::other("EL-REMOTE-053", "a file arrived damaged");
    lab.send(
        0,
        vec![
            JobMessage::Event(Event::Failed {
                step: 2,
                code: failure.code.clone(),
                message: failure.message.clone(),
            }),
            JobMessage::Ended(JobEnd::Failed(failure)),
        ],
    );
    wait_until_idle(&mut lab.harness);
    lab.expect("The run stopped with an error");
    lab.click("Connect to run-1");
    lab.send(1, vec![news(MachineNews::Computing), step(3, 1.0)]);
    lab.expect("Step 3 of 100");
    lab.expect("Loss 1.000, ");
    lab.send(
        1,
        vec![
            JobMessage::Event(Event::Finished { step: 3, loss: 1.0 }),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    wait_until_idle(&mut lab.harness);
    lab.expect(" to 1.000");
    assert!(!lab.shows("The run stopped with an error"));
}

/// The machine has another connection now than when the run was sent there. Whether it is still
/// the same machine only the user knows. Nothing connects before the answer, the careful one has
/// the focus, and it says what else helps.
#[test]
fn a_machine_with_another_connection_is_asked_about_before_it_is_connected_to() {
    let mut lab = on_attic("place-same-machine");
    lab.source.goes_on(0, "the connection to \"Attic\" is gone");
    wait_until_idle(&mut lab.harness);
    lab.source.move_machines();
    let question = "Is Attic still the same machine?";
    lab.click("Connect to run-1");
    lab.expect(question);
    lab.expect("run-1 was sent there over another connection.");
    lab.expect("If it is not there, nothing changes, here or there.");
    assert!(!lab.shows("The run could not be connected to"));
    common::press(&mut lab.harness, egui::Modifiers::NONE, egui::Key::Enter);
    assert!(!lab.shows(question));
    assert_eq!(lab.source.jobs(), 1, "nothing was connected to");
    lab.expect("The run could not be connected to");
    let said = Translator::builtin(Language::En).unwrap();
    lab.expect(&said.explain("EL-CORE-185", &[]).fix);

    lab.click("Connect to run-1");
    lab.click("Yes, the same machine");
    assert!(!lab.shows(question));
    assert_eq!(lab.calls().reconnects, [RunId::new("run-1")]);
    assert_eq!(lab.calls().same_machine, [RunId::new("run-1")]);
    lab.send(1, vec![news(MachineNews::Computing), step(3, 1.0)]);
    lab.expect("Step 3 of 100");
    lab.expect("Loss 1.000, ");
}

/// The area Train with the finished run "run-0" on screen, whose files are still on "Attic".
fn finished_with_files(test: &str) -> Lab {
    let mut lab = lab(test, with_machines(), |core, recipe| {
        let (mut done, mut log) = interrupted("run-0", 40);
        done.phase = RunPhase::Finished;
        done.resumable = false;
        done.place = Some(RunPlace {
            machine: Some("Attic".to_owned()),
            left: LeftThere::Files,
        });
        log.events.push(Event::Finished {
            step: 40,
            loss: 1.0,
        });
        standard(core, recipe).with_run(done, log, Some(40))
    });
    lab.harness
        .get_by_label_contains("run-0 · finished · files are still elsewhere")
        .click();
    wait_until_idle(&mut lab.harness);
    lab
}

/// Connecting to a finished run whose files stayed on its machine only removes them. The window
/// says so, and not that the run has just finished.
#[test]
fn removing_what_a_finished_run_left_there_is_not_called_finishing_it() {
    let mut lab = finished_with_files("place-cleared");
    lab.click("Connect to run-0");
    lab.send(
        0,
        vec![
            news(MachineNews::Clearing),
            JobMessage::Ended(JobEnd::Finished),
        ],
    );
    wait_until_idle(&mut lab.harness);
    lab.expect("What was left of the run run-0 on the other machine is removed.");
}

/// The folder of a finished run is not on its machine, so nothing was removed there. That is no
/// failure of the run, and the window does not call it one.
#[test]
fn a_finished_run_whose_folder_is_missing_there_did_not_fail() {
    let mut lab = finished_with_files("place-not-cleared");
    lab.click("Connect to run-0");
    let failure = CoreFailure::other("EL-REMOTE-123", "the folder of the run is not there");
    lab.send(
        0,
        vec![
            news(MachineNews::Clearing),
            JobMessage::Ended(JobEnd::Failed(failure)),
        ],
    );
    wait_until_idle(&mut lab.harness);
    lab.expect("Connecting to the run run-0 ended with the error EL-REMOTE-123.");
    lab.expect("The run could not be connected to");
    let said = Translator::builtin(Language::En).unwrap();
    lab.expect(&said.explain("EL-REMOTE-123", &[]).what);
    assert!(!lab.shows("The run stopped with an error"));
    assert!(!lab.shows("Run run-0 stopped with the error"));
    lab.expect("Go on without the machine…");
}

#[test]
fn a_run_is_given_up_only_after_the_window_said_what_can_be_lost() {
    let mut lab = on_attic("place-give-up");
    lab.source.goes_on(0, "the connection to \"Attic\" is gone");
    wait_until_idle(&mut lab.harness);
    lab.click("Go on without the machine…");
    lab.expect("Everything of it that EasyLabs has not fetched is lost for this project.");
    lab.expect("If it is still computing on Attic, it goes on");
    assert!(lab.calls().given_up.is_empty());
    lab.click("Keep the run there");
    assert!(lab.calls().given_up.is_empty());
    lab.click("Go on without the machine…");
    lab.click("Go on without it");
    wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().given_up, [RunId::new("run-1")]);
    assert!(
        lab.calls().reconnects.is_empty(),
        "nothing was connected to"
    );
    lab.expect("easylabs-run-1-part1-6f");
    assert!(!lab.shows("Go on without the machine…"));
}

/// The core cannot read which machine the run is on. The window says so and does not offer to
/// continue the run, which can be connected to and given up like any other.
#[test]
fn a_run_on_a_machine_nobody_can_name_is_connected_to_or_given_up() {
    let mut lab = lab("place-unknown-machine", with_machines(), |core, recipe| {
        let (mut there, log) = interrupted("run-0", 40);
        there.resumable = false;
        there.place = Some(RunPlace {
            machine: None,
            left: LeftThere::Run,
        });
        standard(core, recipe).with_run(there, log, Some(200))
    });
    lab.harness
        .get_by_label_contains("run-0 · without a connection · on an unknown machine")
        .click();
    wait_until_idle(&mut lab.harness);
    lab.expect("the note about it cannot be read");
    assert!(!lab.shows("Continue from the checkpoint"));
    lab.expect("Connect to run-0");
    lab.click("Go on without the machine…");
    lab.expect("If it is still computing on an unknown machine, it goes on");
    lab.click("Go on without it");
    wait_until_idle(&mut lab.harness);
    assert_eq!(lab.calls().given_up, [RunId::new("run-0")]);
    lab.expect("EasyLabs no longer looks for this run on an unknown machine.");
}

#[test]
fn a_connection_that_is_gone_for_good_is_no_failure_of_the_run() {
    let mut lab = on_attic("place-lost");
    lab.source.goes_on(0, "the connection to \"Attic\" is gone");
    wait_until_idle(&mut lab.harness);
    lab.expect("There is no connection to the run on the other machine");
    lab.expect("It may still be computing there.");
    assert!(lab.calls().leaves.is_empty());
}

/// The machine answered, and the folder of the run is not there. What always stands with a
/// missing connection names the network first, so what lies behind it is explained below, in the
/// language of the window.
#[test]
fn why_there_is_no_connection_is_explained_in_the_language_of_the_window() {
    for language in [Language::En, Language::De] {
        let said = Translator::builtin(language).unwrap();
        let setup = Setup {
            language,
            ..with_machines()
        };
        let mut lab = lab(&format!("place-cause-{language:?}"), setup, standard);
        choose(&mut lab, attic_in(language));
        lab.click(&said.text("train.recipe.start"));
        lab.source
            .goes_on_because(0, "the folder is not there", Some("EL-REMOTE-121"));
        wait_until_idle(&mut lab.harness);
        lab.expect(&said.text("train_place.goes_on"));
        let behind = said.explain("EL-REMOTE-121", &[]);
        lab.expect(&behind.what);
        lab.expect(&behind.fix);
        // The card above has details as well: how the machine put it.
        let (card, details) = (
            said.text("train_place.cause"),
            said.text("error_part.details"),
        );
        details_in(&lab, &card, &details).scroll_to_me();
        lab.harness.run();
        details_in(&lab, &card, &details).click();
        wait_until_idle(&mut lab.harness);
        lab.expect(&behind.why);
    }
}

/// The line `details` that folds the details of the card `title` away.
#[track_caller]
fn details_in<'a>(lab: &'a Lab, title: &'a str, details: &'a str) -> Node<'a> {
    lab.harness
        .get_by_role_and_label(Role::Group, title)
        .get_by_role_and_label(Role::DisclosureTriangle, details)
}

#[test]
fn closing_the_window_lets_go_of_the_run_and_does_not_stop_it() {
    let mut lab = on_attic("place-close");
    lab.request_close();
    assert!(lab.commands().contains(&ViewportCommand::CancelClose));
    lab.harness.run();
    lab.expect("Closing does not stop the run on Attic.");
    lab.harness
        .get_by_role_and_label(Role::Button, "Disconnect and close")
        .click();
    let mut closed = false;
    for _ in 0..500 {
        lab.harness.step();
        if lab.commands().contains(&ViewportCommand::Close) {
            closed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(closed, "the window closes once the run is let go of");
    assert_eq!(lab.calls().leaves.len(), 1);
    assert!(lab.calls().cancels.is_empty(), "the run was not stopped");
}

/// Closing a project takes its run away from the window: that is asked first, and the answer that
/// changes nothing has the focus.
#[test]
fn a_project_with_a_run_closes_only_after_a_yes() {
    let mut here = lab("place-ask-project-here", Setup::default(), standard);
    here.click("Start training");
    here.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    let away = on_attic("place-ask-project-away");
    for (mut lab, fate, yes) in [
        (
            here,
            "Closing stops the run run-1",
            "Stop the run and close the project",
        ),
        (
            away,
            "Closing does not stop the run on Attic.",
            "Disconnect and close the project",
        ),
    ] {
        lab.close_the_project();
        lab.harness.run();
        lab.expect(fate);
        assert!(lab.harness.state().state().project.is_some());
        let keep = lab
            .harness
            .get_by_role_and_label(Role::Button, "Keep the project open");
        assert!(keep.is_focused(), "{fate}");
        // Nothing passes the question, also not the wish to close the window.
        lab.request_close();
        assert!(lab.commands().contains(&ViewportCommand::CancelClose));
        lab.harness.run();
        lab.expect(fate);
        lab.click("Keep the project open");
        assert!(!lab.shows(fate));
        assert!(lab.harness.state().state().project.is_some());
        assert!(lab.calls().cancels.is_empty(), "{fate}");
        assert!(lab.calls().leaves.is_empty(), "{fate}");

        lab.close_the_project();
        lab.harness.run();
        lab.click(yes);
        wait_until_idle(&mut lab.harness);
        assert!(lab.harness.state().state().project.is_none(), "{fate}");
        let calls = lab.calls();
        assert_eq!(calls.cancels.len() + calls.leaves.len(), 1, "{fate}");
    }
}

/// Another project in the place of the open one takes its run away from the window as well. Enter
/// alone keeps both.
#[test]
fn another_project_opens_only_after_a_yes_while_a_run_goes_on() {
    const OTHER: &str = "Q:/nowhere/Other";
    let with_another = |setup: Setup| Setup {
        look: Some(Box::new(|settings| {
            settings.remember_project(Path::new(OTHER));
        })),
        ..setup
    };
    for (setup, machine, yes) in [
        (
            Setup::default(),
            None,
            "Stop the run and open the other project",
        ),
        (
            with_machines(),
            Some(ATTIC),
            "Disconnect and open the other project",
        ),
    ] {
        let mut lab = lab("place-other-project", with_another(setup), standard);
        common::create_project_in(&lab.source.core, Path::new(OTHER));
        if let Some(machine) = machine {
            choose(&mut lab, machine);
        }
        lab.click("Start training");
        lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
        let folder = |lab: &Lab| {
            let project = lab.harness.state().state().project.as_ref();
            project.map(|project| project.info.folder.clone())
        };

        common::choose_in_project_menu(&mut lab.harness, "Other");
        lab.expect("Open another project while a run goes on?");
        let keep = lab
            .harness
            .get_by_role_and_label(Role::Button, "Keep the project open");
        assert!(keep.is_focused(), "{yes}");
        common::press(&mut lab.harness, Modifiers::NONE, Key::Enter);
        assert!(!lab.shows("Open another project while a run goes on?"));
        assert_eq!(folder(&lab).as_ref(), Some(&lab.folder), "{yes}");
        assert!(lab.calls().cancels.is_empty(), "{yes}");
        assert!(lab.calls().leaves.is_empty(), "{yes}");

        common::choose_in_project_menu(&mut lab.harness, "Other");
        lab.click(yes);
        assert_eq!(folder(&lab).as_deref(), Some(Path::new(OTHER)), "{yes}");
        let calls = lab.calls();
        assert_eq!(calls.cancels.len() + calls.leaves.len(), 1, "{yes}");
    }
}

/// The open project chosen once more is no other one: opened anew, it would only stop its run.
#[test]
fn the_open_project_chosen_once_more_keeps_its_run() {
    let mut lab = lab("place-same-project", Setup::default(), standard);
    lab.click("Start training");
    lab.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    // The dialog of this window chooses the folder of the open project.
    common::press(&mut lab.harness, Modifiers::CTRL, Key::O);
    lab.expect("“Demo” is open already, and its run goes on.");
    assert!(!lab.shows("Open another project while a run goes on?"));
    lab.expect("run-1 · running");
    assert!(lab.calls().cancels.is_empty());
}

/// What became of the run of a closed project stays in the status bar until somebody has read it
/// and takes it away, whatever else is done meanwhile.
#[test]
fn what_becomes_of_a_run_when_its_project_closes_is_said_until_it_is_dismissed() {
    let mut here = lab("place-close-project-here", Setup::default(), standard);
    here.click("Start training");
    here.send(0, vec![started("run-1", 0), step(1, 2.0)]);
    let away = on_attic("place-close-project-away");
    for (mut lab, key, yes) in [
        (
            here,
            "train.announce.stopped_on_close",
            "Stop the run and close the project",
        ),
        (
            away,
            "train_place.said.left_on_close",
            "Disconnect and close the project",
        ),
    ] {
        lab.close_the_project();
        lab.harness.run();
        lab.click(yes);
        assert!(lab.harness.state().state().project.is_none(), "{key}");
        let told = lab.harness.state().texts().text(key);
        lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Num1);
        wait_until_idle(&mut lab.harness);
        let notices = lab.harness.state().notices().to_vec();
        assert!(notices.contains(&told), "{key}: {notices:?}");
        lab.expect(&told);
        lab.click("Dismiss");
        assert!(!lab.harness.state().notices().contains(&told), "{key}");
    }
}

/// The run elsewhere goes on without the window; the recipe that is not saved is asked about
/// after it, and who then keeps working finds both.
#[test]
fn a_recipe_that_is_not_saved_is_asked_about_after_a_run_elsewhere_was_let_go_of() {
    let mut lab = on_attic("place-close-recipe");
    let steps = |lab: &Lab| {
        lab.harness
            .get_by_role_and_label(Role::TextInput, "Steps")
            .value()
            .unwrap_or_default()
    };
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .scroll_to_me();
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .focus();
    lab.harness.run();
    lab.harness.key_press_modifiers(common::CTRL, egui::Key::A);
    lab.harness.run();
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Steps")
        .type_text("77");
    lab.harness.run();
    lab.harness.key_press(egui::Key::Tab);
    lab.harness.run();

    lab.request_close();
    lab.harness.run();
    assert!(!lab.shows("Save your changes?"), "one question at a time");
    lab.harness
        .get_by_role_and_label(Role::Button, "Disconnect and close")
        .click();
    let since = std::time::Instant::now();
    while !lab.commands().contains(&ViewportCommand::Close) {
        assert!(
            since.elapsed() < common::PATIENCE,
            "the window never closes"
        );
        lab.harness.step();
        std::thread::sleep(Duration::from_millis(2));
    }
    // The system hands the close back to the window.
    lab.request_close();
    assert!(lab.commands().contains(&ViewportCommand::CancelClose));
    lab.harness.run();
    lab.expect("Save your changes?");
    lab.click("Keep working");
    assert_eq!(steps(&lab), "77");
    lab.expect("run-1 · without a connection · on Attic");
    assert_eq!(lab.calls().leaves.len(), 1);
    assert!(lab.calls().cancels.is_empty(), "the run was not stopped");
}

/// The area Train in `look` with a run that went on on "Attic" and one that computed there.
fn pictured(test: &str, look: Look) -> Lab {
    let setup = Setup {
        language: look.language,
        steps: 200,
        folder: Some(NOWHERE.into()),
        look: Some(Box::new(move |settings| look.apply(settings))),
        ..with_machines()
    };
    let mut lab = lab(test, setup, |core, recipe| {
        let (mut there, log) = interrupted("run-0", 40);
        there.resumable = false;
        there.place = Some(RunPlace {
            machine: Some("Attic".to_owned()),
            left: LeftThere::Run,
        });
        standard(core, recipe).with_run(there, log, Some(200))
    });
    resize(&mut lab.harness, look.size);
    lab
}

fn attic_in(language: Language) -> &'static str {
    match language {
        Language::En => ATTIC,
        Language::De => "Attic unter anna@lab.example",
    }
}

#[test]
fn nothing_leaves_the_window_and_every_control_has_a_name() {
    for language in [Language::En, Language::De] {
        let look = Look {
            language,
            ..LOOKS[0]
        };
        let mut lab = pictured("place-layout", look);
        choose(&mut lab, attic_in(language));
        assert_every_control_named(&lab.harness);
        assert_no_raw_texts(&lab.harness, &["train_place.", "machines."]);
        // The choice stands far down in its pane. What is scrolled out of a pane lies above it,
        // so the pane goes back to its first lines.
        let first = UiTexts::new(language).unwrap().text("train_data.title");
        lab.harness
            .get_by_role_and_label(Role::Heading, &first)
            .scroll_to_me();
        lab.harness.run();
        for size in SIZES {
            resize(&mut lab.harness, size);
            assert_inside(&lab.harness, size, &format!("Train on Attic, {language:?}"));
        }
    }
}

#[test]
fn pictures_of_a_run_on_another_machine() {
    let mut results = SnapshotResults::new();
    for look in [LOOKS[0], pictures_support::WIDE_DE] {
        let mut lab = pictured("place-pictures", look);
        choose(&mut lab, attic_in(look.language));
        snap(
            &mut results,
            &mut lab.harness,
            &format!("train_place_choice_{}", look.name),
        );
    }
}
