//! The folder of a run: `runs/<run_id>/` with its lock, its copies, its manifest, its
//! event log and its checkpoints.
//!
//! | File | Content |
//! |---|---|
//! | `run.lock` | locked by the one job that works on the run |
//! | `recipe.json`, `graph.json`, `dataset.json` | copies the run is computed from |
//! | `blocks/<id>.toml`, or `blocks/<id>.block.json` with its source | copies of the project blocks it uses |
//! | `manifest.json` | the record of the run ([`RunManifest`](easylabs_ir::RunManifest)) |
//! | `events.jsonl` | the event log |
//! | `checkpoints/part<k>/step<n>.safetensors` | the checkpoints of segment `k`, named by the core |
//! | `files/part<k>/adapter.safetensors` | the adapter segment `k` trained to the last step, named by the core |
//! | `files/part<k>/preference-reference.safetensors` | what the model gave the preference pairs before the first step, if segment `k` began there |
//! | `staging/` | where the worker of the current segment writes its files; none of them counts |

use crate::{CoreError, clock::Moment, crash_points, publish::publish_staged};
use easylabs_ir::{
    HeldLock, LeftOver, Limits, RunFileKind, check_file_identifier, resolve_in_project,
};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// The folder of a project that holds its runs.
pub const RUNS_FOLDER: &str = "runs";
/// The folder of a run that holds its checkpoints.
pub(crate) const CHECKPOINTS_FOLDER: &str = "checkpoints";
/// The folder of a run that holds its files beside the checkpoints, such as a trained adapter.
pub(crate) const FILES_FOLDER: &str = "files";
/// The folder of a run the worker writes checkpoints to before the core names them. Nothing
/// in it is a checkpoint, and no reader looks into it.
pub(crate) const STAGING_FOLDER: &str = "staging";
/// The name of the lock file of a run.
const LOCK_FILE: &str = "run.lock";
/// How many names beyond the runs already there a new run tries, for runs that are made at
/// the same moment by other jobs.
const NAME_TRIES: usize = 1000;

/// The folder of the run `run_id` inside the project, written with `/`.
pub(crate) fn run_folder(run_id: &str) -> String {
    format!("{RUNS_FOLDER}/{run_id}")
}

/// The name of a file of a run that holds `kind`.
pub(crate) fn file_name(kind: RunFileKind) -> &'static str {
    match kind {
        RunFileKind::Adapter => "adapter.safetensors",
        RunFileKind::PreferenceReference => "preference-reference.safetensors",
        RunFileKind::MergedWeights => "merged-weights.safetensors",
    }
}

/// Where segment `segment` of a run keeps its file of `kind`, relative to the run folder and
/// written with `/`.
pub(crate) fn file_place(segment: u64, kind: RunFileKind) -> String {
    format!("{FILES_FOLDER}/part{segment}/{}", file_name(kind))
}

/// Makes the folder of a new run under a name no other run has, `run-<date>-<time>` with
/// `-2`, `-3`, ... added when that is taken, and returns its name and path.
pub(crate) fn allocate(project: &Path, limits: &Limits) -> Result<(String, PathBuf), CoreError> {
    let runs = resolve_in_project(project, RUNS_FOLDER, limits.graph.max_text_bytes)?;
    match fs::create_dir(&runs) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(CoreError::io("creating the folder", &runs, &error)),
    }
    // The folder may have been made just now; it is checked again on disk.
    let runs = resolve_in_project(project, RUNS_FOLDER, limits.graph.max_text_bytes)?;
    let taken = fs::read_dir(&runs)
        .map_err(|error| CoreError::io("reading the folder", &runs, &error))?
        .count();
    let base = format!("run-{}", Moment::now().stamp());
    // Among `taken + 1` names at least one is free; runs that other jobs make meanwhile take
    // names too, so many more are tried.
    for number in 1..=taken.saturating_add(NAME_TRIES) {
        let run_id = if number == 1 {
            base.clone()
        } else {
            format!("{base}-{number}")
        };
        check_file_identifier(&run_id, limits.graph.max_identifier_bytes).map_err(|fault| {
            CoreError::Invalid {
                what: format!("the run name \"{run_id}\""),
                reason: fault.to_string(),
            }
        })?;
        let path = runs.join(&run_id);
        crash_points::reached("making the folder of a new run", || {});
        match fs::create_dir(&path) {
            Ok(()) => return Ok((run_id, path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(CoreError::io("creating the folder", &path, &error)),
        }
    }
    Err(CoreError::Io {
        operation: "finding a free name for a run in",
        path: runs.display().to_string(),
        detail: "every name tried is taken".to_owned(),
    })
}

/// The folder of the existing run `run_id`.
pub(crate) fn existing(
    project: &Path,
    run_id: &str,
    limits: &Limits,
) -> Result<PathBuf, CoreError> {
    let unknown = || CoreError::UnknownRun {
        run: run_id.to_owned(),
    };
    check_file_identifier(run_id, limits.graph.max_identifier_bytes).map_err(|_| unknown())?;
    let path = resolve_in_project(project, &run_folder(run_id), limits.graph.max_text_bytes)?;
    if path.is_dir() {
        Ok(path)
    } else {
        Err(unknown())
    }
}

/// How long [`lock`] waits once before it reports a run as busy: a program that only looks
/// whether a run is in use ([`in_use`]) holds its lock for a moment and has let it go
/// within this time.
const LOOK_PAUSE: Duration = Duration::from_millis(50);

/// The lock file of the run `run_id` of `project`, checked like every other path inside the
/// project: a lock that is a link or junction is refused and never opened.
fn lock_path(project: &Path, run_id: &str, limits: &Limits) -> Result<PathBuf, CoreError> {
    let relative = format!("{}/{LOCK_FILE}", run_folder(run_id));
    Ok(resolve_in_project(
        project,
        &relative,
        limits.graph.max_text_bytes,
    )?)
}

/// Opens the lock file `path`, which is made if it is not there. It holds nothing and is never
/// truncated. `operation` names the step in the message of a failure.
pub(crate) fn open_lock(path: &Path, operation: &'static str) -> Result<File, CoreError> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|error| CoreError::io(operation, path, &error))
}

/// Locks the run `run_id` of `project` for one job. The lock ends when the returned value is
/// dropped, also when the program ends in any way.
pub(crate) fn lock(project: &Path, run_id: &str, limits: &Limits) -> Result<HeldLock, CoreError> {
    let path = lock_path(project, run_id, limits)?;
    crash_points::reached("making the lock of a run", || {});
    let file = open_lock(&path, "opening the lock of the run")?;
    let mut paused = false;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(HeldLock::of(file)),
            Err(TryLockError::WouldBlock) if !paused => {
                paused = true;
                thread::sleep(LOOK_PAUSE);
            }
            Err(TryLockError::WouldBlock) => {
                return Err(CoreError::RunBusy {
                    run: run_id.to_owned(),
                });
            }
            Err(TryLockError::Error(error)) => {
                return Err(CoreError::io("locking the run", &path, &error));
            }
        }
    }
}

/// Opens the lock file `path` of a run to try the lock, without writing anything. Only a file is
/// opened: Unix opens and locks a folder of that name too, which says nothing about a job, and it
/// waits at a pipe until somebody writes into it.
fn open_to_try(path: &Path) -> io::Result<File> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(ErrorKind::InvalidInput, "it is not a file"));
    }
    File::open(path)
}

/// Whether a job of this or another program may work on the run `run_id` of `project` now.
/// Only a lock this program could try and take proves that no job holds it: a run without
/// a lock file has no job, and a lock file that cannot be opened or tried counts as held. A
/// lock that leads out of its place is an error and is not opened.
pub(crate) fn in_use(project: &Path, run_id: &str, limits: &Limits) -> Result<bool, CoreError> {
    lock_path(project, run_id, limits).map(|path| is_held(&path))
}

/// Whether a job of this or another program may hold the lock file `path`, which was checked
/// like every other path inside the project. It is judged as [`in_use`] says.
pub(crate) fn is_held(path: &Path) -> bool {
    let file = match open_to_try(path) {
        Ok(file) => file,
        Err(error) if easylabs_ir::nothing_at(path, &error) => return false,
        Err(_) => return true,
    };
    // A shared lock is refused while a job holds the lock; this one ends here.
    let free = file.try_lock_shared().map(|()| HeldLock::of(file));
    free.is_err()
}

/// Keeps every job away from the run `run_id` of `project` without writing anything: `None` if
/// the run has no lock file, since no job ever worked on it here. The lock is shared, so more
/// than one reader can hold it. It ends when the returned value is dropped.
pub(crate) fn lock_for_reading(
    project: &Path,
    run_id: &str,
    limits: &Limits,
) -> Result<Option<HeldLock>, CoreError> {
    let path = lock_path(project, run_id, limits)?;
    let file = match open_to_try(&path) {
        Ok(file) => file,
        Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(None),
        Err(error) => return Err(CoreError::io("opening the lock of the run", &path, &error)),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(Some(HeldLock::of(file))),
        Err(TryLockError::WouldBlock) => Err(CoreError::RunBusy {
            run: run_id.to_owned(),
        }),
        Err(TryLockError::Error(error)) => Err(CoreError::io("locking the run", &path, &error)),
    }
}

/// Makes the empty folder [`STAGING_FOLDER`] of the run `run_id` of `project` for the worker
/// of a new segment, and returns it relative to the run folder. What an earlier segment left
/// there is removed first: it is no checkpoint.
pub(crate) fn fresh_staging(
    project: &Path,
    run_id: &str,
    limits: &Limits,
) -> Result<String, CoreError> {
    let relative = format!("{}/{STAGING_FOLDER}", run_folder(run_id));
    let staging = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    crash_points::reached("removing what an earlier segment left to stage", || {});
    match fs::remove_dir_all(&staging) {
        Ok(()) => {}
        Err(error) if easylabs_ir::nothing_at(&staging, &error) => {}
        Err(error) => return Err(CoreError::io("removing the folder", &staging, &error)),
    }
    crash_points::reached("making the folder checkpoints are staged in", || {});
    fs::create_dir(&staging)
        .map_err(|error| CoreError::io("creating the folder", &staging, &error))?;
    Ok(STAGING_FOLDER.to_owned())
}

/// Where the checkpoint of `step` of the segment `segment` lies, relative to the run folder.
pub(crate) fn checkpoint_place(segment: u64, step: u64) -> String {
    format!("{CHECKPOINTS_FOLDER}/part{segment}/step{step}.safetensors")
}

/// Gives the checkpoint of `step` the worker wrote to `staged` its name among the
/// checkpoints of the run `run_id` of `project`: `checkpoints/part<segment>/step<n>.safetensors`,
/// returned relative to the run folder, with the staging name of the file if it could not be
/// removed. The folders are made when missing; the name never replaces a file
/// ([`publish_staged`]).
pub(crate) fn name_checkpoint(
    project: &Path,
    run_id: &str,
    segment: u64,
    step: u64,
    staged: &Path,
    limits: &Limits,
) -> Result<(String, Option<LeftOver>), CoreError> {
    let file = checkpoint_place(segment, step);
    let left = name_staged(
        project,
        run_id,
        CHECKPOINTS_FOLDER,
        segment,
        &file,
        staged,
        limits,
    )?;
    Ok((file, left))
}

/// Gives the file of `kind` the worker wrote to `staged` its name among the files of the run
/// `run_id` of `project` ([`file_place`]), as [`name_checkpoint`] does for a checkpoint.
pub(crate) fn name_file(
    project: &Path,
    run_id: &str,
    segment: u64,
    kind: RunFileKind,
    staged: &Path,
    limits: &Limits,
) -> Result<(String, Option<LeftOver>), CoreError> {
    let file = file_place(segment, kind);
    let left = name_staged(
        project,
        run_id,
        FILES_FOLDER,
        segment,
        &file,
        staged,
        limits,
    )?;
    Ok((file, left))
}

/// Gives `staged` the name `file` inside the run folder, in `<parent>/part<segment>/`. The
/// folders are made when missing; no file is replaced.
fn name_staged(
    project: &Path,
    run_id: &str,
    parent: &str,
    segment: u64,
    file: &str,
    staged: &Path,
    limits: &Limits,
) -> Result<Option<LeftOver>, CoreError> {
    let folder = format!("{parent}/part{segment}");
    for made in [parent, folder.as_str()] {
        let relative = format!("{}/{made}", run_folder(run_id));
        let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
        crash_points::reached("making a folder of the files of a segment", || {});
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(CoreError::io("creating the folder", &path, &error)),
        }
    }
    let relative = format!("{}/{file}", run_folder(run_id));
    let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
    publish_staged(staged, &path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{Hardware, SafetyProfile};
    use std::sync::{Arc, Barrier};

    #[test]
    fn runs_started_at_the_same_moment_each_get_a_folder() {
        let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
        let threads = 16;
        for round in 0..3 {
            let project = std::env::temp_dir()
                .join(format!("easylabs-allocate-{}-{round}", std::process::id()));
            let _ = fs::remove_dir_all(&project);
            fs::create_dir_all(&project).unwrap();
            let project = fs::canonicalize(&project).unwrap();
            let start = Arc::new(Barrier::new(threads));
            let made: Vec<_> = (0..threads)
                .map(|_| {
                    let (project, limits, start) = (project.clone(), limits, Arc::clone(&start));
                    thread::spawn(move || {
                        start.wait();
                        allocate(&project, &limits)
                    })
                })
                .collect();
            let mut names: Vec<String> = made
                .into_iter()
                .map(|thread| thread.join().unwrap().unwrap().0)
                .collect();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), threads);
            fs::remove_dir_all(&project).unwrap();
        }
    }

    /// A new project folder for the test `name`, with the folder of the run "run" in it.
    fn project_with_a_run(name: &str) -> PathBuf {
        let project =
            std::env::temp_dir().join(format!("easylabs-lock-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&project);
        fs::create_dir_all(project.join(run_folder("run"))).unwrap();
        fs::canonicalize(&project).unwrap()
    }

    /// Outside Windows a program that another thread is starting has a copy of every open lock
    /// for a moment.
    #[test]
    fn a_run_is_free_as_soon_as_its_lock_is_dropped() {
        let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
        let project = project_with_a_run("dropped");
        let held = lock(&project, "run", &limits).unwrap();
        let copy = held.try_clone().unwrap();
        let before = in_use(&project, "run", &limits);
        drop(held);
        let after = in_use(&project, "run", &limits);
        drop(copy);
        fs::remove_dir_all(&project).unwrap();
        assert!(before.unwrap(), "a run counts as free while its job runs");
        assert!(!after.unwrap(), "a run counts as held although no job runs");
    }

    /// Unix opens and locks a folder as it does a file, so one under the name of the lock could
    /// pass for a lock nobody holds.
    #[test]
    fn a_folder_under_the_name_of_the_lock_counts_as_held() {
        let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
        let project = project_with_a_run("folder");
        fs::create_dir(project.join(run_folder("run")).join(LOCK_FILE)).unwrap();
        let held = in_use(&project, "run", &limits);
        let read = lock_for_reading(&project, "run", &limits).map(|lock| lock.is_some());
        fs::remove_dir_all(&project).unwrap();
        assert!(held.unwrap());
        assert!(read.is_err(), "{read:?}");
    }

    #[test]
    fn a_file_in_place_of_the_folder_of_a_run_has_no_job() {
        let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
        let project = project_with_a_run("file");
        let run = project.join(run_folder("run"));
        fs::remove_dir(&run).unwrap();
        fs::write(&run, b"mine").unwrap();
        let held = in_use(&project, "run", &limits);
        let read = lock_for_reading(&project, "run", &limits).map(|lock| lock.is_some());
        let kept = fs::read(&run);
        fs::remove_dir_all(&project).unwrap();
        assert!(!held.unwrap());
        assert!(!read.unwrap());
        assert_eq!(kept.unwrap(), b"mine");
    }

    /// Opening a pipe waits until somebody writes into it. One under the name of the lock, in a
    /// project from elsewhere, counts as held without that.
    #[cfg(unix)]
    #[test]
    fn a_pipe_under_the_name_of_the_lock_is_not_waited_for() {
        let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
        let project = project_with_a_run("pipe");
        let made = std::process::Command::new("mkfifo")
            .arg(project.join(run_folder("run")).join(LOCK_FILE))
            .status()
            .unwrap();
        assert!(made.success(), "mkfifo made no pipe");
        let (tell, answer) = std::sync::mpsc::channel();
        let root = project.clone();
        // On a thread of its own, so that a wait without end fails here.
        thread::spawn(move || {
            let _ = tell.send(in_use(&root, "run", &limits));
        });
        let held = answer
            .recv_timeout(Duration::from_secs(30))
            .expect("the pipe was waited for");
        fs::remove_dir_all(&project).unwrap();
        assert!(held.unwrap());
    }
}
