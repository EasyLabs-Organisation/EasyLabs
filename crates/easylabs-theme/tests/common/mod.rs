//! Helpers shared by the integration tests.

use easylabs_theme::DesignTokens;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// The text of the built-in token file.
#[allow(dead_code)]
pub const BUILTIN_TEXT: &str = include_str!("../../tokens/tokens.toml");

/// The built-in tokens; a test fails here if they do not load.
#[allow(dead_code)]
pub fn builtin() -> DesignTokens {
    DesignTokens::builtin().unwrap()
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// `text` with the value of `key` inside `[section]` replaced by `raw` (TOML source text).
/// Panics if the key is not there, so that a renamed key cannot make a test pass by accident.
#[allow(dead_code)]
pub fn set(text: &str, section: &str, key: &str, raw: &str) -> String {
    let header = format!("[{section}]");
    let prefix = format!("{key} = ");
    let mut inside = false;
    let mut found = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if is_header(line) {
            inside = line.trim() == header;
        }
        if inside && !found && line.starts_with(&prefix) {
            lines.push(format!("{prefix}{raw}"));
            found = true;
        } else {
            lines.push(line.to_owned());
        }
    }
    assert!(found, "key {key} not found in [{section}]");
    lines.join("\n")
}

/// `text` without the line of `key` inside `[section]`.
#[allow(dead_code)]
pub fn remove(text: &str, section: &str, key: &str) -> String {
    let header = format!("[{section}]");
    let prefix = format!("{key} = ");
    let mut inside = false;
    let mut found = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if is_header(line) {
            inside = line.trim() == header;
        }
        if inside && !found && line.starts_with(&prefix) {
            found = true;
        } else {
            lines.push(line);
        }
    }
    assert!(found, "key {key} not found in [{section}]");
    lines.join("\n")
}

/// `text` with `line` added right below the header of `[section]`.
#[allow(dead_code)]
pub fn insert(text: &str, section: &str, line: &str) -> String {
    let header = format!("[{section}]");
    let mut found = false;
    let mut lines = Vec::new();
    for current in text.lines() {
        lines.push(current.to_owned());
        if current.trim() == header {
            lines.push(line.to_owned());
            found = true;
        }
    }
    assert!(found, "section {section} not found");
    lines.join("\n")
}

/// A fresh file with `bytes` in a folder of its own. The caller removes the folder.
#[allow(dead_code)]
pub fn scratch_file(test: &str, bytes: &[u8]) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "easylabs-theme-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("tokens.toml");
    fs::write(&file, bytes).unwrap();
    file
}
