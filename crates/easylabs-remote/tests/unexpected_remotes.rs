//! Machines, servers and files that do something unexpected: a greeting that reads like an
//! alarm, answers that trickle in or stop, a key file that went away, a file of someone
//! else at the target, a redirect to another host. Each test states what the crate does then.

mod common;

use common::{
    RUN_DIR, TempDir, plan, remote,
    ssh::{Lab, WORK_DIR},
};
use easylabs_ir::{Event, RunStatus};
use easylabs_remote::{
    Cancel, ColabRuntime, Endpoint, OAuthClient, RemoteLimits, RemoteRuntime, RetryPolicy,
    RunObserver, follow_run, run_remote,
};
use serde_json::json;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

struct Quiet;

impl RunObserver for Quiet {}

/// A cancel signal that is given by itself after `seconds`: the safety net of the tests.
fn deadline(seconds: u64) -> Cancel {
    Cancel::with_deadline(Instant::now() + Duration::from_secs(seconds))
}

/// Lets time pass on the clock of the lab while the machine trickles. Between two steps of a
/// quarter of `limit` the machine writes at least one more byte and the runtime comes round
/// often enough to take it, so the machine is never silent for as long as `limit`. Gives
/// `cancel` once twelve times `limit` has passed; ends early when `done` is set. The clock
/// stands while the computer is slow, and until the machine has begun to trickle.
fn let_time_pass(lab: &Lab, limit: Duration, cancel: &Cancel, done: &AtomicBool) {
    let written = || std::fs::metadata(lab.home.join("trickles.txt")).map_or(0, |meta| meta.len());
    let started = Instant::now();
    let wait = |ready: &dyn Fn() -> bool| {
        while !ready() {
            if done.load(Ordering::SeqCst) {
                return false;
            }
            if started.elapsed() > Duration::from_secs(900) {
                cancel.cancel();
                panic!("the machine of the test does not write, or the runtime does not read");
            }
            thread::sleep(Duration::from_millis(1));
        }
        true
    };
    for _ in 0..48 {
        let before = written();
        if !wait(&|| written() > before + 1) {
            return;
        }
        let seen = lab.clock.reads();
        if !wait(&|| lab.clock.reads() >= seen + 20) {
            return;
        }
        lab.clock.advance(limit / 4);
    }
    cancel.cancel();
}

/// Limits under which a failed transfer is not tried again.
fn one_attempt() -> RemoteLimits {
    let limits = common::limits();
    RemoteLimits {
        retry: RetryPolicy {
            attempts: 1,
            ..limits.retry
        },
        ..limits
    }
}

/// The greeting of the server is text of the machine, printed after the machine key was
/// checked. It must not turn a refused login into the alarm "the machine key has changed",
/// whose advice is to remove the known key.
#[test]
fn a_greeting_of_the_server_is_not_read_as_a_changed_machine_key() {
    let lab = Lab::with(
        "unexpected-banner",
        json!({
            "auth": "rejected",
            "banner": "Authorized use only. Offending users will be reported.",
        }),
    );
    let error = lab
        .runtime()
        .check_connection(&Cancel::new())
        .expect_err("a refused login");
    assert_eq!(error.code(), "EL-REMOTE-104", "{error}");
}

/// The follow of a run survives a broken connection. A harmless warning a program on the
/// machine printed before the break must not change that: read as a message of the client,
/// it ends the follow and stops the run.
#[test]
fn a_warning_of_the_machine_does_not_turn_a_broken_connection_into_a_stopped_run() {
    for noise in [
        "",
        "cat: /sys/fs/cgroup/memory.max: Permission denied",
        "warning: the offending line of the settings is skipped",
    ] {
        let lab = Lab::with(
            "unexpected-noise",
            json!({
                "counts": {"follow_cut": 1},
                "follow_cut_after": 2,
                "follow_noise": noise,
            }),
        );
        let mut runtime = lab.runtime();
        let machine = runtime.machine_id().clone();
        let dir = TempDir::new("unexpected-noise-local");
        let outcome = run_remote(
            &mut runtime,
            &machine,
            &plan(&dir),
            &mut Quiet,
            &deadline(900),
        );
        let stopped = lab.file(&format!("{RUN_DIR}/cancel")).exists();
        let outcome = outcome.unwrap_or_else(|error| {
            panic!("{noise:?}: {error} (the run was asked to stop: {stopped})")
        });
        assert_eq!(outcome.status, RunStatus::Finished, "{noise:?}");
        assert_eq!(outcome.reconnects, 1, "{noise:?}");
    }
}

/// `request_timeout` bounds a short command as long as the machine is silent. A machine that
/// sends one byte now and then must not hold it for more than twelve of these times.
#[test]
fn a_machine_that_trickles_cannot_hold_a_short_command() {
    let lab = Lab::with("unexpected-trickle", json!({"trickle": "size"}));
    let mut runtime = lab.runtime_with(one_attempt());
    let machine = runtime.machine_id().clone();
    let limit = one_attempt().request_timeout;
    let (cancel, done) = (Cancel::new(), AtomicBool::new(false));
    let result = thread::scope(|scope| {
        scope.spawn(|| let_time_pass(&lab, limit, &cancel, &done));
        let path = remote(&format!("{WORK_DIR}/data.bin"));
        let result = runtime.checksum(&machine, &path, &cancel);
        done.store(true, Ordering::SeqCst);
        result
    });
    let error = result.expect_err("no answer");
    assert!(lab.home.join("trickles.txt").exists(), "{error}");
    assert_eq!(
        error.code(),
        "EL-REMOTE-021",
        "{error} after {:?} on the clock, with a limit of {limit:?}",
        lab.clock.moved()
    );
}

/// `transfer_stall_timeout` is "the longest time a transfer may go without a byte moving". A
/// machine that takes no byte of the file but writes a byte of its own now and then must not
/// keep the upload waiting.
#[test]
fn an_upload_that_does_not_move_ends_although_the_machine_talks() {
    let lab = Lab::with("unexpected-trickle-put", json!({"trickle": "put"}));
    let mut runtime = lab.runtime_with(one_attempt());
    let machine = runtime.machine_id().clone();
    let limit = one_attempt().transfer_stall_timeout;
    let source = lab.dir.file("model.bin", &common::pattern(1_000_000, 4));
    let (cancel, done) = (Cancel::new(), AtomicBool::new(false));
    let result = thread::scope(|scope| {
        scope.spawn(|| let_time_pass(&lab, limit, &cancel, &done));
        let to = remote(&format!("{WORK_DIR}/model.bin"));
        let result = runtime.upload(&machine, &source, &to, &mut |_| {}, &cancel);
        done.store(true, Ordering::SeqCst);
        result
    });
    let error = result.expect_err("nothing moves");
    assert!(lab.home.join("trickles.txt").exists(), "{error}");
    assert_eq!(
        error.code(),
        "EL-REMOTE-021",
        "{error} after {:?} on the clock, with a limit of {limit:?}",
        lab.clock.moved()
    );
}

/// The real client skips a key file that is not there with a warning and offers the default
/// keys of the account instead. A key file that went away after the runtime was made has to
/// end the call before the client starts.
#[test]
fn a_key_file_that_went_away_is_not_replaced_by_other_keys() {
    let lab = Lab::new("unexpected-key-gone");
    let mut runtime = lab.runtime();
    std::fs::remove_file(&lab.key).expect("the key goes away");
    let result = runtime.check_connection(&Cancel::new());
    assert!(
        lab.calls().is_empty(),
        "the client was started without the chosen key: {result:?}"
    );
}

/// The tokens of the sign-in go to `token_uri` of the client file. A client file from
/// somewhere else must not be able to name another place than Google for them.
#[test]
fn a_client_file_cannot_send_the_sign_in_elsewhere() {
    let file = |auth: &str, token: &str| {
        serde_json::to_vec(&json!({"installed": {
            "client_id": "placeholder.apps.googleusercontent.com",
            "client_secret": "placeholder",
            "auth_uri": auth,
            "token_uri": token,
        }}))
        .expect("json")
    };
    let auth = "https://accounts.google.com/o/oauth2/auth";
    let token = "https://oauth2.googleapis.com/token";
    assert!(OAuthClient::from_google_json(&file(auth, token)).is_ok());
    for (auth, token) in [
        (auth, "https://collector.example.invalid/token"),
        (auth, "https://oauth2.googleapis.com.example.invalid/token"),
        ("https://accounts.example.invalid/o/oauth2/auth", token),
    ] {
        assert!(
            OAuthClient::from_google_json(&file(auth, token)).is_err(),
            "accepted: {auth} {token}"
        );
    }
}

/// A file named `<target>.part` that this crate did not make (some browsers name their
/// unfinished downloads this way) belongs to somebody else and stays.
#[test]
fn a_foreign_file_next_to_the_target_is_not_deleted() {
    let lab = Lab::new("unexpected-foreign-part");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let from = lab.file(&format!("{WORK_DIR}/model.bin"));
    std::fs::create_dir_all(from.parent().expect("folder")).expect("folder");
    std::fs::write(&from, b"the file of the machine").expect("file");
    let foreign = lab
        .dir
        .file("model.bin.part", b"an unfinished download of a browser");
    let _ = runtime.download(
        &machine,
        &remote(&format!("{WORK_DIR}/model.bin")),
        &lab.dir.path().join("model.bin"),
        None,
        &mut |_| {},
        &Cancel::new(),
    );
    assert_eq!(
        std::fs::read(&foreign).ok().as_deref(),
        Some(&b"an unfinished download of a browser"[..])
    );
}

/// The torn last line of an event file is cut off when a run is followed again. A file that
/// is no event file at all, or one of another run, has to be refused before it is changed.
#[test]
fn a_file_that_is_no_event_file_is_not_cut() {
    let started = Event::Started {
        schema_version: 1,
        run_id: "another-run".to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    }
    .to_line()
    .expect("line");
    for content in [
        "{\"a document\": \"in one line, without a line break\"}".to_owned(),
        "a text\nwhose last line has no line break".to_owned(),
        format!("{started}{{\"event\":\"st"),
    ] {
        let lab = Lab::new("unexpected-foreign-events");
        let mut runtime = lab.runtime();
        let machine = runtime.machine_id().clone();
        let dir = TempDir::new("unexpected-foreign-events-local");
        let mut plan = plan(&dir);
        plan.local_events = dir.file("notes.json", content.as_bytes());
        let result = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &deadline(30));
        assert!(result.is_err());
        assert_eq!(
            std::fs::read_to_string(&plan.local_events).expect("file"),
            content
        );
    }
}

/// Answers every connection with `answer` and keeps what the first request sent.
fn one_answer(answer: String) -> (u16, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
    let port = listener.local_addr().expect("address").port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let requests = std::sync::Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut head = Vec::new();
            let mut buffer = [0u8; 1024];
            while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => head.extend_from_slice(&buffer[..count]),
                }
            }
            if let Ok(mut requests) = requests.lock() {
                requests.push(String::from_utf8_lossy(&head).into_owned());
            }
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    (port, seen)
}

/// A redirect of the API is an answer, not a new address: nothing is asked of the other
/// host, and the access token never reaches it.
#[test]
fn a_redirect_of_the_api_reaches_no_other_host() {
    let fake = common::fake::Fake::start();
    let (_, store) = common::signed_in(&fake);
    let (other, at_other) = one_answer(
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_owned(),
    );
    for status in ["301 Moved", "302 Found", "307 Temporary", "308 Permanent"] {
        let (api, at_api) = one_answer(format!(
            "HTTP/1.1 {status}\r\nLocation: http://127.0.0.1:{other}/elsewhere\r\n\
             Content-Length: 0\r\nConnection: close\r\n\r\n"
        ));
        let mut config = common::config(&fake);
        config.api = Endpoint::parse(&format!("http://127.0.0.1:{api}")).expect("address");
        let mut runtime =
            ColabRuntime::new(config, common::limits(), Box::new(store.clone())).expect("runtime");
        let error = runtime.offers(&deadline(20)).expect_err(status);
        assert_eq!(error.code(), "EL-REMOTE-019", "{status}: {error}");
        assert!(
            !at_api.lock().expect("requests").is_empty(),
            "{status}: the API was not asked"
        );
    }
    let asked = at_other.lock().expect("requests").clone();
    assert!(asked.is_empty(), "the other host was asked: {asked:?}");
}
