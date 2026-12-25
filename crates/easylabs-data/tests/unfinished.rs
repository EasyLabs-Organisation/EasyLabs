//! An import or a split that was stopped before its manifest was written, because the
//! program was ended: its folder is shown, blocks nothing for good, and can be removed
//! without touching anything else.
//!
//! The ended steps are real: the tests start this test program as a new process, which
//! begins the step and ends itself in the middle of it the way a killed program ends, with
//! no cleanup at all.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, ImportRequest, Progress, SplitOptions, SplitRequest, SplitUnit, Stage,
    import_dataset, list_datasets, remove_left_over, remove_unfinished, split_dataset,
};
use easylabs_ir::{DatasetFormat, TEMPORARY_SUFFIX};
use std::{
    env,
    fmt::Write as _,
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
    process::Command,
};

/// The variables that tell a started process which step to end, and where.
const PHASE: &str = "EASYLABS_DATA_ENDED_PHASE";
const FOLDER: &str = "EASYLABS_DATA_ENDED_FOLDER";
const NAME: &str = "EASYLABS_DATA_ENDED_NAME";
/// The exit code of a process that ended itself in the middle of a step.
const ENDED: i32 = 77;

/// A JSON Lines file of about a megabyte, so that a step reports its progress several
/// times while it reads it.
fn big_source() -> Vec<u8> {
    let mut text = String::new();
    for number in 0..20_000 {
        writeln!(
            text,
            "{{\"text\":\"entry number {number} of the big file\"}}"
        )
        .unwrap();
    }
    text.into_bytes()
}

/// Starts this test program as a new process that begins `phase`, a step on the dataset
/// `name` in `project`, and ends in the middle of it.
fn end_in_another_process(phase: &str, project: &Path, name: &str) {
    let output = Command::new(env::current_exe().unwrap())
        .args([
            "ended_phase",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(PHASE, phase)
        .env(FOLDER, project)
        .env(NAME, name)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(ENDED),
        "phase {phase}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// One step that ends itself, run only in a process [`end_in_another_process`] started.
#[test]
#[ignore = "a step that ends its process, started by the other tests of this file"]
fn ended_phase() {
    let (Ok(phase), Ok(folder)) = (env::var(PHASE), env::var(FOLDER)) else {
        return;
    };
    let project = PathBuf::from(folder);
    // Ends the process at a progress report in the middle of writing, without unwinding:
    // nothing the step started is cleaned up, as when the program is killed.
    let mut end_midway = |progress: Progress| {
        let writing = matches!(progress.stage, Stage::Copying | Stage::Writing);
        if writing && progress.done_bytes > 0 && progress.done_bytes < progress.total_bytes {
            std::process::exit(ENDED);
        }
        ControlFlow::Continue(())
    };
    match phase.as_str() {
        "import" => {
            let source = project.join("..").join("outside").join("big.jsonl");
            fs::write(&source, big_source()).unwrap();
            let name = env::var(NAME).unwrap();
            let _ = import_dataset(
                &ImportRequest {
                    source: &source,
                    project: &project,
                    name: &name,
                    split: "train",
                    format: DatasetFormat::JsonLines,
                    content: &Content::Any,
                },
                &limits(),
                &mut end_midway,
            );
        }
        "split" => {
            let _ = split_dataset(&split_request(&project), &limits(), &mut end_midway);
        }
        other => panic!("no phase {other}"),
    }
    panic!("the step {phase} was not ended");
}

fn split_request(project: &Path) -> SplitRequest<'_> {
    SplitRequest {
        source: easylabs_data::DatasetRef {
            project,
            name: "source",
        },
        split: "train",
        content: &Content::Any,
        target: "parts",
        options: SplitOptions {
            seed: 1,
            validation_per_mille: 500,
            unit: SplitUnit::Entries,
            deduplicate: false,
        },
    }
}

/// Leaves behind what an import of `name` that was ended while copying leaves.
fn ended_import(scratch: &Scratch, name: &str) {
    end_in_another_process("import", &scratch.project, name);
    // The copy was being written.
    let folder = scratch.project.join("data").join(name);
    assert!(fs::read_dir(&folder).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(TEMPORARY_SUFFIX)
    }));
}

fn import(scratch: &Scratch, name: &str) -> Result<(), DataError> {
    let source = scratch.source(&format!("{name}.jsonl"), b"{\"a\":1}\n{\"a\":2}\n");
    import_dataset(
        &ImportRequest {
            source: &source,
            project: &scratch.project,
            name,
            split: "train",
            format: DatasetFormat::JsonLines,
            content: &Content::Any,
        },
        &limits(),
        &mut go,
    )
    .map(|_| ())
}

#[test]
fn an_ended_import_is_listed_as_unfinished_and_can_be_removed() {
    let scratch = Scratch::new("unfinished");
    import(&scratch, "done").unwrap();
    let before = scratch.project_tree();
    ended_import(&scratch, "ended");
    // The list shows it, with what happened.
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    let names: Vec<&str> = list.datasets.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["done", "ended"]);
    assert!(list.datasets[0].manifest.is_ok());
    let error = list.datasets[1].manifest.as_ref().unwrap_err();
    assert_eq!(error.code(), "EL-DATA-019", "{error:?}");
    // A new import under the name says why it cannot go on.
    let error = import(&scratch, "ended").unwrap_err();
    assert_eq!(error.code(), "EL-DATA-019", "{error:?}");
    // Removing it frees the name, and leaves the finished dataset alone: the copy and the
    // journal are removed.
    assert_eq!(
        remove_unfinished(&scratch.dataset("ended"), &limits()).unwrap(),
        2
    );
    assert_eq!(scratch.project_tree(), before);
    import(&scratch, "ended").unwrap();
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    assert!(list.datasets.iter().all(|d| d.manifest.is_ok()));
    scratch.remove();
}

#[test]
fn only_an_unfinished_folder_of_files_easylabs_writes_is_removed() {
    let scratch = Scratch::new("unfinished-refused");
    import(&scratch, "done").unwrap();
    let before = scratch.project_tree();
    // A finished dataset is not unfinished.
    let error = remove_unfinished(&scratch.dataset("done"), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-013", "{error:?}");
    // A folder that holds anything EasyLabs did not write there is left as it is.
    ended_import(&scratch, "mixed");
    fs::write(scratch.project.join("data/mixed/notes.md"), b"mine").unwrap();
    fs::create_dir(scratch.project.join("data/mixed/inner")).unwrap();
    let error = remove_unfinished(&scratch.dataset("mixed"), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-025", "{error:?}");
    let DataError::NotOwnFile { path } = &error else {
        panic!("{error:?}");
    };
    assert!(
        ["data/mixed/notes.md", "data/mixed/inner"].contains(&path.as_str()),
        "{path}"
    );
    assert!(scratch.project.join("data/mixed/notes.md").exists());
    assert_eq!(
        fs::read_dir(scratch.project.join("data/mixed"))
            .unwrap()
            .count(),
        3
    );
    // A name without anything has nothing left to remove.
    assert_eq!(
        remove_unfinished(&scratch.dataset("none"), &limits()).unwrap(),
        0
    );
    // Once the user has taken their things away, the rest is removed.
    fs::remove_file(scratch.project.join("data/mixed/notes.md")).unwrap();
    fs::remove_dir(scratch.project.join("data/mixed/inner")).unwrap();
    remove_unfinished(&scratch.dataset("mixed"), &limits()).unwrap();
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn an_ended_split_is_unfinished_and_its_files_are_removed() {
    let scratch = Scratch::new("unfinished-split");
    let source = scratch.source("big.jsonl", &big_source());
    import_dataset(
        &ImportRequest {
            source: &source,
            project: &scratch.project,
            name: "source",
            split: "train",
            format: DatasetFormat::JsonLines,
            content: &Content::Any,
        },
        &limits(),
        &mut go,
    )
    .unwrap();
    // A temporary file of another dataset's manifest is not touched.
    let other = scratch
        .project
        .join(format!("data/.source.json.4242.3{TEMPORARY_SUFFIX}"));
    fs::write(&other, b"{").unwrap();
    let before = scratch.project_tree();
    end_in_another_process("split", &scratch.project, "parts");
    let folder = scratch.project.join("data/parts");
    assert!(folder.exists());
    let split = || split_dataset(&split_request(&scratch.project), &limits(), &mut go);
    let error = split().unwrap_err();
    assert_eq!(error.code(), "EL-DATA-019", "{error:?}");
    // The two parts being written and the journal.
    assert_eq!(
        remove_unfinished(&scratch.dataset("parts"), &limits()).unwrap(),
        3
    );
    assert_eq!(scratch.project_tree(), before);
    assert!(other.exists());
    split().unwrap();
    scratch.remove();
}

#[test]
fn temporary_files_left_by_a_finished_import_are_removed_later_and_nothing_else() {
    let scratch = Scratch::new("left-over");
    import(&scratch, "done").unwrap();
    let data = scratch.project.join("data");
    // Files that are not temporary files of a step of this dataset stay, also when they
    // are named like one: no journal names them.
    let keep = [
        data.join("done/notes.md"),
        data.join(format!("done/.other.jsonl.4242.2{TEMPORARY_SUFFIX}")),
        data.join(format!("done/.train.jsonl.4242.0{TEMPORARY_SUFFIX}")),
        data.join(format!(".done.json.4242.1{TEMPORARY_SUFFIX}")),
        data.join(format!(".elsewhere.json.4242.3{TEMPORARY_SUFFIX}")),
    ];
    for file in &keep {
        fs::write(file, b"mine").unwrap();
    }
    assert_eq!(
        remove_left_over(&scratch.dataset("done"), &limits()).unwrap(),
        0
    );
    assert!(keep.iter().all(|file| file.exists()));
    assert_eq!(
        fs::read(data.join("done/train.jsonl")).unwrap(),
        b"{\"a\":1}\n{\"a\":2}\n"
    );
    // An unfinished dataset is removed as a whole instead.
    ended_import(&scratch, "ended");
    let error = remove_left_over(&scratch.dataset("ended"), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-019", "{error:?}");
    scratch.remove();
}

/// On Windows another program can hold the temporary copy open so that it cannot be
/// removed once the copy has its name: the import is finished all the same, reports the
/// temporary file, and keeps its journal as the proof for removing it later.
#[cfg(windows)]
#[test]
fn a_temporary_copy_another_program_holds_open_is_removed_later() {
    use std::os::windows::fs::OpenOptionsExt;
    /// Others may read and write, but not remove (`FILE_SHARE_READ | FILE_SHARE_WRITE`).
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    let scratch = Scratch::new("left-over-held");
    let source = scratch.source("held.jsonl", b"{\"a\":1}\n{\"a\":2}\n");
    let folder = scratch.project.join("data/held");
    let mut held = None;
    let mut hold = |_: Progress| {
        if held.is_none() {
            let copy = fs::read_dir(&folder)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.to_string_lossy().ends_with(TEMPORARY_SUFFIX))
                .unwrap();
            held = Some(
                fs::OpenOptions::new()
                    .read(true)
                    .share_mode(SHARE_READ_WRITE)
                    .open(copy)
                    .unwrap(),
            );
        }
        ControlFlow::Continue(())
    };
    let report = import_dataset(
        &ImportRequest {
            source: &source,
            project: &scratch.project,
            name: "held",
            split: "train",
            format: DatasetFormat::JsonLines,
            content: &Content::Any,
        },
        &limits(),
        &mut hold,
    )
    .unwrap();
    drop(held);
    assert_eq!(report.left_over.len(), 1, "{:?}", report.left_over);
    assert!(
        report.left_over[0]
            .shown
            .starts_with("data/held/.train.jsonl.")
    );
    assert!(scratch.project.join(&report.left_over[0].shown).exists());
    assert!(scratch.project.join("data/.held.journal").exists());
    // The copy and the journal.
    assert_eq!(
        remove_left_over(&scratch.dataset("held"), &limits()).unwrap(),
        2
    );
    assert_eq!(
        scratch.project_tree(),
        [
            "data/",
            "data/held.json",
            "data/held/",
            "data/held/train.jsonl"
        ]
    );
    // Nothing is left to remove.
    assert_eq!(
        remove_left_over(&scratch.dataset("held"), &limits()).unwrap(),
        0
    );
    scratch.remove();
}

/// A link put where the journal names a file is no file EasyLabs wrote: it is neither
/// followed nor removed, and nothing else is removed either. (On Windows a reparse point of
/// another kind, which the standard library does not call a link, is refused the same way:
/// the checks look at the reparse attribute itself.)
#[test]
fn a_link_in_place_of_a_file_of_the_journal_is_left_alone() {
    let scratch = Scratch::new("unfinished-link");
    ended_import(&scratch, "ended");
    let folder = scratch.project.join("data").join("ended");
    let copy = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().ends_with(TEMPORARY_SUFFIX))
        .unwrap();
    fs::remove_file(&copy).unwrap();
    let victim = scratch.outside.join("victim");
    fs::create_dir_all(&victim).unwrap();
    fs::write(victim.join("precious.txt"), b"keep").unwrap();
    // Judged by its result; refusing it does not go through it.
    easylabs_ir::test_links::link_folder(&copy, &victim);
    let before = scratch.project_tree();
    let error = remove_unfinished(&scratch.dataset("ended"), &limits()).unwrap_err();
    // The path through the link is refused before the journal is even asked.
    assert_eq!(error.code(), "EL-DATA-012", "{error:?}");
    assert_eq!(scratch.project_tree(), before);
    assert_eq!(fs::read(victim.join("precious.txt")).unwrap(), b"keep");
    // Once the link is gone, the rest is removed.
    easylabs_ir::test_links::remove_link(&copy);
    remove_unfinished(&scratch.dataset("ended"), &limits()).unwrap();
    assert!(!folder.exists());
    assert_eq!(fs::read(victim.join("precious.txt")).unwrap(), b"keep");
    scratch.remove();
}
