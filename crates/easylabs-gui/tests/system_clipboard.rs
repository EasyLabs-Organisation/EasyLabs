//! What is copied in the window reaches other programs, and what they copied can be pasted
//! into it: a path, a command, a text to try.
//!
//! egui keeps copied text to itself unless the program is built with its feature `clipboard`,
//! and nothing says so. The other tests draw without a window of the system, so none of them
//! would notice.

use std::{fs, path::Path};

#[test]
fn the_window_is_built_with_the_clipboard_of_the_system() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let manifest = fs::read_to_string(manifest).expect("the manifest of the workspace is read");
    let eframe = manifest
        .lines()
        .find(|line| line.starts_with("eframe = "))
        .expect("the window is drawn with eframe");
    assert!(eframe.contains("\"clipboard\""), "{eframe}");
}
