//! How a program of EasyLabs begins: beside others that only use the folder, never beside an
//! exchange, and not at all for a version somebody built.

mod support;

use easylabs_update::{Begun, InUse, InstallError, Installation, LIST_FILE, System, Version};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use support::{Release, Scratch};

const SHORT: Duration = Duration::from_millis(60);
const LONG: Duration = Duration::from_secs(30);

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A folder with the version 0.1.0.
fn home(test: &str) -> (Scratch, Installation) {
    let scratch = Scratch::new(test);
    for (path, content) in Release::new("0.1.0").folder() {
        scratch.write(&path, &content);
    }
    let installation = Installation::new(scratch.folder(), System::WINDOWS);
    (scratch, installation)
}

fn begin(installation: &Installation, own: &str) -> Result<Begun, InstallError> {
    installation.begin(&version(own), SHORT)
}

/// Takes the right to write the lock file from everybody while `work` runs: the file is marked as
/// read-only. That stands for a folder this person may only read.
fn without_the_right_to_write<T>(scratch: &Scratch, work: impl FnOnce() -> T) -> T {
    let lock = scratch.path("easylabs-update/use.lock");
    let mark = |read_only| {
        let mut rights = fs::metadata(&lock).unwrap().permissions();
        rights.set_readonly(read_only);
        fs::set_permissions(&lock, rights).unwrap();
    };
    mark(true);
    let done = work();
    mark(false);
    done
}

/// What a program holds that has begun in a folder of a package.
fn begun(installation: &Installation) -> InUse {
    match begin(installation, "0.1.0").unwrap() {
        Begun::Go {
            in_use: Ok(in_use),
            interrupted: false,
        } => in_use,
        other => panic!("it did not begin: {other:?}"),
    }
}

/// A version somebody built, or a folder without its list, is no business of an update: nothing
/// is made there and nothing is asked.
#[test]
fn a_version_somebody_built_begins_as_ever_and_leaves_nothing() {
    let (scratch, installation) = home("built");
    fs::remove_file(scratch.path(LIST_FILE)).unwrap();
    let before = scratch.files("");
    let begun = begin(&installation, "0.1.0").unwrap();
    assert!(
        matches!(
            begun,
            Begun::Go {
                in_use: Err(InstallError::SelfBuilt),
                interrupted: false
            }
        ),
        "{begun:?}"
    );
    assert_eq!(scratch.files(""), before);
    assert!(!scratch.path("easylabs-update").exists());
}

#[test]
fn programs_of_one_version_run_side_by_side() {
    let (_scratch, installation) = home("beside");
    let first = begun(&installation);
    let second = begun(&installation);
    assert_eq!(second.hindrance(), None);
    drop(first);
    drop((second, begun(&installation)));
}

// --- Who may only read the folder ----------------------------------------------------------

/// A program that may only read the folder cannot hold the lock like the others. An update must
/// not overlook it all the same: it would stay the old version and start the worker of the new one.
#[test]
fn a_program_that_may_only_read_the_folder_keeps_an_update_away() {
    let (scratch, installation) = home("only-read");
    let mut updater = begun(&installation);
    let reader = without_the_right_to_write(&scratch, || begin(&installation, "0.1.0").unwrap());
    assert_eq!(updater.alone(SHORT), Err(InstallError::InUse));
    drop(reader);
    updater.alone(SHORT).unwrap();
}

/// The same where nobody who may write has begun yet: there is no lock file, and a program that
/// only reads can make none.
#[test]
fn a_program_that_can_make_no_lock_file_keeps_an_update_away() {
    let (scratch, installation) = home("no-lock-file");
    // Nothing can be made in the folder of the update as long as a file has its name.
    let in_the_way = scratch.write("easylabs-update", b"");
    let reader = begin(&installation, "0.1.0").unwrap();
    fs::remove_file(in_the_way).unwrap();
    let mut updater = begun(&installation);
    assert_eq!(updater.alone(SHORT), Err(InstallError::InUse));
    drop(reader);
    updater.alone(SHORT).unwrap();
}

/// What such a program holds says why EasyLabs cannot replace itself there, and never becomes the
/// right to do so.
#[test]
fn a_program_that_can_make_no_lock_file_never_holds_the_folder_alone() {
    let (scratch, installation) = home("never-alone");
    scratch.write("easylabs-update", b"");
    let mut reader = begun(&installation);
    let why = reader.hindrance().cloned().unwrap();
    assert!(matches!(why, InstallError::NotWritable { .. }), "{why}");
    assert_eq!(reader.alone(SHORT), Err(why));
    assert!(!reader.is_alone());
    // Others that only read begin beside it.
    drop(begun(&installation));
}

/// It waits for an exchange like the others, and does not take it for one that was cut short.
#[test]
fn a_program_that_may_only_read_the_folder_waits_for_an_exchange() {
    let (scratch, installation) = home("reads-and-waits");
    let mut in_use = begun(&installation);
    in_use.alone(SHORT).unwrap();
    scratch.write("easylabs-update/journal.json", b"{}");
    let refused = without_the_right_to_write(&scratch, || begin(&installation, "0.1.0"));
    assert_eq!(refused.unwrap_err(), InstallError::BeingReplaced);
}

/// An update was cut short, and this program may not put the files back: it does not begin as a
/// mixture of two versions, also not once somebody unpacked a whole one over the folder. Only who
/// holds the lock alone may say that this one counts. So whoever may write has to begin once.
#[test]
fn a_program_that_may_only_read_the_folder_cannot_end_what_an_update_left() {
    let (scratch, installation) = home("left-to-others");
    drop(begun(&installation));
    let lock = scratch.path("easylabs-update/use.lock");
    if !easylabs_ir::test_links::rights_bind(&lock) {
        return;
    }
    scratch.write("easylabs-update/journal.json", b"{}");
    without_the_right_to_write(&scratch, || {
        for _ in 0..2 {
            let error = begin(&installation, "0.1.0").unwrap_err();
            assert_eq!(error.code(), "EL-UPDATE-081", "{error}");
            for (path, content) in Release::new("0.1.0").folder() {
                scratch.write(&path, &content);
            }
        }
    });
    drop(begin(&installation, "0.1.0").unwrap());
    without_the_right_to_write(&scratch, || drop(begun(&installation)));
}

/// Nobody takes the lock from a program that runs: the file it holds cannot be removed, and no
/// other one can take its place.
#[cfg(windows)]
#[test]
fn the_file_a_program_holds_stays_in_its_place() {
    let (scratch, installation) = home("held-file");
    let other = scratch.write("other", b"");
    let lock = scratch.path("easylabs-update/use.lock");
    let in_use = begun(&installation);
    assert!(fs::remove_file(&lock).is_err());
    assert!(fs::rename(&other, &lock).is_err());
    drop(in_use);
    // The same for the list of the package, where that stands for the lock file.
    fs::remove_dir_all(lock.parent().unwrap()).unwrap();
    scratch.write("easylabs-update", b"");
    let list = scratch.path(LIST_FILE);
    let reader = begun(&installation);
    assert!(fs::remove_file(&list).is_err());
    assert!(fs::rename(&other, &list).is_err());
    drop(reader);
    fs::rename(&other, &list).unwrap();
}

// --- Beside an exchange --------------------------------------------------------------------

/// While the files are exchanged nobody begins; whoever waits long enough goes on after it.
#[test]
fn nobody_begins_while_the_files_are_exchanged() {
    let (_scratch, installation) = home("exchanging");
    let mut in_use = begun(&installation);
    in_use.alone(SHORT).unwrap();
    assert_eq!(
        begin(&installation, "0.1.0").unwrap_err(),
        InstallError::BeingReplaced
    );
    let waiting = {
        let installation = installation.clone();
        thread::spawn(move || installation.begin(&version("0.1.0"), LONG))
    };
    thread::sleep(SHORT);
    drop(in_use);
    let begun = waiting.join().unwrap().unwrap();
    assert!(
        matches!(begun, Begun::Go { in_use: Ok(_), .. }),
        "{begun:?}"
    );
}

/// The file of this program may be another version by the time it may go on.
#[test]
fn a_program_that_waited_for_an_exchange_starts_again_as_the_new_version() {
    let (scratch, installation) = home("again");
    let mut in_use = begun(&installation);
    in_use.alone(SHORT).unwrap();
    let waiting = {
        let installation = installation.clone();
        thread::spawn(move || installation.begin(&version("0.1.0"), LONG))
    };
    thread::sleep(SHORT);
    for (path, content) in Release::new("0.2.0").folder() {
        scratch.write(&path, &content);
    }
    drop(in_use);
    let begun = waiting.join().unwrap().unwrap();
    assert!(matches!(begun, Begun::Again { .. }), "{begun:?}");
}

/// Files somebody mixed by hand keep nobody from starting: only an update says no to them.
#[test]
fn a_folder_mixed_by_hand_starts_as_ever() {
    let (scratch, installation) = home("mixed");
    let list = &Release::new("0.2.0").folder()[LIST_FILE];
    scratch.write(LIST_FILE, list);
    drop(begun(&installation));
    scratch.write(LIST_FILE, b"no list at all");
    let begun = begin(&installation, "0.1.0").unwrap();
    assert!(matches!(begun, Begun::Go { .. }), "{begun:?}");
}

#[test]
fn the_lock_is_held_alone_only_while_nobody_else_holds_it() {
    let (_scratch, installation) = home("alone");
    let mut first = begun(&installation);
    let second = begun(&installation);
    assert!(!first.is_alone());
    assert_eq!(first.alone(SHORT), Err(InstallError::InUse));
    assert!(!first.is_alone());
    // It is held as before then: a third one begins beside it, and nobody else gets it alone.
    drop(second);
    let mut third = begun(&installation);
    assert_eq!(third.alone(SHORT), Err(InstallError::InUse));
    drop(third);
    first.alone(SHORT).unwrap();
    assert!(first.is_alone());
    assert!(begin(&installation, "0.1.0").is_err());
    first.shared().unwrap();
    assert!(!first.is_alone());
    drop(begun(&installation));
}

/// Two windows want to be alone at the same moment, and each has to let go of the lock for that.
/// Neither may take the other one for ended: it would exchange the files under a program that runs.
#[test]
fn two_programs_that_want_to_be_alone_at_once_never_overlook_each_other() {
    let (_scratch, installation) = home("both-at-once");
    let both = [begun(&installation), begun(&installation)].map(|mut in_use| {
        thread::spawn(move || {
            let started = Instant::now();
            while started.elapsed() < Duration::from_secs(1) {
                assert_eq!(in_use.alone(Duration::ZERO), Err(InstallError::InUse));
            }
            // Held until the other one has asked for the last time, too.
            in_use
        })
    });
    let held = both.map(|program| program.join().expect("nobody was alone"));
    drop(held);
}

/// A program that lets go of the lock to hold it alone locks the list of the package meanwhile. One
/// that begins right then leaves it the version it has got ready.
#[test]
fn whoever_begins_leaves_what_another_program_has_got_ready() {
    let (scratch, installation) = home("got-ready");
    let ready = scratch.write("easylabs-update/new/README.txt", b"the new text");
    let list = fs::File::open(scratch.path(LIST_FILE)).unwrap();
    list.try_lock_shared().unwrap();
    drop(begun(&installation));
    assert!(ready.is_file(), "it is needed");
    list.unlock().unwrap();
    drop(begun(&installation));
    assert!(!ready.exists(), "nobody needs it any more");
}

/// An exchange is not over, and somebody else holds the lock as well: nobody can settle it then,
/// so nobody goes on either.
#[test]
fn nobody_goes_on_beside_an_unfinished_exchange_nobody_can_settle() {
    let (scratch, installation) = home("held-up");
    let other = begun(&installation);
    scratch.write("easylabs-update/journal.json", b"{}");
    let refused = begin(&installation, "0.1.0").unwrap_err();
    assert_eq!(refused, InstallError::BeingReplaced);
    drop(other);
    drop(begin(&installation, "0.1.0").unwrap());
    assert!(!scratch.path("easylabs-update/journal.json").exists());
}

/// An exchange is not over and the lock cannot be had: nobody may put the files back then, and
/// nobody runs a mixture of two versions.
#[cfg(unix)]
#[test]
fn nobody_begins_beside_an_unfinished_exchange_without_the_lock() {
    use std::os::unix::fs::PermissionsExt;
    let (scratch, installation) = home("no-lock");
    let own = scratch.path("easylabs-update");
    scratch.write("easylabs-update/journal.json", b"{}");
    if !easylabs_ir::test_links::rights_bind(&own) {
        return;
    }
    let rights = |mode| fs::set_permissions(&own, fs::Permissions::from_mode(mode));
    rights(0o555).unwrap();
    let begun = begin(&installation, "0.1.0");
    rights(0o755).unwrap();
    assert_eq!(begun.unwrap_err().code(), "EL-UPDATE-081");
}

/// Somebody else may have closed the folder of the update. Whether an update was cut short cannot be
/// seen then: the program does not begin, and says what keeps it out and not that one was.
#[cfg(unix)]
#[test]
fn a_folder_nobody_can_look_into_is_not_called_an_update_that_was_cut_short() {
    use std::os::unix::fs::PermissionsExt;
    let (scratch, installation) = home("closed");
    drop(begun(&installation));
    let own = scratch.path("easylabs-update");
    if !easylabs_ir::test_links::rights_bind(&own) {
        return;
    }
    let rights = |mode| fs::set_permissions(&own, fs::Permissions::from_mode(mode));
    rights(0o000).unwrap();
    let refused = begin(&installation, "0.1.0");
    rights(0o755).unwrap();
    assert_eq!(refused.unwrap_err().code(), "EL-UPDATE-051");
}

/// A journal nobody can read is not guessed at: the program does not begin, until somebody
/// unpacks a whole version over the folder.
#[test]
fn a_journal_that_makes_no_sense_is_not_guessed_at() {
    let (scratch, installation) = home("no-sense");
    for journal in ["", "{}", "{\"schema_version\": 2}", "no journal at all"] {
        scratch.write("easylabs.exe", b"half a file");
        scratch.write("easylabs-update/journal.json", journal.as_bytes());
        for _ in 0..2 {
            let error = begin(&installation, "0.1.0").unwrap_err();
            assert_eq!(error.code(), "EL-UPDATE-081", "{journal}");
        }
        for (path, content) in Release::new("0.1.0").folder() {
            scratch.write(&path, &content);
        }
        drop(begin(&installation, "0.1.0").unwrap());
        drop(begun(&installation));
        assert!(!scratch.path("easylabs-update/back.json").exists());
    }
}

/// A folder nobody may write to: EasyLabs runs there as ever, it only cannot be replaced.
#[cfg(unix)]
#[test]
fn a_folder_nobody_may_write_to_is_no_reason_not_to_begin() {
    use std::os::unix::fs::PermissionsExt;
    let (scratch, installation) = home("read-only");
    if !easylabs_ir::test_links::rights_bind(scratch.folder()) {
        return;
    }
    let rights = |mode| fs::set_permissions(scratch.folder(), fs::Permissions::from_mode(mode));
    rights(0o555).unwrap();
    let begun = begin(&installation, "0.1.0");
    rights(0o755).unwrap();
    let Ok(Begun::Go {
        in_use: Ok(in_use),
        interrupted: false,
    }) = begun
    else {
        panic!("{begun:?}");
    };
    let why = in_use.hindrance();
    assert!(
        matches!(why, Some(InstallError::NotWritable { .. })),
        "{why:?}"
    );
}
