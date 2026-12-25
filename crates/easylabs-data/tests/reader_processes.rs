//! Resuming the training reader in another process: a run saves its reader state, ends, and
//! a new program reads on from the saved bytes alone.
//!
//! The test starts this test program twice more, as two separate processes: the first
//! reads three epochs and saves the state at several places, the second reads the same
//! epochs again on its own and resumes from every saved state. Nothing but files passes
//! between them.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{Content, ReaderState, TrainingReader};
use easylabs_ir::DatasetFormat;
use std::{env, fs, path::Path, process::Command};

/// The variable that tells a started process which phase to run, and where.
const PHASE: &str = "EASYLABS_DATA_READER_PHASE";
const FOLDER: &str = "EASYLABS_DATA_READER_FOLDER";

/// The places, in entries handed out, at which the first process saves its state: the
/// start, inside the first epoch, at and around the ends of the first two epochs.
const SAVED_AT: [usize; 7] = [0, 1, 16, 17, 18, 33, 34];
const ENTRIES: usize = 17;
const EPOCHS: usize = 3;
const SEED: u64 = 971;

/// Starts this test program as a new process that runs only [`phase`] for `name`.
fn run_phase(name: &str, project: &Path) {
    let output = Command::new(env::current_exe().unwrap())
        .args([
            "phase",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(PHASE, name)
        .env(FOLDER, project)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "phase {name}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(&format!("phase {name} done")),
        "phase {name} did not run: {stdout}"
    );
}

fn reader(project: &Path) -> TrainingReader {
    let dataset = easylabs_data::DatasetRef {
        project,
        name: "rows",
    };
    TrainingReader::open(&dataset, "train", &Content::Any, SEED, &limits(), &mut go).unwrap()
}

fn resume(project: &Path, state: &ReaderState) -> Result<TrainingReader, easylabs_data::DataError> {
    let dataset = easylabs_data::DatasetRef {
        project,
        name: "rows",
    };
    TrainingReader::resume(&dataset, "train", &Content::Any, state, &limits(), &mut go)
}

fn order_file(project: &Path, process: u32) -> std::path::PathBuf {
    project.join(format!("order-{process}.txt"))
}

fn state_file(project: &Path, at: usize) -> std::path::PathBuf {
    project.join(format!("state-{at}.json"))
}

/// One phase, run only in a process [`run_phase`] started.
#[test]
#[ignore = "a phase of resuming_in_a_second_process_reads_on_exactly, started by it"]
fn phase() {
    let (Ok(name), Ok(folder)) = (env::var(PHASE), env::var(FOLDER)) else {
        return;
    };
    let project = Path::new(&folder);
    let mut reader = reader(project);
    let mut order = Vec::new();
    for at in 0..EPOCHS * ENTRIES {
        if name == "save" && SAVED_AT.contains(&at) {
            fs::write(state_file(project, at), reader.state().to_json().unwrap()).unwrap();
        }
        order.push(reader.next_entry().unwrap().line);
    }
    drop(reader);
    fs::write(
        order_file(project, std::process::id()),
        format!("{order:?}"),
    )
    .unwrap();
    if name == "read" {
        for at in SAVED_AT {
            let state =
                ReaderState::from_json(&fs::read(state_file(project, at)).unwrap()).unwrap();
            let mut reader = resume(project, &state).unwrap();
            for (offset, line) in order[at..].iter().enumerate() {
                assert_eq!(
                    reader.next_entry().unwrap().line,
                    *line,
                    "resumed at {at}, entry {offset}"
                );
            }
        }
    }
    println!("phase {name} done");
}

#[test]
fn resuming_in_a_second_process_reads_on_exactly() {
    let scratch = Scratch::new("reader-processes");
    // JSON Lines with CRLF line breaks, as in the probe that first showed it.
    let rows: String = (0..ENTRIES)
        .map(|id| format!("{{\"id\":{id}}}\r\n"))
        .collect();
    scratch.import("rows", DatasetFormat::JsonLines, rows.as_bytes());
    run_phase("save", &scratch.project);
    run_phase("read", &scratch.project);
    // Both processes wrote the order they read; it is the same, and every epoch hands out
    // every entry once.
    let mut orders: Vec<String> = fs::read_dir(&scratch.project)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("order-")
        })
        .map(|path| fs::read_to_string(path).unwrap())
        .collect();
    assert_eq!(orders.len(), 2, "{orders:?}");
    assert_eq!(orders[0], orders[1]);
    let order: Vec<u64> = orders
        .pop()
        .unwrap()
        .trim_matches(['[', ']'])
        .split(", ")
        .map(|line| line.parse().unwrap())
        .collect();
    for epoch in order.chunks(ENTRIES) {
        let mut lines = epoch.to_vec();
        lines.sort_unstable();
        assert_eq!(lines, (1..=ENTRIES as u64).collect::<Vec<_>>());
    }
    // The epochs are shuffled differently.
    assert_ne!(order[..ENTRIES], order[ENTRIES..2 * ENTRIES]);
    // A state saved by the first process does not fit once only the format in the
    // manifest says otherwise: the same bytes read as text are other entries.
    let state =
        ReaderState::from_json(&fs::read(state_file(&scratch.project, 17)).unwrap()).unwrap();
    resume(&scratch.project, &state).unwrap();
    let manifest = scratch.project.join("data/rows.json");
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("\"json_lines\""), "{text}");
    fs::write(&manifest, text.replace("\"json_lines\"", "\"text\"")).unwrap();
    let error = resume(&scratch.project, &state).unwrap_err();
    assert_eq!(error.code(), "EL-DATA-050", "{error:?}");
    scratch.remove();
}
