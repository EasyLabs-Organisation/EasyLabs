//! The one settings folder of the command line and the window, and taking over the
//! decisions an earlier command line kept elsewhere: never replaced, moved or deleted.
//!
//! Every folder here is a folder of the test; the real settings of the user are never
//! looked at, because the environment is given as a function.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{
    Core, HOME_VARIABLE, TakeOver, earlier_settings_folder_with, settings_folder_with,
    take_over_settings,
};
use easylabs_ir::{ProjectTrust, SafetyProfile};
use std::{collections::BTreeMap, ffi::OsString, fs, path::Path};

fn environment(pairs: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> + use<> {
    let map: BTreeMap<String, OsString> = pairs
        .iter()
        .map(|(name, path)| ((*name).to_owned(), path.as_os_str().to_owned()))
        .collect();
    move |name| map.get(name).cloned()
}

#[test]
fn the_named_folder_wins_and_takes_nothing_over() {
    let scratch = Scratch::new("named-home");
    let home = scratch.path("home");
    let variables = environment(&[
        (HOME_VARIABLE, &home),
        ("LOCALAPPDATA", &scratch.path("local")),
        ("APPDATA", &scratch.path("roaming")),
        ("HOME", &scratch.path("user")),
    ]);
    assert_eq!(settings_folder_with(&variables).unwrap(), home);
    assert_eq!(earlier_settings_folder_with(&variables), None);
}

#[cfg(windows)]
#[test]
fn on_windows_the_folder_is_local_and_the_earlier_one_roaming() {
    let scratch = Scratch::new("windows-home");
    let variables = environment(&[
        ("LOCALAPPDATA", &scratch.path("local")),
        ("APPDATA", &scratch.path("roaming")),
    ]);
    assert_eq!(
        settings_folder_with(&variables).unwrap(),
        scratch.path("local").join("EasyLabs")
    );
    assert_eq!(
        earlier_settings_folder_with(&variables),
        Some(scratch.path("roaming").join("EasyLabs"))
    );
    let relative = |name: &str| -> Option<OsString> {
        (name == "LOCALAPPDATA").then(|| OsString::from("relative"))
    };
    assert_eq!(
        settings_folder_with(&relative).unwrap_err().code(),
        "EL-CORE-022"
    );
}

/// A program started from the Finder gets no variable of the shell: only the home folder counts,
/// so that the window and the command line find one folder. No earlier version kept decisions.
#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_folder_is_in_the_library_of_the_person_and_there_is_no_earlier_one() {
    let scratch = Scratch::new("mac-home");
    let variables = environment(&[
        ("XDG_DATA_HOME", &scratch.path("shell")),
        ("HOME", &scratch.path("person")),
    ]);
    assert_eq!(
        settings_folder_with(&variables).unwrap(),
        scratch
            .path("person")
            .join("Library")
            .join("Application Support")
            .join("EasyLabs")
    );
    assert_eq!(earlier_settings_folder_with(&variables), None);
    let nothing = |_: &str| -> Option<OsString> { None };
    assert_eq!(
        settings_folder_with(&nothing).unwrap_err().code(),
        "EL-CORE-022"
    );
}

/// The decisions file of a core with the settings in `settings` that approved `folder`.
fn approve(scratch: &Scratch, settings: &str, folder: &str) -> Vec<u8> {
    let core = Core::new(config(&scratch.path(settings), no_worker()));
    core.create_project(&scratch.path(folder), folder, "tiny-bytes")
        .unwrap();
    fs::read(scratch.path(settings).join("trust.json")).unwrap()
}

#[test]
fn earlier_decisions_are_copied_once_and_then_apply_in_the_one_folder() {
    let scratch = Scratch::new("take-over");
    let earlier = approve(&scratch, "earlier", "lab");
    let settings = scratch.path("settings");
    assert_eq!(
        take_over_settings(&settings, &scratch.path("earlier")),
        TakeOver::Copied
    );
    assert_eq!(fs::read(settings.join("trust.json")).unwrap(), earlier);
    // The earlier file stays where it is.
    assert_eq!(
        fs::read(scratch.path("earlier").join("trust.json")).unwrap(),
        earlier
    );
    assert_eq!(
        take_over_settings(&settings, &scratch.path("earlier")),
        TakeOver::AlreadyKnown
    );
    // The project the earlier command line approved is approved for the window too.
    let core = Core::new(config(&settings, no_worker()));
    let project = core.open_project(&scratch.path("lab")).unwrap();
    assert_eq!(
        project.trust,
        ProjectTrust::Approved {
            up_to: SafetyProfile::Learning
        }
    );
    // A decision made later in the one folder is not a difference to report.
    core.trust_project(&scratch.path("lab"), SafetyProfile::Standard)
        .unwrap();
    assert_eq!(
        take_over_settings(&settings, &scratch.path("earlier")),
        TakeOver::AlreadyKnown
    );
}

#[test]
fn differing_decisions_in_both_folders_are_both_kept_and_reported_once() {
    let scratch = Scratch::new("kept-both");
    let earlier = approve(&scratch, "earlier", "one");
    let present = approve(&scratch, "settings", "two");
    let settings = scratch.path("settings");
    assert_eq!(
        take_over_settings(&settings, &scratch.path("earlier")),
        TakeOver::KeptBoth
    );
    assert_eq!(fs::read(settings.join("trust.json")).unwrap(), present);
    assert_eq!(
        fs::read(scratch.path("earlier").join("trust.json")).unwrap(),
        earlier
    );
    assert_eq!(
        take_over_settings(&settings, &scratch.path("earlier")),
        TakeOver::AlreadyKnown
    );
    // A new decision of the earlier command line is reported again, and still kept apart.
    let again = approve(&scratch, "earlier", "three");
    assert_eq!(
        take_over_settings(&settings, &scratch.path("earlier")),
        TakeOver::KeptBoth
    );
    assert_eq!(fs::read(settings.join("trust.json")).unwrap(), present);
    assert_eq!(
        fs::read(scratch.path("earlier").join("trust.json")).unwrap(),
        again
    );
}

#[test]
fn nothing_there_or_something_else_there_changes_nothing() {
    let scratch = Scratch::new("nothing");
    let settings = scratch.path("settings");
    assert_eq!(
        take_over_settings(&settings, &scratch.path("missing")),
        TakeOver::NothingThere
    );
    assert!(!settings.exists());
    assert_eq!(
        take_over_settings(&settings, &settings),
        TakeOver::NothingThere
    );
    let earlier = scratch.path("earlier");
    fs::create_dir_all(&earlier).unwrap();
    fs::write(earlier.join("trust.json"), b"{\"not\": \"decisions\"}").unwrap();
    assert!(matches!(
        take_over_settings(&settings, &earlier),
        TakeOver::Refused(_)
    ));
    assert!(!settings.join("trust.json").exists());
    assert_eq!(
        fs::read(earlier.join("trust.json")).unwrap(),
        b"{\"not\": \"decisions\"}"
    );
    fs::remove_file(earlier.join("trust.json")).unwrap();
    fs::create_dir_all(earlier.join("trust.json")).unwrap();
    assert!(matches!(
        take_over_settings(&settings, &earlier),
        TakeOver::Refused(_)
    ));
}

/// Holds the lock of the decisions in `settings` the way another program does while it
/// changes them.
fn hold_lock(settings: &Path) -> fs::File {
    fs::create_dir_all(settings).unwrap();
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(settings.join("trust.lock"))
        .unwrap();
    lock.lock().unwrap();
    lock
}

#[test]
fn taking_over_changes_the_settings_only_under_their_lock() {
    let scratch = Scratch::new("take-over-lock");
    let earlier = approve(&scratch, "earlier", "lab");
    let settings = scratch.path("settings");
    let holder = hold_lock(&settings);
    let (target, source) = (settings.clone(), scratch.path("earlier"));
    let taking = std::thread::spawn(move || take_over_settings(&target, &source));
    std::thread::sleep(std::time::Duration::from_millis(500));
    // While another program changes the decisions, neither the decisions nor the record of
    // what was taken over are written.
    let early = (
        taking.is_finished(),
        settings.join("trust.json").exists(),
        settings.join("taken-over.json").exists(),
    );
    holder.unlock().unwrap();
    let answer = taking.join().unwrap();
    assert_eq!(early, (false, false, false), "the take-over did not wait");
    assert_eq!(answer, TakeOver::Copied);
    assert_eq!(fs::read(settings.join("trust.json")).unwrap(), earlier);
}

#[test]
fn only_decisions_the_core_can_read_are_taken_over() {
    let scratch = Scratch::new("take-over-unreadable");
    let earlier = scratch.path("earlier");
    fs::create_dir_all(&earlier).unwrap();
    let unreadable: [&[u8]; 4] = [
        br#"{"schema_version":1,"projects":["corrupt"],"free_runs":[]}"#,
        br#"{"schema_version":1,"projects":[],"free_runs":[],"extra":1}"#,
        br#"{"schema_version":1,"projects":[{"folder":"x","up_to":"nowhere"}],"free_runs":[]}"#,
        br#"{"schema_version":1,"projects":[],"free_runs":[{"folder":"x"}]}"#,
    ];
    for bytes in unreadable {
        let settings = scratch.path("settings");
        fs::write(earlier.join("trust.json"), bytes).unwrap();
        let answer = take_over_settings(&settings, &earlier);
        assert!(
            matches!(answer, TakeOver::Refused(_)),
            "{answer:?} for {}",
            String::from_utf8_lossy(bytes)
        );
        assert!(!settings.join("trust.json").exists());
        assert!(!settings.join("taken-over.json").exists());
        assert_eq!(fs::read(earlier.join("trust.json")).unwrap(), bytes);
        // The core still works with the settings folder.
        let core = Core::new(config(&settings, no_worker()));
        core.create_project(&scratch.path("lab"), "lab", "tiny-bytes")
            .unwrap();
        fs::remove_dir_all(scratch.path("lab")).unwrap();
        fs::remove_dir_all(&settings).unwrap();
    }
}

#[test]
fn decisions_that_cannot_be_compared_are_refused_and_tried_again() {
    let scratch = Scratch::new("take-over-not-a-file");
    approve(&scratch, "earlier", "lab");
    let settings = scratch.path("settings");
    // Something that is not a file of decisions holds the name in the settings folder.
    fs::create_dir_all(settings.join("trust.json")).unwrap();
    for _ in 0..2 {
        let answer = take_over_settings(&settings, &scratch.path("earlier"));
        assert!(matches!(answer, TakeOver::Refused(_)), "{answer:?}");
        assert!(!settings.join("taken-over.json").exists());
    }
}

#[test]
fn a_lock_of_the_settings_held_elsewhere_ends_in_an_error_not_in_a_wait_without_end() {
    let scratch = Scratch::new("held-lock");
    // A program that changes the decisions keeps out readers; one that reads them keeps
    // out changes. Each keeps settings of its own in use, so that the core waits for both
    // at the same time.
    let waits = ["changing", "reading"].map(|holding| {
        let settings = scratch.path(&format!("settings-{holding}"));
        let folder = scratch.path(&format!("lab-{holding}"));
        let core = Core::new(config(&settings, no_worker()));
        core.create_project(&folder, "lab", "tiny-bytes").unwrap();
        let holder = hold_lock(&settings);
        if holding == "reading" {
            holder.unlock().unwrap();
            holder.lock_shared().unwrap();
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let other = Core::new(config(&settings, no_worker()));
        std::thread::spawn(move || {
            let _ = sender.send(
                other
                    .trust_project(&folder, SafetyProfile::Standard)
                    .map(drop),
            );
        });
        (holder, receiver)
    });
    for (holder, receiver) in waits {
        // Far longer than the core waits for the lock; only a bound for a test that fails.
        let answer = receiver.recv_timeout(std::time::Duration::from_secs(60));
        drop(holder);
        let error = answer
            .expect("the core waited for the lock without end")
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-018", "{error}");
    }
}
