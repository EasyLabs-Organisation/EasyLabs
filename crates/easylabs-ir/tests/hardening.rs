//! Smaller hardening cases: bounds on the names of an event log, and the helpers
//! that make text from a file safe to show.

use easylabs_ir::{EventError, EventLog, GraphLimits, PREVIEW_CHARACTERS, preview, printable};

fn limits() -> GraphLimits {
    GraphLimits {
        max_nodes: 8,
        max_inputs_per_node: 8,
        max_params_per_node: 8,
        max_outputs: 8,
        max_identifier_bytes: 8,
        max_text_bytes: 16,
    }
}

fn started(run_id: &str) -> String {
    format!(
        "{{\"event\":\"started\",\"schema_version\":1,\"run_id\":\"{run_id}\",\
         \"step\":0,\"device\":\"cpu\"}}\n"
    )
}

#[test]
fn an_event_log_can_bound_the_names_it_holds() {
    let short = started("run1");
    let long = started("a_run_name_far_too_long");
    EventLog::parse(long.as_bytes()).unwrap();
    EventLog::parse_limited(short.as_bytes(), &limits()).unwrap();
    let error = EventLog::parse_limited(long.as_bytes(), &limits()).unwrap_err();
    assert!(
        matches!(
            error,
            EventError::Invalid {
                line: 1,
                field: "run_id",
                ..
            }
        ),
        "{error:?}"
    );

    let checkpoint = |file: &str| {
        format!(
            "{short}{{\"event\":\"checkpoint\",\"step\":1,\"file\":\"{file}\",\"sha256\":\"{}\"}}\n",
            "0".repeat(64)
        )
    };
    EventLog::parse_limited(checkpoint("ckpt/1.bin").as_bytes(), &limits()).unwrap();
    let error = EventLog::parse_limited(
        checkpoint("checkpoints/step-000001.bin").as_bytes(),
        &limits(),
    )
    .unwrap_err();
    assert!(
        matches!(
            error,
            EventError::Invalid {
                line: 2,
                field: "file",
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn text_from_a_file_can_be_made_safe_to_show() {
    assert_eq!(printable("a\u{1b}[31mb"), "a\\u{1b}[31mb");
    assert_eq!(printable("plain"), "plain");
    let long = "x".repeat(PREVIEW_CHARACTERS + 10);
    let shown = preview(&long);
    assert!(shown.ends_with("..."));
    assert_eq!(shown.chars().count(), PREVIEW_CHARACTERS + 3);
    assert_eq!(preview("\u{202e}kcah"), "\\u{202e}kcah");
}
