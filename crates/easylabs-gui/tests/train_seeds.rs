//! Repeating a recipe with several seeds in the area Train: the switch, the seeds and the
//! time limit, the runs of a group one after another, stopping and going on, and every state
//! of the list of groups. The area works on the stand-in core, whose jobs play scripts.

mod common;
mod train_support;

use easylabs_egui_kit::testing::assert_named;
use easylabs_gui::areas::TrainArea;
use easylabs_i18n::Language;
use easylabs_ir::{Event, SCHEMA_VERSION, SafetyProfile};
use easylabs_workbench::{
    CoreFailure, CoreMethod, FakeCoreBuilder, FakeSeedGroup, FakeSeedGroups, JobEnd, JobMessage,
    Milestone,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::sync::Arc;
use std::time::{Duration, Instant};
use train_support::{
    ATTIC, Lab, Setup, attic, recipe, standard, unfolded_lab as lab, with_real_commands,
};

const SWITCH: &str = "Repeat with 3 seeds";
/// What stands in its place for experts.
const RUNS: &str = "Number of runs";
const START: &str = "Start training";
const GROUP_QUESTION: &str = "Allow the profile “Free” for this group of runs?";
/// Later than any test lets its clock run.
const NEVER_MS: u64 = 1_000_000_000;

/// The messages of a run that does a step and then goes on, or finishes.
fn script(finishes: bool) -> Vec<(u64, JobMessage)> {
    let mut messages = vec![
        (
            0,
            JobMessage::Event(Event::Started {
                schema_version: SCHEMA_VERSION,
                run_id: "played".to_owned(),
                step: 0,
                device: "cpu".to_owned(),
                inputs_sha256: None,
            }),
        ),
        (
            0,
            JobMessage::Event(Event::Step {
                step: 1,
                loss: 2.0,
                learning_rate: 0.01,
            }),
        ),
    ];
    if finishes {
        messages.push((0, JobMessage::Event(Event::Finished { step: 1, loss: 2.0 })));
        messages.push((0, JobMessage::Ended(JobEnd::Finished)));
    } else {
        messages.push((NEVER_MS, JobMessage::Ended(JobEnd::Finished)));
    }
    messages
}

/// A setup whose core has groups and plays `scripts`, one for each start of a run; `true`
/// for a run that finishes.
fn with_groups(scripts: &[bool]) -> Setup {
    let scripts = scripts.to_vec();
    with_core(move |builder| {
        scripts.iter().fold(builder, |builder, finishes| {
            builder.run_script(script(*finishes))
        })
    })
}

fn with_core(change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder + 'static) -> Setup {
    Setup {
        core: Some(Box::new(move |builder| {
            change(builder.fake_seed_groups(FakeSeedGroups {
                groups: Some(Vec::new()),
            }))
        })),
        // The area as the program makes it: its runs come from the core of the window.
        stand_in: Some(Box::new(TrainArea::new())),
        ..Setup::default()
    }
}

/// As [`with_core`], with the commands the program really has and every field in view.
fn with_commands(change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder + 'static) -> Setup {
    Setup {
        expert: true,
        ..with_core(move |builder| change(with_real_commands(builder)))
    }
}

impl Lab {
    /// Clicks the control `label` of the kind `role` and draws one frame.
    #[track_caller]
    fn press_on(&mut self, role: Role, label: &str) {
        common::control(&self.harness, role, label).scroll_to_me();
        self.harness.run();
        common::control(&self.harness, role, label).click();
        self.harness.step();
    }

    /// Lets the jobs send what is due and draws frames until the window shows `text`.
    #[track_caller]
    fn play_until(&mut self, text: &str) {
        let since = Instant::now();
        while !self.shows(text) {
            assert!(since.elapsed() < common::PATIENCE, "never shown: {text}");
            self.source.core.pump();
            self.harness.step();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn is_off(&self, label: &str) -> bool {
        common::control(&self.harness, Role::Button, label)
            .accesskit_node()
            .is_disabled()
    }

    /// Puts `text` in the place of what the field `label` holds.
    #[track_caller]
    fn retype(&mut self, label: &str, text: &str) {
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .focus();
        self.harness.run();
        self.harness.key_press_modifiers(common::CTRL, Key::A);
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::TextInput, label)
            .type_text(text);
        self.harness.run();
    }

    /// Types how many runs the next start makes, as experts do.
    #[track_caller]
    fn set_runs(&mut self, count: &str) {
        self.type_runs(count);
        self.harness.key_press(Key::Enter);
        self.harness.run();
    }

    /// Types the number of runs and stays in its field.
    #[track_caller]
    fn type_runs(&mut self, count: &str) {
        self.harness
            .get_by_role_and_label(Role::SpinButton, RUNS)
            .scroll_to_me();
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::SpinButton, RUNS)
            .focus();
        self.harness.run();
        self.harness.key_press_modifiers(common::CTRL, Key::A);
        self.harness.run();
        self.harness
            .get_by_role_and_label(Role::SpinButton, RUNS)
            .type_text(count);
        self.harness.run();
    }

    /// The seeds of every group with whether a run was made for them.
    fn groups(&self) -> Vec<Vec<(u64, bool)>> {
        self.source.core.fake_seed_groups(|groups| {
            groups
                .groups
                .iter()
                .flatten()
                .map(|group| {
                    let members = group.members.iter();
                    members.map(|(seed, run)| (*seed, run.is_some())).collect()
                })
                .collect()
        })
    }
}

#[test]
fn without_groups_in_the_core_nothing_is_offered() {
    let lab = lab("seeds-not-offered", Setup::default(), standard);
    let switch = lab.harness.query_by_role_and_label(Role::CheckBox, SWITCH);
    assert!(switch.is_none());
    assert!(!lab.is_off(START));
}

#[test]
fn with_the_switch_off_one_ordinary_run_starts() {
    let mut lab = lab("seeds-off", with_groups(&[true]), standard);
    assert_named(&lab.harness);
    lab.press_on(Role::Button, START);
    lab.play_until("run-1 · finished");
    assert!(lab.groups().is_empty());
    assert_eq!(lab.source.core.calls(CoreMethod::StartRun), 1);
}

#[test]
fn the_switch_trains_the_recipe_once_for_each_seed() {
    let mut lab = lab("seeds-three", with_groups(&[true]), standard);
    lab.press_on(Role::CheckBox, SWITCH);
    lab.expect("Seeds 1, 2, 3: 3 runs, one after another.");
    lab.press_on(Role::Button, START);
    lab.play_until("All 3 runs of group-1 are finished.");
    lab.play_until("group-1: 3 of 3 runs finished");
    assert_eq!(lab.groups(), [[(1, true), (2, true), (3, true)]]);
    assert_eq!(lab.source.core.calls(CoreMethod::StartRun), 0);
    let state = lab.harness.state().state();
    assert!(state.milestones.contains(&Milestone::RanASeedGroup));
    common::wait_until_idle(&mut lab.harness);
    assert_named(&lab.harness);
    let next = lab
        .harness
        .query_by_role_and_label(Role::Button, "Continue group-1");
    assert!(next.is_none(), "nothing is left to continue");
}

#[test]
fn a_group_stopped_in_its_second_run_goes_on_with_that_run() {
    let mut lab = lab("seeds-stopped", with_groups(&[true, false, true]), standard);
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until("Run 2 of 3 of the group goes on, with the seed 2.");
    lab.play_until("Step 1 of 100");
    assert!(lab.is_off("Training is running…"), "one run at a time");
    lab.press_on(Role::Button, "Pause");
    lab.play_until("group-1 has stopped.");
    lab.play_until("group-1: 1 of 3 runs finished");
    lab.play_until("Seed 1: finished · Seed 2: paused · Seed 3: not started yet");
    assert_eq!(lab.groups(), [[(1, true), (2, true), (3, false)]]);

    common::wait_until_idle(&mut lab.harness);
    assert_named(&lab.harness);
    lab.press_on(Role::Button, "Continue group-1");
    lab.play_until("All 3 runs of group-1 are finished.");
    assert_eq!(lab.groups(), [[(1, true), (2, true), (3, true)]]);
    lab.play_until("run-3 · finished");
    assert!(!lab.shows("run-4"), "no seed got a second run");
}

/// Continued while another run is on screen, the run of the group says what it did before: its
/// curve and its first loss are those of the whole run, not of what comes after the pause.
#[test]
fn a_run_of_a_group_goes_on_from_what_it_did_also_if_it_was_not_on_screen() {
    let went_on = vec![
        (
            0,
            JobMessage::Event(Event::Started {
                schema_version: SCHEMA_VERSION,
                run_id: "played".to_owned(),
                step: 1,
                device: "cpu".to_owned(),
                inputs_sha256: None,
            }),
        ),
        (
            0,
            JobMessage::Event(Event::Step {
                step: 2,
                loss: 0.5,
                learning_rate: 0.01,
            }),
        ),
        (NEVER_MS, JobMessage::Ended(JobEnd::Finished)),
    ];
    let setup = with_core(move |builder| {
        builder
            .run_script(script(true))
            .run_script(script(false))
            .run_script(went_on)
    });
    let mut lab = lab("seeds-goes-on", setup, standard);
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until("Run 2 of 3 of the group goes on, with the seed 2.");
    lab.play_until("Step 1 of 100");
    lab.press_on(Role::Button, "Pause");
    lab.play_until("group-1: 1 of 3 runs finished");
    lab.play_until("run-1 · finished");
    common::wait_until_idle(&mut lab.harness);

    // The list scrolls inside a pane that scrolls too, and may lie below what is in view: the row
    // is pressed as a screen reader does it.
    lab.harness
        .get_by_label_contains("run-1 · finished")
        .click_accesskit();
    lab.play_until("Run run-1: finished");
    common::wait_until_idle(&mut lab.harness);
    lab.press_on(Role::Button, "Continue group-1");
    lab.play_until("Loss 0.5000, ");
    lab.expect("Step 2 of 100");
    lab.expect("At the start it was 2.000");
}

#[test]
fn the_seeds_can_be_typed_and_what_makes_no_group_keeps_the_start_off() {
    let setup = Setup {
        expert: true,
        ..with_groups(&[true])
    };
    let mut lab = lab("seeds-typed", setup, standard);
    lab.set_runs("3");
    for (typed, why) in [
        ("1, 1", "A seed occurs twice."),
        ("one", "Type whole numbers with commas"),
        ("7", "Type at least two seeds"),
        // The learning profile allows five.
        (
            "1-6",
            "Too many seeds: in this project a group has at most 5.",
        ),
    ] {
        lab.retype("Seeds", typed);
        lab.expect(why);
        lab.expect("A field under “Several seeds” needs a fix.");
        assert!(lab.is_off(START), "{typed}");
    }
    lab.retype("Seeds", "8, 4-5");
    lab.expect("Seeds 8, 4, 5: 3 runs");
    lab.retype("Time limit in minutes", "soon");
    lab.expect("Type a whole number of minutes from 1");
    assert!(lab.is_off(START));
    lab.retype("Time limit in minutes", "60");
    assert!(!lab.is_off(START));
    lab.press_on(Role::Button, START);
    lab.play_until("All 3 runs of group-1 are finished.");
    assert_eq!(lab.groups(), [[(8, true), (4, true), (5, true)]]);
}

/// Experts say how many runs they want. One is an ordinary run. Several get the seed of the recipe
/// and the next ones, until others are typed, and those stay when the number changes.
#[test]
fn experts_say_how_many_runs_and_their_seeds_stay() {
    let setup = Setup {
        expert: true,
        ..with_groups(&[true])
    };
    let mut lab = lab("seeds-number", setup, standard);
    let switch = lab.harness.query_by_role_and_label(Role::CheckBox, SWITCH);
    assert!(switch.is_none(), "the number stands in its place");
    let repeats = "runs, one after another";
    assert!(!lab.shows(repeats));
    lab.set_runs("5");
    lab.expect("Seeds 1, 2, 3, 4, 5: 5 runs, one after another.");
    // The learning profile allows no more.
    lab.set_runs("9");
    lab.expect("Seeds 1, 2, 3, 4, 5: 5 runs, one after another.");
    lab.retype("Seeds", "8, 4-5");
    lab.expect("Seeds 8, 4, 5: 3 runs");
    lab.set_runs("4");
    lab.expect("Seeds 8, 4, 5, 9: 4 runs");
    lab.set_runs("2");
    lab.expect("Seeds 8, 4: 2 runs");
    assert_named(&lab.harness);
    lab.set_runs("1");
    assert!(!lab.shows(repeats));
    lab.press_on(Role::Button, START);
    lab.play_until("run-1 · finished");
    assert!(lab.groups().is_empty());
}

/// Started with the keys while the number is still being typed, the start makes as many runs as
/// the field shows. A number given up with Escape counts for nothing.
#[test]
fn a_start_with_the_keys_takes_the_number_just_typed() {
    let setup = Setup {
        expert: true,
        ..with_groups(&[true, true, true])
    };
    let mut lab = lab("seeds-number-keys", setup, standard);
    lab.type_runs("4");
    lab.harness.key_press(Key::Escape);
    lab.harness.run();
    assert!(!lab.shows("runs, one after another"));
    lab.type_runs("3");
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Enter);
    lab.play_until("All 3 runs of group-1 are finished.");
    assert_eq!(lab.groups(), [[(1, true), (2, true), (3, true)]]);
}

#[test]
fn once_the_time_has_passed_no_further_run_starts() {
    let setup = Setup {
        expert: true,
        ..with_groups(&[false])
    };
    let mut lab = lab("seeds-time", setup, standard);
    lab.set_runs("3");
    lab.retype("Time limit in minutes", "1");
    lab.press_on(Role::Button, START);
    lab.play_until("Run 1 of 3 of the group goes on");
    // The first run ends long after the limit.
    lab.clock.advance(NEVER_MS + 1);
    lab.play_until("The time limit has passed");
    assert_eq!(lab.groups()[0][1], (2, false), "the second run never began");
}

#[test]
fn while_the_group_is_made_the_window_says_so() {
    let mut lab = lab("seeds-making", with_groups(&[true]), standard);
    let core = Arc::clone(&lab.source.core);
    core.hold(CoreMethod::CreateSeedGroup);
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until("Making the group of runs…");
    // The frame that takes the click has drawn the button before; the next one shows it off.
    lab.harness.step();
    assert!(lab.is_off("Starting…"));
    core.release(CoreMethod::CreateSeedGroup);
    lab.play_until("All 3 runs of group-1 are finished.");
}

#[test]
fn a_group_that_cannot_be_made_and_a_run_that_cannot_start_are_cards() {
    let mut lab = lab("seeds-failed", with_groups(&[true]), standard);
    let core = Arc::clone(&lab.source.core);
    let failure = |code: &str| Some(CoreFailure::other(code, "refused by the test"));
    lab.press_on(Role::CheckBox, SWITCH);
    core.set_failure(CoreMethod::CreateSeedGroup, failure("EL-CORE-008"));
    lab.press_on(Role::Button, START);
    lab.play_until("The group could not go on");
    common::wait_until_idle(&mut lab.harness);
    assert!(lab.groups().is_empty());
    assert!(!lab.is_off(START), "another try is possible");
    core.set_failure(CoreMethod::CreateSeedGroup, None);

    core.set_failure(CoreMethod::NextSeedGroupRun, failure("EL-CORE-109"));
    lab.press_on(Role::Button, START);
    lab.play_until("EL-CORE-109");
    assert_eq!(lab.groups(), [[(1, false), (2, false), (3, false)]]);
    core.set_failure(CoreMethod::NextSeedGroupRun, None);
    lab.play_until("Continue group-1");
    common::wait_until_idle(&mut lab.harness);
    lab.press_on(Role::Button, "Continue group-1");
    lab.play_until("All 3 runs of group-1 are finished.");
}

#[test]
fn groups_that_cannot_be_read_are_named_and_read_again() {
    let setup = with_core(|builder| {
        builder.fail(
            CoreMethod::SeedGroups,
            CoreFailure::other("EL-CORE-001", "the folder groups cannot be read"),
        )
    });
    let mut lab = lab("seeds-unread", setup, standard);
    lab.expect("The groups of seeds could not be read");
    let core = Arc::clone(&lab.source.core);
    core.set_failure(CoreMethod::SeedGroups, None);
    core.fake_seed_groups(|groups| {
        groups.groups = Some(vec![FakeSeedGroup::new("group-old", recipe(5), &[4, 5])]);
    });
    // One group that cannot be read does not hide the list.
    let failure = CoreFailure::other("EL-CORE-106", "it contradicts itself");
    core.set_failure(CoreMethod::SeedGroup, Some(failure));
    lab.click("Read the groups again");
    lab.expect("group-old cannot be read (EL-CORE-106).");
}

#[test]
fn in_the_free_profile_one_yes_counts_for_the_whole_group_and_for_nothing_after_it() {
    let setup = Setup {
        profile: SafetyProfile::Free,
        ..with_groups(&[true])
    };
    let mut lab = lab("seeds-free", setup, standard);
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until(GROUP_QUESTION);
    lab.expect("Runs your answer counts for: at most 3.");
    lab.click("Do not allow");
    assert!(lab.groups().is_empty(), "nothing was made");

    lab.press_on(Role::Button, START);
    lab.play_until(GROUP_QUESTION);
    lab.press_on(Role::Button, "Allow for this group");
    // A second question would hold the group back for good.
    lab.play_until("All 3 runs of group-1 are finished.");
    assert_eq!(lab.groups(), [[(1, true), (2, true), (3, true)]]);
    common::wait_until_idle(&mut lab.harness);

    // Not for another group ...
    lab.press_on(Role::Button, START);
    lab.play_until(GROUP_QUESTION);
    lab.click("Do not allow");
    assert_eq!(lab.groups().len(), 1);
    assert_eq!(lab.source.core.calls(CoreMethod::NextSeedGroupRun), 3);

    // ... and not for a single run.
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until("Your yes counts only for this one new run");
    lab.click("No, do not start");
    assert_eq!(lab.source.core.calls(CoreMethod::StartRun), 0);
}

#[test]
fn a_group_in_the_free_profile_asks_again_after_it_stopped() {
    let setup = Setup {
        profile: SafetyProfile::Free,
        ..with_groups(&[true, false, true])
    };
    let mut lab = lab("seeds-free-stopped", setup, standard);
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until(GROUP_QUESTION);
    lab.press_on(Role::Button, "Allow for this group");
    lab.play_until("Run 2 of 3 of the group goes on, with the seed 2.");
    lab.play_until("Step 1 of 100");
    lab.press_on(Role::Button, "Pause");
    lab.play_until("group-1 has stopped.");
    common::wait_until_idle(&mut lab.harness);

    lab.press_on(Role::Button, "Continue group-1");
    lab.play_until(GROUP_QUESTION);
    lab.expect("This group: “group-1” of the recipe “graphs/main.json”");
    lab.expect("Runs your answer counts for: at most 2.");
    assert_eq!(lab.source.core.calls(CoreMethod::NextSeedGroupRun), 2);
    lab.press_on(Role::Button, "Allow for this group");
    lab.play_until("All 3 runs of group-1 are finished.");
}

#[test]
fn a_group_in_the_free_profile_asks_again_after_a_run_did_not_start() {
    let setup = Setup {
        profile: SafetyProfile::Free,
        ..with_groups(&[true])
    };
    let mut lab = lab("seeds-free-failed", setup, standard);
    let core = Arc::clone(&lab.source.core);
    let failure = CoreFailure::other("EL-CORE-008", "refused by the test");
    core.set_failure(CoreMethod::NextSeedGroupRun, Some(failure));
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until(GROUP_QUESTION);
    lab.press_on(Role::Button, "Allow for this group");
    lab.play_until("The run could not start");
    common::wait_until_idle(&mut lab.harness);
    core.set_failure(CoreMethod::NextSeedGroupRun, None);

    lab.press_on(Role::Button, "Continue group-1");
    lab.play_until(GROUP_QUESTION);
    lab.click("Do not allow");
    assert_eq!(lab.groups(), [[(1, false), (2, false), (3, false)]]);
}

#[test]
fn closing_the_window_stops_the_run_and_starts_no_other() {
    let mut lab = lab("seeds-close", with_groups(&[false]), standard);
    lab.press_on(Role::CheckBox, SWITCH);
    lab.press_on(Role::Button, START);
    lab.play_until("Run 1 of 3 of the group goes on");
    lab.request_close();
    assert!(lab.commands().contains(&ViewportCommand::CancelClose));
    lab.harness.step();
    lab.harness
        .get_by_role_and_label(Role::Button, "Stop the run and close")
        .click();
    let since = Instant::now();
    loop {
        lab.harness.step();
        if lab.commands().contains(&ViewportCommand::Close) {
            break;
        }
        assert!(since.elapsed() < common::PATIENCE, "the window closes");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(lab.groups(), [[(1, true), (2, false), (3, false)]]);
}

#[test]
fn the_german_window_says_it_in_german() {
    let setup = Setup {
        language: Language::De,
        core: Some(Box::new(|builder| {
            builder.fake_seed_groups(FakeSeedGroups {
                groups: Some(vec![FakeSeedGroup::new("group-old", recipe(5), &[4, 5])]),
            })
        })),
        ..with_groups(&[true])
    };
    let mut lab = lab("seeds-german", setup, standard);
    lab.expect("Mehrere Startwerte (Seeds)");
    lab.expect("group-old: 0 von 2 Läufen fertig");
    lab.press_on(Role::CheckBox, "Mit 3 Startwerten wiederholen");
    lab.expect("Startwerte 1, 2, 3: 3 Läufe nacheinander.");
    lab.press_on(Role::Button, "group-old fortsetzen");
    lab.play_until("Alle 2 Läufe von group-old sind fertig.");
}

/// Whoever copies the command gets what the start button starts, however it was asked for.
#[test]
fn the_command_shown_names_the_seeds_and_the_time_limit_of_the_start() {
    let setup = with_commands(|builder| builder.run_script(script(true)));
    let mut lab = lab("seeds-command", setup, standard);
    lab.press_on(Role::Button, START);
    lab.play_until("run-1 · finished");
    lab.expect_command("run", "--recipe recipes/train.json");
    common::wait_until_idle(&mut lab.harness);

    lab.set_runs("3");
    lab.press_on(Role::Button, START);
    lab.play_until("All 3 runs of group-1 are finished.");
    lab.expect_command("run", "--recipe recipes/train.json --seeds 1,2,3");
    common::wait_until_idle(&mut lab.harness);

    lab.retype("Seeds", "8, 4-5");
    lab.retype("Time limit in minutes", " 60 ");
    lab.harness.key_press_modifiers(Modifiers::CTRL, Key::Enter);
    lab.play_until("All 3 runs of group-2 are finished.");
    lab.expect_command(
        "run",
        "--recipe recipes/train.json --seeds 8,4,5 --time-limit 60",
    );
    assert_eq!(lab.groups()[1], [(8, true), (4, true), (5, true)]);
}

/// `--seeds` and `--on` exclude each other, and the start button computes nothing then: no
/// command is shown that would compute something else.
#[test]
fn a_start_refused_because_of_its_seeds_shows_no_command() {
    let setup = with_commands(|builder| builder.fake_machines(attic()));
    let mut lab = lab("seeds-command-refused", setup, standard);
    lab.press_on(Role::RadioButton, ATTIC);
    common::wait_until_idle(&mut lab.harness);
    lab.set_runs("3");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    lab.expect("Repeating with several seeds works only on this computer.");
    assert_eq!(lab.command_line(), None);
    assert!(!lab.shows("EL-WB-"), "no line was tried and refused");

    lab.press_on(Role::RadioButton, "This computer");
    lab.retype("Seeds", "7");
    common::press(&mut lab.harness, Modifiers::CTRL, Key::Enter);
    lab.expect("A field under “Several seeds” needs a fix.");
    assert_eq!(lab.command_line(), None);
    assert!(!lab.shows("EL-WB-"), "no line was tried and refused");

    // Without the seeds, the machine is named again.
    lab.set_runs("1");
    lab.press_on(Role::RadioButton, ATTIC);
    common::wait_until_idle(&mut lab.harness);
    lab.click(START);
    lab.expect_command("run", "--recipe recipes/train.json --on Attic");
    assert!(lab.groups().is_empty());
    assert_eq!(lab.source.core.calls(CoreMethod::StartRunOn), 1);
}

/// In the palette the action only turns the switch on: the command is that of the start that
/// follows.
#[test]
fn turned_on_in_the_palette_the_seeds_are_in_the_command_at_once() {
    let setup = with_commands(|builder| builder);
    let mut lab = lab("seeds-command-palette", setup, standard);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::K);
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text("repeat with several seeds");
    lab.harness.run();
    common::press(&mut lab.harness, Modifiers::NONE, Key::Enter);
    lab.expect("Seeds 1, 2, 3: 3 runs, one after another.");
    lab.expect_command("run", "--recipe recipes/train.json --seeds 1,2,3");
    assert!(lab.groups().is_empty(), "nothing started yet");
}

/// Whoever is sent to the switch, from the search or from another area, finds it: the line it
/// stands behind opens, and the switch has the keyboard.
#[test]
fn the_way_to_the_switch_opens_the_line_it_stands_behind() {
    let mut lab = train_support::lab("seeds-way", with_groups(&[true]), standard);
    let switch = |lab: &Lab| {
        let switch = lab.harness.query_by_role_and_label(Role::CheckBox, SWITCH);
        switch.map(|switch| switch.is_focused())
    };
    assert_eq!(switch(&lab), None);
    common::press(&mut lab.harness, Modifiers::CTRL, Key::K);
    lab.harness
        .get_by_role_and_label(Role::TextInput, "Search actions, settings and blocks")
        .type_text("repeat with several seeds");
    lab.harness.run();
    common::press(&mut lab.harness, Modifiers::NONE, Key::Enter);
    assert_eq!(switch(&lab), Some(true));
    lab.expect("More settings: 3 seeds");
}

/// The time limit typed counts for "Continue" too, so its command names it.
#[test]
fn the_command_of_continue_names_the_group_and_the_time_limit() {
    let setup = with_commands(|builder| {
        builder
            .run_script(script(true))
            .fake_seed_groups(FakeSeedGroups {
                groups: Some(vec![FakeSeedGroup::new("group-old", recipe(5), &[4, 5])]),
            })
    });
    let mut lab = lab("seeds-command-continue", setup, standard);
    lab.set_runs("3");
    lab.retype("Time limit in minutes", "60");
    lab.press_on(Role::Button, "Continue group-old");
    lab.play_until("All 2 runs of group-old are finished.");
    lab.expect_command("resume-group", "--group group-old --time-limit 60");
}
