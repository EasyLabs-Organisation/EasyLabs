//! Only text and source files inside the project folder, on a local disk, are opened in an
//! editor. Nothing is started in these tests: only the check runs.

mod common;

use common::scratch_folder;
use easylabs_gui::editable_file;
use std::fs;
use std::path::{Path, PathBuf};

fn project_with_files(test: &str) -> (PathBuf, PathBuf) {
    let scratch = scratch_folder(test);
    let project = scratch.join("project");
    fs::create_dir_all(project.join("blocks")).unwrap();
    fs::write(project.join("blocks").join("mixer.formula"), "x").unwrap();
    fs::write(project.join("run.bat"), "echo").unwrap();
    fs::write(project.join("notes.TXT"), "notes").unwrap();
    fs::create_dir_all(project.join("folder.txt")).unwrap();
    let outside = scratch.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("other.txt"), "other").unwrap();
    (project, outside)
}

fn refused(project: &Path, path: &Path) -> String {
    let error = editable_file(project, path).expect_err("refused");
    assert_eq!(error.code(), "EL-GUI-011", "{error}");
    error.to_string()
}

#[test]
fn a_source_file_of_the_project_is_opened() {
    let (project, _) = project_with_files("opener-ok");
    let file = editable_file(&project, Path::new("blocks/mixer.formula")).unwrap();
    assert!(file.ends_with(Path::new("blocks").join("mixer.formula")));
    assert!(file.is_absolute());
    assert!(
        !file.to_string_lossy().starts_with(r"\\"),
        "the editor gets a plain path: {}",
        file.display()
    );
    // Endings count in any case; absolute paths inside the project are fine.
    editable_file(&project, &project.join("notes.TXT")).unwrap();
}

#[test]
fn programs_folders_and_missing_files_are_refused() {
    let (project, _) = project_with_files("opener-kind");
    refused(&project, Path::new("run.bat"));
    refused(&project, Path::new("folder.txt"));
    refused(&project, Path::new("missing.txt"));
    refused(&project, Path::new("blocks"));
}

#[test]
fn a_file_outside_the_project_is_refused() {
    let (project, outside) = project_with_files("opener-outside");
    let reason = refused(&project, &outside.join("other.txt"));
    assert!(reason.contains("outside the project"), "{reason}");
    refused(&project, Path::new("../outside/other.txt"));
}

#[cfg(windows)]
#[test]
fn shares_devices_and_switches_are_refused_before_the_disk_is_touched() {
    let (project, _) = project_with_files("opener-share");
    for path in [
        r"\\server.invalid\share\block.txt",
        r"\\?\UNC\server.invalid\share\block.txt",
        r"\\.\pipe\block.txt",
        r"\\?\GLOBALROOT\Device\block.txt",
    ] {
        let reason = refused(&project, Path::new(path));
        assert!(
            reason.contains("network share or names a device"),
            "{path}: {reason}"
        );
    }
    refused(&project, Path::new(r"/select,C:\Windows\notepad.txt"));
    refused(&project, Path::new(r"shell:startup\block.txt"));
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_of_the_project_is_refused() {
    let (project, outside) = project_with_files("opener-link");
    std::os::unix::fs::symlink(outside.join("other.txt"), project.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(project.join("run.bat"), project.join("tricky.txt")).unwrap();
    refused(&project, Path::new("link.txt"));
    refused(&project, Path::new("tricky.txt"));
}

#[test]
fn names_that_mean_something_else_are_refused() {
    let (project, _) = project_with_files("opener-names-rules");
    fs::write(project.join("evil.exe"), "program").unwrap();
    // On Windows this writes a data stream of the program, which really exists then.
    if cfg!(windows) {
        fs::write(project.join("evil.exe:notes.txt"), "stream").unwrap();
    }
    // A data stream of a program, a device, a short name, a drive of its own.
    for path in [
        "evil.exe:notes.txt",
        "notes.TXT:hidden.txt",
        "NUL.txt",
        "blocks/AUX.formula",
        "PROGRA~1.txt",
        "C:notes.txt",
    ] {
        refused(&project, Path::new(path));
    }
}

#[test]
fn an_absolute_path_counts_inside_only_as_the_system_compares_names() {
    let (project, _) = project_with_files("opener-case");
    let shown = project.to_string_lossy().into_owned();
    let other_case = PathBuf::from(shown.to_uppercase()).join("notes.TXT");
    let checked = editable_file(&project, &other_case);
    if cfg!(any(windows, target_os = "macos")) {
        // The same folder: inside, and the checks inside the project apply to it.
        let file = checked.unwrap();
        assert!(file.ends_with("notes.TXT"));
        refused(
            &project,
            &PathBuf::from(shown.to_uppercase()).join("evil.exe:notes.txt"),
        );
    } else {
        assert!(checked.is_err(), "another folder on this system");
    }
}
