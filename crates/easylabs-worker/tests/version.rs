//! An update starts every program of a new version once and asks for its version, before
//! anything of the old one goes. The worker answers like the other two.

use std::process::{Command, Stdio};

#[test]
fn the_worker_says_its_version_in_one_line_and_waits_for_no_order() {
    let output = Command::new(env!("CARGO_BIN_EXE_easylabs-worker"))
        .arg("--version")
        // An input that never ends: whoever waited for an order would wait for ever.
        .stdin(Stdio::piped())
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        format!("easylabs-worker {}", env!("CARGO_PKG_VERSION"))
    );
    assert!(output.stderr.is_empty());
}
