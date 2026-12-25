//! What a person reads when the window does not open, or has to close because of a fault: the
//! window cannot say it then.

mod common;

use common::{home, save_settings, scratch_folder};
use easylabs_gui::{GuiError, LastMessage, language_without_window, watch_faults};
use easylabs_i18n::{Language, System, Translator};
use easylabs_update::InstallError;
#[cfg(debug_assertions)]
use easylabs_workbench::HOME_VARIABLE;
use std::sync::mpsc;
use std::time::Duration;

/// Every code a start can end with, or tell of, while there is no window.
const CODES_OF_A_START: [&str; 12] = [
    "EL-CAPS-003",
    "EL-CAPS-004",
    "EL-CORE-009",
    "EL-GUI-001",
    "EL-GUI-002",
    "EL-GUI-003",
    "EL-GUI-004",
    "EL-GUI-015",
    "EL-GUI-016",
    "EL-GUI-017",
    "EL-GUI-018",
    "EL-WB-003",
];

#[test]
fn the_message_says_what_why_and_what_to_do_in_both_languages() {
    for language in [Language::En, Language::De] {
        let general = Translator::builtin(language).unwrap();
        for code in CODES_OF_A_START {
            let text = LastMessage::new(code, "a detail of the system").text(language);
            let explanation = general.explain(code, &[]);
            assert!(explanation.known, "{code} has no explanation");
            // A part that names a value nobody knows here is left out.
            for part in [&explanation.what, &explanation.why, &explanation.fix] {
                let told = part.contains("[missing") || text.contains(part.as_str());
                assert!(told, "{code} lacks {part:?}: {text}");
            }
            assert!(!text.contains("[missing"), "{code}: {text}");
            assert!(text.contains(code), "{text}");
            assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
            assert!(text.ends_with("a detail of the system"), "{text}");
        }
    }
}

/// Before the window opens, an update that is not over can keep the program from starting. The
/// message names the file the person has to look after.
#[test]
fn a_file_that_an_update_could_not_put_back_is_named() {
    let error = InstallError::NotUndone {
        path: "easylabs-worker.exe".to_owned(),
        detail: "somebody holds it".to_owned(),
    };
    for (language, named) in [
        (
            Language::En,
            "“easylabs-worker.exe” could not be put back yet",
        ),
        (
            Language::De,
            "„easylabs-worker.exe“ ließ sich noch nicht zurücklegen",
        ),
    ] {
        let message = LastMessage::from(error.clone());
        assert_eq!(message.code(), "EL-UPDATE-081");
        let text = message.text(language);
        assert!(text.contains(named), "{text}");
        assert!(!text.contains("[missing"), "{text}");
    }
}

#[test]
fn what_easylabs_refuses_itself_keeps_its_own_code() {
    let own = GuiError::Tasks {
        reason: "no room for a thread".to_owned(),
    };
    let message = LastMessage::of_window(&eframe::Error::AppCreation(Box::new(own)));
    assert_eq!(message.code(), "EL-GUI-004");
    assert!(message.text(Language::En).contains("no room for a thread"));

    let foreign = eframe::Error::AppCreation("the driver gave up".into());
    let message = LastMessage::of_window(&foreign);
    assert_eq!(message.code(), "EL-GUI-015");
    assert!(message.text(Language::En).contains("the driver gave up"));
}

/// Whoever double-clicks the window inside the ZIP file gets this one program alone: Windows
/// unpacks nothing else. They read so at once, and what to do. On the other systems the download is
/// another file and is opened in another way.
#[test]
fn a_start_without_the_program_that_computes_says_to_unpack_the_zip_file() {
    let scratch = scratch_folder("no-worker");
    let worker = scratch.join("easylabs-worker.exe");
    let message = LastMessage::of_missing_worker(&worker).expect("it is not there");
    assert_eq!(message.code(), "EL-GUI-017");
    let steps = match System::here() {
        System::Windows => [
            ["ZIP", "Extract All", "virus scanner"],
            ["ZIP", "Alle extrahieren", "Virenscanner"],
        ],
        System::Linux => [
            ["in one folder", "unpack the whole", "easylabs-gui"],
            ["in einen Ordner", "noch einmal ganz", "easylabs-gui"],
        ],
        System::MacOs => [
            ["The app EasyLabs", "“Applications”", "“Replace”"],
            ["der App EasyLabs", "„Programme“", "„Ersetzen“"],
        ],
    };
    for (language, steps) in [Language::En, Language::De].into_iter().zip(steps) {
        let text = message.text(language);
        for step in steps {
            assert!(text.contains(step), "{step}: {text}");
        }
        assert!(text.contains("easylabs-worker.exe"), "{text}");
        // The folder holds the name of the person.
        let folder = scratch.to_string_lossy();
        assert!(!text.contains(folder.as_ref()), "{text}");
    }

    std::fs::write(&worker, "a program").unwrap();
    assert_eq!(LastMessage::of_missing_worker(&worker), None);
    // A name without a folder is looked for by the system.
    let named = std::path::Path::new("easylabs-worker-of-nobody");
    assert_eq!(LastMessage::of_missing_worker(named), None);
}

/// The driver of the graphics card can fail while a run computes, sometimes because of the run.
/// Whoever reads of it learns that, what becomes of the run and what helps. The message about a
/// fault in EasyLabs would send them to look in the wrong place.
#[test]
fn a_graphics_driver_that_failed_is_named_with_what_becomes_of_a_run() {
    let message = LastMessage::from(&GuiError::GraphicsLost {
        reason: "Device is lost".to_owned(),
    });
    assert_eq!(message.code(), "EL-GUI-018");
    let fault = LastMessage::new("EL-GUI-016", "");
    for (language, parts, blame) in [
        (
            Language::En,
            ["graphics driver", "writes a checkpoint", "processor (CPU)"],
            "fault in EasyLabs",
        ),
        (
            Language::De,
            [
                "Grafiktreiber",
                "speichert noch einen Checkpoint",
                "Prozessor (CPU)",
            ],
            "Fehler in EasyLabs",
        ),
    ] {
        let text = message.text(language);
        for part in parts {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains(blame), "{text}");
        assert!(fault.text(language).contains(blame), "{blame}");
    }
}

/// Ends the calling thread with `reason`.
fn fail_with(reason: &str) {
    panic!("{reason}");
}

/// All of it in one test: the watch belongs to the whole program, and two tests at the same time
/// would take it from each other.
#[test]
fn a_fault_is_told_once_with_its_reason_and_its_place() {
    let (told, heard) = mpsc::channel();
    let watch = watch_faults(move |message| told.send(message.clone()).unwrap());
    // A background task that fails ends alone; the program goes on.
    let elsewhere = std::thread::spawn(|| fail_with("a task in the background"));
    assert!(elsewhere.join().is_err());
    watch.wait();
    assert!(heard.try_recv().is_err(), "only the watched thread is told");

    let caught = std::panic::catch_unwind(|| fail_with("the list of runs is empty"));
    assert!(caught.is_err());
    watch.wait();
    let message = heard.try_recv().expect("the fault is told");
    assert_eq!(message.code(), "EL-GUI-016");
    let text = message.text(Language::En);
    assert!(text.contains("the list of runs is empty"), "{text}");
    assert!(text.contains("last_message.rs:"), "{text}");

    // What fails on the way out says nothing new, and it goes on only once the first message
    // was read: it could end the program on the spot.
    let (told, heard) = mpsc::channel();
    let _watch = watch_faults(move |message| {
        std::thread::sleep(Duration::from_millis(50));
        told.send(message.text(Language::En)).unwrap();
    });
    for reason in ["the first fault", "one on the way out"] {
        assert!(std::panic::catch_unwind(|| fail_with(reason)).is_err());
    }
    let text = heard.try_recv().expect("the first fault was told by now");
    assert!(text.contains("the first fault"), "{text}");
    assert!(heard.try_recv().is_err(), "a fault is told once");
}

#[test]
fn a_long_or_misleading_detail_stays_readable() {
    let detail = format!("a\0b\u{202E}c{}", "x".repeat(50_000));
    let text = LastMessage::new("EL-GUI-015", detail).text(Language::De);
    assert!(text.contains("a[U+0000]b[U+202E]c"), "{text}");
    assert!(text.ends_with("x…"), "{text}");
    assert!(text.chars().count() < 2_500, "{}", text.chars().count());
}

#[test]
fn the_message_follows_the_language_of_the_settings() {
    for language in [Language::En, Language::De] {
        let scratch = scratch_folder("last-message");
        save_settings(&scratch, |settings| settings.language = Some(language));
        assert_eq!(language_without_window(Some(&home(&scratch))), language);
    }
}

/// What the program says when it is started with `variables` in its environment, and with no folder
/// for its settings but one they name. It has to end by itself, with a failure. A release build
/// shows what it says in a message window that waits for a click, so this is for debug builds only.
#[cfg(debug_assertions)]
fn said_by_a_start(variables: &[(&str, &std::ffi::OsStr)]) -> String {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let mut program = Command::new(env!("CARGO_BIN_EXE_easylabs-gui"))
        .env_remove(HOME_VARIABLE)
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let ended = loop {
        if let Some(ended) = program.try_wait().unwrap() {
            break ended;
        }
        if started.elapsed() > Duration::from_secs(120) {
            program.kill().unwrap();
            panic!("the program did not end by itself");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut said = String::new();
    let mut output = program.stderr.take().unwrap();
    output.read_to_string(&mut said).unwrap();
    assert!(!ended.success(), "{said}");
    said
}

/// A start that fails before there is a window ends with the reason, not in silence.
#[test]
#[cfg(debug_assertions)]
fn a_start_that_fails_says_why() {
    let said = said_by_a_start(&[(HOME_VARIABLE, "".as_ref())]);
    assert!(said.contains("EL-WB-003"), "{said}");
    assert!(said.contains(HOME_VARIABLE), "{said}");
}

/// So does one whose window nothing can draw. It is asked for a graphics interface that only a Mac
/// has, so this needs neither a graphics card nor a screen.
#[test]
#[cfg(all(debug_assertions, not(target_os = "macos")))]
fn a_window_that_nothing_can_draw_says_why() {
    let scratch = scratch_folder("no-graphics");
    let said = said_by_a_start(&[
        (HOME_VARIABLE, scratch.as_os_str()),
        ("WGPU_BACKEND", "metal".as_ref()),
    ]);
    assert_eq!(said.matches("(EL-GUI-015, ").count(), 1, "{said}");
}

/// What became of the settings of an earlier command line is said once, in the window. So a start
/// without a window leaves them to the next.
#[test]
#[cfg(all(debug_assertions, windows))]
fn a_start_without_a_window_takes_over_no_earlier_settings() {
    let scratch = scratch_folder("not-taken-over");
    let (local, roaming) = (scratch.join("local"), scratch.join("roaming"));
    let earlier = roaming.join("EasyLabs");
    std::fs::create_dir_all(&earlier).unwrap();
    let decisions = r#"{"schema_version":1,"projects":[],"free_runs":[]}"#;
    std::fs::write(earlier.join("trust.json"), decisions).unwrap();
    let said = said_by_a_start(&[
        ("LOCALAPPDATA", local.as_os_str()),
        ("APPDATA", roaming.as_os_str()),
        ("WGPU_BACKEND", "metal".as_ref()),
    ]);
    assert!(said.contains("EL-GUI-015"), "{said}");
    assert!(!local.join("EasyLabs").join("trust.json").exists());
}

/// What has to be known before the window opens is told once. A start that only follows another
/// one, to draw the window in another way, does not tell it again.
#[test]
#[cfg(all(debug_assertions, not(target_os = "macos")))]
fn only_the_first_start_tells_that_the_program_that_computes_is_missing() {
    let scratch = scratch_folder("told-once");
    let worker = scratch.join("easylabs-worker.exe");
    let start_after = |failed: &str| {
        said_by_a_start(&[
            (HOME_VARIABLE, scratch.as_os_str()),
            (easylabs_live::WORKER_VARIABLE, worker.as_os_str()),
            ("WGPU_BACKEND", "metal".as_ref()),
            ("EASYLABS_WINDOW_WITHOUT", failed.as_ref()),
        ])
    };
    let first = start_after("");
    assert!(first.contains("EL-GUI-017"), "{first}");
    let next = start_after("dx12");
    assert!(!next.contains("EL-GUI-017"), "{next}");
}
