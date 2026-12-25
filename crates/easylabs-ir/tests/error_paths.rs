//! Messages name a file by its path inside the project, never by the full path on the
//! machine, which holds the name of the person and their folders. The full path stays
//! available as a field.

mod common;

use common::{learning_limits, scratch_folder};
use easylabs_ir::{
    DatasetSplit, PathError, VerifyError, WriteError, WriteOptions, fingerprint, read_in_project,
    resolve_in_project, verify_file, write_atomic, write_in_project,
};
use std::{fs, path::Path};

const KEEP: WriteOptions = WriteOptions { overwrite: false };

/// The folder as it may appear in a message, in its spellings.
fn spellings(folder: &Path) -> Vec<String> {
    let mut spellings = vec![folder.display().to_string()];
    if let Ok(resolved) = fs::canonicalize(folder) {
        spellings.push(resolved.display().to_string());
    }
    if let Some(parent) = folder.parent() {
        spellings.push(parent.display().to_string());
    }
    spellings
}

fn assert_no_folder(message: &str, folder: &Path) {
    for spelling in spellings(folder) {
        assert!(
            !message.contains(&spelling),
            "the message names the folder {spelling:?}: {message}"
        );
    }
}

#[test]
fn a_failed_write_names_the_file_not_the_folder() {
    let folder = scratch_folder("message-write");
    let target = folder.join("recipe.json");
    fs::write(&target, b"first").unwrap();
    let error = write_atomic(&target, b"second", KEEP).unwrap_err();
    let message = error.to_string();
    assert_no_folder(&message, &folder);
    assert!(message.contains("\"recipe.json\""), "{message}");
    // The full path stays a field.
    let WriteError::Exists { path, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(path, &target.display().to_string());

    let missing = folder.join("absent").join("recipe.json");
    let message = write_atomic(&missing, b"x", KEEP).unwrap_err().to_string();
    assert_no_folder(&message, &folder);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_failed_write_inside_a_project_names_the_path_inside_the_project() {
    let project = scratch_folder("message-project-write");
    fs::create_dir(project.join("runs")).unwrap();
    fs::write(project.join("runs").join("recipe.json"), b"first").unwrap();
    let error = write_in_project(&project, "runs/recipe.json", 4_096, b"x", KEEP).unwrap_err();
    let message = error.to_string();
    assert_no_folder(&message, &project);
    assert!(message.contains("\"runs/recipe.json\""), "{message}");
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn a_failed_check_of_a_file_names_the_path_inside_the_project() {
    let project = scratch_folder("message-verify");
    fs::create_dir(project.join("data")).unwrap();
    fs::write(project.join("data").join("train.txt"), b"hello").unwrap();
    let split = DatasetSplit {
        name: "train".to_owned(),
        file: "data/train.txt".to_owned(),
        sha256: fingerprint(b"other"),
        bytes: 5,
    };
    let error = split
        .open_verified(&project, &learning_limits())
        .unwrap_err();
    assert!(
        matches!(error, VerifyError::ChecksumMismatch { .. }),
        "{error:?}"
    );
    let message = error.to_string();
    assert_no_folder(&message, &project);
    assert!(message.contains("\"data/train.txt\""), "{message}");

    // Without a project, the file is named by its name.
    let path = project.join("data").join("train.txt");
    let error = verify_file(&path, &fingerprint(b"hello"), Some(4), 100).unwrap_err();
    let message = error.to_string();
    assert_no_folder(&message, &project);
    assert!(message.contains("\"train.txt\""), "{message}");
    let VerifyError::SizeMismatch { path: full, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(full, &path.display().to_string());
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn a_project_folder_that_cannot_be_resolved_is_named_by_its_name() {
    let base = scratch_folder("message-root");
    let project = base.join("my-project");
    let error = resolve_in_project(&project, "data/train.txt", 4_096).unwrap_err();
    assert!(matches!(error, PathError::Root { .. }), "{error:?}");
    let message = error.to_string();
    assert_no_folder(&message, &base);
    assert!(message.contains("\"my-project\""), "{message}");
    let message = read_in_project(&project, "x.json", 4_096, 10)
        .unwrap_err()
        .to_string();
    assert_no_folder(&message, &base);
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_caller_that_knows_the_project_names_the_file_by_its_path_inside() {
    let project = scratch_folder("message-relative");
    fs::create_dir(project.join("runs")).unwrap();
    let target = project.join("runs").join("recipe.json");
    fs::write(&target, b"first").unwrap();
    let error = write_atomic(&target, b"x", KEEP)
        .unwrap_err()
        .relative_to(&project);
    assert_eq!(error.shown(), "runs/recipe.json");
    assert_eq!(error.path(), target.display().to_string());
    assert!(
        error.to_string().contains("\"runs/recipe.json\""),
        "{error}"
    );
    // Through the resolved project folder, as resolve_in_project gives it, too.
    let resolved = resolve_in_project(&project, "runs/recipe.json", 4_096).unwrap();
    let error = write_atomic(&resolved, b"x", KEEP)
        .unwrap_err()
        .relative_to(&project);
    assert_eq!(error.shown(), "runs/recipe.json");
    // A target outside the folder keeps its name.
    let error = write_atomic(&target, b"x", KEEP)
        .unwrap_err()
        .relative_to(&project.join("data"));
    assert_eq!(error.shown(), "recipe.json");
    fs::remove_dir_all(&project).unwrap();
}
