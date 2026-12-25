//! Only a folder on a local disk that is no link is shown in the file manager, and only a
//! plain https address is opened in the browser. Nothing is started in these tests: only the
//! checks run.

mod common;

use common::scratch_folder;
use easylabs_gui::{shown_folder, web_address};
use std::fs;
use std::path::Path;

#[test]
fn a_local_folder_is_shown_as_a_plain_path() {
    let scratch = scratch_folder("show-folder-ok");
    let folder = scratch.join("models").join("tiny");
    fs::create_dir_all(&folder).unwrap();
    let shown = shown_folder(&folder).unwrap();
    assert!(shown.is_absolute());
    assert!(shown.ends_with(Path::new("models").join("tiny")));
    assert!(
        !shown.to_string_lossy().starts_with(r"\\"),
        "the file manager gets a plain path: {}",
        shown.display()
    );
}

#[test]
fn what_is_no_local_folder_is_not_shown() {
    let scratch = scratch_folder("show-folder-refused");
    fs::create_dir_all(&scratch).unwrap();
    let file = scratch.join("notes.txt");
    fs::write(&file, "notes").unwrap();
    let mut refused = vec![
        Path::new("relative/folder").to_owned(),
        scratch.join("missing"),
        file,
    ];
    if cfg!(windows) {
        refused.push(Path::new(r"\\server\share\folder").to_owned());
        refused.push(Path::new(r"\\.\COM1").to_owned());
    }
    for folder in refused {
        let error = shown_folder(&folder).expect_err("refused");
        assert_eq!(error.code(), "EL-GUI-013", "{}: {error}", folder.display());
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_a_folder_is_not_shown() {
    let scratch = scratch_folder("show-folder-link");
    let real = scratch.join("real");
    fs::create_dir_all(&real).unwrap();
    let link = scratch.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let error = shown_folder(&link).expect_err("refused");
    assert_eq!(error.code(), "EL-GUI-013", "{error}");
}

#[test]
fn only_plain_web_addresses_are_opened() {
    for address in [
        "https://huggingface.co/model",
        "https://example.org/licence",
        "HTTPS://example.org",
    ] {
        assert_eq!(web_address(address).unwrap(), address);
    }
    for address in [
        "http://example.org/licence",
        "https://trusted.example@example.org/",
        "file:///C:/Windows/System32/calc.exe",
        r"C:\Windows\System32\calc.exe",
        "javascript:alert(1)",
        "https://",
        "https://example.org/a b",
        "https://exa\u{202e}mple.org",
        "ms-settings:privacy",
        "",
    ] {
        let error = web_address(address).expect_err(address);
        assert_eq!(error.code(), "EL-GUI-014", "{address}: {error}");
    }
}
