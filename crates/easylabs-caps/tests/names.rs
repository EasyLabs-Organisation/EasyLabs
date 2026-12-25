//! What the calls of `names` do on the file system of this machine, measured: a name that is
//! taken is never replaced, an open name cannot be taken away, and the number of a file
//! tells it apart from every other file.
#![cfg(windows)]

use easylabs_caps::names::{file_id, link_open, open_file, open_name, remove_open, rename_open};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Barrier,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

/// A fresh folder that is removed when the value is dropped, also after a failure.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-caps-names-{test}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What has the name `path`, in words.
fn what(path: &Path) -> String {
    match fs::symlink_metadata(path) {
        Err(error) => format!("nothing ({:?})", error.kind()),
        Ok(metadata) if metadata.is_dir() => {
            let entries = fs::read_dir(path).unwrap().count();
            format!("a folder with {entries} entries")
        }
        Ok(_) => format!(
            "the file {:?}",
            String::from_utf8_lossy(&fs::read(path).unwrap())
        ),
    }
}

/// Makes what a name is to hold: `file`, `empty file`, `empty folder` or `full folder`.
fn make(path: &Path, kind: &str) {
    match kind {
        "file" => fs::write(path, b"theirs").unwrap(),
        "empty file" => fs::write(path, b"").unwrap(),
        "empty folder" => fs::create_dir(path).unwrap(),
        "full folder" => {
            fs::create_dir(path).unwrap();
            fs::write(path.join("theirs.txt"), b"theirs").unwrap();
        }
        other => panic!("{other}"),
    }
}

fn outcome(result: &io::Result<()>) -> String {
    match result {
        Ok(()) => "Ok".to_owned(),
        Err(error) => format!("Err({:?}, {:?})", error.kind(), error.raw_os_error()),
    }
}

#[test]
fn the_rename_of_the_standard_library_replaces_a_file_with_a_folder_here() {
    // The reason this crate has its own rename: measured, not assumed.
    let scratch = Scratch::new("std");
    let mut replaced = Vec::new();
    for kind in ["file", "empty file", "empty folder", "full folder"] {
        let source = scratch.path(&format!("source-{}", kind.replace(' ', "-")));
        make(&source, "empty folder");
        fs::write(source.join("ours.txt"), b"ours").unwrap();
        let target = scratch.path(&format!("target-{}", kind.replace(' ', "-")));
        make(&target, kind);
        let result = fs::rename(&source, &target);
        eprintln!(
            "std::fs::rename(folder, {kind}): {}; the name holds {}",
            outcome(&result),
            what(&target)
        );
        if result.is_ok() {
            replaced.push(kind);
        }
    }
    eprintln!("std::fs::rename of a folder replaced: {replaced:?}");
}

#[test]
fn a_rename_without_replace_never_takes_a_name_that_anything_has() {
    let scratch = Scratch::new("taken");
    for source_kind in ["file", "empty folder", "full folder"] {
        for target_kind in ["file", "empty file", "empty folder", "full folder"] {
            let label = format!("{source_kind} onto {target_kind}");
            let source = scratch.path(&format!("s-{}", label.replace(' ', "-")));
            make(&source, source_kind);
            let target = scratch.path(&format!("t-{}", label.replace(' ', "-")));
            make(&target, target_kind);
            let before = what(&target);
            let open = open_name(&source).unwrap();
            let result = rename_open(&open, &target, false);
            drop(open);
            eprintln!("{label}: {}", outcome(&result));
            let error = result.expect_err(&label);
            assert_eq!(
                error.kind(),
                io::ErrorKind::AlreadyExists,
                "{label}: {error}"
            );
            assert_eq!(what(&target), before, "{label}");
            assert!(
                source.symlink_metadata().is_ok(),
                "{label}: the source is gone"
            );
        }
    }
}

#[test]
fn a_rename_without_replace_gives_a_free_name_to_a_file_or_a_folder() {
    let scratch = Scratch::new("free");
    // A file, a folder with a file in it, and a name written with forward slashes.
    let file = scratch.path("a.txt");
    fs::write(&file, b"ours").unwrap();
    let open = open_name(&file).unwrap();
    rename_open(&open, &scratch.path("b.txt"), false).unwrap();
    drop(open);
    let folder = scratch.path(".project.1.2.tmp");
    make(&folder, "full folder");
    let open = open_name(&folder).unwrap();
    let slashed = PathBuf::from(scratch.0.to_string_lossy().replace('\\', "/")).join("project");
    rename_open(&open, &slashed, false).unwrap();
    drop(open);
    assert_eq!(scratch.names(), ["b.txt", "project"]);
    assert_eq!(fs::read(scratch.path("b.txt")).unwrap(), b"ours");
    assert_eq!(
        fs::read(scratch.path("project").join("theirs.txt")).unwrap(),
        b"theirs"
    );
    // A name longer than the old limit of 260 characters.
    let deep = scratch.path(&"d".repeat(120)).join("e".repeat(120));
    fs::create_dir_all(&deep).unwrap();
    let long = deep.join("f".repeat(60));
    let open = open_name(&scratch.path("b.txt")).unwrap();
    rename_open(&open, &long, false).unwrap();
    drop(open);
    assert!(long.as_os_str().len() > 260);
    assert_eq!(fs::read(&long).unwrap(), b"ours");
}

#[test]
fn a_rename_with_replace_replaces_a_file_and_never_a_folder() {
    let scratch = Scratch::new("replace");
    let source = scratch.path("new.txt");
    fs::write(&source, b"new").unwrap();
    let target = scratch.path("old.txt");
    fs::write(&target, b"old").unwrap();
    // Another program holds the old file open, sharing everything.
    let reader = fs::File::open(&target).unwrap();
    let open = open_name(&source).unwrap();
    rename_open(&open, &target, true).unwrap();
    drop(open);
    drop(reader);
    assert_eq!(fs::read(&target).unwrap(), b"new");
    for kind in ["empty folder", "full folder"] {
        let source = scratch.path("file.txt");
        fs::write(&source, b"ours").unwrap();
        let folder = scratch.path(&kind.replace(' ', "-"));
        make(&folder, kind);
        let open = open_name(&source).unwrap();
        let result = rename_open(&open, &folder, true);
        drop(open);
        eprintln!(
            "replacing rename of a file onto an {kind}: {}",
            outcome(&result)
        );
        assert!(result.is_err(), "{kind}");
        assert!(folder.is_dir(), "{kind}");
        fs::remove_file(&source).unwrap();
    }
}

#[test]
fn while_a_name_is_open_no_other_program_can_replace_rename_or_remove_it() {
    let scratch = Scratch::new("held");
    let name = scratch.path("progress.json");
    fs::write(&name, b"ours").unwrap();
    let open = open_name(&name).unwrap();
    let theirs = scratch.path("theirs.part");
    fs::write(&theirs, b"theirs").unwrap();
    let replace = fs::rename(&theirs, &name);
    let away = fs::rename(&name, scratch.path("moved.json"));
    let remove = fs::remove_file(&name);
    eprintln!(
        "while open: replace {}, rename away {}, remove {}",
        outcome(&replace),
        outcome(&away),
        outcome(&remove)
    );
    for (step, result) in [
        ("replace", &replace),
        ("rename away", &away),
        ("remove", &remove),
    ] {
        let error = result.as_ref().expect_err(step);
        assert!(
            matches!(error.raw_os_error(), Some(5 | 32)),
            "{step}: {error:?}"
        );
    }
    // Reading, writing and a second name stay possible.
    assert_eq!(fs::read(&name).unwrap(), b"ours");
    fs::write(&name, b"ours, written again").unwrap();
    let link = fs::hard_link(&name, scratch.path("second.json"));
    eprintln!("while open: hard link {}", outcome(&link));
    link.unwrap();
    assert_eq!(
        file_id(&open).unwrap(),
        file_id(&open_name(&scratch.path("second.json")).unwrap()).unwrap()
    );
    drop(open);
    // Once the handle is closed, the other program can.
    fs::rename(&theirs, &name).unwrap();
    assert_eq!(fs::read(&name).unwrap(), b"theirs");
}

#[test]
fn removing_through_a_handle_removes_only_the_name_it_was_opened_by() {
    let scratch = Scratch::new("remove");
    let first = scratch.path("a.json");
    fs::write(&first, b"ours").unwrap();
    let second = scratch.path("b.json");
    fs::hard_link(&first, &second).unwrap();
    let open = open_name(&first).unwrap();
    remove_open(&open).unwrap();
    drop(open);
    assert_eq!(scratch.names(), ["b.json"]);
    assert_eq!(fs::read(&second).unwrap(), b"ours");
    // A name another program holds open, sharing deletion, is gone at once all the same.
    let reader = fs::File::open(&second).unwrap();
    let open = open_name(&second).unwrap();
    remove_open(&open).unwrap();
    drop(open);
    let free_at_once = fs::write(&second, b"new").is_ok();
    eprintln!("a removed name another program holds open is free at once: {free_at_once}");
    drop(reader);
    // An empty folder goes, one with something in it stays.
    let empty = scratch.path("empty");
    make(&empty, "empty folder");
    let open = open_name(&empty).unwrap();
    remove_open(&open).unwrap();
    drop(open);
    assert!(empty.symlink_metadata().is_err());
    let full = scratch.path("full");
    make(&full, "full folder");
    let open = open_name(&full).unwrap();
    let result = remove_open(&open);
    drop(open);
    eprintln!("removing a folder with a file in it: {}", outcome(&result));
    assert!(result.is_err());
    assert_eq!(fs::read(full.join("theirs.txt")).unwrap(), b"theirs");
}

#[test]
fn the_number_of_a_file_tells_it_apart_where_its_times_do_not() {
    let scratch = Scratch::new("ids");
    let id = |path: &Path| file_id(&open_name(path).unwrap()).unwrap();
    let rounds = 2000;
    let (mut two_new, mut made_again, mut saved_over, mut written) = (0, 0, 0, 0);
    for round in 0..rounds {
        let a = scratch.path(&format!("a{round}"));
        let b = scratch.path(&format!("b{round}"));
        fs::File::create(&a).unwrap();
        fs::File::create(&b).unwrap();
        if id(&a) == id(&b) {
            two_new += 1;
        }
        let before = id(&a);
        fs::remove_file(&a).unwrap();
        fs::File::create(&a).unwrap();
        if id(&a) == before {
            made_again += 1;
        }
        let c = scratch.path(&format!("c{round}"));
        fs::write(&c, b"1234").unwrap();
        let before = id(&c);
        let part = scratch.path(&format!("c{round}.part"));
        fs::write(&part, b"abcd").unwrap();
        fs::rename(&part, &c).unwrap();
        if id(&c) == before {
            saved_over += 1;
        }
        // Writing into a file keeps its number.
        let before = id(&b);
        fs::write(&b, b"written").unwrap();
        if id(&b) != before {
            written += 1;
        }
        for path in [&a, &b, &c] {
            fs::remove_file(path).unwrap();
        }
    }
    eprintln!(
        "of {rounds}: two new files with one number {two_new}; a file made again under its \
         name with the old number {made_again}; a file saved over another with its number \
         {saved_over}; a written file with a new number {written}"
    );
    assert_eq!((two_new, made_again, saved_over, written), (0, 0, 0, 0));
}

/// Waits without giving the processor away: a wait of a few microseconds is one then.
fn spin(wait: std::time::Duration) {
    let started = std::time::Instant::now();
    while started.elapsed() < wait {
        std::hint::spin_loop();
    }
}

#[test]
fn a_folder_never_replaces_a_file_another_program_makes_at_the_same_moment() {
    // The race of a new project folder: another program makes a file under the name at a
    // random moment while the finished folder gets the name.
    let scratch = Scratch::new("race");
    let rounds = 3000_u64;
    let (mut ours, mut theirs, mut replaced, mut other_error) = (0, 0, 0, 0);
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    // Who waits before the race, in microseconds: above 0 the other program, below 0 this one.
    // The balance follows who came first, in larger steps while it is the same one again. So
    // both come first and most rounds are close, however busy the computer is.
    let (mut balance, mut step, mut last_first) = (100_i64, 5_i64, None);
    let microseconds = |wait: i64| std::time::Duration::from_micros(wait.max(0).unsigned_abs());
    for round in 0..rounds {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let lead = balance + i64::try_from(seed % 200).unwrap() - 100;
        let (their_wait, our_wait) = (microseconds(lead), microseconds(-lead));
        let folder = scratch.path(&format!(".p{round}.1.0.tmp"));
        make(&folder, "full folder");
        let target = scratch.path(&format!("p{round}"));
        let barrier = Arc::new(Barrier::new(2));
        let made = Arc::new(AtomicBool::new(false));
        let other = std::thread::spawn({
            let (target, barrier, made) = (target.clone(), Arc::clone(&barrier), Arc::clone(&made));
            move || {
                barrier.wait();
                spin(their_wait);
                let created = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&target)
                    .and_then(|mut file| {
                        io::Write::write_all(&mut file, b"A FILE OF ANOTHER PROGRAM")
                    });
                made.store(created.is_ok(), Ordering::SeqCst);
            }
        });
        let open = open_name(&folder).unwrap();
        barrier.wait();
        spin(our_wait);
        let result = rename_open(&open, &target, false);
        drop(open);
        other.join().unwrap();
        let made = made.load(Ordering::SeqCst);
        step = if last_first == Some(made) {
            (step * 2).min(5_000)
        } else {
            5
        };
        last_first = Some(made);
        balance = (balance + if made { step } else { -step }).clamp(-20_000, 20_000);
        let file_survives =
            fs::read(&target).is_ok_and(|bytes| bytes == b"A FILE OF ANOTHER PROGRAM");
        match (result, made) {
            (Ok(()), false) => ours += 1,
            (Err(error), true) if error.kind() == io::ErrorKind::AlreadyExists && file_survives => {
                theirs += 1;
            }
            (Err(error), false) => {
                other_error += 1;
                eprintln!("round {round}: the rename was refused for another reason: {error:?}");
            }
            (result, made) => {
                replaced += 1;
                eprintln!(
                    "round {round}: rename {result:?}, other program made its file: {made}, it survives: {file_survives}"
                );
            }
        }
    }
    eprintln!(
        "of {rounds} rounds: the folder got the name {ours}, the other program kept its file {theirs}, a file was lost {replaced}, refused for another reason {other_error}"
    );
    assert_eq!(replaced, 0);
    assert!(
        ours > 0 && theirs > 0,
        "the race was not run: {ours} {theirs}"
    );
}

#[test]
fn an_open_name_keeps_only_itself_and_both_names_of_a_file_can_be_open() {
    let scratch = Scratch::new("other-name");
    let first = scratch.path("target.json");
    let second = scratch.path(".target.json.1.2.tmp");
    let theirs = scratch.path("theirs.part");
    // One name open: the other name of the same file is not kept (measured, printed).
    fs::write(&first, b"ours").unwrap();
    fs::hard_link(&first, &second).unwrap();
    let open = open_name(&second).unwrap();
    fs::write(&theirs, b"theirs").unwrap();
    let replace = fs::rename(&theirs, &first);
    eprintln!(
        "with only the second name open, replacing the first: {}",
        outcome(&replace)
    );
    drop(open);
    let _ = fs::remove_file(&first);
    let _ = fs::remove_file(&second);
    let _ = fs::remove_file(&theirs);
    // Both names open: neither can be replaced, renamed or removed by another program.
    fs::write(&first, b"ours").unwrap();
    fs::hard_link(&first, &second).unwrap();
    let open_second = open_name(&second).unwrap();
    let open_first = open_name(&first).unwrap();
    assert_eq!(
        file_id(&open_first).unwrap(),
        file_id(&open_second).unwrap()
    );
    fs::write(&theirs, b"theirs").unwrap();
    for name in [&first, &second] {
        let replace = fs::rename(&theirs, name);
        let away = fs::rename(name, scratch.path("moved.json"));
        let remove = fs::remove_file(name);
        eprintln!(
            "both open, {}: replace {}, rename away {}, remove {}",
            name.file_name().unwrap().to_string_lossy(),
            outcome(&replace),
            outcome(&away),
            outcome(&remove)
        );
        for (step, result) in [
            ("replace", &replace),
            ("rename away", &away),
            ("remove", &remove),
        ] {
            let error = result.as_ref().expect_err(step);
            assert!(
                matches!(error.raw_os_error(), Some(5 | 32)),
                "{step}: {error:?}"
            );
        }
    }
    // The second name goes through its handle while the first stays open and whole.
    remove_open(&open_second).unwrap();
    drop(open_second);
    drop(open_first);
    assert_eq!(fs::read(&first).unwrap(), b"ours");
    assert!(second.symlink_metadata().is_err());
}

#[test]
fn a_link_through_a_handle_is_made_while_a_scanner_holds_the_file_and_never_over_a_name() {
    let scratch = Scratch::new("link");
    let source = scratch.path(".a.json.1.2.tmp");
    fs::write(&source, b"ours").unwrap();
    // A scanner that shares reading and writing, not deleting.
    let scanner = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&source)
            .unwrap()
    };
    let open = open_file(&source).unwrap();
    let held_name = open_name(&source).map(drop);
    eprintln!(
        "while a scanner holds the file: open_name {}",
        outcome(&held_name)
    );
    link_open(&open, &scratch.path("a.json")).unwrap();
    assert_eq!(fs::read(scratch.path("a.json")).unwrap(), b"ours");
    // A taken name, a file or a folder, is never replaced.
    for kind in ["file", "empty folder"] {
        let taken = scratch.path(&kind.replace(' ', "-"));
        make(&taken, kind);
        let error = link_open(&open, &taken).unwrap_err();
        assert_eq!(
            error.kind(),
            io::ErrorKind::AlreadyExists,
            "{kind}: {error:?}"
        );
    }
    assert_eq!(fs::read(scratch.path("file")).unwrap(), b"theirs");
    drop(open);
    drop(scanner);
}

#[test]
fn a_link_through_a_handle_names_the_file_of_the_handle_not_what_has_the_name_now() {
    let scratch = Scratch::new("link-replaced");
    let source = scratch.path("settings.json");
    fs::write(&source, b"ours").unwrap();
    let open = open_file(&source).unwrap();
    let ours = file_id(&open).unwrap();
    // Another program saves its own file over the name; the handle shares deleting.
    let theirs = scratch.path("theirs.part");
    fs::write(&theirs, b"theirs").unwrap();
    fs::rename(&theirs, &source).unwrap();
    let linked = link_open(&open, &scratch.path("settings.damaged-1.json"));
    eprintln!(
        "a link through a handle whose name another program replaced: {}; the new name holds {}",
        outcome(&linked),
        what(&scratch.path("settings.damaged-1.json"))
    );
    if linked.is_ok() {
        let new = open_file(&scratch.path("settings.damaged-1.json")).unwrap();
        assert_eq!(file_id(&new).unwrap(), ours);
    }
    assert_ne!(
        fs::read(scratch.path("settings.damaged-1.json"))
            .ok()
            .as_deref(),
        Some(&b"theirs"[..]),
        "the file of the other program got the new name"
    );
    assert_eq!(fs::read(&source).unwrap(), b"theirs");
}
