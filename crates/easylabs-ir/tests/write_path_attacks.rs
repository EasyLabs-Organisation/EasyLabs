//! Attacks on the one write path: steps that take effect and report an error all the same,
//! the last name of what was written, folders a cloud service keeps, and two programs that
//! really are two processes. The comment of each test says which rule it holds the write
//! path to.

#![cfg(feature = "faults")]

mod common;

use common::Scratch;
use easylabs_ir::{
    RetryLimits, WriteOptions, WriteStage,
    faults::{FileSystem, on_this_thread},
    remove_left_over, rename_file, write_atomic,
};
use std::{
    fs, io,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const KEEP: WriteOptions = WriteOptions { overwrite: false };
const REPLACE: WriteOptions = WriteOptions { overwrite: true };

/// `ERROR_UNEXP_NET_ERR`: what Windows answers when the connection to a network drive drops
/// while a call is under way. The server may have carried the call out.
fn connection_lost() -> io::Error {
    io::Error::from_raw_os_error(59)
}

fn text(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The stage of an error says what the target holds now: a rename that was carried out must
/// not be reported as "the target is as it was".
#[test]
fn a_replacing_write_that_took_effect_is_not_reported_as_unchanged() {
    let scratch = Scratch::new("attack-effect-rename");
    let target = scratch.join("recipe.json");
    fs::write(&target, b"old").unwrap();
    let file_system = FileSystem {
        rename: Box::new(|from, to| {
            fs::rename(from, to)?;
            Err(connection_lost())
        }),
        ..FileSystem::default()
    };
    let result = on_this_thread(file_system, || write_atomic(&target, b"new", REPLACE));
    let holds = text(&target);
    if let Err(error) = &result {
        assert!(
            !(error.stage() == WriteStage::TargetUnchanged && holds.as_deref() == Some("new")),
            "the target holds the new content, the error says {:?}: {error}",
            error.stage()
        );
    }
}

/// The same for a new file: the hard link was made, the answer got lost.
#[test]
fn a_new_file_that_got_its_name_is_not_reported_as_unchanged() {
    let scratch = Scratch::new("attack-effect-link");
    let target = scratch.join("recipe.json");
    let file_system = FileSystem {
        link: Box::new(|from, to| {
            fs::hard_link(from, to)?;
            Err(connection_lost())
        }),
        ..FileSystem::default()
    };
    let result = on_this_thread(file_system, || write_atomic(&target, b"new", KEEP));
    let holds = text(&target);
    if let Err(error) = &result {
        assert!(
            !(error.stage() == WriteStage::TargetUnchanged && holds.is_some()),
            "the target holds {holds:?}, the error says {:?}: {error}",
            error.stage()
        );
    }
}

/// The same for a move: the file has both names, and the error has to say so.
#[test]
fn a_move_whose_link_was_made_leaves_one_name_or_says_both() {
    let scratch = Scratch::new("attack-effect-move");
    let from = scratch.join("model.safetensors.part");
    let to = scratch.join("model.safetensors");
    fs::write(&from, b"weights").unwrap();
    let file_system = FileSystem {
        link: Box::new(|from, to| {
            fs::hard_link(from, to)?;
            Err(connection_lost())
        }),
        ..FileSystem::default()
    };
    let result = on_this_thread(file_system, || {
        rename_file(&from, &to, KEEP, &RetryLimits::NONE)
    });
    let both = from.exists() && to.exists();
    let said = matches!(&result, Err(error) if error.stage() == WriteStage::BothNames);
    assert!(
        !both || said,
        "the file has both names, the move answered {result:?}"
    );
}

/// `LeftOver` promises that it is never the only name of a real file, and callers remove a
/// left-over file without asking because of it.
#[test]
fn a_left_over_file_is_never_the_only_name_of_what_was_written() {
    let scratch = Scratch::new("attack-only-name");
    let target = scratch.join("step10.safetensors");
    let file_system = FileSystem {
        link: Box::new({
            let theirs = scratch.join("theirs");
            move |from, to| {
                fs::hard_link(from, to)?;
                // Another program saves its own file under the name right after.
                fs::write(&theirs, b"theirs")?;
                fs::rename(&theirs, to)
            }
        }),
        ..FileSystem::default()
    };
    let written = on_this_thread(file_system, || write_atomic(&target, b"ours", KEEP)).unwrap();
    assert!(written.left_over.is_some(), "{written:?}");
    // What the core, the export and the install do with every reported left-over file.
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    let ours_somewhere = fs::read_dir(target.parent().unwrap())
        .unwrap()
        .any(|entry| text(&entry.unwrap().path()).as_deref() == Some("ours"));
    assert!(
        ours_somewhere,
        "the only name of what was written is gone, the clean-up says {cleanup:?}"
    );
}

/// Two names of one file, and the first is moved onto the second: afterwards only the new
/// name is there, as the documentation of the move says.
#[test]
fn a_move_onto_a_second_name_of_the_same_file_leaves_the_new_name_only() {
    let scratch = Scratch::new("attack-two-names");
    let from = scratch.join("a.json");
    let to = scratch.join("b.json");
    fs::write(&from, b"one file").unwrap();
    fs::hard_link(&from, &to).unwrap();
    let result = rename_file(&from, &to, REPLACE, &RetryLimits::NONE);
    assert_eq!(text(&to).as_deref(), Some("one file"), "{result:?}");
    assert!(result.is_err() || !from.exists(), "{result:?}");
}

/// A folder that OneDrive keeps: its files and folders carry the attribute of a reparse
/// point, and none of them is a link. Reads only the attributes, writes nothing, and names
/// nothing of what is there. Without OneDrive on the machine there is nothing to look at.
/// It is a folder of the person who runs the tests, so this one runs only when asked for:
/// `cargo test -p easylabs-ir --test write_path_attacks -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "looks at the names and attributes in the OneDrive folder of the person running it"]
fn files_and_folders_onedrive_keeps_are_not_refused_as_links() {
    use easylabs_ir::{PathError, resolve_in_project};
    use std::os::windows::fs::MetadataExt;
    let Some(root) = std::env::var_os("OneDrive").map(std::path::PathBuf::from) else {
        eprintln!("no OneDrive on this machine: nothing was looked at");
        return;
    };
    let (mut looked_at, mut marked, mut refused) = (0, 0, 0);
    for entry in fs::read_dir(&root).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(metadata) = entry.path().symlink_metadata() else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        looked_at += 1;
        marked += usize::from(metadata.file_attributes() & 0x400 != 0);
        refused += usize::from(matches!(
            resolve_in_project(&root, &name, 4096),
            Err(PathError::Link { .. })
        ));
    }
    eprintln!("{looked_at} entries, {marked} with the attribute 0x400, {refused} refused");
    assert_eq!(
        refused, 0,
        "{refused} of {looked_at} entries that are no links are refused as links"
    );
}

/// What a child process of the tests below does, chosen by a variable of its environment;
/// without it, as in a normal run, nothing.
#[test]
fn child_process() {
    let Ok(role) = std::env::var("EASYLABS_TEST_ROLE") else {
        return;
    };
    let target = std::env::var_os("EASYLABS_TEST_TARGET").unwrap();
    let target = Path::new(&target);
    let until = Instant::now()
        + Duration::from_millis(std::env::var("EASYLABS_TEST_MS").unwrap().parse().unwrap());
    let mut round: u64 = 0;
    let mut failed: u64 = 0;
    let mut kinds = std::collections::BTreeMap::<String, u64>::new();
    while Instant::now() < until {
        round += 1;
        match role.as_str() {
            "replace" => {
                let letter = b'a' + u8::try_from(round % 26).unwrap();
                if let Err(error) = write_atomic(target, &vec![letter; 200_000], REPLACE) {
                    failed += 1;
                    *kinds
                        .entry(format!("{:?} {error}", error.stage()))
                        .or_default() += 1;
                }
            }
            "clean" => {
                if let Err(error) = remove_left_over(target, &RetryLimits::NONE) {
                    failed += 1;
                    *kinds.entry(error.to_string()).or_default() += 1;
                }
            }
            other => panic!("no role {other}"),
        }
    }
    println!("CHILD {role}: {round} rounds, {failed} failed, {kinds:?}");
}

fn child(role: &str, target: &Path, milliseconds: u64) -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_process", "--nocapture"])
        .env("EASYLABS_TEST_ROLE", role)
        .env("EASYLABS_TEST_TARGET", target)
        .env("EASYLABS_TEST_MS", milliseconds.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Whether `bytes` is one whole version: 200 000 times one letter.
fn whole(bytes: &[u8]) -> bool {
    bytes.len() == 200_000 && bytes.iter().all(|byte| byte == &bytes[0])
}

fn report(child: std::process::Child) -> String {
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.lines()
        .find(|line| line.contains("CHILD "))
        .unwrap_or("the child said nothing")
        .to_owned()
}

/// Two programs replace one file again and again, and a third reads it: no reader ever sees
/// a part of a file or no file, and nobody's write fails.
#[test]
fn two_processes_that_replace_one_file_never_show_a_part_of_it() {
    let scratch = Scratch::new("attack-two-writers");
    let target = scratch.join("recipe.json");
    write_atomic(&target, &vec![b'a'; 200_000], REPLACE).unwrap();
    let writers = [
        child("replace", &target, 6_000),
        child("replace", &target, 6_000),
    ];
    let until = Instant::now() + Duration::from_secs(6);
    let (mut reads, mut torn) = (0_u64, 0_u64);
    let mut refused = std::collections::BTreeMap::<String, u64>::new();
    while Instant::now() < until {
        match fs::read(&target) {
            Ok(bytes) => {
                reads += 1;
                torn += u64::from(!whole(&bytes));
            }
            Err(error) => *refused.entry(error.to_string()).or_default() += 1,
        }
    }
    let said: Vec<String> = writers.into_iter().map(report).collect();
    eprintln!("{reads} reads, {torn} torn, refused {refused:?}; {said:#?}");
    assert_eq!(torn, 0);
    assert!(
        said.iter().all(|line| line.contains(", 0 failed")),
        "{said:#?}"
    );
}

/// One program writes while another one clears away left-over files of the same target: a
/// write may fail, and then says that the target is unchanged; the target is always whole.
#[test]
fn a_second_process_that_clears_away_left_overs_never_harms_the_target() {
    let scratch = Scratch::new("attack-cleaner");
    let target = scratch.join("recipe.json");
    write_atomic(&target, &vec![b'a'; 200_000], REPLACE).unwrap();
    let running = [
        child("replace", &target, 6_000),
        child("clean", &target, 6_000),
    ];
    let until = Instant::now() + Duration::from_secs(6);
    let mut torn = 0_u64;
    while Instant::now() < until {
        if let Ok(bytes) = fs::read(&target) {
            torn += u64::from(!whole(&bytes));
        }
    }
    let said: Vec<String> = running.into_iter().map(report).collect();
    eprintln!("{torn} torn; {said:#?}");
    assert_eq!(torn, 0);
}

/// A program that is ended hard at any moment leaves the target whole, and beside it only
/// temporary files that the clean-up finds.
#[test]
fn a_program_ended_at_any_moment_leaves_the_target_whole() {
    let scratch = Scratch::new("attack-killed");
    let target = scratch.join("recipe.json");
    write_atomic(&target, &vec![b'a'; 200_000], REPLACE).unwrap();
    let (mut left, mut kills) = (0_usize, 0_u64);
    for round in 0..60_u64 {
        let mut running = child("replace", &target, 60_000);
        std::thread::sleep(Duration::from_millis(60 + round * 7 % 90));
        running.kill().unwrap();
        running.wait().unwrap();
        kills += 1;
        assert!(whole(&fs::read(&target).unwrap()), "round {round}");
        let cleanup = remove_left_over(&target, &RetryLimits::default()).unwrap();
        assert!(cleanup.failed.is_empty(), "round {round}: {cleanup:?}");
        left += cleanup.removed.len();
        let names: Vec<_> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["recipe.json"], "round {round}");
    }
    eprintln!("{kills} programs ended, {left} temporary files cleared away");
}
