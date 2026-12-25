//! The small HTTP server of the tests reads every request whole, also one whose body comes
//! in chunks, before it answers and closes the connection.
//!
//! A request it left partly unread made Windows answer the close with a reset, which can
//! reach the client before the answer: the client then saw a broken connection although the
//! program did nothing wrong. The client of this crate sends a POST without a body in chunks
//! (`Transfer-Encoding: chunked`, then `0`), for example to interrupt a kernel.

mod common;

use common::http::{Reply, Server};
use std::{
    io::{Read, Write},
    net::{Shutdown, TcpStream},
    sync::{Arc, mpsc},
    time::Duration,
};

/// A guard against hanging only.
const PATIENCE: Duration = Duration::from_secs(60);

/// Sends `head` and then `body` in a second write, once the server has read the head, and
/// returns the body the server saw and the whole answer.
fn send(head: &str, body: &[u8]) -> (Vec<u8>, String) {
    let (seen, bodies) = mpsc::channel();
    let server = Server::start(Arc::new(move |request: common::http::Request| {
        let _ = seen.send(request.body);
        Reply::bytes(200, b"done".to_vec())
    }));
    let mut stream = TcpStream::connect(server.address).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).expect("timeout");
    stream.write_all(head.as_bytes()).expect("head");
    stream.flush().expect("flush");
    stream.write_all(body).expect("body");
    stream.flush().expect("flush");
    let received = bodies
        .recv_timeout(PATIENCE)
        .expect("the server read the request");
    let mut answer = String::new();
    stream
        .read_to_string(&mut answer)
        .expect("the whole answer");
    let _ = stream.shutdown(Shutdown::Both);
    (received, answer)
}

#[test]
fn a_chunked_body_is_read_whole() {
    let (body, answer) = send(
        "POST /x HTTP/1.1\r\nHost: test\r\nTransfer-Encoding: chunked\r\n\r\n",
        b"5\r\nhallo\r\n6;name=x\r\n welt!\r\n0\r\n\r\n",
    );
    assert_eq!(body, b"hallo welt!");
    assert!(answer.starts_with("HTTP/1.1 200 "), "{answer:?}");
    assert!(answer.ends_with("done"), "{answer:?}");
}

#[test]
fn an_empty_chunked_body_is_read_too() {
    let (body, answer) = send(
        "POST /api/kernels/k/interrupt HTTP/1.1\r\nHost: test\r\ntransfer-encoding: chunked\r\n\r\n",
        b"0\r\n\r\n",
    );
    assert!(body.is_empty());
    assert!(answer.ends_with("done"), "{answer:?}");
}

#[test]
fn a_body_with_a_length_is_read_as_before() {
    let (body, answer) = send(
        "POST /x HTTP/1.1\r\nHost: test\r\nContent-Length: 5\r\n\r\n",
        b"hallo",
    );
    assert_eq!(body, b"hallo");
    assert!(answer.ends_with("done"), "{answer:?}");
}
