//! A small HTTP server on 127.0.0.1 for the tests of the real transport. It records every
//! request with its headers and answers what the test asks for. It speaks plain HTTP: the
//! transport reaches it only through its constructor for tests.

#![allow(dead_code)]

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

/// One request as the server saw it.
#[derive(Debug, Clone)]
pub struct Recorded {
    /// The path with its query, as sent.
    pub path: String,
    /// The headers, with names in lower case.
    pub headers: Vec<(String, String)>,
}

impl Recorded {
    /// The value of the header `name`, if it was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// What the server answers to one request.
#[derive(Debug, Clone)]
pub enum Answer {
    /// A complete answer; `Content-Length` is the length of the body unless `headers`
    /// names one.
    Full {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    /// Announces `announced` bytes, sends `body` and closes the connection.
    BreaksOff {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        announced: u64,
    },
    /// Announces `announced` bytes, sends `body` and then stays silent until the server
    /// ends.
    FallsSilent { body: Vec<u8>, announced: u64 },
    /// Reads the request and never answers until the server ends.
    NeverReplies,
}

impl Answer {
    /// `200` with `body`.
    pub fn ok(body: &[u8]) -> Self {
        Self::Full {
            status: 200,
            headers: Vec::new(),
            body: body.to_vec(),
        }
    }

    /// A redirect with `status` to `location`.
    pub fn redirect(status: u16, location: &str) -> Self {
        Self::Full {
            status,
            headers: vec![("Location".to_owned(), location.to_owned())],
            body: Vec::new(),
        }
    }

    /// `206` with the part of `whole` from `from` on and its `Content-Range`.
    pub fn part(whole: &[u8], from: usize) -> Self {
        Self::Full {
            status: 206,
            headers: vec![(
                "Content-Range".to_owned(),
                format!("bytes {from}-{}/{}", whole.len() - 1, whole.len()),
            )],
            body: whole[from..].to_vec(),
        }
    }
}

type Route = dyn Fn(&Recorded, usize) -> Answer + Send + Sync;

/// The server; it stops when dropped, and so does every connection it holds open.
pub struct LoopbackServer {
    port: u16,
    recorded: Arc<Mutex<Vec<Recorded>>>,
    stop: Arc<AtomicBool>,
    release: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl LoopbackServer {
    /// Starts a server that answers the `n`-th request (counted from 0) `request` with
    /// `route(request, n)`.
    pub fn start(route: impl Fn(&Recorded, usize) -> Answer + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let route: Arc<Route> = Arc::new(route);
        let thread = {
            let recorded = Arc::clone(&recorded);
            let stop = Arc::clone(&stop);
            let release = Arc::clone(&release);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let recorded = Arc::clone(&recorded);
                    let release = Arc::clone(&release);
                    let route = Arc::clone(&route);
                    std::thread::spawn(move || serve(stream, &recorded, &release, route.as_ref()));
                }
            })
        };
        Self {
            port,
            recorded,
            stop,
            release,
            thread: Some(thread),
        }
    }

    /// The port on 127.0.0.1.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Every request so far, in order.
    pub fn requests(&self) -> Vec<Recorded> {
        self.recorded.lock().unwrap().clone()
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let (released, changed) = &*self.release;
        *released.lock().unwrap() = true;
        changed.notify_all();
        // Wakes the accepting thread, which then sees `stop`.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(
    mut stream: TcpStream,
    recorded: &Mutex<Vec<Recorded>>,
    release: &(Mutex<bool>, Condvar),
    route: &Route,
) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let index = {
        let mut all = recorded.lock().unwrap();
        all.push(request.clone());
        all.len() - 1
    };
    let wait_for_release = || {
        let (released, changed) = release;
        let mut done = released.lock().unwrap();
        while !*done {
            done = changed.wait(done).unwrap();
        }
    };
    match route(&request, index) {
        Answer::Full {
            status,
            headers,
            body,
        } => {
            let announced = headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-length"));
            let mut head = head(status, &headers);
            if !announced {
                head.push_str(&format!("Content-Length: {}\r\n", body.len()));
            }
            head.push_str("\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
        Answer::BreaksOff {
            status,
            headers,
            body,
            announced,
        } => {
            let mut head = head(status, &headers);
            head.push_str(&format!("Content-Length: {announced}\r\n\r\n"));
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
        Answer::FallsSilent { body, announced } => {
            let mut head = head(200, &[]);
            head.push_str(&format!("Content-Length: {announced}\r\n\r\n"));
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
            wait_for_release();
        }
        Answer::NeverReplies => wait_for_release(),
    }
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

fn head(status: u16, headers: &[(String, String)]) -> String {
    let mut head = format!("HTTP/1.1 {status} Test\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head
}

/// Reads the request line and headers; `None` for a connection that sends no request.
fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut bytes = Vec::new();
    let mut block = [0_u8; 1024];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        let count = stream.read(&mut block).ok()?;
        if count == 0 || bytes.len() > 64 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&block[..count]);
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split(' ');
    let method = parts.next()?;
    assert_eq!(method, "GET", "the transport only ever sends GET");
    let path = parts.next()?.to_owned();
    let headers = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Some(Recorded { path, headers })
}
