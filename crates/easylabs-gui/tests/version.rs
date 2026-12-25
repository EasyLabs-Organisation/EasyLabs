//! An update starts every program of a new version once and asks for its version, before
//! anything of the old one goes. The window answers without opening, also where there is no
//! screen.

use std::process::Command;

#[test]
fn the_program_of_the_window_says_its_version_without_a_window() {
    let output = Command::new(env!("CARGO_BIN_EXE_easylabs-gui"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.status);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        format!("easylabs-gui {}", env!("CARGO_PKG_VERSION"))
    );
}
