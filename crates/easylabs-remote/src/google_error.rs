//! Google's error format (AIP-193) and what its answers mean for EasyLabs.
//!
//! An error answer of a Google API carries `{"error": {"code", "message", "status",
//! "details": [{"@type": ".../google.rpc.ErrorInfo", "reason", ...}]}}`. A failed
//! long-running operation carries the inner object (a `google.rpc.Status`) directly.

use crate::{PlainCode, RemoteError, http::Answer};
use serde_json::Value;

/// The parts of a Google error that this crate looks at: the numbers and the
/// machine-readable names. The message of the error is free text of the server and is not
/// read at all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GoogleStatus {
    /// The numeric code: an HTTP status in an answer, a gRPC code in an operation.
    pub(crate) code: i64,
    /// The status name, such as `FAILED_PRECONDITION`, if it is a plain code.
    pub(crate) status: Option<PlainCode>,
    /// The reason of the first `ErrorInfo`, if there is one and it is a plain code.
    pub(crate) reason: Option<PlainCode>,
}

impl GoogleStatus {
    /// Reads a `google.rpc.Status` object.
    pub(crate) fn from_status(value: &Value) -> Self {
        let reason = value["details"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|detail| {
                detail["@type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("google.rpc.ErrorInfo"))
            })
            .and_then(|detail| detail["reason"].as_str())
            .and_then(PlainCode::new);
        Self {
            code: value["code"].as_i64().unwrap_or(0),
            status: value["status"].as_str().and_then(PlainCode::new),
            reason,
        }
    }

    /// Reads the error of an answer; an answer that is not in the format gives a status
    /// with only its HTTP code.
    pub(crate) fn from_answer(answer: &Answer) -> Self {
        let value: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
        let mut status = Self::from_status(&value["error"]);
        status.code = i64::from(answer.status);
        status
    }

    fn has_status(&self, name: &str) -> bool {
        self.status
            .as_ref()
            .is_some_and(|status| status.as_str() == name)
    }
}

/// What an error answer of the Colab API means, for answers the caller did not handle
/// itself.
pub(crate) fn classify(answer: &Answer) -> RemoteError {
    let google = GoogleStatus::from_answer(answer);
    match answer.status {
        403 => RemoteError::PermissionDenied {
            reason: google.reason,
        },
        429 => RemoteError::RateLimited {
            retry_after_ms: answer
                .retry_after
                .map(|pause| u64::try_from(pause.as_millis()).unwrap_or(u64::MAX)),
        },
        503 => RemoteError::Unavailable {
            reason: google.reason,
        },
        400 if google.has_status("FAILED_PRECONDITION") => refusal(&google),
        _ => RemoteError::Api {
            http_status: answer.status,
            status: google.status,
            reason: google.reason,
        },
    }
}

/// Whether an answer is worth sending the same request again for: the server asked to
/// slow down, was busy, or ran out of time.
pub(crate) fn is_passing(answer: &Answer) -> bool {
    matches!(answer.status, 429 | 500 | 502 | 503 | 504)
}

/// What a refusal to create a machine means.
///
/// Google documents `FAILED_PRECONDITION` for "the runtime cannot be created at this time
/// (e.g. no capacity, quota exceeded, or too many active runtimes)" but not the reasons
/// that tell these apart. The words looked for here are a guess and the unknown case keeps
/// the reason, so that a real answer can improve the guess.
pub(crate) fn refusal(google: &GoogleStatus) -> RemoteError {
    let upper = google
        .reason
        .as_ref()
        .map(|reason| reason.as_str().to_ascii_uppercase())
        .unwrap_or_default();
    let reason = google.reason.clone();
    let has = |word: &str| upper.contains(word);
    if has("QUOTA") || has("CREDIT") || has("COMPUTE_UNIT") {
        RemoteError::QuotaExhausted { reason }
    } else if has("CAPACITY") || has("STOCKOUT") || has("AVAILAB") {
        RemoteError::NoCapacity { reason }
    } else if has("TOO_MANY") || has("LIMIT") {
        RemoteError::TooManyMachines { reason }
    } else if google.has_status("RESOURCE_EXHAUSTED") || google.code == 8 {
        RemoteError::QuotaExhausted { reason }
    } else {
        RemoteError::RuntimeRefused { reason }
    }
}

#[cfg(test)]
mod tests {
    use super::{GoogleStatus, refusal};
    use crate::PlainCode;
    use serde_json::json;

    #[test]
    fn statuses_are_read_and_refusals_sorted() {
        let status = GoogleStatus::from_status(&json!({
            "code": 9, "message": "no", "status": "FAILED_PRECONDITION",
            "details": [{"@type": "type.googleapis.com/google.rpc.Help"},
                        {"@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": "QUOTA_EXCEEDED"}]
        }));
        assert_eq!(status.reason, PlainCode::new("QUOTA_EXCEEDED"));
        assert_eq!(status.status, PlainCode::new("FAILED_PRECONDITION"));
        assert_eq!(status.code, 9);
        assert_eq!(refusal(&status).code(), "EL-REMOTE-012");
        let unknown = GoogleStatus {
            code: 9,
            reason: None,
            ..GoogleStatus::default()
        };
        assert_eq!(refusal(&unknown).code(), "EL-REMOTE-014");
        let exhausted = GoogleStatus {
            code: 8,
            ..GoogleStatus::default()
        };
        assert_eq!(refusal(&exhausted).code(), "EL-REMOTE-012");
    }
}
