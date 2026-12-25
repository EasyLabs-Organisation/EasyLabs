//! JSON-RPC 2.0 as MCP uses it: reading one untrusted message and writing answers.

use crate::{
    error::{ProtocolError, shorten},
    framing::deeper_than,
    settings::Limits,
};
use easylabs_ir::parse;
use serde_json::{Map, Value, json};

/// The members a message may have.
const MEMBERS: [&str; 6] = ["jsonrpc", "id", "method", "params", "result", "error"];

/// A message that was read.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Incoming {
    /// A request, which gets an answer.
    Request {
        /// The id: a string or an integer.
        id: Value,
        /// The method.
        method: String,
        /// The parameters, if any.
        params: Option<Map<String, Value>>,
    },
    /// A notification, which gets no answer.
    Notification {
        /// The method.
        method: String,
    },
    /// An answer from the client. The server sends no requests, so it is dropped.
    Response,
}

/// A message that is answered with an error, and the id to answer with (`null` when the
/// id could not be read).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Refusal {
    pub(crate) id: Value,
    pub(crate) error: ProtocolError,
}

fn refuse(id: Value, error: ProtocolError) -> Refusal {
    Refusal { id, error }
}

fn invalid(reason: &str) -> ProtocolError {
    ProtocolError::InvalidRequest {
        reason: reason.to_owned(),
    }
}

/// Whether `id` is an id MCP allows: a string or an integer, not `null`.
fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}

/// The bytes `id` takes in an answer, as the server writes it.
fn id_bytes(id: &Value) -> usize {
    serde_json::to_string(id).map_or(usize::MAX, |text| text.len())
}

/// Reads one message of at most `limits.max_line_bytes` bytes. A notification whose
/// parameters are not valid is still a notification: it gets no answer. An id longer than
/// `limits.max_id_bytes` is not read: the message is refused with the id `null`.
pub(crate) fn decode(line: &[u8], limits: &Limits) -> Result<Incoming, Refusal> {
    if line.len() > limits.max_line_bytes {
        return Err(refuse(
            Value::Null,
            ProtocolError::LineTooLong {
                limit: limits.max_line_bytes,
            },
        ));
    }
    if std::str::from_utf8(line).is_err() {
        return Err(refuse(Value::Null, ProtocolError::NotUtf8));
    }
    if deeper_than(line, limits.max_depth) {
        return Err(refuse(
            Value::Null,
            ProtocolError::TooDeep {
                limit: limits.max_depth,
            },
        ));
    }
    let message = parse(line).map_err(|error| refuse(Value::Null, error.into()))?;
    let object = match message {
        Value::Object(object) => object,
        Value::Array(_) => return Err(refuse(Value::Null, ProtocolError::Batch)),
        _ => return Err(refuse(Value::Null, invalid("it is not a JSON object"))),
    };
    let id = match object.get("id") {
        None => None,
        Some(id) if valid_id(id) && id_bytes(id) > limits.max_id_bytes => {
            return Err(refuse(
                Value::Null,
                invalid(&format!(
                    "the id is longer than {} bytes",
                    limits.max_id_bytes
                )),
            ));
        }
        Some(id) if valid_id(id) => Some(id.clone()),
        Some(_) => {
            return Err(refuse(
                Value::Null,
                invalid("the id has to be a string or an integer"),
            ));
        }
    };
    let answer_id = id.clone().unwrap_or(Value::Null);
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(refuse(answer_id, invalid("\"jsonrpc\" has to be \"2.0\"")));
    }
    if let Some(member) = object.keys().find(|key| !MEMBERS.contains(&key.as_str())) {
        return Err(refuse(
            answer_id,
            invalid(&format!(
                "the member \"{}\" is not allowed",
                shorten(member)
            )),
        ));
    }
    let is_answer = object.contains_key("result") || object.contains_key("error");
    let method = match object.get("method") {
        None if is_answer && id.is_some() => return Ok(Incoming::Response),
        None => return Err(refuse(answer_id, invalid("the method is missing"))),
        Some(_) if is_answer => {
            return Err(refuse(
                answer_id,
                invalid("a request cannot hold \"result\" or \"error\""),
            ));
        }
        Some(Value::String(method)) => method.clone(),
        Some(_) => return Err(refuse(answer_id, invalid("the method has to be a string"))),
    };
    let Some(id) = id else {
        return Ok(Incoming::Notification { method });
    };
    let params = match object.get("params") {
        None => None,
        Some(Value::Object(params)) => Some(params.clone()),
        Some(_) => {
            return Err(refuse(
                id,
                ProtocolError::InvalidParams {
                    reason: "the parameters have to be a JSON object".to_owned(),
                },
            ));
        }
    };
    Ok(Incoming::Request { id, method, params })
}

/// A successful answer.
pub(crate) fn success(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// An error answer; `data.code` carries the code of this crate.
pub(crate) fn failure(id: Value, error: &ProtocolError) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": error.rpc_code(),
            "message": error.to_string(),
            "data": {"code": error.code()},
        },
    })
}

/// The answer written when an answer cannot be serialized; it holds nothing from the
/// message.
pub(crate) const INTERNAL_FAILURE: &str = r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"the server could not write its answer","data":{"code":"EL-MCP-114"}}}"#;
