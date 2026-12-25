//! What may be handed to the shell of Windows: a plain `https` address, or a folder on a
//! local disk; and which text a message window takes. Nothing is opened in these tests: only
//! the checks run.
#![cfg(windows)]

use easylabs_caps::shell::{ShellError, check_folder, check_page, show_message};
use std::fs;
use std::path::{Path, PathBuf};

/// A folder of its own for one test, inside the target folder of the build.
fn scratch_folder(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("easylabs-shell-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn what_is_no_plain_https_address_is_refused() {
    let long = format!("https://example.org/{}", "a".repeat(4096));
    for address in [
        "",
        "https://",
        "https:///path",
        "http://example.org/",
        "HTTPS://example.org/",
        "file:///C:/Windows/System32/calc.exe",
        r"C:\Windows\System32\calc.exe",
        r"\\server\share\program.exe",
        "calc.exe",
        "ms-settings:privacy",
        "javascript:alert(1)",
        "shell:startup",
        "mailto:someone@example.org",
        " https://example.org/",
        "https://example.org/a b",
        "https://example.org/\" --other-argument",
        "https://example.org/'x'<y>",
        r"https://example.org\program.exe",
        "https://example.org/\nnext",
        "https://example.org/\0",
        "https://ex\u{E4}mple.org/",
        "https://exa\u{202E}mple.org/",
        "https://trusted.example@other.example/",
        long.as_str(),
    ] {
        assert!(check_page(address).is_err(), "{address:?} is refused");
    }
}

#[test]
fn a_message_that_would_be_cut_short_is_refused_before_a_window_opens() {
    for (title, text) in [("a\0b", "text"), ("title", "a\0b")] {
        let refused = show_message(title, text);
        assert!(
            matches!(refused, Err(ShellError::Refused { .. })),
            "{refused:?}"
        );
    }
}

#[test]
fn a_plain_https_address_passes() {
    for address in [
        "https://example.org",
        "https://example.org/licenses/LICENSE-2.0",
        "https://example.org/a/tree/93efa2f097d5?x=1&y=2#part",
    ] {
        assert!(check_page(address).is_ok(), "{address}");
    }
}

#[test]
fn what_is_no_local_folder_is_refused() {
    let scratch = scratch_folder("refused");
    let file = scratch.join("program.exe");
    fs::write(&file, "no program").unwrap();
    let namespace = scratch.join("Panel.{21EC2020-3AEA-1069-A2DD-08002B30309D}");
    fs::create_dir_all(&namespace).unwrap();
    for folder in [
        PathBuf::new(),
        PathBuf::from("relative"),
        PathBuf::from(r"\only\a\root"),
        PathBuf::from(r"C:relative"),
        PathBuf::from(r"\\server.invalid\share\folder"),
        PathBuf::from(r"\\?\UNC\server.invalid\share"),
        PathBuf::from(r"\\?\C:\Windows"),
        PathBuf::from(r"\\.\C:\"),
        PathBuf::from("shell:startup"),
        PathBuf::from("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"),
        PathBuf::from("https://example.org/"),
        scratch.join("missing"),
        scratch.join("..").join("elsewhere"),
        file,
        namespace,
    ] {
        assert!(
            check_folder(&folder).is_err(),
            "{} is refused",
            folder.display()
        );
    }
}

#[test]
fn a_folder_on_a_local_disk_passes() {
    let scratch = scratch_folder("passes");
    let folder = scratch.join("models").join("files");
    fs::create_dir_all(&folder).unwrap();
    check_folder(&folder).unwrap();
}
