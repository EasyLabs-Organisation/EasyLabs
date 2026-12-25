//! A migration that stopped part way is recognisable as such, and a second attempt finishes
//! it without replacing any file it did not write itself. A folder that holds anything else,
//! such as a finished project, is refused and stays as it is.

mod common;

use common::{limits, migrate_while, put, sample_bytes, scratch};
use easylabs_legacy_import::{
    IMPORT_FOLDER, Migration, MigrationOptions, MigrationState, NewFolder, Stage, check_new_folder,
    check_only_ours, migrate, migration_state,
};
use std::{collections::BTreeMap, fs, path::Path};

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    }
}

/// A small old folder: a text job with its data and a classic graph.
fn old_folder(name: &str) -> std::path::PathBuf {
    let old = scratch(name);
    for file in ["job.json", "train.txt", "sft.jsonl", "eval.jsonl"] {
        put(
            &old,
            &format!("job/{file}"),
            &sample_bytes(&format!("job/{file}")),
        );
    }
    put(
        &old,
        "graph.json",
        &sample_bytes("classic/Qwen_Beispielprojekt.json"),
    );
    old
}

/// Every file under `folder`, by path with `/`, with its content.
fn files_of(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    paths_of(folder)
        .into_iter()
        .map(|relative| {
            let content = fs::read(folder.join(&relative)).expect("file");
            (relative, content)
        })
        .collect()
}

/// The path of every file under `folder`, with `/`, in order.
fn paths_of(folder: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).expect("folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                open.push(path);
            } else {
                let relative = path
                    .strip_prefix(folder)
                    .expect("inside")
                    .to_string_lossy()
                    .replace('\\', "/");
                files.push(relative);
            }
        }
    }
    files.sort();
    files
}

/// The name an attempt wrote into its lock file, as its part files bear it.
const ATTEMPT: &str = "00112233445566778899aabbccddeeff";

fn report_path(new: &Path) -> std::path::PathBuf {
    new.join(IMPORT_FOLDER).join("report.json")
}

fn first_run(name: &str) -> (std::path::PathBuf, std::path::PathBuf, Migration) {
    let old = old_folder(&format!("{name}-old"));
    let new = scratch(&format!("{name}-new"));
    let migration = migrate(&old, &new, &options(), &limits()).expect("first migration");
    assert!(migration.files.iter().all(|file| file.problems.is_empty()));
    (old, new, migration)
}

/// Takes the folder of a finished migration back to where one leaves it that stops just before
/// its report: the project file still waits, and the journal names neither of the two.
fn stop_before_the_report(new: &Path) {
    let import = new.join(IMPORT_FOLDER);
    fs::remove_file(report_path(new)).expect("report");
    fs::rename(new.join("easylabs.toml"), import.join("easylabs.toml")).expect("project file");
    let journal = import.join("journal.jsonl");
    let text = fs::read_to_string(&journal).expect("journal");
    let mut lines: Vec<&str> = text.lines().collect();
    for last in ["easylabs.toml", "legacy-import/report.json"] {
        let line = lines.pop().expect("a line of the journal");
        assert!(line.contains(&format!("\"write\":\"{last}\"")), "{line}");
    }
    let kept: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(&journal, kept).expect("journal");
}

#[test]
fn a_migration_stopped_before_its_report_is_finished_by_a_second_attempt() {
    let (old, new, first) = first_run("before-report");
    let finished = files_of(&new);
    stop_before_the_report(&new);
    let second = migrate(&old, &new, &options(), &limits()).expect("a second attempt");
    assert_eq!(second.written, first.written);
    assert_eq!(second.files, first.files);
    assert_eq!(files_of(&new), finished);
}

#[test]
fn a_migration_stopped_part_way_is_rolled_back_and_finished() {
    let (old, new, first) = first_run("part-way");
    let finished = files_of(&new);
    stop_before_the_report(&new);
    let half = first.written.len() / 2;
    for path in &first.written[half..] {
        if let Err(error) = fs::remove_file(new.join(path)) {
            panic!("{path}: {error}");
        }
    }
    put(&new, &format!("{IMPORT_FOLDER}/lock"), ATTEMPT.as_bytes());
    put(
        &new,
        &format!("{IMPORT_FOLDER}/temp/{ATTEMPT}-7.part"),
        b"a file cut off while it was written",
    );
    let second = migrate(&old, &new, &options(), &limits()).expect("a second attempt");
    assert_eq!(second.written, first.written);
    assert_eq!(files_of(&new), finished);
}

#[test]
fn a_file_changed_after_a_stop_is_neither_removed_nor_replaced() {
    let (old, new, _) = first_run("changed");
    stop_before_the_report(&new);
    put(&new, "graphs/job_job.json", b"changed by hand");
    let left = files_of(&new);
    let error = migrate(&old, &new, &options(), &limits()).expect_err("a changed file");
    assert_eq!(error.code(), "EL-LEGACY-018", "{error}");
    let message = error.to_string();
    assert!(message.contains("\"graphs/job_job.json\""), "{message}");
    assert_eq!(files_of(&new), left, "nothing is rolled back");
}

/// Files that another program puts into the folder while the migration runs stay as they are,
/// and no new file is written that would name one of them.
#[test]
fn a_file_that_appears_while_a_migration_runs_is_neither_removed_nor_replaced() {
    let old = old_folder("appears-old");
    let new = scratch("appears-new");
    let migration = migrate_while(&old, &new, &options(), &limits(), Stage::Copy, || {
        put(&new, "graphs/job_job.json", b"changed by hand");
        put(&new, "notes.txt", b"kept");
    })
    .expect("migration");
    assert_eq!(
        fs::read(new.join("graphs/job_job.json")).expect("kept"),
        b"changed by hand"
    );
    assert_eq!(fs::read(new.join("notes.txt")).expect("kept"), b"kept");
    let job = migration
        .files
        .iter()
        .find(|file| file.path == "job/job.json")
        .expect("outcome");
    let codes: Vec<&str> = job
        .problems
        .iter()
        .map(|problem| problem.code.as_str())
        .collect();
    assert!(codes.contains(&"EL-LEGACY-011"), "{codes:?}");
    assert!(codes.contains(&"EL-LEGACY-014"), "{codes:?}");
    assert!(
        !migration
            .written
            .iter()
            .any(|path| path.starts_with("recipes/"))
    );
    common::assert_references_hold(&new, &migration.written);
}

/// The part files of the stopped attempt go. Whoever puts another file beside them while the
/// next one still looks at the old files keeps it, also one that looks much the same.
#[test]
fn only_the_part_files_of_the_stopped_attempt_are_removed() {
    let old = old_folder("parts-old");
    let new = scratch("parts-new");
    let temp = |name: &str| format!("{IMPORT_FOLDER}/temp/{name}");
    put(&new, &format!("{IMPORT_FOLDER}/lock"), ATTEMPT.as_bytes());
    let part = put(&new, &temp(&format!("{ATTEMPT}-12.part")), b"half");
    let others = [
        "letter.txt".to_owned(),
        "1.part".to_owned(),
        format!("{}-1.part", ATTEMPT.replace('0', "1")),
        format!("{ATTEMPT}-.part"),
        format!("{ATTEMPT}-a.part"),
        format!("{ATTEMPT}-1.part.txt"),
    ];
    migrate_while(&old, &new, &options(), &limits(), Stage::Survey, || {
        for name in &others {
            put(&new, &temp(name), name.as_bytes());
        }
    })
    .expect("migration");
    assert!(!part.exists());
    let left: Vec<String> = paths_of(&new)
        .into_iter()
        .filter(|path| path.starts_with(&temp("")))
        .collect();
    let mut expected: Vec<String> = others.iter().map(|name| temp(name)).collect();
    expected.sort();
    assert_eq!(left, expected);
    for name in &others {
        let content = fs::read(new.join(temp(name))).expect("kept");
        assert_eq!(content, name.as_bytes());
    }
    assert_eq!(migration_state(&new), Ok(MigrationState::Complete));
}

/// What the stopped attempt wrote is known by its journal and its name; any other file in the
/// folder, and one changed since, is named.
#[test]
fn a_file_that_is_not_of_the_stopped_migration_is_found_wherever_it_lies() {
    let (_, new, _) = first_run("ours");
    let notes = put(&new, "notes.txt", b"kept");
    let refused = |what: &str| {
        let error = check_only_ours(&new, &limits()).expect_err(what);
        assert_eq!(error.code(), "EL-LEGACY-018", "{what}: {error}");
        error.to_string()
    };
    assert!(refused("a file at the top").contains("\"notes.txt\""));
    fs::remove_file(notes).expect("notes");
    stop_before_the_report(&new);
    put(&new, &format!("{IMPORT_FOLDER}/lock"), ATTEMPT.as_bytes());
    let part = format!("{IMPORT_FOLDER}/temp/{ATTEMPT}-3.part");
    put(&new, &part, b"half");
    fs::create_dir_all(new.join("an/empty/folder")).expect("folder");
    assert_eq!(check_only_ours(&new, &limits()), Ok(()));

    for path in [
        "legacy-import/temp/letter.txt",
        "legacy-import/original/job/letter.txt",
        "an/empty/folder/letter.txt",
    ] {
        let mine = put(&new, path, b"mine");
        assert!(refused(path).contains(path));
        assert_eq!(fs::read(&mine).expect("kept"), b"mine");
        fs::remove_file(mine).expect(path);
    }
    let graph = "graphs/job_job.json";
    let made = fs::read(new.join(graph)).expect(graph);
    put(&new, graph, b"changed by hand");
    assert!(refused("a changed file").contains(graph));
    put(&new, graph, &made);
    assert_eq!(check_only_ours(&new, &limits()), Ok(()));

    // A lock file that holds something else is somebody's file, and no migration takes it.
    let lock = put(&new, &format!("{IMPORT_FOLDER}/lock"), b"my own notes");
    assert!(refused("a lock file of others").contains("legacy-import/lock"));
    let old = old_folder("ours-old-again");
    let error = migrate(&old, &new, &options(), &limits()).expect_err("not taken");
    assert_eq!(error.code(), "EL-LEGACY-018", "{error}");
    assert_eq!(fs::read(lock).expect("kept"), b"my own notes");
}

/// A folder of that name says nothing by itself: another program may have made it.
#[test]
fn a_folder_that_only_has_the_name_is_no_stopped_migration() {
    let new = scratch("only-the-name");
    fs::create_dir_all(new.join(IMPORT_FOLDER).join("temp")).expect("folder");
    assert_eq!(migration_state(&new), Ok(MigrationState::Incomplete));
    let letter = put(&new, &format!("{IMPORT_FOLDER}/temp/letter.txt"), b"mine");
    assert_eq!(migration_state(&new), Ok(MigrationState::Absent));
    fs::remove_file(letter).expect("letter");
    put(&new, &format!("{IMPORT_FOLDER}/journal.jsonl"), b"");
    assert_eq!(migration_state(&new), Ok(MigrationState::Incomplete));
}

#[test]
fn a_finished_migration_is_not_repeated_and_nothing_changes() {
    let (old, new, _) = first_run("finished");
    let finished = files_of(&new);
    let error = migrate(&old, &new, &options(), &limits()).expect_err("finished");
    assert_eq!(error.code(), "EL-LEGACY-011");
    assert_eq!(files_of(&new), finished);
}

/// The report may hold private texts, so a user may delete it alone, or all the folder it lies
/// in. What is left is a project in use and no migration that stopped: a second migration that
/// rolled it back would clear the project away.
#[test]
fn a_finished_project_is_not_rolled_back_whatever_is_left_of_its_import() {
    let (old, new, _) = first_run("no-report");
    let refused = |what: &str| {
        let left = files_of(&new);
        let error = migrate(&old, &new, &options(), &limits()).expect_err(what);
        assert_eq!(error.code(), "EL-LEGACY-011", "{what}: {error}");
        let message = error.to_string();
        assert!(message.contains("\"easylabs.toml\""), "{what}: {message}");
        assert_eq!(files_of(&new), left, "{what}: the project stays as it is");
    };
    fs::remove_file(report_path(&new)).expect("report");
    refused("without its report");
    fs::remove_dir_all(new.join(IMPORT_FOLDER)).expect("the folder of the import");
    refused("without the folder of the import");
}

/// The old files are looked at before the migration takes the folder for itself, and that can
/// take a while. A folder that became a project meanwhile is not rolled back either.
#[test]
fn a_folder_that_becomes_a_project_before_it_is_taken_is_not_rolled_back() {
    let (old, new, _) = first_run("meanwhile");
    stop_before_the_report(&new);
    let theirs = b"name = \"made by another program\"\n";
    let mut expected = files_of(&new);
    expected.insert("easylabs.toml".to_owned(), theirs.to_vec());
    let error = migrate_while(&old, &new, &options(), &limits(), Stage::Survey, || {
        put(&new, "easylabs.toml", theirs);
    })
    .expect_err("a project");
    assert_eq!(error.code(), "EL-LEGACY-011", "{error}");
    assert_eq!(files_of(&new), expected, "nothing is rolled back");
}

/// A new project does not come to lie among files that have nothing to do with it.
#[test]
fn a_folder_that_holds_anything_else_is_refused_and_stays_as_it_is() {
    let old = old_folder("taken-old");
    for (path, named) in [
        ("notes.txt", "notes.txt"),
        ("letters/spring/letter.txt", "letters"),
        ("easylabs.toml", "easylabs.toml"),
        // A folder of that name says nothing by itself.
        ("legacy-import/letter.txt", "legacy-import"),
    ] {
        let new = scratch("taken-new");
        put(&new, path, b"mine");
        let error = migrate(&old, &new, &options(), &limits()).expect_err(path);
        assert_eq!(error.code(), "EL-LEGACY-011", "{path}: {error}");
        let message = error.to_string();
        assert!(message.contains(&format!("\"{named}\"")), "{message}");
        assert_eq!(paths_of(&new), [path], "nothing is written there");
    }
}

/// A caller can ask before anything is done, also for a folder that does not exist yet, and
/// hears what the migration would say.
#[test]
fn whether_a_new_folder_will_do_is_said_without_touching_it() {
    let empty = scratch("asked-empty");
    let missing = empty.join("not/there/yet");
    // Nothing is below a file either; whoever makes the folder hears that it cannot be made.
    let letters = scratch("asked-file");
    put(&letters, "letter.txt", b"mine");
    let below_a_file = letters.join("letter.txt/new");
    for folder in [&empty, &missing, &below_a_file] {
        assert_eq!(check_new_folder(folder, &limits()), Ok(NewFolder::Free));
    }
    assert_eq!(fs::read_dir(&empty).expect("folder").count(), 0);
    assert_eq!(paths_of(&letters), ["letter.txt"]);

    let (_, new, _) = first_run("asked");
    let refused = |code: &str| {
        let left = files_of(&new);
        let error = check_new_folder(&new, &limits()).expect_err(code);
        assert_eq!(error.code(), code, "{error}");
        assert_eq!(files_of(&new), left, "{code}");
    };
    refused("EL-LEGACY-011");
    stop_before_the_report(&new);
    let left = files_of(&new);
    assert_eq!(check_new_folder(&new, &limits()), Ok(NewFolder::Unfinished));
    assert_eq!(files_of(&new), left);
    put(&new, "notes.txt", b"mine");
    refused("EL-LEGACY-018");
}

#[test]
fn a_migration_that_is_running_is_not_entered() {
    let old = old_folder("busy-old");
    let new = scratch("busy-new");
    let lock = put(&new, &format!("{IMPORT_FOLDER}/lock"), b"");
    let held = fs::OpenOptions::new()
        .write(true)
        .open(&lock)
        .expect("lock file");
    held.try_lock().expect("the lock of the running migration");
    assert_eq!(migration_state(&new), Ok(MigrationState::Running));
    let asked = check_new_folder(&new, &limits()).expect_err("busy");
    assert_eq!(asked.code(), "EL-LEGACY-015", "{asked}");
    let error = migrate(&old, &new, &options(), &limits()).expect_err("busy");
    assert_eq!(error.code(), "EL-LEGACY-015", "{error}");
    let left = paths_of(&new);
    assert_eq!(left, [format!("{IMPORT_FOLDER}/lock")]);
    drop(held);
    assert_eq!(migration_state(&new), Ok(MigrationState::Incomplete));
    migrate(&old, &new, &options(), &limits()).expect("once the other one is done");
}

#[test]
fn a_folder_tells_how_far_its_migration_came() {
    let empty = scratch("state-empty");
    assert_eq!(
        migration_state(&empty).expect("state"),
        MigrationState::Absent
    );
    let (_, new, _) = first_run("state");
    assert_eq!(
        migration_state(&new).expect("state"),
        MigrationState::Complete
    );
    fs::remove_file(report_path(&new)).expect("report");
    assert_eq!(
        migration_state(&new).expect("state"),
        MigrationState::Incomplete
    );
}

/// Every state a migration can stop in, rebuilt from the journal of one that finished:
/// after each line of the journal, with the file that line names published or not yet,
/// and with the lock and the journal left as a stop leaves them. In every state the folder
/// is a project (it has `easylabs.toml`) only if its migration is complete, and a second
/// migration ends where an uninterrupted one ends, or is refused as finished. In none does it
/// touch anything while a file of somebody else lies there.
#[test]
fn a_migration_stopped_at_any_point_is_no_project_until_it_is_finished() {
    let (old, full, _) = first_run("every-point");
    let finished = files_of(&full);
    let journal = fs::read_to_string(full.join(IMPORT_FOLDER).join("journal.jsonl"))
        .expect("the journal of the finished migration");
    let lines: Vec<&str> = journal.lines().collect();
    let named: Vec<String> = lines
        .iter()
        .map(|line| {
            let entry: serde_json::Value = serde_json::from_str(line).expect("a journal line");
            entry["write"].as_str().expect("a written file").to_owned()
        })
        .collect();
    let waiting = format!("{IMPORT_FOLDER}/easylabs.toml");
    assert!(named.contains(&waiting), "{named:?}");
    assert_eq!(named.last().map(String::as_str), Some("easylabs.toml"));
    let mut states = 0;
    for count in 0..=lines.len() {
        for published in [false, true] {
            if count == 0 && published {
                continue;
            }
            states += 1;
            let new = scratch("every-point-state");
            put(&new, &format!("{IMPORT_FOLDER}/lock"), b"");
            let kept: String = lines[..count]
                .iter()
                .map(|line| format!("{line}\n"))
                .collect();
            put(
                &new,
                &format!("{IMPORT_FOLDER}/journal.jsonl"),
                kept.as_bytes(),
            );
            let shown = if published {
                count
            } else {
                count.saturating_sub(1)
            };
            for path in &named[..shown] {
                let content = if *path == waiting {
                    &finished["easylabs.toml"]
                } else {
                    &finished[path]
                };
                put(&new, path, content);
            }
            let at = format!(
                "after {count} of {} lines, published {published}",
                lines.len()
            );
            let state = migration_state(&new).expect("state");
            let project = new.join("easylabs.toml").exists();
            assert_eq!(
                project,
                state == MigrationState::Complete,
                "{at}: {state:?}"
            );
            if state == MigrationState::Complete {
                let error = migrate(&old, &new, &options(), &limits()).expect_err("finished");
                assert_eq!(error.code(), "EL-LEGACY-011", "{at}");
            } else {
                let notes = put(&new, "notes.txt", b"kept");
                let left = files_of(&new);
                let error = migrate(&old, &new, &options(), &limits()).expect_err("notes");
                assert_eq!(error.code(), "EL-LEGACY-018", "{at}: {error}");
                assert_eq!(files_of(&new), left, "{at}");
                fs::remove_file(notes).expect("notes");
                migrate(&old, &new, &options(), &limits())
                    .unwrap_or_else(|error| panic!("{at}: {error}"));
                assert_eq!(files_of(&new), finished, "{at}");
            }
        }
    }
    eprintln!("{states} states of a stopped migration");
}

/// Another program puts a project file in place while a migration runs, after the report
/// is written and before the migration publishes its own: the migration fails to publish
/// and stops. The folder holds a report, the waiting project file and a project file of
/// another content. That is no complete migration, and no folder for a further one while the
/// other project file is there. Once it is gone, the next one rolls back what the stopped one
/// wrote and finishes.
#[test]
fn a_project_file_put_in_place_by_another_program_leaves_the_migration_incomplete() {
    let (old, new, first) = first_run("raced");
    let finished = files_of(&new);
    let waiting = new.join(IMPORT_FOLDER).join("easylabs.toml");
    let project = new.join("easylabs.toml");
    let ours = fs::read(&project).expect("the project file");
    // The state the race leaves: the waiting copy is still there, and the project file is
    // not the one this migration made.
    fs::write(&waiting, &ours).expect("the waiting copy");
    fs::remove_file(&project).expect("ours");
    fs::write(&project, b"name = \"made by another program\"\n").expect("theirs");
    let journal = new.join(IMPORT_FOLDER).join("journal.jsonl");
    let mut lines = fs::read_to_string(&journal).expect("journal");
    lines.push_str("{\"dropped\":\"easylabs.toml\"}\n");
    fs::write(&journal, lines).expect("journal");
    assert_eq!(
        migration_state(&new).expect("state"),
        MigrationState::Incomplete
    );
    let left = files_of(&new);
    let error = migrate(&old, &new, &options(), &limits()).expect_err("a project of others");
    assert_eq!(error.code(), "EL-LEGACY-011", "{error}");
    assert_eq!(files_of(&new), left, "nothing is rolled back");

    fs::remove_file(&project).expect("theirs");
    let second = migrate(&old, &new, &options(), &limits()).expect("a second attempt");
    assert_eq!(second.written, first.written);
    assert_eq!(files_of(&new), finished);
    assert!(!waiting.exists());
    assert_eq!(
        migration_state(&new).expect("state"),
        MigrationState::Complete
    );
    // Where the waiting copy and the project file are one, the migration stopped after it
    // published its project file: it is complete.
    fs::write(&waiting, &ours).expect("the same content");
    assert_eq!(
        migration_state(&new).expect("state"),
        MigrationState::Complete
    );
}
