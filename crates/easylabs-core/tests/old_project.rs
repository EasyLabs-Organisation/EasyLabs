//! Taking a project of the earlier application over, through the core: the samples of every
//! format, names EasyLabs cannot use as they are, a stop and going on, a full drive, a folder
//! that cannot be the new one, and a new project that nobody has approved. The old folder never
//! changes.

mod common;

use common::{Scratch, config, hardware, links, no_worker};
use easylabs_core::{
    Core, CoreError, GraphWrite, NewFolder, NoProject, OldProject, OldProjectError, SplitState,
    old_files::{Migration, MigrationState, Progress, REPORT_FILE, Stage, migration_state},
};
use easylabs_ir::{
    ProjectTrust, SafetyProfile,
    faults::{FileSystem, on_this_thread},
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    fs,
    io::ErrorKind,
    ops::ControlFlow,
    path::{Path, PathBuf},
};

/// The files of the earlier application kept for the tests of the import.
fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../easylabs-legacy-import/tests/data")
}

/// Copies the folder `from` with everything in it to `to`.
fn copy_folder(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            fs::write(&target, fs::read(entry.path()).unwrap()).unwrap();
        }
    }
}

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

/// A core with settings of its own, and the folder `old` with every sample.
struct Lab {
    scratch: Scratch,
    core: Core,
    old: PathBuf,
    before: BTreeMap<PathBuf, Vec<u8>>,
}

impl Lab {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), no_worker()));
        let old = scratch.path("old");
        copy_folder(&samples(), &old);
        let before = files_of(&old);
        Self {
            scratch,
            core,
            old,
            before,
        }
    }

    fn look(&self) -> OldProject {
        self.core
            .look_at_old_project(&self.old, &mut go_on)
            .unwrap()
    }

    /// Checks that the old folder is, byte for byte, what it was.
    fn assert_old_is_untouched(&self) {
        assert!(files_of(&self.old) == self.before, "the old folder changed");
    }
}

fn go_on(_: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// A watch that stops at the first file of `stage`.
fn stop_at(stage: Stage) -> impl FnMut(Progress) -> ControlFlow<()> {
    move |progress| {
        if progress.stage == stage {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }
}

/// How many fields the reports of `migration` list as lost.
fn losses(migration: &Migration) -> usize {
    let reports = migration.files.iter().flat_map(|file| &file.reports);
    reports.map(|report| report.lost.len()).sum()
}

#[test]
fn every_sample_is_taken_over_into_a_project_that_nobody_has_approved() {
    let lab = Lab::new("old-all");
    let old = lab.look();
    assert_eq!(old.survey.files.len(), lab.before.len());
    assert!(old.survey.own_files().count() > 10);
    assert_eq!(old.plan.files, old.survey.files.len());
    let new = lab.scratch.path("deep/new");
    assert_eq!(
        lab.core.check_new_folder(&old, &new).unwrap(),
        NewFolder::Free
    );
    assert!(!new.exists(), "a check makes nothing");

    let taken = lab
        .core
        .take_over_project(&old, &new, " Alt ", &mut go_on)
        .unwrap();
    assert_eq!(taken.migration.survey, old.survey);
    assert!(losses(&taken.migration) > 0);
    assert_eq!(taken.project.file.name, "Alt");
    assert!(!taken.project.graphs.is_empty());
    assert!(!taken.project.recipes.is_empty());
    assert!(!taken.project.datasets.is_empty());
    assert!(new.join(REPORT_FILE).is_file());
    lab.assert_old_is_untouched();

    // Nobody has approved it, so it is open for reading only, also when it is opened again.
    assert_eq!(taken.project.trust, ProjectTrust::ReadOnly);
    assert_eq!(taken.project.effective.profile(), None);
    let opened = lab.core.open_project(&new).unwrap();
    assert_eq!(opened.trust, ProjectTrust::ReadOnly);
    let approved = lab
        .core
        .trust_project(&new, SafetyProfile::Learning)
        .unwrap();
    assert!(approved.effective.profile().is_some());
}

/// Puts files into `old` whose names EasyLabs cannot use as they are, and names them: far too
/// long, alike up to their end, too long only with what the import adds, equal to a name with
/// that, or those of another kind of file.
fn add_names_that_do_not_fit(old: &Path) -> Vec<String> {
    let put = |path: &str, content: &[u8]| {
        let path = old.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    };
    let mut names = Vec::new();
    let deep = format!("{}/{}", "tief".repeat(20), "unten".repeat(16));
    let graph = fs::read(samples().join("algorithmen/Graph_A.json")).unwrap();
    for name in [
        format!("{deep}/Modell_1.json"),
        format!("{deep}/Modell_2.json"),
        format!("{}.json", "x".repeat(200)),
        "Graph.json".to_owned(),
        "Graph.layout.json".to_owned(),
    ] {
        put(&name, &graph);
        names.push(name);
    }
    let pairs = r#"{"schema": "kb-human-preferences-v1", "pairs": [{"prompt": "2 + 2?",
        "chosen": "4", "rejected": "5", "source": "human_manual"}]}"#;
    for name in [
        format!("{deep}/Paare.json"),
        "Paare.json.json".to_owned(),
        "nah_job-pretraining.json".to_owned(),
    ] {
        put(&name, pairs.as_bytes());
        names.push(name);
    }
    for folder in ["nah".to_owned(), "auftrag".repeat(8)] {
        for file in ["job.json", "train.txt", "sft.jsonl", "eval.jsonl"] {
            let content = fs::read(samples().join("job").join(file)).unwrap();
            put(&format!("{folder}/{file}"), &content);
        }
        names.push(format!("{folder}/job.json"));
    }
    names
}

/// What the window shows of a project are the lists of the core. Each new file is in one of
/// them, none is damaged, and what can be changed can be saved in the strictest profile,
/// whatever the old files were called.
#[test]
fn everything_taken_over_is_listed_and_can_be_saved_in_the_strictest_profile() {
    let mut lab = Lab::new("old-names");
    let names = add_names_that_do_not_fit(&lab.old);
    lab.before = files_of(&lab.old);
    let old = lab.look();
    let new = lab.scratch.path("new");
    let taken = lab
        .core
        .take_over_project(&old, &new, "Alt", &mut go_on)
        .unwrap();
    let files = &taken.migration.files;
    for name in &names {
        let file = files.iter().find(|file| file.path == *name).unwrap();
        assert!(file.problems.is_empty(), "{name}: {:?}", file.problems);
        let shown = |path: &String| path.starts_with("graphs/") || path.starts_with("data/");
        assert!(file.made.iter().any(shown), "{name}: {:?}", file.made);
    }

    let project = lab
        .core
        .trust_project(&new, SafetyProfile::Learning)
        .unwrap();
    let made_in = |folder: &str| -> BTreeSet<String> {
        let made = files.iter().flat_map(|file| &file.made);
        made.filter(|path| Path::new(path).parent() == Some(Path::new(folder)))
            .cloned()
            .collect()
    };
    let strictest = SafetyProfile::Learning.limits(&hardware());
    let longest = strictest.graph.max_identifier_bytes + ".json".len();
    for (folder, listed) in [
        ("graphs", &project.graphs),
        ("recipes", &project.recipes),
        ("data", &project.datasets),
    ] {
        assert!(!listed.is_empty(), "{folder}");
        assert_eq!(BTreeSet::from_iter(listed.clone()), made_in(folder));
        for path in listed {
            assert!(path.len() <= folder.len() + 1 + longest, "{path}");
        }
    }

    for path in &project.graphs {
        let graph = lab.core.load_graph(&project, path).unwrap();
        lab.core
            .save_graph(&project, path, &graph, GraphWrite::Replace)
            .unwrap_or_else(|error| panic!("{path}: {error}"));
    }
    for path in &project.recipes {
        let recipe = lab.core.load_recipe(&project, path).unwrap();
        assert!(project.graphs.contains(&recipe.graph), "{path}");
        assert!(project.datasets.contains(&recipe.data), "{path}");
    }
    let datasets = lab.core.datasets(&project).unwrap();
    let found: BTreeSet<String> = datasets.iter().map(|state| state.file.clone()).collect();
    assert_eq!(found, made_in("data"));
    for state in &datasets {
        let mut splits = state.splits.iter();
        let whole = splits.all(|(_, split)| *split == SplitState::Verified);
        let fault = state.manifest.is_err() || state.problem.is_some();
        assert!(whole && !fault && !state.splits.is_empty(), "{state:?}");
    }
    // An old run is no run of EasyLabs: the course of its loss is a file beside the copies.
    assert!(!made_in("legacy-import/traces").is_empty());
    let runs = lab.core.runs(&project).unwrap();
    assert!(runs.is_empty(), "{runs:?}");

    // A further attempt finds the same names.
    let again = lab.scratch.path("again");
    let again = lab
        .core
        .take_over_project(&old, &again, "Alt", &mut go_on)
        .unwrap();
    assert_eq!(again.migration.written, taken.migration.written);
    lab.assert_old_is_untouched();
}

#[test]
fn an_approval_of_what_was_there_before_does_not_count_for_the_new_project() {
    let lab = Lab::new("old-approved");
    let new = lab.scratch.path("new");
    lab.core.create_project(&new, "mine", "tiny-mlp").unwrap();
    let beside = lab.scratch.path("beside");
    lab.core
        .create_project(&beside, "mine", "tiny-mlp")
        .unwrap();
    fs::remove_dir_all(&new).unwrap();
    let taken = lab
        .core
        .take_over_project(&lab.look(), &new, "", &mut go_on)
        .unwrap();
    assert_eq!(taken.project.file.name, "new", "named after its folder");
    assert_eq!(taken.project.trust, ProjectTrust::ReadOnly);
    // What was decided about other folders stays.
    let beside = lab.core.open_project(&beside).unwrap();
    assert!(beside.effective.profile().is_some());
}

/// Agents were let into the project that used to be there, not into this one.
#[test]
fn a_project_in_the_place_of_one_opened_to_agents_is_closed_to_them() {
    let lab = Lab::new("old-agents");
    let new = lab.scratch.path("new");
    let first = lab.core.create_project(&new, "mine", "tiny-mlp").unwrap();
    lab.core.open_to_agents(&first, &BTreeSet::new()).unwrap();
    fs::remove_dir_all(&new).unwrap();
    lab.core
        .take_over_project(&lab.look(), &new, "", &mut go_on)
        .unwrap();
    let approved = lab
        .core
        .trust_project(&new, SafetyProfile::Learning)
        .unwrap();
    assert_eq!(lab.core.agent_releases(&approved).unwrap(), None);
}

/// Checks that `new` holds a stopped take-over of `lab` that opens as no project, and that
/// the same call finishes it.
fn assert_goes_on(lab: &Lab, old: &OldProject, new: &Path) {
    assert_eq!(migration_state(new), Ok(MigrationState::Incomplete));
    let refused = lab.core.open_project(new).unwrap_err();
    assert_eq!(refused.code(), "EL-CORE-002");
    assert_eq!(lab.core.why_no_project(new), NoProject::Unfinished);
    assert_eq!(
        lab.core.check_new_folder(old, new).unwrap(),
        NewFolder::Unfinished
    );
    lab.assert_old_is_untouched();
    let taken = lab
        .core
        .take_over_project(old, new, "Alt", &mut go_on)
        .unwrap();
    let whole = lab.scratch.path("whole");
    let once = lab
        .core
        .take_over_project(old, &whole, "Alt", &mut go_on)
        .unwrap();
    assert_eq!(taken.migration, once.migration);
    assert!(files_of(new) == files_of(&whole), "the same project");
    lab.assert_old_is_untouched();
}

#[test]
fn a_stopped_take_over_stays_and_goes_on() {
    for stage in [Stage::Copy, Stage::Convert, Stage::Finish] {
        let lab = Lab::new("old-stop");
        let old = lab.look();
        let new = lab.scratch.path("new");
        let error = lab
            .core
            .take_over_project(&old, &new, "Alt", &mut stop_at(stage))
            .unwrap_err();
        assert_eq!(error.code(), "EL-LEGACY-016", "{error}");
        assert_goes_on(&lab, &old, &new);
    }
}

#[test]
fn a_take_over_stopped_before_it_wrote_leaves_no_folder() {
    let lab = Lab::new("old-early");
    let old = lab.look();
    let new = lab.scratch.path("deep/new");
    let mut stop = stop_at(Stage::Survey);
    let error = lab
        .core
        .take_over_project(&old, &new, "", &mut stop)
        .unwrap_err();
    assert_eq!(error.code(), "EL-LEGACY-016", "{error}");
    assert!(!lab.scratch.path("deep").exists());
    // An empty folder of the user stays.
    let empty = lab.scratch.path("empty");
    fs::create_dir(&empty).unwrap();
    lab.core
        .take_over_project(&old, &empty, "", &mut stop)
        .unwrap_err();
    assert!(empty.is_dir());
    lab.assert_old_is_untouched();
}

#[test]
fn a_full_drive_stops_the_take_over_and_it_goes_on_later() {
    let lab = Lab::new("old-full");
    let old = lab.look();
    let new = lab.scratch.path("new");
    let left = Cell::new(6);
    let drive = FileSystem {
        link: Box::new(move |from, to| {
            left.set(left.get() - 1);
            if left.get() < 0 {
                return Err(ErrorKind::StorageFull.into());
            }
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let error = on_this_thread(drive, || {
        lab.core
            .take_over_project(&old, &new, "Alt", &mut go_on)
            .unwrap_err()
    });
    assert_eq!(error.code(), "EL-LEGACY-017", "{error}");
    assert_goes_on(&lab, &old, &new);
}

#[test]
fn a_folder_that_holds_something_else_or_lies_in_the_old_one_is_refused() {
    let lab = Lab::new("old-target");
    let old = lab.look();
    let taken = lab.scratch.path("taken");
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join("letter.txt"), "mine").unwrap();
    let refused = |new: &Path| {
        let checked = lab.core.check_new_folder(&old, new).unwrap_err();
        let tried = lab
            .core
            .take_over_project(&old, new, "", &mut go_on)
            .unwrap_err();
        assert_eq!(tried, checked);
        checked.code().to_owned()
    };
    assert_eq!(refused(&taken), "EL-CORE-003");
    assert_eq!(files_of(&taken).len(), 1, "nothing is written there");
    assert_eq!(refused(&lab.old), "EL-LEGACY-010");
    assert_eq!(refused(&lab.old.join("inside/new")), "EL-LEGACY-010");
    assert!(!lab.old.join("inside").exists());
    assert_eq!(refused(&lab.scratch.root), "EL-LEGACY-010");
    // A finished take-over is a project like any other.
    let done = lab.scratch.path("done");
    lab.core
        .take_over_project(&old, &done, "", &mut go_on)
        .unwrap();
    assert_eq!(refused(&done), "EL-CORE-003");
    lab.assert_old_is_untouched();
}

/// The import names no place of this machine. So the core says which place it is that the user
/// chose and that is no folder.
#[test]
fn a_file_given_as_the_new_folder_is_refused_by_its_path() {
    let lab = Lab::new("old-into-file");
    let old = lab.look();
    let file = lab.scratch.path("letter.txt");
    fs::write(&file, "mine").unwrap();
    let checked = lab.core.check_new_folder(&old, &file).unwrap_err();
    assert_eq!(checked.code(), "EL-CORE-001", "{checked}");
    assert!(checked.to_string().contains("letter.txt"), "{checked}");
    let tried = lab
        .core
        .take_over_project(&old, &file, "", &mut go_on)
        .unwrap_err();
    assert_eq!(tried, checked);
    assert_eq!(fs::read(&file).unwrap(), b"mine");
}

#[test]
fn a_new_folder_below_a_file_cannot_be_made_and_the_file_stays() {
    let lab = Lab::new("old-below-file");
    let old = lab.look();
    let file = lab.scratch.path("letter.txt");
    fs::write(&file, "mine").unwrap();
    let new = file.join("new");
    assert_eq!(
        lab.core.check_new_folder(&old, &new).unwrap(),
        NewFolder::Free
    );
    let tried = lab
        .core
        .take_over_project(&old, &new, "", &mut go_on)
        .unwrap_err();
    assert_eq!(tried.code(), "EL-CORE-001", "{tried}");
    assert_eq!(fs::read(&file).unwrap(), b"mine");
    lab.assert_old_is_untouched();
}

/// The report may hold private texts, so a user may delete it alone. What is left is a project
/// in use and no take-over that stopped: going on there would clear the project away.
#[test]
fn a_project_whose_report_was_deleted_is_not_taken_for_a_stopped_take_over() {
    let lab = Lab::new("old-no-report");
    let old = lab.look();
    let new = lab.scratch.path("new");
    lab.core
        .take_over_project(&old, &new, "Alt", &mut go_on)
        .unwrap();
    fs::remove_file(new.join(REPORT_FILE)).unwrap();
    let before = files_of(&new);
    let checked = lab.core.check_new_folder(&old, &new).unwrap_err();
    assert_eq!(checked.code(), "EL-CORE-003", "{checked}");
    let tried = lab
        .core
        .take_over_project(&old, &new, "", &mut go_on)
        .unwrap_err();
    assert_eq!(tried.code(), "EL-CORE-003", "{tried}");
    assert!(files_of(&new) == before, "the project stays as it is");
    lab.core.open_project(&new).unwrap();
}

/// Going on clears away only what the stopped attempt wrote. A file that is not from it would
/// stay among the files of the new project, so the user is told of it first.
#[test]
fn a_stopped_take_over_with_a_file_of_the_user_beside_it_is_refused_and_nothing_goes() {
    let lab = Lab::new("old-half-foreign");
    let old = lab.look();
    let new = lab.scratch.path("new");
    let mut stop = stop_at(Stage::Convert);
    lab.core
        .take_over_project(&old, &new, "Alt", &mut stop)
        .unwrap_err();
    for path in ["letter.txt", "legacy-import/temp/letter.txt"] {
        fs::write(new.join(path), "mine").unwrap();
        let before = files_of(&new);
        let checked = lab.core.check_new_folder(&old, &new).unwrap_err();
        assert_eq!(checked.code(), "EL-LEGACY-018", "{checked}");
        assert!(checked.to_string().contains(path), "{checked}");
        let tried = lab
            .core
            .take_over_project(&old, &new, "Alt", &mut go_on)
            .unwrap_err();
        assert_eq!(tried, checked);
        assert!(files_of(&new) == before, "nothing is removed");
        fs::remove_file(new.join(path)).unwrap();
    }
    assert_goes_on(&lab, &old, &new);

    // A folder that only has the name of the one the import uses is no stopped take-over.
    let other = lab.scratch.path("other");
    fs::create_dir_all(other.join("legacy-import")).unwrap();
    fs::write(other.join("legacy-import/letter.txt"), "mine").unwrap();
    let error = lab.core.check_new_folder(&old, &other).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-003", "{error}");
    assert_eq!(lab.core.why_no_project(&other), NoProject::Unknown);
}

#[test]
fn a_project_taken_over_that_does_not_open_is_said_to_be_finished() {
    let lab = Lab::new("old-not-opened");
    let old = lab.look();
    let new = lab.scratch.path("new");
    let trust = lab.scratch.path("settings").join("trust.json");
    // Another program damages the settings while the last step runs, so only the opening
    // after it, which reads them, fails.
    let mut damage = |progress: Progress| {
        if progress.stage == Stage::Finish {
            fs::create_dir_all(trust.parent().unwrap()).unwrap();
            fs::write(&trust, "no settings").unwrap();
        }
        ControlFlow::Continue(())
    };
    let error = lab
        .core
        .take_over_project(&old, &new, "", &mut damage)
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-175", "{error}");
    let message = error.to_string();
    assert!(message.contains("taken over completely"), "{message}");
    assert_eq!(migration_state(&new), Ok(MigrationState::Complete));
    // The whole project is there: it opens once the settings can be read again.
    fs::remove_file(&trust).unwrap();
    lab.core.open_project(&new).unwrap();
    lab.assert_old_is_untouched();
}

#[test]
fn a_folder_a_project_is_being_taken_over_into_says_so() {
    let lab = Lab::new("old-running");
    let old = lab.look();
    let new = lab.scratch.path("new");
    let mut asked = 0;
    // Asked from inside the take-over: it still runs, and holds its lock.
    let mut ask = |progress: Progress| {
        if progress.stage == Stage::Convert && asked == 0 {
            asked += 1;
            assert_eq!(lab.core.why_no_project(&new), NoProject::Running);
            let looked = lab.core.look_at_old_project(&new, &mut go_on).unwrap_err();
            assert_eq!(looked.code(), "EL-LEGACY-015", "{looked}");
            let checked = lab.core.check_new_folder(&old, &new).unwrap_err();
            assert_eq!(checked.code(), "EL-LEGACY-015", "{checked}");
            assert!(checked.to_string().contains("another window"), "{checked}");
        }
        ControlFlow::Continue(())
    };
    lab.core
        .take_over_project(&old, &new, "", &mut ask)
        .unwrap();
    assert_eq!(asked, 1);
}

#[test]
fn a_folder_that_is_no_old_project_says_what_it_is() {
    let lab = Lab::new("old-other");
    let assert_is = |folder: &Path, code: &str, what: NoProject| {
        let error = lab
            .core
            .look_at_old_project(folder, &mut go_on)
            .unwrap_err();
        assert!(matches!(error, CoreError::OldProject(_)), "{error}");
        assert_eq!(error.code(), code, "{error}");
        assert_eq!(lab.core.why_no_project(folder), what);
    };
    let other = lab.scratch.path("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("config.json"), r#"{"model_type": "llama"}"#).unwrap();
    assert_is(&other, "EL-CORE-171", NoProject::Unknown);
    let missing = lab.scratch.path("missing");
    assert_is(&missing, "EL-LEGACY-001", NoProject::Unknown);
    assert_eq!(lab.core.why_no_project(&lab.old), NoProject::OldProject);

    // The new folder holds copies of the old files, but it is not the old one.
    let new = lab.scratch.path("new");
    let old = lab.look();
    let mut stop = stop_at(Stage::Convert);
    lab.core
        .take_over_project(&old, &new, "", &mut stop)
        .unwrap_err();
    assert_is(&new, "EL-CORE-174", NoProject::Unfinished);
    lab.core
        .take_over_project(&old, &new, "", &mut go_on)
        .unwrap();
    let error = lab.core.look_at_old_project(&new, &mut go_on).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-173", "{error}");
}

/// The old folder may lie where nothing can be written, such as on a disc or a stick with a
/// lock. Every file of it is marked so here, and nothing is written beside them.
#[test]
fn an_old_folder_that_can_only_be_read_is_taken_over() {
    let lab = Lab::new("old-read-only");
    let lock = |locked: bool| {
        for file in lab.before.keys() {
            let path = lab.old.join(file);
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_readonly(locked);
            fs::set_permissions(&path, permissions).unwrap();
        }
    };
    lock(true);
    let new = lab.scratch.path("new");
    let taken = lab
        .core
        .take_over_project(&lab.look(), &new, "", &mut go_on);
    // Removed again when the test ends, also where the mark hinders that.
    lock(false);
    let taken = taken.unwrap();
    assert!(!taken.project.graphs.is_empty());
    lab.assert_old_is_untouched();
    // The copies are files of the new project and may be changed.
    for file in files_of(&new).keys() {
        let permissions = fs::metadata(new.join(file)).unwrap().permissions();
        assert!(!permissions.readonly(), "{}", file.display());
    }
}

#[test]
fn a_link_in_a_foreign_old_folder_leads_nowhere() {
    let lab = Lab::new("old-foreign");
    let private = lab.scratch.path("private");
    fs::create_dir(&private).unwrap();
    fs::write(private.join("job.json"), r#"{"schema": "kb-secret"}"#).unwrap();
    links::link_folder(&lab.old.join("link"), &private);
    let old = lab.look();
    let skipped: Vec<&str> = old
        .survey
        .skipped
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(skipped, ["link"]);
    let new = lab.scratch.path("new");
    let taken = lab
        .core
        .take_over_project(&old, &new, "", &mut go_on)
        .unwrap();
    assert!(
        taken
            .migration
            .files
            .iter()
            .all(|file| !file.path.starts_with("link"))
    );
    let copied = files_of(&new).into_values().any(|bytes| {
        let text = String::from_utf8_lossy(&bytes);
        text.contains("kb-secret")
    });
    assert!(!copied, "what the link points to stays where it is");
}

#[test]
fn a_name_that_no_project_can_have_is_refused_before_anything_is_written() {
    let lab = Lab::new("old-name");
    let new = lab.scratch.path("new");
    let name = "a".repeat(100_000);
    let error = lab
        .core
        .take_over_project(&lab.look(), &new, &name, &mut go_on)
        .unwrap_err();
    assert!(matches!(error, CoreError::Format(_)), "{error}");
    assert!(!new.exists());
    let refused = OldProjectError::NotEnoughRoom { needed: 2, free: 1 };
    assert_eq!(refused.code(), "EL-CORE-172");
}
