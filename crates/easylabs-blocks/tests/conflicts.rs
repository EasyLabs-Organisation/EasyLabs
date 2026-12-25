//! A change names the version of the block it is based on; an older state never replaces
//! a newer one, also when two changes run at the same time in two threads or in two
//! processes.

mod common;

use common::*;
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{
    BlocksError, CancelSignal, Original, SourceLanguage, Trust, block_version, create_variant,
    discard_variant, reset_variant, write_source,
};
use easylabs_ir::BlockId;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Barrier},
    thread,
    time::{Duration, Instant},
};

/// Every file of the folder `blocks` with its bytes.
fn files(project: &TempProject) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(project.path("blocks"))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            (name, fs::read(entry.path()).unwrap())
        })
        .collect();
    files.sort();
    files
}

fn outdated(result: Result<impl std::fmt::Debug, BlocksError>) -> bool {
    matches!(result, Err(BlocksError::Outdated { .. }))
}

/// Two edits begin with the same text; the second one, based on the older state, once
/// replaced the first.
#[test]
fn an_edit_of_an_older_state_does_not_replace_a_newer_one() {
    let project = TempProject::new("two-edits");
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let id = BlockId::new("a");
    let base = block_version(&project.root, &id, &limits()).unwrap();
    let left = project.read("blocks/a.formula");
    let right = project.read("blocks/a.formula");
    write_source(&project.root, &id, &format!("{left} + 1"), &base, &limits()).unwrap();
    let after_first = files(&project);
    let second = write_source(
        &project.root,
        &id,
        &format!("{right} + 2"),
        &base,
        &limits(),
    );
    let error = second.expect_err("the second edit is based on an older state");
    assert_eq!(error.code(), "EL-BLOCKS-029", "{error}");
    assert_eq!(files(&project), after_first, "nothing was written");
    let loaded = project.load(&Trust::Own);
    assert_eq!(loaded.blocks()[0].source.as_deref(), Some("x + 1"));
    // The version the load hands out is the one a change names.
    let version = loaded.blocks()[0].version.clone().unwrap();
    assert_eq!(
        version,
        block_version(&project.root, &id, &limits()).unwrap()
    );
    write_source(&project.root, &id, "x + 2", &version, &limits()).unwrap();
    assert_eq!(project.read("blocks/a.formula"), "x + 2");
}

/// The version covers every byte of the description and of the source: a change by
/// another program, of either file, ends it, and so does a missing source.
#[test]
fn every_change_of_the_files_gives_another_version() {
    let project = TempProject::new("versions");
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let id = BlockId::new("a");
    let version = || block_version(&project.root, &id, &limits()).unwrap();
    let first = version();
    assert_eq!(version(), first, "reading changes nothing");

    project.write("blocks/a.formula", "x ");
    let source_changed = version();
    assert_ne!(source_changed, first);
    let refused = write_source(&project.root, &id, "x * 2", &first, &limits());
    assert!(outdated(refused));
    assert_eq!(project.read("blocks/a.formula"), "x ");

    let description = project.read("blocks/a.block.json");
    project.write("blocks/a.block.json", &format!("{description}\n"));
    let description_changed = version();
    assert_ne!(description_changed, source_changed);
    project.write("blocks/a.block.json", &description);
    assert_eq!(
        version(),
        source_changed,
        "the same bytes, the same version"
    );

    fs::remove_file(project.path("blocks/a.formula")).unwrap();
    let missing = version();
    assert_ne!(missing, source_changed);
    let loaded = project.load(&Trust::Own);
    assert_eq!(
        loaded.blocks()[0].version.as_deref(),
        Some(missing.as_str())
    );
    // A block whose source is missing can be written again with the version it has.
    write_source(&project.root, &id, "x * 3", &missing, &limits()).unwrap();
    assert_eq!(project.read("blocks/a.formula"), "x * 3");

    let unknown = block_version(&project.root, &BlockId::new("nothing"), &limits());
    assert_eq!(unknown.unwrap_err().code(), "EL-BLOCKS-015");
}

/// Resetting and discarding a variant name a version too.
#[test]
fn reset_and_discard_of_an_older_state_are_refused() {
    let project = TempProject::new("variant-versions");
    create(
        &project,
        &new_block("w", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let original = Original::from_project(&project.root, &BlockId::new("w"), &limits()).unwrap();
    let id = BlockId::new("v");
    create_variant(&project.root, &original, &id, &limits(), &Registry::new()).unwrap();
    let base = block_version(&project.root, &id, &limits()).unwrap();
    write_source(&project.root, &id, "x * 2", &base, &limits()).unwrap();
    let before = files(&project);
    assert!(outdated(reset_variant(
        &project.root,
        &id,
        &base,
        &limits()
    )));
    assert!(outdated(discard_variant(
        &project.root,
        &id,
        &base,
        &limits()
    )));
    assert_eq!(files(&project), before, "nothing was written or removed");
    // A garbled or empty version is just another version.
    for wrong in ["", "x", &"0".repeat(64), &base.to_uppercase()] {
        assert!(outdated(write_source(
            &project.root,
            &id,
            "x",
            wrong,
            &limits()
        )));
    }
    assert_eq!(files(&project), before);

    let now = block_version(&project.root, &id, &limits()).unwrap();
    reset_variant(&project.root, &id, &now, &limits()).unwrap();
    assert_eq!(project.read("blocks/v.formula"), "x");
    let now = block_version(&project.root, &id, &limits()).unwrap();
    discard_variant(&project.root, &id, &now, &limits()).unwrap();
    assert!(!project.exists("blocks/v.block.json"));
}

/// Two threads load the same version and save at the same moment: exactly one save is
/// made, the other is refused, and the source is the one of the save that was made.
#[test]
fn of_two_threads_saving_the_same_version_exactly_one_wins() {
    let project = TempProject::new("two-threads");
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let root = project.root.clone();
    for round in 0..8 {
        let base = block_version(&root, &BlockId::new("a"), &limits()).unwrap();
        let start = Arc::new(Barrier::new(2));
        let saves: Vec<_> = (0..2)
            .map(|side| {
                let (root, base, start) = (root.clone(), base.clone(), Arc::clone(&start));
                thread::spawn(move || {
                    let text = format!("x + {round}{side}");
                    start.wait();
                    let result = write_source(&root, &BlockId::new("a"), &text, &base, &limits());
                    (text, result.map(|_| ()))
                })
            })
            .collect();
        let results: Vec<(String, Result<(), BlocksError>)> =
            saves.into_iter().map(|save| save.join().unwrap()).collect();
        let made: Vec<&String> = results
            .iter()
            .filter(|(_, result)| result.is_ok())
            .map(|(text, _)| text)
            .collect();
        assert_eq!(made.len(), 1, "round {round}: {results:?}");
        assert!(
            results
                .iter()
                .all(|(_, result)| result.is_ok() || outdated(result.clone())),
            "round {round}: {results:?}"
        );
        assert_eq!(&project.read("blocks/a.formula"), made[0], "round {round}");
    }
}

/// The text and version of the block `c` as one load found them, with the number the
/// text counts to: `x + <number>`.
fn counted(root: &Path) -> (u64, String) {
    let mut make_ops = |seed: u64| -> Result<Box<dyn easylabs_api::Ops>, easylabs_api::OpsError> {
        Ok(Box::new(recording::RecordingOps::new(seed)))
    };
    let blocks = easylabs_blocks::load_project(
        root,
        &limits(),
        &Trust::Own,
        &mut make_ops,
        &easylabs_api::CheckSettings::default(),
        &CancelSignal::new(),
    )
    .unwrap();
    let block = blocks.get(&BlockId::new("c")).unwrap();
    let text = block.source.clone().unwrap();
    let number = text.trim_start_matches("x + ").parse().unwrap();
    (number, block.version.clone().unwrap())
}

/// Counts up `rounds` times: each round loads the block, and saves the next number on the
/// version it loaded. Returns how many saves were made; every other one has to be refused
/// as outdated.
fn count_up(root: &Path, rounds: usize) -> u64 {
    let mut made = 0;
    for _ in 0..rounds {
        let (number, version) = counted(root);
        let text = format!("x + {}", number + 1);
        match write_source(root, &BlockId::new("c"), &text, &version, &limits()) {
            Ok(_) => made += 1,
            Err(BlocksError::Outdated { .. }) => {}
            Err(error) => panic!("{} {error}", error.code()),
        }
    }
    made
}

/// Four threads count up the same block: no save is lost, so the number in the source is
/// the number of saves that were made.
#[test]
fn threads_counting_up_lose_no_save() {
    let project = TempProject::new("count-threads");
    create(
        &project,
        &new_block("c", BlockKind::Layer, SourceLanguage::Formula, "x + 0"),
    );
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let root = project.root.clone();
            thread::spawn(move || count_up(&root, 12))
        })
        .collect();
    let made: u64 = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .sum();
    assert!(
        made >= 12,
        "at least the saves of one thread are made: {made}"
    );
    assert_eq!(counted(&project.root).0, made);
}

/// The names of what the two processes share.
const ROOT: &str = "EASYLABS_BLOCKS_TEST_ROOT";
const SIGNALS: &str = "EASYLABS_BLOCKS_TEST_SIGNALS";

fn wait_for(path: &Path, limit: Duration) -> bool {
    let start = Instant::now();
    while !path.exists() {
        if start.elapsed() > limit {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// The second process: counts up the block of the project it is given, once the first
/// process says go, and writes how many of its saves were made.
#[test]
#[ignore = "the second process of processes_counting_up_lose_no_save"]
fn second_process() {
    let (Ok(root), Ok(signals)) = (std::env::var(ROOT), std::env::var(SIGNALS)) else {
        return;
    };
    let signals = Path::new(&signals).to_path_buf();
    fs::write(signals.join("ready"), b"").unwrap();
    assert!(wait_for(&signals.join("go"), Duration::from_secs(120)));
    let made = count_up(Path::new(&root), 20);
    fs::write(signals.join("made.tmp"), made.to_string()).unwrap();
    fs::rename(signals.join("made.tmp"), signals.join("made")).unwrap();
}

/// Two processes count up the same block at the same time: no save is lost.
#[test]
fn processes_counting_up_lose_no_save() {
    let project = TempProject::new("count-processes");
    create(
        &project,
        &new_block("c", BlockKind::Layer, SourceLanguage::Formula, "x + 0"),
    );
    let signals = project.path("signals");
    fs::create_dir_all(&signals).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["second_process", "--exact", "--ignored", "--test-threads=1"])
        .env(ROOT, &project.root)
        .env(SIGNALS, &signals)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    if !wait_for(&signals.join("ready"), Duration::from_secs(120)) {
        let _ = child.kill();
        panic!("the second process did not start");
    }
    fs::write(signals.join("go"), b"").unwrap();
    let here = count_up(&project.root, 20);
    let status = child.wait().unwrap();
    assert!(status.success());
    let there: u64 = fs::read_to_string(signals.join("made"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(counted(&project.root).0, here + there, "{here} + {there}");
    assert!(here + there >= 20);
}
