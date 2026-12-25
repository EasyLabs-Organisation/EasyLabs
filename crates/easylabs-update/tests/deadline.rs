//! An answer counts only for a check that is still wanted and within its time. Every order
//! of request, redirect, status, body and failure is played on a test clock against every
//! deadline and every moment of stopping; what the check gives is held against a model
//! written here: the moment the whole answer is known, compared with the deadline and the
//! stop. No request and no read may begin once the check is stopped or late.
//!
//! Nothing is sent anywhere: the transports answer from memory.

mod support;

use easylabs_components::{
    CancelSignal,
    library::{HttpRequest, HttpResponse, Transport, TransportError},
};
use easylabs_update::{
    CheckOptions, Clock, Finding, Report, UpdateError, Version, check, check_with,
};
use std::{
    io::{Cursor, Read},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use support::{ADDRESS, MemoryTransport, Reply, list, release, source};

const MS: Duration = Duration::from_millis(1);

/// A clock that moves only when the server of the test lets time pass.
#[derive(Clone)]
struct TestClock {
    start: Instant,
    passed: Arc<Mutex<Duration>>,
    /// The moment the person stops the check, and the signal it stops.
    stop_at: Option<(Duration, CancelSignal)>,
}

impl TestClock {
    fn new(stop_at: Option<(Duration, CancelSignal)>) -> Self {
        let clock = Self {
            start: Instant::now(),
            passed: Arc::new(Mutex::new(Duration::ZERO)),
            stop_at,
        };
        clock.advance(Duration::ZERO);
        clock
    }

    fn elapsed(&self) -> Duration {
        *self.passed.lock().unwrap()
    }

    fn advance(&self, by: Duration) {
        let now = {
            let mut passed = self.passed.lock().unwrap();
            *passed += by;
            *passed
        };
        if let Some((at, stop)) = &self.stop_at
            && now >= *at
        {
            stop.cancel();
        }
    }
}

impl Clock for TestClock {
    fn now(&self) -> Instant {
        self.start + self.elapsed()
    }
}

/// What the server does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// 404 without a body.
    NotFound,
    /// 200 with an empty list.
    Empty,
    /// 200 with a list that holds a newer version.
    News,
    /// A redirect on the same host, then 200 with the list of `News`.
    Redirected,
    /// The connection fails.
    Fails,
}

/// A server on the test clock: each answer takes `answer` to come, each read of its body
/// `read` and gives at most `chunk` bytes. It writes down when each request and each read
/// began.
struct SlowServer {
    kind: Kind,
    answer: Duration,
    read: Duration,
    chunk: usize,
    clock: TestClock,
    began: Arc<Mutex<Vec<Duration>>>,
}

fn news() -> Vec<u8> {
    list(&[
        release("v99.0.0", "News", "Notes"),
        release("v0.1.0", "", ""),
    ])
}

struct SlowBody {
    bytes: Cursor<Vec<u8>>,
    read: Duration,
    chunk: usize,
    clock: TestClock,
    began: Arc<Mutex<Vec<Duration>>>,
}

impl Read for SlowBody {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.began.lock().unwrap().push(self.clock.elapsed());
        self.clock.advance(self.read);
        let end = buffer.len().min(self.chunk);
        self.bytes.read(&mut buffer[..end])
    }
}

impl Transport for SlowServer {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.began.lock().unwrap().push(self.clock.elapsed());
        self.clock.advance(self.answer);
        let first = !request.url.to_string().contains("second=1");
        let body = |bytes: Vec<u8>| -> Box<dyn Read + Send> {
            Box::new(SlowBody {
                bytes: Cursor::new(bytes),
                read: self.read,
                chunk: self.chunk,
                clock: self.clock.clone(),
                began: Arc::clone(&self.began),
            })
        };
        let answer = |status: u16, bytes: Vec<u8>, location: Option<String>| HttpResponse {
            status,
            content_length: Some(bytes.len() as u64),
            content_range: None,
            location,
            body: body(bytes),
        };
        Ok(match self.kind {
            Kind::NotFound => answer(404, Vec::new(), None),
            Kind::Empty => answer(200, b"[]".to_vec(), None),
            Kind::News => answer(200, news(), None),
            Kind::Redirected if first => {
                answer(302, Vec::new(), Some(format!("{ADDRESS}?second=1")))
            }
            Kind::Redirected => answer(200, news(), None),
            Kind::Fails => {
                return Err(TransportError {
                    detail: "the host was not found".to_owned(),
                });
            }
        })
    }
}

/// The result of the model, as a code or a finding.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Error(&'static str),
    Newer,
    Nothing,
}

fn outcome(result: &Result<Report, UpdateError>) -> Outcome {
    match result {
        Err(error) => Outcome::Error(error.code()),
        Ok(report) => match report.finding {
            Finding::Newer(_) => Outcome::Newer,
            Finding::NothingPublished => Outcome::Nothing,
            ref other => panic!("unexpected finding {other:?}"),
        },
    }
}

/// The moments a check of `kind` may look whether it is still wanted: before each request,
/// before each read, and once the whole answer is known (the last moment); and what the
/// answer is when it counts.
fn model(kind: Kind, answer: Duration, read: Duration, chunk: usize) -> (Vec<Duration>, Outcome) {
    // A body is known to be complete at the read that gives nothing.
    let reads = |bytes: usize| u32::try_from(bytes.div_ceil(chunk) + 1).unwrap();
    let body = |from: Duration, bytes: usize| -> Vec<Duration> {
        (0..=reads(bytes))
            .map(|index| from + read * index)
            .collect()
    };
    match kind {
        Kind::NotFound => (
            vec![Duration::ZERO, answer],
            Outcome::Error("EL-UPDATE-031"),
        ),
        Kind::Fails => (
            vec![Duration::ZERO, answer],
            Outcome::Error("EL-UPDATE-011"),
        ),
        Kind::Empty => (
            [vec![Duration::ZERO], body(answer, 2)].concat(),
            Outcome::Nothing,
        ),
        Kind::News => (
            [vec![Duration::ZERO], body(answer, news().len())].concat(),
            Outcome::Newer,
        ),
        Kind::Redirected => (
            [vec![Duration::ZERO, answer], body(answer * 2, news().len())].concat(),
            Outcome::Newer,
        ),
    }
}

/// What the check has to give: at the first moment it looks after the person stopped it,
/// it is stopped; at the first moment it looks after its deadline, it is late; else the
/// answer counts.
fn expected(
    moments: &[Duration],
    natural: Outcome,
    stop: Option<Duration>,
    deadline: Duration,
) -> Outcome {
    for moment in moments {
        if stop.is_some_and(|at| at <= *moment) {
            return Outcome::Error("EL-UPDATE-014");
        }
        if deadline <= *moment {
            return Outcome::Error("EL-UPDATE-010");
        }
    }
    natural
}

#[test]
fn an_answer_counts_only_while_it_is_wanted_and_within_its_time() {
    let kinds = [
        Kind::NotFound,
        Kind::Empty,
        Kind::News,
        Kind::Redirected,
        Kind::Fails,
    ];
    let mut cases = 0;
    let mut wrong = Vec::new();
    for kind in kinds {
        for answer in [0, 30, 60, 100].map(|ms| MS * ms) {
            for read in [0, 20, 50].map(|ms| MS * ms) {
                for whole in [1, 50, 100, 150, 400, 10_000].map(|ms| MS * ms) {
                    for stop in [None, Some(0), Some(40), Some(100), Some(250)] {
                        cases += 1;
                        let chunk = 64;
                        let signal = CancelSignal::new();
                        let stop_at = stop.map(|ms| (MS * ms, signal.clone()));
                        let clock = TestClock::new(stop_at);
                        let began = Arc::new(Mutex::new(Vec::new()));
                        let server = SlowServer {
                            kind,
                            answer,
                            read,
                            chunk,
                            clock: clock.clone(),
                            began: Arc::clone(&began),
                        };
                        let options = CheckOptions {
                            whole_time: whole,
                            ..CheckOptions::default()
                        };
                        let result = check_with(
                            &source(),
                            &server,
                            &Version::parse("1.0.0").unwrap(),
                            &options,
                            &clock,
                            &signal,
                        );
                        let (moments, natural) = model(kind, answer, read, chunk);
                        let stopped_at = stop.map(|ms| MS * ms);
                        let expected = expected(&moments, natural, stopped_at, whole);
                        let got = outcome(&result);
                        let case = format!(
                            "{kind:?}, answer {answer:?}, read {read:?}, deadline {whole:?}, stop {stopped_at:?}"
                        );
                        if got != expected {
                            wrong.push(format!("{case}: {got:?}, the model says {expected:?}"));
                        }
                        // Nothing begins once the check is stopped or late.
                        let limit = stopped_at.map_or(whole, |at| at.min(whole));
                        let late: Vec<Duration> = began
                            .lock()
                            .unwrap()
                            .iter()
                            .copied()
                            .filter(|moment| *moment >= limit)
                            .collect();
                        if !late.is_empty() {
                            wrong.push(format!("{case}: steps began at {late:?}"));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 1_800);
    assert!(
        wrong.is_empty(),
        "{} of {cases} cases differ:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The same on the clock of the system, through the plain check: a status that comes after
/// the deadline is a time-out, and so is an answer whose end comes after it.
#[test]
fn a_late_status_or_a_late_end_of_the_answer_is_a_time_out() {
    let late_status = MemoryTransport::new(|_, _| {
        std::thread::sleep(Duration::from_millis(150));
        Reply::Status(404, Vec::new())
    });
    let options = CheckOptions {
        whole_time: Duration::from_millis(40),
        ..CheckOptions::default()
    };
    let current = Version::parse("1.0.0").unwrap();
    assert_eq!(
        check(&source(), &late_status, &current, &options).unwrap_err(),
        UpdateError::TimedOut
    );

    // "[" after 120 ms, "]" after 240 ms, the end after 360 ms.
    let trickle =
        MemoryTransport::new(|_, _| Reply::Trickles(b"[]".to_vec(), Duration::from_millis(120)));
    let options = CheckOptions {
        whole_time: Duration::from_millis(310),
        ..CheckOptions::default()
    };
    assert_eq!(
        check(&source(), &trickle, &current, &options).unwrap_err(),
        UpdateError::TimedOut
    );
}
