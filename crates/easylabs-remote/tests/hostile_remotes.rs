//! A remote that lies or never stops: lists of machines that come back to an earlier page
//! or never end, an upload the machine spoils again and again, short commands that print
//! without end, names and texts that would change how other text is shown. Everything
//! ends, with an error that says what happened, after a bounded number of steps.
//!
//! The tests give every call a deadline of their own, so that a crate that loops forever
//! fails the test (cancelled) instead of hanging it.

mod common;

use common::{
    Browser, BrowserMode, TempDir, colab,
    fake::{Fake, Pages, google_error},
    remote,
    ssh::{Lab, WORK_DIR},
};
use easylabs_remote::{
    Accelerator, Cancel, MachineRequest, MemoryTokenStore, RemoteRuntime, ResourceSample, Shape,
    parse_frame, parse_nvidia_smi,
};
use serde_json::json;
use std::time::{Duration, Instant};

/// A cancel signal that is given by itself after `seconds`: the safety net of the tests.
fn deadline(seconds: u64) -> Cancel {
    Cancel::with_deadline(Instant::now() + Duration::from_secs(seconds))
}

fn signed_in(fake: &Fake) -> easylabs_remote::ColabRuntime {
    let store = MemoryTokenStore::new();
    let mut runtime = colab(fake, &store);
    runtime
        .sign_in(&mut Browser::new(fake, BrowserMode::Visit), &Cancel::new())
        .expect("sign-in");
    runtime
}

#[test]
fn a_list_of_machines_that_comes_back_to_an_earlier_page_ends() {
    let fake = Fake::start();
    let mut runtime = signed_in(&fake);
    fake.state().pages = Pages::Cycle;
    let error = runtime.machines(&deadline(5)).expect_err("a cycle");
    assert_eq!(error.code(), "EL-REMOTE-043", "{error}");
    let asked = fake.state().list_requests;
    assert!(asked <= 3, "{asked} pages were asked for");
}

#[test]
fn a_list_of_machines_without_end_ends() {
    let fake = Fake::start();
    let mut runtime = signed_in(&fake);
    fake.state().pages = Pages::Endless;
    let error = runtime.machines(&deadline(10)).expect_err("no end");
    assert_eq!(error.code(), "EL-REMOTE-043", "{error}");
    let asked = fake.state().list_requests;
    assert!(asked <= 100, "{asked} pages were asked for");
}

#[test]
fn the_machines_a_runtime_knows_do_not_grow_with_every_list() {
    let fake = Fake::start();
    let mut runtime = signed_in(&fake);
    fake.state().pages = Pages::FreshNames;
    for _ in 0..20 {
        let listed = runtime.machines(&deadline(5)).expect("list");
        assert_eq!(listed.len(), 5);
    }
    let shown = format!("{runtime:?}");
    let known = shown.matches("fresh-").count();
    assert!(known <= 5, "the runtime keeps {known} machines: {shown}");
}

#[test]
fn an_upload_the_machine_spoils_again_and_again_ends() {
    let lab = Lab::with(
        "spoiled-upload",
        json!({"keep_part": true, "counts": {"sha_wrong": 10_000}}),
    );
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let bytes = common::pattern(20_000, 4);
    let source = lab.dir.file("model.bin", &bytes);
    let to = remote(&format!("{WORK_DIR}/model.bin"));
    // A partial copy of an earlier attempt is on the machine already.
    let part = lab.file(&format!("{WORK_DIR}/model.bin.part"));
    std::fs::create_dir_all(part.parent().expect("folder")).expect("folder");
    std::fs::write(&part, &bytes[..1000]).expect("partial copy");
    let error = runtime
        .upload(&machine, &source, &to, &mut |_| {}, &deadline(10))
        .expect_err("spoiled");
    assert_eq!(error.code(), "EL-REMOTE-032", "{error}");
    let calls = lab.calls().len();
    assert!(calls <= 40, "{calls} calls of ssh");
}

#[test]
fn a_short_command_that_writes_errors_without_end_is_cut_off() {
    for tag in ["size", "hash"] {
        let lab = Lab::with("stderr-flood", json!({"stderr_flood": tag}));
        let mut runtime = lab.runtime();
        let machine = runtime.machine_id().clone();
        let file = lab.file(&format!("{WORK_DIR}/data.bin"));
        std::fs::create_dir_all(file.parent().expect("folder")).expect("folder");
        std::fs::write(&file, b"data").expect("file");
        let started = Instant::now();
        let error = runtime
            .checksum(
                &machine,
                &remote(&format!("{WORK_DIR}/data.bin")),
                &deadline(20),
            )
            .expect_err(tag);
        assert_eq!(error.code(), "EL-REMOTE-043", "{tag}: {error}");
        assert!(started.elapsed() < Duration::from_secs(20), "{tag}");
    }
}

#[test]
fn a_checksum_command_that_prints_without_end_is_cut_off() {
    let fake = Fake::start();
    let mut runtime = signed_in(&fake);
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect("machine");
    fake.state().checksum_flood = true;
    let dir = TempDir::new("checksum-flood");
    let error = runtime
        .download(
            &machine.id,
            &remote("/content/data.bin"),
            &dir.path().join("data.bin"),
            None,
            &mut |_| {},
            &deadline(20),
        )
        .expect_err("endless");
    assert_eq!(error.code(), "EL-REMOTE-043", "{error}");
}

/// Characters that change how the text around them is shown: escape sequences of a
/// terminal, a line break of its own, and the controls of the writing direction.
const UNSAFE: &[char] = &[
    '\u{1b}', '\u{7}', '\u{85}', '\u{2028}', '\u{2029}', '\u{200e}', '\u{200f}', '\u{202a}',
    '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    '\u{61c}',
];

fn holds_unsafe(text: &str) -> Option<char> {
    text.chars().find(|character| UNSAFE.contains(character))
}

#[test]
fn text_that_changes_how_other_text_shows_is_refused_from_the_machine() {
    for unsafe_char in UNSAFE {
        let escaped = format!("\\u{:04x}", u32::from(*unsafe_char));
        // A measurement with such a graphics card name.
        let sample = format!(
            r#"{{"schema_version":1,"at_ms":1,"ram_used_mib":1,"ram_total_mib":2,"gpus":[{{"index":0,"name":"T4{escaped}x","mem_used_mib":1,"mem_total_mib":2}}]}}"#
        );
        assert!(
            ResourceSample::from_json(&sample).is_err(),
            "{escaped} in a card name"
        );
        let frame = format!("@easylabs/1 resources {sample}");
        assert!(parse_frame(&frame).is_err(), "{escaped} in a frame");
        // An error frame of the worker.
        let frame = format!("@easylabs/1 error E1 gone{unsafe_char}x");
        let error = parse_frame(&frame).expect_err("an error frame with it");
        for text in [error.to_string(), format!("{error:?}")] {
            assert_eq!(holds_unsafe(&text), None, "{escaped}: {text:?}");
        }
        // A line of nvidia-smi.
        let line = format!("0, Tesla{unsafe_char}T4, 1, 2, 3, 4");
        let error = parse_nvidia_smi(&line).expect_err("a card name with it");
        assert_eq!(holds_unsafe(&error.to_string()), None, "{escaped}");
    }
}

#[test]
fn an_error_of_google_shows_no_text_that_changes_other_text() {
    let fake = Fake::start();
    let mut runtime = signed_in(&fake);
    let message = format!(
        "no capacity\u{1b}[2J\u{202e}gnimoc\u{2066}x\u{85}y{}",
        "\u{200f}"
    );
    fake.state().create_http_failures.push_back((
        400,
        google_error(
            400,
            "FAILED_PRECONDITION",
            &message,
            Some("STOCKOUT\u{202e}"),
        ),
    ));
    let error = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect_err("refused");
    for text in [error.to_string(), format!("{error:?}")] {
        assert_eq!(holds_unsafe(&text), None, "{text:?}");
    }
}

#[test]
fn a_machine_name_or_card_name_that_is_no_plain_name_is_not_taken() {
    let fake = Fake::start();
    let mut runtime = signed_in(&fake);
    {
        let mut state = fake.state();
        state.specs.push(json!({"key": {"variant": "VARIANT_GPU", "accelerator": "T4\u{1b}[31m", "shape": "SHAPE_STANDARD"}, "eligible": true}));
        state.specs.push(json!({"key": {"variant": "VARIANT_GPU", "accelerator": "x".repeat(10_000), "shape": "SHAPE_STANDARD"}, "eligible": true}));
    }
    let offers = runtime.offers(&Cancel::new()).expect("offers");
    for offer in &offers {
        let name = offer.accelerator.to_string();
        assert_eq!(holds_unsafe(&name), None, "{name:?}");
        assert!(name.len() <= 300, "a name of {} bytes", name.len());
    }
    // A machine in the list whose name is far too long or holds a control character.
    for name in ["x".repeat(5_000), "rt\u{1b}[2J".to_owned()] {
        let fake = Fake::start();
        let mut runtime = signed_in(&fake);
        fake.state().runtimes.insert(
            name.clone(),
            common::fake::Runtime {
                spec: json!({"variant": "VARIANT_CPU", "accelerator": "NONE", "shape": "SHAPE_STANDARD"}),
                version: Some("v\u{202e}1".to_owned()),
                proxy_token: "proxy-hostile".to_owned(),
                expire_unix: 4_000_000_000,
                files: Default::default(),
                executable: Default::default(),
                dirs: Default::default(),
                kernels: Default::default(),
                runs: Default::default(),
                chunks: Default::default(),
            },
        );
        let error = runtime.machines(&Cancel::new()).expect_err(&name);
        assert_eq!(error.code(), "EL-REMOTE-043", "{error}");
        assert!(
            error.to_string().len() < 2_000,
            "{}",
            error.to_string().len()
        );
        assert_eq!(holds_unsafe(&error.to_string()), None);
    }
}

#[test]
fn a_system_that_is_not_linux_or_macos_is_refused_and_a_greeting_is_not_mistaken() {
    let lab = Lab::with("mingw", json!({"system": "mingw"}));
    let error = lab
        .runtime()
        .check_connection(&Cancel::new())
        .expect_err("Git Bash on Windows");
    assert_eq!(error.code(), "EL-REMOTE-107", "{error}");
    let lab = Lab::with("banner", json!({"system": "banner"}));
    let report = lab
        .runtime()
        .check_connection(&Cancel::new())
        .expect("a greeting before the answer");
    assert_eq!(report.system.as_str(), "Linux");
}

#[test]
fn an_error_holds_no_endless_text_of_the_machine() {
    // A frame line of a megabyte: the error that refuses it quotes a short piece only.
    let line = format!("@easylabs/1 bogus {}", "x".repeat(1 << 20));
    let error = parse_frame(&line).expect_err("refused");
    assert!(
        error.to_string().len() < 1_000,
        "{}",
        error.to_string().len()
    );
    let error = parse_nvidia_smi(&format!("0, {}, 1", "y".repeat(1 << 20))).expect_err("refused");
    assert!(
        error.to_string().len() < 1_000,
        "{}",
        error.to_string().len()
    );
}
