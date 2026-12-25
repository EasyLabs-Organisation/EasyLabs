//! Where the command line keeps its settings when `EASYLABS_HOME` is given.

use std::{fs, path::PathBuf, process::Command};

/// A folder of its own for one test below the folder cargo gives tests, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("easylabs-cli-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_relative_settings_folder_is_read_from_the_current_folder() {
    let scratch = Scratch::new("relative-home");
    let output = Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .args(["new", "--folder", "lab"])
        .current_dir(&scratch.0)
        .env("EASYLABS_HOME", "home")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The new project is approved for this user: the decision lies in the settings folder
    // below the current folder.
    assert!(scratch.0.join("home").join("trust.json").is_file());
    assert!(scratch.0.join("lab").join("easylabs.toml").is_file());
}

#[test]
fn an_empty_settings_folder_is_refused() {
    let scratch = Scratch::new("empty-home");
    let output = Command::new(env!("CARGO_BIN_EXE_easylabs"))
        .args(["new", "--folder", "lab"])
        .current_dir(&scratch.0)
        .env("EASYLABS_HOME", "")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("EASYLABS_HOME is empty"), "{error}");
    assert!(!scratch.0.join("lab").exists());
}
