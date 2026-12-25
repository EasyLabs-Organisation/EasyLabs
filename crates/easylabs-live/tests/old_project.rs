//! Taking a project of the earlier application over, as the window asks for it: with the
//! samples of every format, a stop part way, a full drive, and a new project that nobody has
//! approved.

mod common;

use common::{Scratch, live};
use easylabs_ir::{
    SafetyProfile,
    faults::{FileSystem, on_this_thread},
};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    Core, NewFolder, NoProject, OldProject, REPORT_FILE, SplitIntegrity, TaskContext, WbError,
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// Every file under `folder`, by path, with its content.
fn files_of(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let inside = path.strip_prefix(folder).unwrap().to_owned();
                files.insert(inside, fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// A core and the folder `old` with every sample of the earlier application.
struct Lab {
    scratch: Scratch,
    core: LiveCore,
    old: PathBuf,
    before: BTreeMap<PathBuf, Vec<u8>>,
}

impl Lab {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = live(&scratch.path("home"));
        let old = scratch.path("old");
        let samples =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-legacy-import/tests/data");
        let before = files_of(&samples);
        for (file, bytes) in &before {
            let path = old.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        Self {
            scratch,
            core,
            old,
            before,
        }
    }

    fn look(&self) -> OldProject {
        self.core
            .look_at_old_project(&self.old, &TaskContext::detached())
            .unwrap()
    }

    /// Checks that `new` holds a stopped take-over, and that the same call finishes it.
    fn assert_goes_on(&self, old: &OldProject, new: &Path) {
        assert_eq!(
            self.core.check_new_folder(old, new),
            Ok(NewFolder::Unfinished)
        );
        assert_eq!(self.core.open_project(new).unwrap_err().code, "EL-CORE-002");
        assert_eq!(self.core.why_no_project(new), Ok(NoProject::Unfinished));
        self.core
            .take_over_project(old, new, "Alt", &TaskContext::detached())
            .unwrap();
        let whole = self.scratch.path("whole");
        self.core
            .take_over_project(old, &whole, "Alt", &TaskContext::detached())
            .unwrap();
        assert!(files_of(new) == files_of(&whole), "the same project");
        assert!(files_of(&self.old) == self.before, "the old folder changed");
    }
}

#[test]
fn every_sample_becomes_a_project_the_worker_checks_once_it_is_approved() {
    let lab = Lab::new("old-all");
    let task = &TaskContext::detached();
    assert_eq!(lab.core.why_no_project(&lab.old), Ok(NoProject::OldProject));
    let old = lab.look();
    assert_eq!(old.survey.files.len(), lab.before.len());
    let new = lab.scratch.path("new");
    assert_eq!(lab.core.check_new_folder(&old, &new), Ok(NewFolder::Free));
    let taken = lab.core.take_over_project(&old, &new, "Alt", task).unwrap();
    assert_eq!(taken.project.file.name, "Alt");
    assert_eq!(taken.migration.files.len(), lab.before.len());
    assert!(new.join(REPORT_FILE).is_file());
    assert!(files_of(&lab.old) == lab.before, "the old folder changed");

    // Nobody has approved it: it opens for reading only, and nothing of it is computed.
    assert_eq!(taken.project.profile.profile(), None);
    let opened = lab.core.open_project(&new).unwrap();
    assert_eq!(opened, taken.project);
    let recipe = lab.core.load_recipe(&opened, &opened.recipes[0]).unwrap();
    let refused = lab.core.start_run(&opened, &recipe, false).unwrap_err();
    assert_eq!(refused.code, "EL-IR-321", "{refused}");

    let approved = lab
        .core
        .trust_project(&new, SafetyProfile::Learning)
        .unwrap();
    let datasets = lab.core.datasets(&approved, task).unwrap();
    assert!(!datasets.is_empty());
    for (name, state) in datasets.iter().flat_map(|dataset| &dataset.splits) {
        assert_eq!(state, &SplitIntegrity::Verified, "{name}");
    }
    // The worker answers for every graph; blocks EasyLabs does not have are its problems.
    for path in &approved.graphs {
        let graph = lab.core.load_graph(&approved, path).unwrap();
        let check = lab.core.check_graph(&approved, &graph, None, task).unwrap();
        let runs = check.parameter_count.is_some();
        assert_eq!(check.problems.is_empty(), runs, "{path}");
    }
}

/// Counts the files that get their name and lets `then` decide from the `after`th on.
fn after(after: i32, then: impl Fn(&Path, &Path) -> io::Result<()> + 'static) -> FileSystem {
    let left = Cell::new(after);
    FileSystem {
        link: Box::new(move |from, to| {
            left.set(left.get() - 1);
            if left.get() < 0 {
                return then(from, to);
            }
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    }
}

#[test]
fn a_cancel_part_way_leaves_a_folder_that_goes_on() {
    let lab = Lab::new("old-cancel");
    let old = lab.look();
    let new = lab.scratch.path("new");
    let task = TaskContext::detached();
    let cancels = task.clone();
    let cancel = after(5, move |from, to| {
        cancels.cancel();
        fs::hard_link(from, to)
    });
    let failure = on_this_thread(cancel, || {
        lab.core
            .take_over_project(&old, &new, "Alt", &task)
            .unwrap_err()
    });
    assert!(failure.is_cancelled(), "{failure}");
    lab.assert_goes_on(&old, &new);
}

#[test]
fn a_cancel_before_anything_was_written_leaves_nothing() {
    let lab = Lab::new("old-early");
    let old = lab.look();
    let task = TaskContext::detached();
    task.cancel();
    let new = lab.scratch.path("new");
    let failure = lab
        .core
        .take_over_project(&old, &new, "Alt", &task)
        .unwrap_err();
    assert_eq!(failure, WbError::Cancelled.into());
    assert!(!new.exists());
    let failure = lab.core.look_at_old_project(&lab.old, &task).unwrap_err();
    assert_eq!(failure, WbError::Cancelled.into());
}

#[test]
fn a_full_drive_says_so_and_the_take_over_goes_on_later() {
    let lab = Lab::new("old-full");
    let old = lab.look();
    let new = lab.scratch.path("new");
    let full = after(6, |_, _| Err(ErrorKind::StorageFull.into()));
    let failure = on_this_thread(full, || {
        lab.core
            .take_over_project(&old, &new, "Alt", &TaskContext::detached())
            .unwrap_err()
    });
    assert_eq!(failure.code, "EL-LEGACY-017", "{failure}");
    lab.assert_goes_on(&old, &new);
}

/// A failure names a folder the user chose by its last part, never by where it is.
#[test]
fn a_refused_folder_is_named_by_its_last_part() {
    let lab = Lab::new("old-refused");
    let old = lab.look();
    let task = &TaskContext::detached();
    let taken = lab.scratch.path("taken");
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join("letter.txt"), "mine").unwrap();
    let failures = [
        (
            "EL-CORE-003",
            lab.core.check_new_folder(&old, &taken).unwrap_err(),
        ),
        (
            "EL-CORE-171",
            lab.core.look_at_old_project(&taken, task).unwrap_err(),
        ),
        (
            "EL-LEGACY-010",
            lab.core
                .check_new_folder(&old, &lab.old.join("inside"))
                .unwrap_err(),
        ),
    ];
    let above = lab.scratch.path("").display().to_string();
    for (code, failure) in failures {
        assert_eq!(failure.code, code, "{failure}");
        assert!(!failure.message.contains(&above), "{failure}");
    }
    assert_eq!(lab.core.why_no_project(&taken), Ok(NoProject::Unknown));
    assert_eq!(files_of(&taken).len(), 1);
}
