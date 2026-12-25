//! Temporary files a write could not remove: they are reported, and removed later without
//! touching anything else.

mod common;

use common::{Scratch, links};
use easylabs_ir::{
    RetryLimits, TEMPORARY_SUFFIX, WriteError, WriteLimits, WriteOptions, create_temporary_file,
    publish_temporary_file, remove_left_over, write_atomic, write_atomic_by, write_atomic_retrying,
};
use std::{
    fs,
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const KEEP: WriteOptions = WriteOptions { overwrite: false };
const REPLACE: WriteOptions = WriteOptions { overwrite: true };

/// The time of a writer that competes with others for one file. On a busy computer such a
/// writer can find the file held at every try for longer than the default time, which is an
/// error that says so and leaves the file as it was, not what the race is about.
const PATIENT: RetryLimits = RetryLimits {
    total: Duration::from_secs(120),
    first_pause: Duration::from_millis(5),
    longest_pause: Duration::from_millis(50),
};

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn temporaries(folder: &Path) -> Vec<String> {
    names(folder)
        .into_iter()
        .filter(|name| name.ends_with(TEMPORARY_SUFFIX))
        .collect()
}

#[test]
fn only_temporary_files_of_the_target_are_removed() {
    let scratch = Scratch::new("left-over-only");
    let target = scratch.join("recipe.json");
    fs::write(&target, b"the file").unwrap();
    let doomed = [
        ".recipe.json.123.4.tmp",
        ".recipe.json.0.0.tmp",
        ".recipe.json.4294967295.4294967295.tmp",
        // A temporary file of a write that ended long ago in this very process.
        &format!(".recipe.json.{}.999999.tmp", std::process::id()),
    ];
    for name in doomed {
        fs::write(scratch.join(name), b"left").unwrap();
    }
    let kept = [
        "recipe.json.1.2.tmp",
        ".recipe.json.tmp",
        ".recipe.json.1.tmp",
        ".recipe.json.1.2.3.tmp",
        ".recipe.json..2.tmp",
        ".recipe.json.a.2.tmp",
        ".recipe.json.1.2.tmp.bak",
        ".recipe.json.1.2.TMP",
        ".recipe.jsonx.1.2.tmp",
        ".recipe.json.\u{0661}.2.tmp",
        ".other.json.1.2.tmp",
        ".Recipe.json.1.2.tmp",
        "notes.txt",
    ];
    for name in kept {
        fs::write(scratch.join(name), b"mine").unwrap();
    }
    // A folder with the name of a temporary file, and a temporary file in a subfolder.
    fs::create_dir(scratch.join(".recipe.json.5.6.tmp")).unwrap();
    fs::create_dir(scratch.join("sub")).unwrap();
    fs::write(scratch.join("sub").join(".recipe.json.7.8.tmp"), b"mine").unwrap();
    // A link with the name of a temporary file, to a folder outside: neither the link nor
    // what it leads to is touched. The link is looked at without following it, so that the
    // check runs the same in a session that may not go through it.
    let outside = Scratch::new("left-over-outside");
    fs::write(outside.join("precious"), b"precious").unwrap();
    let link = scratch.join(".recipe.json.9.9.tmp");
    let made = links::link_folder(&link, &outside.0);
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    assert_eq!(fs::read(outside.join("precious")).unwrap(), b"precious");
    assert!(links::is_link(&link), "the link was removed");
    if made == links::Link::Followed {
        assert_eq!(fs::read(link.join("precious")).unwrap(), b"precious");
    }
    remove_link(&link);
    check_only(&scratch, &target, &doomed, &kept, &cleanup);
}

/// A link with the name of a temporary file that cannot be followed, as every link in a
/// session that may not go through one, or one whose target is gone, stays as it is.
#[test]
fn a_link_with_the_name_of_a_temporary_file_that_cannot_be_followed_stays() {
    let scratch = Scratch::new("left-over-not-followed");
    let target = scratch.join("recipe.json");
    fs::write(&target, b"the file").unwrap();
    let gone = Scratch::new("left-over-gone");
    let link = scratch.join(".recipe.json.9.9.tmp");
    links::link_folder(&link, &gone.0);
    drop(gone);
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    assert_eq!(cleanup, easylabs_ir::Cleanup::default());
    assert!(links::is_link(&link), "the link was removed");
    assert_eq!(fs::read(&target).unwrap(), b"the file");
    remove_link(&link);
}

/// Removes the link `link` itself, never what it leads to.
fn remove_link(link: &Path) {
    #[cfg(windows)]
    fs::remove_dir(link).unwrap();
    #[cfg(not(windows))]
    fs::remove_file(link).unwrap();
}

fn check_only(
    scratch: &Scratch,
    target: &Path,
    doomed: &[&str],
    kept: &[&str],
    cleanup: &easylabs_ir::Cleanup,
) {
    let mut removed = cleanup.removed.clone();
    removed.sort();
    let mut expected: Vec<String> = doomed.iter().map(|name| (*name).to_owned()).collect();
    expected.sort();
    assert_eq!(removed, expected);
    assert!(
        cleanup.in_use.is_empty() && cleanup.failed.is_empty(),
        "{cleanup:?}"
    );
    for name in doomed {
        assert!(!scratch.join(name).exists(), "{name}");
    }
    for name in kept {
        assert_eq!(fs::read(scratch.join(name)).unwrap(), b"mine", "{name}");
    }
    assert!(scratch.join(".recipe.json.5.6.tmp").is_dir());
    assert!(scratch.join("sub").join(".recipe.json.7.8.tmp").exists());
    assert_eq!(fs::read(target).unwrap(), b"the file");
    // Nothing left to do the second time.
    assert_eq!(
        remove_left_over(target, &RetryLimits::NONE).unwrap(),
        easylabs_ir::Cleanup::default()
    );
}

#[test]
fn a_temporary_file_a_write_still_holds_is_left_alone() {
    let scratch = Scratch::new("left-over-in-use");
    let target = scratch.join("train.txt");
    // The temporary file of a write in this program, still open.
    let (temporary, mut file) = create_temporary_file(&target).unwrap();
    file.write_all(b"half").unwrap();
    // The temporary file of a write in another program: a file with such a name that
    // another handle holds locked, as a running write does.
    let other = scratch.join(".train.txt.4242.17.tmp");
    let locked = fs::File::create(&other).unwrap();
    locked.lock().unwrap();
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    let mut in_use = cleanup.in_use.clone();
    in_use.sort();
    let mut expected = vec![
        temporary
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        ".train.txt.4242.17.tmp".to_owned(),
    ];
    expected.sort();
    assert_eq!(in_use, expected, "{cleanup:?}");
    assert!(cleanup.removed.is_empty(), "{cleanup:?}");
    assert!(temporary.exists() && other.exists());
    // The write goes on and finishes as if nothing had happened.
    file.write_all(b" and half").unwrap();
    file.sync_all().unwrap();
    drop(file);
    publish_temporary_file(&temporary, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"half and half");
    // Once the other program is gone, its file is a left-over like any other.
    drop(locked);
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    assert_eq!(cleanup.removed, [".train.txt.4242.17.tmp"], "{cleanup:?}");
    assert_eq!(names(&scratch.0), ["train.txt"]);
}

#[test]
fn looking_for_left_overs_needs_a_file_name_and_a_folder_and_names_neither_folder() {
    let scratch = Scratch::new("left-over-errors");
    let error = remove_left_over(&scratch.join(".."), &RetryLimits::NONE).unwrap_err();
    assert_eq!(error.code(), "EL-IR-224");
    let missing = scratch.join("absent").join("recipe.json");
    let error = remove_left_over(&missing, &RetryLimits::NONE).unwrap_err();
    assert_eq!(error.code(), "EL-IR-224");
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    let text = error.to_string();
    assert!(text.contains("recipe.json"), "{text}");
    assert!(!text.contains(&scratch.0.display().to_string()), "{text}");
}

#[test]
fn removing_left_overs_while_others_write_never_spoils_a_write() {
    let scratch = Scratch::new("left-over-race");
    let target = scratch.join("state.json");
    let stop = Arc::new(AtomicBool::new(false));
    let cleaner = {
        let (target, stop) = (target.clone(), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut rounds = 0_u32;
            let mut removed = Vec::new();
            while !stop.load(Ordering::SeqCst) || rounds < 50 {
                let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
                assert!(cleanup.failed.is_empty(), "{cleanup:?}");
                removed.extend(cleanup.removed);
                rounds += 1;
            }
            removed
        })
    };
    let writers: Vec<_> = (0..4_u8)
        .map(|writer| {
            let target = target.clone();
            std::thread::spawn(move || {
                for round in 0..50_u32 {
                    let content = vec![b'a' + writer; 2048 + usize::try_from(round).unwrap()];
                    // Replacing writes, and stream writes that pause half way.
                    if round % 2 == 0 {
                        write_atomic_retrying(&target, &content, REPLACE, &PATIENT).unwrap();
                    } else {
                        let limits = WriteLimits {
                            max_bytes: 1 << 20,
                            retry: PATIENT,
                        };
                        write_atomic_by(&target, REPLACE, &limits, |out| {
                            out.write_all(&content[..1024])?;
                            out.flush()?;
                            std::thread::yield_now();
                            out.write_all(&content[1024..])?;
                            Ok(())
                        })
                        .unwrap();
                    }
                    let mine = scratch_new_file(&target, writer, round);
                    assert_eq!(fs::read(&mine).unwrap(), content);
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    stop.store(true, Ordering::SeqCst);
    // No write in this program leaves anything behind, so nothing is ever removed.
    let removed = cleaner.join().unwrap();
    assert!(removed.is_empty(), "{removed:?}");
    let content = fs::read(&target).unwrap();
    assert!(content.iter().all(|byte| *byte == content[0]));
    assert!(
        temporaries(&scratch.0).is_empty(),
        "{:?}",
        names(&scratch.0)
    );
}

/// Writes a new file of `writer` beside `target` and returns its path; the cleaner of
/// `target` must not touch its temporary file either.
fn scratch_new_file(target: &Path, writer: u8, round: u32) -> std::path::PathBuf {
    let path = target.with_file_name(format!("new-{writer}-{round}"));
    let content = vec![b'a' + writer; 2048 + usize::try_from(round).unwrap()];
    let written = write_atomic(&path, &content, KEEP).unwrap();
    assert_eq!(written.left_over, None);
    path
}

/// The variable that makes [`child_writer_of_the_race_between_processes`] act.
const CHILD: &str = "EASYLABS_IR_LEFT_OVER_CHILD";

#[test]
fn two_processes_never_replace_each_others_new_file_and_leave_nothing_behind() {
    let scratch = Scratch::new("left-over-processes");
    let me = std::env::current_exe().unwrap();
    let children: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|tag| {
            std::process::Command::new(&me)
                .args([
                    "--exact",
                    "child_writer_of_the_race_between_processes",
                    "--ignored",
                    "--nocapture",
                    "--test-threads",
                    "1",
                ])
                .env(CHILD, format!("{tag}|{}", scratch.0.display()))
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let outputs: Vec<_> = children
        .into_iter()
        .map(|child| child.wait_with_output().unwrap())
        .collect();
    for output in &outputs {
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    // Each child lists the files it won; together they won every file exactly once, and
    // each file holds what its winner wrote, whole.
    let won = |tag: &str| -> Vec<String> {
        let list = fs::read_to_string(scratch.join(&format!("won-{tag}.txt"))).unwrap();
        list.lines().map(str::to_owned).collect()
    };
    let (a, b) = (won("a"), won("b"));
    for round in 0..ROUNDS {
        let name = format!("file-{round}");
        let winners = usize::from(a.contains(&name)) + usize::from(b.contains(&name));
        assert_eq!(winners, 1, "{name}: a {a:?} b {b:?}");
        let tag = if a.contains(&name) { "a" } else { "b" };
        assert_eq!(
            fs::read(scratch.join(&name)).unwrap(),
            child_content(tag),
            "{name}"
        );
    }
    assert!(
        temporaries(&scratch.0).is_empty(),
        "{:?}",
        names(&scratch.0)
    );
}

const ROUNDS: usize = 200;

fn child_content(tag: &str) -> Vec<u8> {
    tag.repeat(10_000).into_bytes()
}

/// One of the two processes of the race above; does nothing unless started by it.
#[test]
#[ignore = "started by two_processes_never_replace_each_others_new_file_and_leave_nothing_behind"]
fn child_writer_of_the_race_between_processes() {
    let Ok(job) = std::env::var(CHILD) else {
        return;
    };
    let (tag, folder) = job.split_once('|').unwrap();
    let folder = Path::new(folder);
    let content = child_content(tag);
    // Both children start writing together: each says it is ready and waits for the other.
    fs::write(folder.join(format!("ready-{tag}")), b"").unwrap();
    let started = std::time::Instant::now();
    while !(folder.join("ready-a").exists() && folder.join("ready-b").exists()) {
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let mut won = String::new();
    for round in 0..ROUNDS {
        let name = format!("file-{round}");
        match write_atomic(&folder.join(&name), &content, KEEP) {
            Ok(written) => {
                assert_eq!(written.left_over, None);
                won.push_str(&name);
                won.push('\n');
            }
            Err(WriteError::Exists { left_over, .. }) => assert_eq!(left_over, None),
            Err(error) => panic!("{error:?}"),
        }
    }
    fs::write(folder.join(format!("won-{tag}.txt")), won).unwrap();
}

/// Opens `path` the way a virus scanner may: others may read and write it, but nobody may
/// delete or rename it while it is open (no `FILE_SHARE_DELETE`).
#[cfg(windows)]
fn hold_open(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ_WRITE)
        .open(path)
        .unwrap()
}

/// Writes `target` while a scanner opens the temporary file during the write and keeps it
/// open; returns the result and the scanner's handle.
#[cfg(windows)]
fn write_while_a_scanner_holds_the_temporary_file(
    target: &Path,
    options: WriteOptions,
) -> (Result<easylabs_ir::Written, WriteError>, Option<fs::File>) {
    let mut scanner = None;
    let limits = WriteLimits {
        max_bytes: 1 << 20,
        retry: RetryLimits::NONE,
    };
    let name = target.file_name().unwrap().to_string_lossy().into_owned();
    let folder = target.parent().unwrap();
    let written = write_atomic_by(target, options, &limits, |out| {
        out.write_all(b"new content")?;
        out.flush()?;
        let temporary = names(folder)
            .into_iter()
            .find(|candidate| candidate.starts_with(&format!(".{name}.")))
            .unwrap();
        scanner = Some(hold_open(&folder.join(temporary)));
        Ok(())
    });
    (written, scanner)
}

#[cfg(windows)]
#[test]
fn a_new_file_whose_temporary_file_a_scanner_holds_is_written_and_the_left_over_reported() {
    let scratch = Scratch::new("left-over-scanner-new");
    let target = scratch.join("receipt.json");
    let (written, scanner) = write_while_a_scanner_holds_the_temporary_file(&target, KEEP);
    let written = written.unwrap();
    let left = written.left_over.expect("the temporary file is reported");
    // ERROR_SHARING_VIOLATION
    assert_eq!(left.os_code, Some(32), "{left:?}");
    assert_eq!(fs::read(&target).unwrap(), b"new content");
    assert_eq!(temporaries(&scratch.0), std::slice::from_ref(&left.shown));
    // While the scanner holds it, it cannot be removed, and that is said.
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    assert_eq!(cleanup.failed.len(), 1, "{cleanup:?}");
    assert_eq!(cleanup.failed[0].shown, left.shown);
    drop(scanner);
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    assert_eq!(cleanup.removed, [left.shown]);
    assert_eq!(names(&scratch.0), ["receipt.json"]);
    assert_eq!(fs::read(&target).unwrap(), b"new content");
}

#[cfg(windows)]
#[test]
fn a_replacing_write_whose_temporary_file_a_scanner_holds_fails_and_names_the_left_over() {
    let scratch = Scratch::new("left-over-scanner-replace");
    let target = scratch.join("settings.json");
    fs::write(&target, b"old").unwrap();
    let (written, scanner) = write_while_a_scanner_holds_the_temporary_file(&target, REPLACE);
    let error = written.unwrap_err();
    assert_eq!(error.code(), "EL-IR-223", "{error:?}");
    let left = error
        .left_over()
        .expect("the temporary file is reported")
        .clone();
    assert!(error.to_string().contains(&left.shown), "{error}");
    assert!(
        !error.to_string().contains(&scratch.0.display().to_string()),
        "{error}"
    );
    assert_eq!(fs::read(&target).unwrap(), b"old");
    drop(scanner);
    let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
    assert_eq!(cleanup.removed, [left.shown]);
    assert_eq!(names(&scratch.0), ["settings.json"]);
}

#[cfg(windows)]
#[test]
fn a_published_file_whose_temporary_name_a_scanner_holds_is_reported() {
    let scratch = Scratch::new("left-over-scanner-publish");
    let target = scratch.join("model.bin");
    let (temporary, mut file) = create_temporary_file(&target).unwrap();
    file.write_all(b"weights").unwrap();
    file.sync_all().unwrap();
    drop(file);
    let scanner = hold_open(&temporary);
    let written =
        easylabs_ir::publish_temporary_file_retrying(&temporary, &target, &RetryLimits::NONE)
            .unwrap();
    let left = written.left_over.expect("the temporary file is reported");
    assert_eq!(Path::new(&left.path), temporary);
    assert_eq!(fs::read(&target).unwrap(), b"weights");
    drop(scanner);
    assert_eq!(
        remove_left_over(&target, &RetryLimits::NONE)
            .unwrap()
            .removed,
        [left.shown]
    );
    assert_eq!(names(&scratch.0), ["model.bin"]);
}
