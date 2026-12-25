//! A WebSocket connection to a kernel of a machine, with bounded waits.
//!
//! The connection is set up by hand so that every step has a time limit: the name lookup
//! (in a helper thread, because the system call has none), the TCP connection, the way
//! through a proxy, the TLS handshake and the WebSocket handshake. Afterwards a read waits at
//! most one poll interval, so that the caller can look at its cancel signal and its idle
//! limit.
//!
//! In a network that reaches the outside only through a proxy, the requests of the API and
//! this connection have to take the same way: both read it from the environment
//! ([`http::proxy`]). The proxy gets the name of the machine and passes the encrypted bytes
//! on; it sees neither the token nor what a kernel says.

use crate::{Endpoint, RemoteError, RemoteLimits, Secret, http};
use base64::Engine;
use std::{
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::mpsc,
    thread,
    time::Instant,
};
use tungstenite::{
    WebSocket, client::IntoClientRequest, handshake::HandshakeError, http::HeaderValue,
    protocol::WebSocketConfig, stream::MaybeTlsStream,
};

/// A TCP stream whose reads and writes never report `WouldBlock`.
///
/// With a read timeout, Windows reports an expired wait as `TimedOut` and other systems as
/// `WouldBlock`. tungstenite treats `WouldBlock` during a TLS handshake as a bug and
/// panics, so both become `TimedOut`.
pub(crate) struct Guarded(TcpStream);

fn guard<T>(result: io::Result<T>) -> io::Result<T> {
    result.map_err(|error| match error.kind() {
        io::ErrorKind::WouldBlock => {
            io::Error::new(io::ErrorKind::TimedOut, "no data within the wait")
        }
        _ => error,
    })
}

impl Read for Guarded {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        guard(self.0.read(buffer))
    }
}

impl Write for Guarded {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        guard(self.0.write(buffer))
    }

    fn flush(&mut self) -> io::Result<()> {
        guard(self.0.flush())
    }
}

/// An open connection to a kernel.
pub(crate) type Socket = WebSocket<MaybeTlsStream<Guarded>>;

/// Looks up `host`, waiting at most `limits.connect_timeout`.
fn resolve(host: &str, port: u16, limits: &RemoteLimits) -> Result<Vec<SocketAddr>, RemoteError> {
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(address, port)]);
    }
    let (sender, receiver) = mpsc::channel();
    let name = format!("{host}:{port}");
    // The thread ends by itself when the lookup returns; if that takes longer than the
    // limit, nobody waits for it any more.
    thread::spawn(move || {
        let _ = sender.send(name.to_socket_addrs().map(Iterator::collect::<Vec<_>>));
    });
    match receiver.recv_timeout(limits.connect_timeout) {
        Ok(Ok(addresses)) => Ok(addresses),
        Ok(Err(error)) => Err(RemoteError::Network {
            reason: "the name of the machine could not be looked up",
            kind: Some(error.kind()),
        }),
        Err(_) => Err(RemoteError::TimedOut {
            what: "looking up the name of the machine",
        }),
    }
}

/// The error of a step of setting up a connection.
fn setup(error: io::Error) -> RemoteError {
    RemoteError::Network {
        reason: "the connection to the machine could not be set up",
        kind: Some(error.kind()),
    }
}

/// A TCP connection to `host`, each step within `limits.connect_timeout`, as every wait on
/// it until it is set up.
fn dial(host: &str, port: u16, limits: &RemoteLimits) -> Result<TcpStream, RemoteError> {
    let mut last = RemoteError::Network {
        reason: "the name of the machine has no address",
        kind: None,
    };
    let mut stream = None;
    for address in resolve(host, port, limits)? {
        match TcpStream::connect_timeout(&address, limits.connect_timeout) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(error) => {
                last = RemoteError::Network {
                    reason: "no connection to the machine could be made",
                    kind: Some(error.kind()),
                };
            }
        }
    }
    let Some(stream) = stream else {
        return Err(last);
    };
    stream
        .set_read_timeout(Some(limits.connect_timeout))
        .map_err(setup)?;
    stream
        .set_write_timeout(Some(limits.connect_timeout))
        .map_err(setup)?;
    stream.set_nodelay(true).map_err(setup)?;
    Ok(stream)
}

/// The longest answer of a proxy that is read, in bytes.
const PROXY_ANSWER_BYTES: usize = 16 * 1024;

/// A connection to `host` through `proxy`: the proxy is asked with `CONNECT` and then only
/// passes bytes on.
fn dial_through(
    proxy: &ureq::Proxy,
    host: &str,
    port: u16,
    limits: &RemoteLimits,
) -> Result<TcpStream, RemoteError> {
    let refused = |reason| RemoteError::Network { reason, kind: None };
    if proxy.protocol() != ureq::ProxyProtocol::Http {
        return Err(refused(
            "the proxy of the environment is not an http:// proxy, and a kernel is reached through no other kind",
        ));
    }
    let end = Instant::now() + limits.connect_timeout;
    let mut stream = dial(proxy.host(), proxy.port(), limits)?;
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(user) = proxy.username() {
        let login = format!("{user}:{}", proxy.password().unwrap_or_default());
        let login = base64::engine::general_purpose::STANDARD.encode(login);
        request.push_str(&format!("Proxy-Authorization: Basic {login}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).map_err(setup)?;
    // Byte by byte: what follows the answer belongs to the connection behind the proxy.
    let mut answer = Vec::new();
    let mut byte = [0u8; 1];
    while !answer.ends_with(b"\r\n\r\n") {
        if answer.len() >= PROXY_ANSWER_BYTES || Instant::now() >= end {
            return Err(refused("the proxy did not answer as an HTTP proxy does"));
        }
        if stream.read(&mut byte).map_err(setup)? == 0 {
            return Err(refused("the proxy closed the connection"));
        }
        answer.push(byte[0]);
    }
    let status = String::from_utf8_lossy(&answer)
        .split_whitespace()
        .nth(1)
        .and_then(|status| status.parse::<u16>().ok());
    match status {
        Some(200..=299) => Ok(stream),
        Some(407) => Err(refused(
            "the proxy asks for a login; put it into the proxy setting of the environment",
        )),
        _ => Err(refused("the proxy refused the connection to the machine")),
    }
}

/// Connects to `path` below `base` with the machine token in its header. A refusal of the
/// handshake gives its HTTP status as `Ok(Err(status))`.
pub(crate) fn connect(
    base: &Endpoint,
    path: &str,
    token: &Secret,
    limits: &RemoteLimits,
) -> Result<Result<Socket, u16>, RemoteError> {
    let (host, port) = base.host_and_port();
    let direct = |proxy: &ureq::Proxy| {
        base.as_str()
            .parse::<ureq::http::Uri>()
            .is_ok_and(|address| proxy.is_no_proxy(&address))
    };
    let stream = match http::proxy() {
        Some(proxy) if !direct(&proxy) => dial_through(&proxy, &host, port, limits)?,
        _ => dial(&host, port, limits)?,
    };

    let invalid = || RemoteError::protocol("the address of a kernel is not valid");
    let mut request = base
        .websocket(path)
        .into_client_request()
        .map_err(|_| invalid())?;
    let value = HeaderValue::from_str(token.expose()).map_err(|_| {
        RemoteError::protocol("the machine token holds characters a header cannot carry")
    })?;
    request
        .headers_mut()
        .insert("x-colab-runtime-proxy-token", value);
    let max_bytes = usize::try_from(limits.max_response_bytes).unwrap_or(usize::MAX);
    let config = WebSocketConfig::default()
        .max_message_size(Some(max_bytes))
        .max_frame_size(Some(max_bytes));
    let socket =
        match tungstenite::client_tls_with_config(request, Guarded(stream), Some(config), None) {
            Ok((socket, _)) => socket,
            Err(HandshakeError::Failure(tungstenite::Error::Http(response))) => {
                return Ok(Err(response.status().as_u16()));
            }
            Err(HandshakeError::Failure(error)) => return Err(map_error(&error)),
            Err(HandshakeError::Interrupted(_)) => {
                return Err(RemoteError::TimedOut {
                    what: "the connection to a kernel",
                });
            }
        };
    // The wait of a read is set on the socket itself: a clone of the stream is a handle
    // of its own on Windows, and its timeout does not reach this one.
    let tcp = match socket.get_ref() {
        MaybeTlsStream::Plain(guarded) => &guarded.0,
        MaybeTlsStream::NativeTls(tls) => &tls.get_ref().0,
        _ => return Err(RemoteError::protocol("a connection of an unexpected kind")),
    };
    tcp.set_read_timeout(Some(limits.poll_interval))
        .map_err(setup)?;
    Ok(Ok(socket))
}

/// Whether an error of a read only means that nothing arrived within the wait.
pub(crate) fn is_quiet(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(inner) if matches!(inner.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock))
}

/// An error of the connection as an error of this crate: its kind only, never its text,
/// which may hold an address or a part of a message.
pub(crate) fn map_error(error: &tungstenite::Error) -> RemoteError {
    match error {
        tungstenite::Error::Io(inner) if inner.kind() == io::ErrorKind::TimedOut => {
            RemoteError::TimedOut {
                what: "the connection to a kernel",
            }
        }
        tungstenite::Error::Capacity(_) => {
            RemoteError::protocol("a kernel message is larger than the limit max_response_bytes")
        }
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
            RemoteError::Disconnected {
                reason: "the connection to the kernel was closed",
            }
        }
        tungstenite::Error::Tls(_) => RemoteError::Disconnected {
            reason: "the secure connection (TLS) to the kernel failed",
        },
        tungstenite::Error::Io(_) => RemoteError::Disconnected {
            reason: "reading or writing on the connection to the kernel failed",
        },
        _ => RemoteError::Disconnected {
            reason: "the connection to the kernel broke",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::dial_through;
    use crate::RemoteLimits;
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, TcpListener},
        thread::{self, JoinHandle},
    };

    /// A proxy that takes one connection, answers its request with `answer` and passes back
    /// the request it got.
    fn proxy(answer: &'static str) -> (u16, JoinHandle<String>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("proxy");
        let port = listener.local_addr().expect("address").port();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("a connection");
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte).expect("request") == 0 {
                    break;
                }
                request.push(byte[0]);
            }
            stream.write_all(answer.as_bytes()).expect("answer");
            String::from_utf8_lossy(&request).into_owned()
        });
        (port, handle)
    }

    fn setting(port: u16) -> ureq::Proxy {
        ureq::Proxy::new(&format!("http://anna:pass%20word@127.0.0.1:{port}")).expect("proxy")
    }

    #[test]
    fn a_kernel_is_reached_through_the_proxy_and_no_byte_behind_its_answer_is_lost() {
        let (port, seen) =
            proxy("HTTP/1.1 200 Connection established\r\nVia: x\r\n\r\nfirst bytes");
        let limits = RemoteLimits::for_unit_tests();
        let mut stream =
            dial_through(&setting(port), "kernel.example", 443, &limits).expect("a connection");
        let mut text = String::new();
        stream.read_to_string(&mut text).expect("what follows");
        assert_eq!(text, "first bytes");
        let request = seen.join().expect("proxy");
        assert!(
            request
                .starts_with("CONNECT kernel.example:443 HTTP/1.1\r\nHost: kernel.example:443\r\n"),
            "{request}"
        );
        // "anna:pass word"
        assert!(
            request.contains("Proxy-Authorization: Basic YW5uYTpwYXNzIHdvcmQ=\r\n"),
            "{request}"
        );
    }

    #[test]
    fn a_proxy_that_refuses_is_an_error_without_its_words() {
        for (answer, part) in [
            (
                "HTTP/1.1 407 Proxy-words\r\nProxy-Authenticate: Basic\r\n\r\n",
                "asks for a login",
            ),
            ("HTTP/1.1 403 Proxy-words\r\n\r\n", "refused"),
            ("Proxy-words\r\n\r\n", "refused"),
            ("", "closed"),
        ] {
            let (port, seen) = proxy(answer);
            let limits = RemoteLimits::for_unit_tests();
            let error =
                dial_through(&setting(port), "kernel.example", 443, &limits).expect_err("refused");
            let shown = format!("{error} {error:?}");
            assert_eq!(error.code(), "EL-REMOTE-020", "{shown}");
            assert!(shown.contains(part), "{answer:?}: {shown}");
            for hidden in ["Proxy-words", "kernel.example", "anna", "word@"] {
                assert!(!shown.contains(hidden), "{shown}");
            }
            let _ = seen.join();
        }
    }

    #[test]
    fn only_an_http_proxy_is_used_for_a_kernel() {
        let proxy = ureq::Proxy::new("https://127.0.0.1:1").expect("proxy");
        let limits = RemoteLimits::for_unit_tests();
        let error = dial_through(&proxy, "kernel.example", 443, &limits).expect_err("refused");
        assert_eq!(error.code(), "EL-REMOTE-020");
        assert!(error.to_string().contains("http:// proxy"), "{error}");
    }
}
