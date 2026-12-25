//! What a model folder may hold: only a missing name counts as a missing file, every file
//! that is there must be a regular file (not a folder, not a link), and the two files that
//! name special tokens must agree on every role both of them name.

mod common;
mod hf_common;

use common::scratch_folder;
use easylabs_tokenizer::{HfModelFiles, TokenizerError};
use hf_common::{Fixture, roomy};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// The vocabulary has 256 bytes; the file adds four special tokens with ids 256 to 259.
fn fixture() -> Fixture {
    Fixture::gpt2()
        .added(256, "<|endoftext|>", true, false)
        .added(257, "<mask>", true, false)
        .added(258, "<other>", true, false)
        .added(259, "<sep>", true, false)
}

fn folder(name: &str) -> std::path::PathBuf {
    let folder = scratch_folder(name);
    fs::write(folder.join("tokenizer.json"), fixture().bytes()).unwrap();
    folder
}

fn write(folder: &Path, name: &str, value: &Value) {
    fs::write(folder.join(name), serde_json::to_vec(value).unwrap()).unwrap();
}

fn load_error(folder: &Path) -> TokenizerError {
    let error = HfModelFiles::load(folder, &roomy())
        .map(|_| ())
        .unwrap_err();
    fs::remove_dir_all(folder).unwrap();
    error
}

#[test]
fn a_folder_in_place_of_a_file_is_refused_not_taken_as_missing() {
    for name in [
        "tokenizer.json",
        "tokenizer_config.json",
        "special_tokens_map.json",
        "chat_template.jinja",
    ] {
        let folder = folder("hf-folder-dir");
        if name == "tokenizer.json" {
            fs::remove_file(folder.join(name)).unwrap();
        }
        fs::create_dir(folder.join(name)).unwrap();
        let error = load_error(&folder);
        assert_eq!(error.code(), "EL-IR-004", "{name}: {error}");
        let message = error.to_string();
        assert!(message.contains(name), "{message}");
        assert!(message.contains("a folder"), "{message}");
    }
}

#[test]
fn a_missing_file_is_still_optional() {
    let folder = folder("hf-folder-missing");
    let files = HfModelFiles::load(&folder, &roomy()).unwrap();
    assert_eq!(files.tokenizer().vocab_size(), 260);
    assert_eq!(
        files.chat_template().unwrap_err().code(),
        "EL-TOK-215",
        "no template is there"
    );
    fs::remove_dir_all(&folder).unwrap();
    let empty = scratch_folder("hf-folder-empty");
    assert_eq!(load_error(&empty).code(), "EL-IR-004");
}

/// A link to a file elsewhere. Creating a link to a file needs extra rights on Windows, a
/// junction (a link to a folder) does not; both are links and must be refused as such.
#[cfg(unix)]
fn link(target: &Path, name: &Path) {
    std::os::unix::fs::symlink(target, name).unwrap();
}

#[cfg(windows)]
fn link(target: &Path, name: &Path) {
    easylabs_ir::test_links::link_folder(name, target.parent().unwrap());
}

#[test]
fn a_link_is_refused_not_followed() {
    for name in [
        "tokenizer.json",
        "tokenizer_config.json",
        "special_tokens_map.json",
        "chat_template.jinja",
    ] {
        let elsewhere = scratch_folder("hf-folder-elsewhere");
        let target = elsewhere.join("file.json");
        write(&elsewhere, "file.json", &json!({}));
        let folder = folder("hf-folder-link");
        if name == "tokenizer.json" {
            fs::rename(folder.join(name), &target).unwrap();
        }
        link(&target, &folder.join(name));
        let error = load_error(&folder);
        fs::remove_dir_all(&elsewhere).unwrap();
        assert_eq!(error.code(), "EL-IR-004", "{name}: {error}");
        let message = error.to_string();
        assert!(message.contains(name), "{message}");
        assert!(message.contains("a link"), "{message}");
    }
}

#[test]
fn every_role_both_files_name_must_agree() {
    for (role, config, map) in [
        ("mask_token", "<mask>", "<other>"),
        ("sep_token", "<sep>", "<other>"),
        ("cls_token", "<sep>", "<mask>"),
        ("eos_token", "<|endoftext|>", "<mask>"),
    ] {
        let folder = folder("hf-folder-roles");
        write(&folder, "tokenizer_config.json", &json!({ role: config }));
        write(&folder, "special_tokens_map.json", &json!({ role: map }));
        let error = load_error(&folder);
        assert_eq!(error.code(), "EL-TOK-202", "{role}: {error}");
        assert!(error.to_string().contains(role), "{error}");
    }
}

#[test]
fn named_extra_tokens_are_roles_too() {
    let folder = folder("hf-folder-extra");
    write(
        &folder,
        "tokenizer_config.json",
        &json!({"extra_special_tokens": {"image_token": "<mask>"}}),
    );
    write(
        &folder,
        "special_tokens_map.json",
        &json!({"extra_special_tokens": {"image_token": "<other>"}}),
    );
    let error = load_error(&folder);
    assert_eq!(error.code(), "EL-TOK-202", "{error}");
    assert!(error.to_string().contains("image_token"), "{error}");
}

#[test]
fn roles_that_agree_and_lists_load() {
    let folder = folder("hf-folder-agree");
    write(
        &folder,
        "tokenizer_config.json",
        &json!({"mask_token": "<mask>", "sep_token": "<sep>",
            "additional_special_tokens": ["<mask>", "<other>"]}),
    );
    write(
        &folder,
        "special_tokens_map.json",
        &json!({"mask_token": "<mask>", "cls_token": "<other>",
            "additional_special_tokens": ["<sep>"]}),
    );
    let files = HfModelFiles::load(&folder, &roomy()).unwrap();
    assert_eq!(files.tokenizer().vocab_size(), 260);
    fs::remove_dir_all(&folder).unwrap();
}

/// A link to a folder: a junction on Windows (no special right needed), a symbolic link
/// elsewhere, judged by its result.
fn link_folder(target: &Path, name: &Path) {
    easylabs_ir::test_links::link_folder(name, target);
}

/// Removes a link to a folder, not what it points to.
fn unlink_folder(name: &Path) {
    if cfg!(windows) {
        fs::remove_dir(name).unwrap();
    } else {
        fs::remove_file(name).unwrap();
    }
}

/// The model folder itself must not be a link: a folder that came with an archive or a
/// project from elsewhere could point anywhere. It is refused with its own code and a
/// message that says why, as the import of old projects refuses such a folder; the folder
/// it points to loads when it is named itself.
#[test]
fn a_model_folder_that_is_a_link_is_refused() {
    let real = folder("hf-folder-real");
    let around = scratch_folder("hf-folder-around");
    let linked = around.join("model");
    link_folder(&real, &linked);
    let error = HfModelFiles::load(&linked, &roomy())
        .map(|_| ())
        .unwrap_err();
    unlink_folder(&linked);
    fs::remove_dir_all(&around).unwrap();
    assert_eq!(error, TokenizerError::HfModelFolderIsLink);
    assert_eq!(error.code(), "EL-TOK-220");
    assert!(error.to_string().contains("link"), "{error}");
    HfModelFiles::load(&real, &roomy()).unwrap();
    fs::remove_dir_all(&real).unwrap();
}
