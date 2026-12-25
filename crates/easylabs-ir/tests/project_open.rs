//! Opening a file inside a project folder and checking the opened file.

mod common;

use common::scratch_folder;
use easylabs_ir::{PathError, ReadError, open_in_project};
use std::{fs, io::Read};

const MAX_PATH: usize = 4_096;

#[test]
fn a_plain_file_is_opened_checked_and_read() {
    let project = scratch_folder("open-plain");
    fs::create_dir(project.join("data")).unwrap();
    fs::write(project.join("data").join("train.txt"), b"hello").unwrap();
    let mut opened = open_in_project(&project, "data/train.txt", MAX_PATH, 5).unwrap();
    assert_eq!(opened.size(), 5);
    assert!(opened.path().ends_with("data/train.txt"));
    assert!(
        opened
            .path()
            .starts_with(fs::canonicalize(&project).unwrap())
    );
    let mut content = String::new();
    opened.read_to_string(&mut content).unwrap();
    assert_eq!(content, "hello");
    drop(opened);
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn a_folder_is_not_a_file() {
    let project = scratch_folder("open-folder");
    fs::create_dir(project.join("data")).unwrap();
    let error = open_in_project(&project, "data", MAX_PATH, 100).unwrap_err();
    assert!(
        matches!(error, PathError::Read(ReadError::File { .. })),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-IR-004");
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn a_file_over_the_limit_is_refused_by_the_size_of_the_opened_file() {
    let project = scratch_folder("open-large");
    fs::write(project.join("big.bin"), [0; 11]).unwrap();
    let error = open_in_project(&project, "big.bin", MAX_PATH, 10).unwrap_err();
    assert_eq!(
        error,
        PathError::Read(ReadError::TooLarge { limit: 10 }),
        "{error:?}"
    );
    open_in_project(&project, "big.bin", MAX_PATH, 11).unwrap();
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn a_missing_file_and_a_path_outside_are_refused() {
    let project = scratch_folder("open-missing");
    let error = open_in_project(&project, "absent.txt", MAX_PATH, 10).unwrap_err();
    assert!(
        matches!(error, PathError::Read(ReadError::File { .. })),
        "{error:?}"
    );
    let error = open_in_project(&project, "../x.txt", MAX_PATH, 10).unwrap_err();
    assert!(matches!(error, PathError::Invalid { .. }), "{error:?}");
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn a_link_on_the_way_is_refused() {
    let base = scratch_folder("open-link");
    let project = base.join("project");
    let outside = base.join("home");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("train.txt"), b"secret").unwrap();
    // Refusing the link does not go through it: the check runs the same in a session that
    // may not go through a link.
    common::links::link_folder(&project.join("data"), &outside);
    let error = open_in_project(&project, "data/train.txt", MAX_PATH, 100).unwrap_err();
    assert!(matches!(error, PathError::Link { .. }), "{error:?}");
    fs::remove_dir_all(&base).unwrap();
}

/// Opening a pipe waits until someone writes into it. One in the folder of a project, which
/// may come from a stranger, is refused without that.
#[cfg(unix)]
#[test]
fn a_pipe_in_the_project_is_refused_and_not_waited_for() {
    use std::{process::Command, sync::mpsc, thread, time::Duration};
    let project = scratch_folder("open-pipe");
    let made = Command::new("mkfifo")
        .arg(project.join("pipe.json"))
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo made no pipe");
    let (tell, answer) = mpsc::channel();
    let root = project.clone();
    // On a thread of its own, so that a wait without end fails here.
    thread::spawn(move || {
        let opened = open_in_project(&root, "pipe.json", MAX_PATH, 100);
        let _ = tell.send(opened.map(|_| ()));
    });
    let error = answer
        .recv_timeout(Duration::from_secs(30))
        .expect("the pipe was waited for")
        .unwrap_err();
    assert_eq!(error.code(), "EL-IR-004", "{error:?}");
    fs::remove_dir_all(&project).unwrap();
}

/// Elsewhere the names of an open file and of the folders above it can change. What was
/// opened and checked is still what is read.
#[cfg(not(windows))]
#[test]
fn what_was_opened_is_read_whatever_has_its_name_then() {
    let project = scratch_folder("open-renamed");
    fs::create_dir(project.join("data")).unwrap();
    fs::write(project.join("data").join("train.txt"), b"hello").unwrap();
    let mut opened = open_in_project(&project, "data/train.txt", MAX_PATH, 100).unwrap();
    fs::rename(project.join("data"), project.join("data-moved")).unwrap();
    fs::create_dir(project.join("data")).unwrap();
    fs::write(project.join("data").join("train.txt"), b"another file").unwrap();
    let mut content = String::new();
    opened.read_to_string(&mut content).unwrap();
    assert_eq!(content, "hello");
    fs::remove_dir_all(&project).unwrap();
}

/// While the file is open, its path cannot change on Windows: the file and the folders
/// above it can be neither renamed nor deleted. Others can still read and write it.
#[cfg(windows)]
#[test]
fn while_the_file_is_open_its_path_stays_as_it_was() {
    let project = scratch_folder("open-pinned");
    fs::create_dir_all(project.join("data").join("poems")).unwrap();
    let file = project.join("data").join("poems").join("train.txt");
    fs::write(&file, b"hello").unwrap();
    let opened = open_in_project(&project, "data/poems/train.txt", MAX_PATH, 100).unwrap();

    assert!(fs::rename(&file, project.join("moved.txt")).is_err());
    assert!(fs::remove_file(&file).is_err());
    assert!(fs::rename(project.join("data"), project.join("data-moved")).is_err());
    assert!(
        fs::rename(
            project.join("data").join("poems"),
            project.join("data").join("other")
        )
        .is_err()
    );
    assert_eq!(fs::read(&file).unwrap(), b"hello");
    let mut writer = fs::OpenOptions::new().append(true).open(&file).unwrap();
    std::io::Write::write_all(&mut writer, b"!").unwrap();
    drop(writer);

    drop(opened);
    fs::rename(project.join("data"), project.join("data-moved")).unwrap();
    fs::remove_dir_all(&project).unwrap();
}
