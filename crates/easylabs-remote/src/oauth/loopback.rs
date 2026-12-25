//! The receiver on 127.0.0.1 that Google's sign-in page sends the browser back to.
//!
//! It listens on a free port that the system picks, only on the loopback address, only
//! while a sign-in waits. It answers every request with a short page and takes only an
//! answer that carries the random `state` of this sign-in, so that another program on the
//! computer cannot slip in a code of its own. A connection has a time of its own as a whole,
//! so that a program that sends a byte now and then cannot hold up a cancel.

use crate::{RemoteError, Secret, endpoint::decode_query};
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::{Duration, Instant},
};

/// What came back from the sign-in page.
pub(crate) enum Reply {
    /// The authorization code.
    Code(Secret),
    /// Google reported an error, such as `access_denied`.
    Error(String),
}

/// The listening receiver.
pub(crate) struct Receiver {
    listener: TcpListener,
    port: u16,
}

/// The longest request head the receiver reads.
const HEAD_BYTES: usize = 16 * 1024;

/// Google sent a code. Whether the sign-in works shows only when EasyLabs has exchanged it.
const PAGE_CODE: &str = "<!doctype html><meta charset=\"utf-8\"><title>EasyLabs</title><p>Google has answered. You can close this window and return to EasyLabs, which finishes the sign-in.</p>";
/// Google sent an error, for example because the person refused.
const PAGE_REFUSED: &str = "<!doctype html><meta charset=\"utf-8\"><title>EasyLabs</title><p>Google did not grant access, so you are not signed in. You can close this window and return to EasyLabs.</p>";
const PAGE_OTHER: &str = "<!doctype html><meta charset=\"utf-8\"><title>EasyLabs</title><p>This address does not belong to the sign-in EasyLabs is waiting for.</p>";

impl Receiver {
    /// Starts listening on 127.0.0.1 on a free port.
    pub(crate) fn bind() -> Result<Self, RemoteError> {
        let failed = |_: std::io::Error| RemoteError::SignInFailed {
            reason: "no local receiver for the sign-in could be opened",
            code: None,
        };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        Ok(Self { listener, port })
    }

    /// The address Google sends the browser back to.
    pub(crate) fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Takes the next waiting connection, if there is one, and returns its answer if it
    /// carries `state`. Reading a connection takes `limit` at most, however slowly its other
    /// end sends, and so does each write of the short answer.
    pub(crate) fn poll(&self, state: &str, limit: Duration) -> Option<Reply> {
        let stream = match self.listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == ErrorKind::WouldBlock => return None,
            Err(_) => return None,
        };
        let target = read_target(&stream, limit);
        let answer = target.as_deref().and_then(|target| {
            let query = target.strip_prefix("/?")?;
            parse_answer(query, state)
        });
        let (status, page) = match &answer {
            Some(Reply::Code(_)) => (200, PAGE_CODE),
            Some(Reply::Error(_)) => (200, PAGE_REFUSED),
            None => (400, PAGE_OTHER),
        };
        respond(stream, status, page);
        answer
    }

    /// Reads an address the person pasted from the browser; it has to lead to this
    /// receiver and carry `state`.
    pub(crate) fn pasted(&self, address: &str, state: &str) -> Option<Reply> {
        let address = address.trim();
        let rest = address.strip_prefix(&self.redirect_uri())?;
        let query = rest.strip_prefix("/?").or_else(|| rest.strip_prefix('?'))?;
        parse_answer(query, state)
    }
}

/// Reads the request line and returns its target, such as `/?state=..&code=..`. The whole
/// request head has to arrive within `limit`.
fn read_target(stream: &TcpStream, limit: Duration) -> Option<String> {
    let end = Instant::now() + limit;
    stream.set_nonblocking(false).ok()?;
    stream.set_write_timeout(Some(limit)).ok()?;
    let mut head = Vec::new();
    let mut buffer = [0u8; 1024];
    let mut reader = stream;
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        let count = reader.read(&mut buffer).ok()?;
        if count == 0 {
            break;
        }
        head.extend_from_slice(&buffer[..count]);
        if head.len() > HEAD_BYTES {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&head);
    let line = text.lines().next()?;
    let mut parts = line.split(' ');
    match (parts.next(), parts.next()) {
        (Some("GET"), Some(target)) => Some(target.to_owned()),
        _ => None,
    }
}

fn respond(mut stream: TcpStream, status: u16, page: &str) {
    let reason = if status == 200 { "OK" } else { "Bad Request" };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        page.len()
    );
    // The page is a courtesy for the person; if the browser has gone, nothing is lost.
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(page.as_bytes()))
        .and_then(|()| stream.flush());
}

/// The answer in a query, if it carries `state`.
fn parse_answer(query: &str, state: &str) -> Option<Reply> {
    let pairs = decode_query(query);
    let value = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    if value("state")? != state {
        return None;
    }
    if let Some(error) = value("error") {
        return Some(Reply::Error(error));
    }
    value("code")
        .filter(|code| !code.is_empty())
        .map(|code| Reply::Code(Secret::new(code)))
}

#[cfg(test)]
mod tests {
    use super::{Receiver, Reply};
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, TcpStream},
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    /// Polls until the visitor has its page, and returns the reply the receiver took from it.
    fn poll_until(receiver: &Receiver, done: &mpsc::Receiver<String>) -> (Option<Reply>, String) {
        let started = Instant::now();
        let mut reply = None;
        loop {
            if let Some(taken) = receiver.poll("state-1", Duration::from_secs(20)) {
                reply = Some(taken);
            }
            if let Ok(page) = done.try_recv() {
                return (reply, page);
            }
            assert!(started.elapsed() < Duration::from_secs(60), "no answer");
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Asks for `target` as a browser does; the page arrives at the returned end.
    fn visit(port: u16, target: &'static str) -> mpsc::Receiver<String> {
        let (page, done) = mpsc::channel();
        thread::spawn(move || {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
            stream
                .write_all(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                .expect("request");
            let mut text = String::new();
            let _ = stream.read_to_string(&mut text);
            let _ = page.send(text);
        });
        done
    }

    #[test]
    fn the_page_says_what_google_answered() {
        let receiver = Receiver::bind().expect("receiver");
        let (reply, page) =
            poll_until(&receiver, &visit(receiver.port, "/?state=state-1&code=abc"));
        assert!(matches!(reply, Some(Reply::Code(_))));
        assert!(page.contains("finishes the sign-in"), "{page}");
        let (reply, page) = poll_until(
            &receiver,
            &visit(receiver.port, "/?state=state-1&error=access_denied"),
        );
        assert!(matches!(reply, Some(Reply::Error(_))));
        assert!(page.contains("not signed in"), "{page}");
        assert!(!page.contains("finishes the sign-in"), "{page}");
        let (reply, page) = poll_until(&receiver, &visit(receiver.port, "/?state=forged&code=abc"));
        assert!(reply.is_none());
        assert!(page.contains("does not belong"), "{page}");
    }

    /// A program of this computer that sends a byte now and then holds the receiver for the
    /// time of one connection, not for that time again with every byte.
    #[test]
    fn a_slow_sender_cannot_hold_the_receiver() {
        let receiver = Receiver::bind().expect("receiver");
        let port = receiver.port;
        let limit = Duration::from_millis(300);
        let (stop, stopped) = mpsc::channel::<()>();
        let sender = thread::spawn(move || {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
            while stopped.recv_timeout(Duration::from_millis(20))
                == Err(mpsc::RecvTimeoutError::Timeout)
            {
                if stream.write_all(b"x").is_err() {
                    return;
                }
            }
        });
        let started = Instant::now();
        // A poll without a waiting connection returns at once; the one that takes the slow
        // connection lasts for the limit.
        let held = loop {
            let before = Instant::now();
            assert!(receiver.poll("state-1", limit).is_none());
            let took = before.elapsed();
            if took >= limit {
                break took;
            }
            assert!(started.elapsed() < Duration::from_secs(60), "never taken");
            thread::sleep(Duration::from_millis(1));
        };
        let _ = stop.send(());
        sender.join().expect("sender");
        // Many limits, so that a slow computer passes: a wait per byte lasts minutes.
        assert!(held < limit * 40, "{held:?}");
    }
}
