//! Every combination of the files of a run, made from the files of a real run, and the state
//! the table of the core (`easylabs_core::runs`, "The one table") gives each of them.
//!
//! The tests of the core, of the window gateway and of the command line include this file,
//! so that each public way to the state of a run is checked against the same combinations
//! and the same expectation. It needs only the standard library and `easylabs_ir`.
//!
//! The source is a real run of the template recipe (30 steps, a checkpoint every 10) in
//! three segments: stopped after step 10, continued and stopped after step 20 ("stopped"),
//! then continued to its finish ("finished"). Each case copies the folder of one of them
//! under a run name of its own and changes its files: the manifest, the copy of the recipe,
//! the event log, the checkpoints and the lock.
#![allow(dead_code)]

use easylabs_ir::{Event, JsonFile, Recipe, RunManifest};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The manifest of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manifest {
    Missing,
    Broken,
    Valid,
}

/// The copy of the recipe in the run folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecipeCopy {
    Missing,
    /// As the manifest pins it.
    Pinned,
    /// Another recipe, the manifest unchanged.
    Other,
    /// Another recipe, and the manifest changed to pin it: only the log still knows the
    /// recipe the run was computed with.
    OtherPinned,
}

/// The event log of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Log {
    Missing,
    Empty,
    /// Only the first half of its first line, no line end.
    OnlyRest,
    /// Only the start of the run at step 0.
    OnlyStart,
    /// Valid lines up to the step of the last checkpoint, cut cleanly before the line that
    /// records it.
    UpToStep,
    /// Every line of the stopped run but its last (the stop): cut cleanly at a line end.
    CutAtEnd,
    /// Like [`Log::CutAtEnd`], and then the first half of the stop, no line end.
    Torn,
    /// The stopped run with a line in its middle cut in half.
    BrokenMiddle,
    /// The stopped run, complete.
    Stopped,
    /// The finished run, complete.
    Finished,
    /// The stopped run as an earlier version wrote it: no start pins the record.
    OldStart,
    /// The stopped run whose second start pins another record than the first.
    OtherLaterStart,
    /// The stopped run whose second start pins no record, as an earlier version wrote it.
    OldLaterStart,
}

/// The files under `checkpoints/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checkpoints {
    /// None at all.
    None,
    /// Exactly the checkpoints the log records.
    AsRecorded,
    /// Those, and one of a later step than the log records in the folder of its last
    /// segment.
    Newer,
    /// Those, and one in a folder no segment of the log names.
    UnknownFolder,
    /// Those, and what a stop between naming the checkpoint of the last step and recording
    /// it leaves: that checkpoint under its name (unless the log records it), and a file in
    /// the staging folder.
    StopLeftover,
    /// Those, and a checkpoint the log does not record of a step the last segment records
    /// before its last step.
    EarlierStep,
    /// Those, the last one changed.
    LastChanged,
    /// Those, the last one gone.
    LastMissing,
    /// Those, the first one changed while it is not the last.
    EarlierChanged,
}

/// The lock of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    Free,
    Held,
}

const MANIFESTS: [Manifest; 3] = [Manifest::Missing, Manifest::Broken, Manifest::Valid];
const RECIPES: [RecipeCopy; 4] = [
    RecipeCopy::Missing,
    RecipeCopy::Pinned,
    RecipeCopy::Other,
    RecipeCopy::OtherPinned,
];
const LOGS: [Log; 13] = [
    Log::Missing,
    Log::Empty,
    Log::OnlyRest,
    Log::OnlyStart,
    Log::UpToStep,
    Log::CutAtEnd,
    Log::Torn,
    Log::BrokenMiddle,
    Log::Stopped,
    Log::Finished,
    Log::OldStart,
    Log::OtherLaterStart,
    Log::OldLaterStart,
];
const CHECKPOINTS: [Checkpoints; 9] = [
    Checkpoints::None,
    Checkpoints::AsRecorded,
    Checkpoints::Newer,
    Checkpoints::UnknownFolder,
    Checkpoints::StopLeftover,
    Checkpoints::EarlierStep,
    Checkpoints::LastChanged,
    Checkpoints::LastMissing,
    Checkpoints::EarlierChanged,
];
const LOCKS: [Lock; 2] = [Lock::Free, Lock::Held];

/// One combination of the files of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Case {
    pub manifest: Manifest,
    pub recipe: RecipeCopy,
    pub log: Log,
    pub checkpoints: Checkpoints,
    pub lock: Lock,
}

/// Every combination, each once.
pub fn every_case() -> Vec<Case> {
    let mut cases = Vec::new();
    for manifest in MANIFESTS {
        for recipe in RECIPES {
            for log in LOGS {
                for checkpoints in CHECKPOINTS {
                    for lock in LOCKS {
                        cases.push(Case {
                            manifest,
                            recipe,
                            log,
                            checkpoints,
                            lock,
                        });
                    }
                }
            }
        }
    }
    cases
}

/// The state a case must have, by the table of the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    /// No run: the folder is not listed, and nothing of it is read.
    Unlisted,
    Running,
    Interrupted {
        from: u64,
    },
    Cancelled {
        from: u64,
    },
    Finished,
    Damaged,
}

impl Expected {
    /// The step a continuation starts from, if the run can be continued at all.
    pub fn resumes_from(self) -> Option<u64> {
        match self {
            Self::Interrupted { from } | Self::Cancelled { from } => Some(from),
            Self::Unlisted | Self::Running | Self::Finished | Self::Damaged => None,
        }
    }
}

/// The files of the source run: the folder of the stopped run and of the finished one.
pub struct Source {
    pub stopped: PathBuf,
    pub finished: PathBuf,
}

/// A segment of a log: the step it started from, the last step it records and the
/// checkpoints it records, as `(step, file)`.
#[derive(Debug, Clone)]
struct Segment {
    start: u64,
    last: u64,
    folder: String,
    saved: Vec<(u64, String)>,
}

/// What a case writes as its log, and what that log records.
struct Written {
    /// The bytes of the log; none if there is no log.
    bytes: Option<Vec<u8>>,
    /// Its segments, from its valid lines.
    segments: Vec<Segment>,
}

fn lines_of(folder: &Path) -> Vec<String> {
    let text = fs::read_to_string(folder.join("events.jsonl")).unwrap();
    assert!(text.ends_with('\n'), "the source log ends in a line end");
    text.lines().map(str::to_owned).collect()
}

/// `line` with the run name `run` in a start, pinning `pin`, the record of the source run
/// under the name `run` (a start pins the record with its name), or nothing if `old`.
fn renamed(line: &str, run: &str, pin: &str, old: bool) -> String {
    match Event::from_line(line).unwrap() {
        Event::Started {
            schema_version,
            step,
            device,
            inputs_sha256,
            ..
        } => {
            assert!(
                inputs_sha256.is_some(),
                "the core pins the record in a start"
            );
            let event = Event::Started {
                schema_version,
                run_id: run.to_owned(),
                step,
                device,
                inputs_sha256: if old { None } else { Some(pin.to_owned()) },
            };
            event.to_line().unwrap().trim_end().to_owned()
        }
        _ => line.to_owned(),
    }
}

/// The start `line` pinning another record than it does, or with `none` no record at all.
fn pinned_otherwise(line: &str, none: bool) -> String {
    match Event::from_line(line).unwrap() {
        Event::Started {
            schema_version,
            run_id,
            step,
            device,
            inputs_sha256,
        } => {
            let other = inputs_sha256.map(|pinned| {
                let flipped = if pinned.starts_with('0') { "1" } else { "0" };
                format!("{flipped}{}", &pinned[1..])
            });
            let event = Event::Started {
                schema_version,
                run_id,
                step,
                device,
                inputs_sha256: if none { None } else { other },
            };
            event.to_line().unwrap().trim_end().to_owned()
        }
        _ => panic!("not a start: {line}"),
    }
}

fn segments_of(lines: &[String]) -> Vec<Segment> {
    let mut segments: Vec<Segment> = Vec::new();
    for line in lines {
        let Ok(event) = Event::from_line(line) else {
            continue;
        };
        match event {
            Event::Started { step, .. } => segments.push(Segment {
                start: step,
                last: step,
                folder: format!("part{}", segments.len() + 1),
                saved: Vec::new(),
            }),
            Event::Checkpoint { step, file, .. } => {
                let segment = segments.last_mut().unwrap();
                segment.saved.push((step, file));
            }
            other => {
                if let Some(segment) = segments.last_mut() {
                    segment.last = other.step();
                }
            }
        }
    }
    segments
}

fn joined(lines: &[String]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|line| format!("{line}\n").into_bytes())
        .collect()
}

fn half(line: &str) -> String {
    line[..line.len() / 2].to_owned()
}

fn written(log: Log, source: &Source, run: &str, pin: &str) -> Written {
    let stopped: Vec<String> = lines_of(&source.stopped)
        .iter()
        .map(|line| renamed(line, run, pin, false))
        .collect();
    let checkpoint_lines: Vec<usize> = stopped
        .iter()
        .enumerate()
        .filter(|(_, line)| matches!(Event::from_line(line), Ok(Event::Checkpoint { .. })))
        .map(|(at, _)| at)
        .collect();
    assert!(
        segments_of(&stopped).len() >= 2 && checkpoint_lines.len() >= 2,
        "the source run has two segments with checkpoints"
    );
    let all_but_last = &stopped[..stopped.len() - 1];
    let (bytes, valid): (Option<Vec<u8>>, Vec<String>) = match log {
        Log::Missing => (None, Vec::new()),
        Log::Empty => (Some(Vec::new()), Vec::new()),
        Log::OnlyRest => (Some(half(&stopped[0]).into_bytes()), Vec::new()),
        Log::OnlyStart => {
            let first = stopped[..1].to_vec();
            (Some(joined(&first)), first)
        }
        Log::UpToStep => {
            let cut = stopped[..*checkpoint_lines.last().unwrap()].to_vec();
            (Some(joined(&cut)), cut)
        }
        Log::CutAtEnd => (Some(joined(all_but_last)), all_but_last.to_vec()),
        Log::Torn => {
            let mut bytes = joined(all_but_last);
            bytes.extend_from_slice(half(stopped.last().unwrap()).as_bytes());
            (Some(bytes), all_but_last.to_vec())
        }
        Log::BrokenMiddle => {
            let middle = stopped.len() / 2;
            let mut broken = stopped.clone();
            broken[middle] = half(&broken[middle]);
            (Some(joined(&broken)), broken)
        }
        Log::Stopped => (Some(joined(&stopped)), stopped.clone()),
        Log::Finished => {
            let finished: Vec<String> = lines_of(&source.finished)
                .iter()
                .map(|line| renamed(line, run, pin, false))
                .collect();
            (Some(joined(&finished)), finished)
        }
        Log::OldStart => {
            let old: Vec<String> = lines_of(&source.stopped)
                .iter()
                .map(|line| renamed(line, run, pin, true))
                .collect();
            (Some(joined(&old)), old)
        }
        Log::OtherLaterStart | Log::OldLaterStart => {
            let mut starts = 0;
            let later: Vec<String> = stopped
                .iter()
                .map(|line| match Event::from_line(line) {
                    Ok(Event::Started { .. }) => {
                        starts += 1;
                        if starts == 2 {
                            pinned_otherwise(line, log == Log::OldLaterStart)
                        } else {
                            line.clone()
                        }
                    }
                    _ => line.clone(),
                })
                .collect();
            assert_eq!(starts, 2, "the stopped source run has two starts");
            (Some(joined(&later)), later)
        }
    };
    Written {
        bytes,
        segments: segments_of(&valid),
    }
}

/// Copies the folder `from` with everything in it to `to`.
pub fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Every file under `checkpoints/` of the run folder `run`, relative to the run folder.
pub fn checkpoint_files(run: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(folders) = fs::read_dir(run.join("checkpoints")) else {
        return found;
    };
    for folder in folders {
        let folder = folder.unwrap();
        for file in fs::read_dir(folder.path()).unwrap() {
            let file = file.unwrap();
            found.push(format!(
                "checkpoints/{}/{}",
                folder.file_name().to_string_lossy(),
                file.file_name().to_string_lossy()
            ));
        }
    }
    found.sort();
    found
}

/// Makes the run `run` of the project in `project` with the files of `case`; returns the
/// state the table gives it. Holding the lock is left to the caller ([`hold`]).
pub fn make(case: Case, source: &Source, project: &Path, run: &str) -> Expected {
    let folder = project.join("runs").join(run);
    let from = if case.log == Log::Finished {
        &source.finished
    } else {
        &source.stopped
    };
    copy_folder(from, &folder);

    // The record, under the name of the case.
    let mut manifest =
        RunManifest::from_json(&fs::read(folder.join("manifest.json")).unwrap()).unwrap();
    manifest.run_id = run.to_owned();
    // The record the log of the run under its new name is bound to, before a case changes it.
    let pin = manifest.record_fingerprint().unwrap();
    let recipe = Recipe::from_json(&fs::read(folder.join("recipe.json")).unwrap()).unwrap();
    let mut other = recipe.clone();
    other.seed = other.seed.wrapping_add(1);
    match case.recipe {
        RecipeCopy::Missing => fs::remove_file(folder.join("recipe.json")).unwrap(),
        RecipeCopy::Pinned => {}
        RecipeCopy::Other => {
            fs::write(folder.join("recipe.json"), other.to_json().unwrap()).unwrap()
        }
        RecipeCopy::OtherPinned => {
            fs::write(folder.join("recipe.json"), other.to_json().unwrap()).unwrap();
            manifest.recipe_sha256 = other.fingerprint().unwrap();
        }
    }
    fs::write(folder.join("manifest.json"), manifest.to_json().unwrap()).unwrap();
    match case.manifest {
        Manifest::Missing => fs::remove_file(folder.join("manifest.json")).unwrap(),
        Manifest::Broken => fs::write(folder.join("manifest.json"), "{").unwrap(),
        Manifest::Valid => {}
    }

    // The log.
    let log = written(case.log, source, run, &pin);
    match &log.bytes {
        Some(bytes) => fs::write(folder.join("events.jsonl"), bytes).unwrap(),
        None => fs::remove_file(folder.join("events.jsonl")).unwrap(),
    }

    // The checkpoints: first exactly those the log records.
    let recorded: Vec<(u64, String)> = log
        .segments
        .iter()
        .flat_map(|segment| segment.saved.iter().cloned())
        .collect();
    for file in checkpoint_files(&folder) {
        if !recorded.iter().any(|(_, kept)| *kept == file) {
            fs::remove_file(folder.join(&file)).unwrap();
        }
    }
    let some_bytes = b"a checkpoint the log does not record".to_vec();
    let last_segment = log.segments.last();
    let last_folder = last_segment.map_or("part1".to_owned(), |segment| segment.folder.clone());
    let last_step = last_segment.map_or(0, |segment| segment.last);
    let last_start = last_segment.map_or(0, |segment| segment.start);
    let put = |relative: &str| {
        let path = folder.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &some_bytes).unwrap();
    };
    let change = |relative: &str| {
        let path = folder.join(relative);
        let mut bytes = fs::read(&path).unwrap();
        let at = bytes.len() / 2;
        bytes[at] ^= 0x55;
        fs::write(path, bytes).unwrap();
    };
    match case.checkpoints {
        Checkpoints::None => {
            let _ = fs::remove_dir_all(folder.join("checkpoints"));
        }
        Checkpoints::AsRecorded => {}
        Checkpoints::Newer => put(&format!(
            "checkpoints/{last_folder}/step{}.safetensors",
            last_step + 3
        )),
        Checkpoints::UnknownFolder => put("checkpoints/part9/step12.safetensors"),
        Checkpoints::StopLeftover => {
            if !recorded.iter().any(|(step, _)| *step == last_step) {
                put(&format!(
                    "checkpoints/{last_folder}/step{last_step}.safetensors"
                ));
            }
            put(&format!("staging/step{last_step}.safetensors"));
        }
        Checkpoints::EarlierStep => {
            let earlier = last_start + 1;
            if earlier < last_step && !recorded.iter().any(|(step, _)| *step == earlier) {
                put(&format!(
                    "checkpoints/{last_folder}/step{earlier}.safetensors"
                ));
            }
        }
        Checkpoints::LastChanged => {
            if let Some((_, file)) = recorded.last() {
                change(file);
            }
        }
        Checkpoints::LastMissing => {
            if let Some((_, file)) = recorded.last() {
                fs::remove_file(folder.join(file)).unwrap();
            }
        }
        Checkpoints::EarlierChanged => {
            if recorded.len() > 1 {
                change(&recorded[0].1);
            }
        }
    }
    let files_left = !checkpoint_files(&folder).is_empty();
    expected(case, &log, files_left)
}

/// The state of `case` with the log `log`, by the table of the core.
fn expected(case: Case, log: &Written, files_left: bool) -> Expected {
    let held = case.lock == Lock::Held;
    match case.manifest {
        // A folder without a record whose log holds at most the start and no checkpoint
        // holds no run: a job makes its files under its lock, and without the lock its job
        // ended before it made the record. Any other folder without a record lost it.
        Manifest::Missing => {
            let at_most_the_start = matches!(
                case.log,
                Log::Missing | Log::Empty | Log::OnlyRest | Log::OnlyStart
            ) && !files_left;
            return match (at_most_the_start, held) {
                (true, true) => Expected::Running,
                (true, false) => Expected::Unlisted,
                (false, _) => Expected::Damaged,
            };
        }
        Manifest::Broken => return Expected::Damaged,
        Manifest::Valid => {}
    }
    if case.recipe != RecipeCopy::Pinned {
        return Expected::Damaged;
    }
    // The log must hold the history of the run, readable, and every start of it bound to
    // the record of the run.
    if matches!(
        case.log,
        Log::Missing
            | Log::Empty
            | Log::OnlyRest
            | Log::BrokenMiddle
            | Log::OldStart
            | Log::OtherLaterStart
            | Log::OldLaterStart
    ) {
        return Expected::Damaged;
    }
    let recorded: Vec<u64> = log
        .segments
        .iter()
        .flat_map(|segment| segment.saved.iter().map(|(step, _)| *step))
        .collect();
    let last = log.segments.last().expect("a log with a start");
    let proven = match case.checkpoints {
        Checkpoints::AsRecorded | Checkpoints::EarlierChanged => true,
        // The checkpoint the run stands on must be there and unchanged.
        Checkpoints::None | Checkpoints::LastChanged | Checkpoints::LastMissing => {
            recorded.is_empty()
        }
        // Work the log does not hold.
        Checkpoints::Newer | Checkpoints::UnknownFolder => false,
        // A stop between naming the checkpoint of a step the segment made and recording it,
        // unless the log records it: the staging folder is never read.
        Checkpoints::StopLeftover => last.last > last.start || recorded.contains(&last.last),
        // A checkpoint of a step the segment records is no work the log does not hold.
        Checkpoints::EarlierStep => true,
    };
    if !proven {
        return Expected::Damaged;
    }
    let from = recorded.last().copied().unwrap_or(0);
    match case.log {
        Log::Finished => Expected::Finished,
        Log::Stopped => Expected::Cancelled { from },
        _ if held => Expected::Running,
        _ => Expected::Interrupted { from },
    }
}

/// Holds the lock of the run folder `run`, as a job of another program does, until the
/// file is dropped.
pub fn hold(run: &Path) -> fs::File {
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(run.join("run.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    lock
}

/// Every file of the run folder `run` with its bytes, the lock file left out: what must not
/// change when a run is refused.
pub fn snapshot(run: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    collect(run, run, &mut found);
    found.sort();
    found
}

fn collect(root: &Path, folder: &Path, found: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries {
        let entry = entry.unwrap();
        let path = entry.path();
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if entry.file_type().unwrap().is_dir() {
            found.push((format!("{name}/"), Vec::new()));
            collect(root, &path, found);
        } else if name != "run.lock" {
            found.push((name, fs::read(&path).unwrap()));
        }
    }
}

/// A short name of a case for a message.
pub fn named(case: Case) -> String {
    format!(
        "manifest {:?}, recipe {:?}, log {:?}, checkpoints {:?}, lock {:?}",
        case.manifest, case.recipe, case.log, case.checkpoints, case.lock
    )
}
