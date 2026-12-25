//! The messages of the Jupyter kernel protocol (version 5.3) as the WebSocket of a Jupyter
//! server carries them: one JSON text per message, with a `channel` field.

use crate::{RemoteError, clock};
use serde_json::{Value, json};

/// Builds an `execute_request` for `code`.
pub(crate) fn execute_request(msg_id: &str, session: &str, code: &str) -> String {
    json!({
        "header": {
            "msg_id": msg_id,
            "username": "easylabs",
            "session": session,
            "msg_type": "execute_request",
            "version": "5.3",
            "date": clock::format_rfc3339(clock::now_unix()),
        },
        "parent_header": {},
        "metadata": {},
        "content": {
            "code": code,
            "silent": false,
            "store_history": false,
            "user_expressions": {},
            "allow_stdin": false,
            "stop_on_error": true,
        },
        "channel": "shell",
        "buffers": [],
    })
    .to_string()
}

/// What a message of the kernel says about an execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Incoming {
    /// Text on standard output (`stdout: true`) or standard error.
    Stream { stdout: bool, text: String },
    /// The code raised an error.
    Error { detail: String },
    /// The kernel changed its state: `busy`, `idle`, `starting`, `dead`, `restarting`.
    Status(String),
    /// The answer on the shell channel; whether the code ran without error.
    Reply { ok: bool, detail: String },
    /// Anything else (display data, input requests, comm messages).
    Other,
}

/// Reads a message and returns it if it belongs to the request `msg_id`.
pub(crate) fn parse(text: &str, msg_id: &str) -> Result<Option<Incoming>, RemoteError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|_| RemoteError::protocol("a kernel message is not JSON"))?;
    if value["parent_header"]["msg_id"].as_str() != Some(msg_id) {
        return Ok(None);
    }
    let content = &value["content"];
    let text_of = |field: &str| content[field].as_str().unwrap_or("").to_owned();
    // Taken whole: the caller hides the token of the machine in it before it is cut, so
    // that no piece of the token stays at the cut (see `kernel.rs`).
    let error_detail = || format!("{}: {}", text_of("ename"), text_of("evalue"));
    let incoming = match value["header"]["msg_type"].as_str().unwrap_or("") {
        "stream" => Incoming::Stream {
            stdout: content["name"].as_str() != Some("stderr"),
            text: text_of("text"),
        },
        "error" => Incoming::Error {
            detail: error_detail(),
        },
        "status" => Incoming::Status(text_of("execution_state")),
        "execute_reply" => Incoming::Reply {
            ok: content["status"].as_str() == Some("ok"),
            detail: error_detail(),
        },
        _ => Incoming::Other,
    };
    Ok(Some(incoming))
}

#[cfg(test)]
mod tests {
    use super::{Incoming, execute_request, parse};

    #[test]
    fn requests_are_built_and_answers_read() {
        let request: serde_json::Value =
            serde_json::from_str(&execute_request("m1", "s1", "!echo x")).expect("json");
        assert_eq!(request["header"]["msg_type"], "execute_request");
        assert_eq!(request["channel"], "shell");
        assert_eq!(request["content"]["code"], "!echo x");
        let stream = r#"{"header":{"msg_type":"stream"},"parent_header":{"msg_id":"m1"},"content":{"name":"stderr","text":"x\n"}}"#;
        assert_eq!(
            parse(stream, "m1").expect("parse"),
            Some(Incoming::Stream {
                stdout: false,
                text: "x\n".into()
            })
        );
        assert_eq!(parse(stream, "other").expect("parse"), None);
        assert!(parse("{", "m1").is_err());
    }
}
