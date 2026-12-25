//! Removing a run from a project: only what belongs to a run goes, no link is followed, and what
//! an earlier removal left is cleared away. Real runs need a worker and are tested in
//! `fake_worker/run_removal.rs`.

mod common;

use common::{Scratch, config, links, no_worker};
use easylabs_core::{Core, CoreError, Project, RunRemoval, RunUse};
use easylabs_ir::{
    JsonFile as _, Recipe, StartWeights,
    faults::{FileSystem, on_this_thread},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Barrier,
    thread,
};

/// Every kind of file a run can have, by its path in the folder of the run.
const EVERY_FILE: &[&str] = &[
    "run.lock",
    "recipe.json",
    "graph.json",
    "dataset.json",
    "manifest.json",
    "events.jsonl",
    "events.torn-1.jsonl",
    "events.torn-12.jsonl",
    "remote.unreadable-1.json",
    ".manifest.json.4711.3.tmp",
    "blocks/my.relu.toml",
    "blocks/my_gelu.block.json",
    "blocks/my_gelu.formula",
    "blocks/my_script.rhai",
    "checkpoints/part1/step10.safetensors",
    "checkpoints/part1/step20.safetensors",
    "checkpoints/part12/step30.safetensors",
    "checkpoints/part1/.step20.safetensors.4711.4.tmp",
    "files/part1/preference-reference.safetensors",
    "files/part12/adapter.safetensors",
    "remote/part1.order.json",
    "remote/part1.jsonl",
    "remote/part1.damaged.jsonl",
    "remote/part1.whole-2.jsonl",
    "remote/part1.engine.json",
    "staging/step30.safetensors",
    "staging/.step30.safetensors.4711.5.tmp",
    "staging/step30.safetensors.part",
    "staging/step30.safetensors.part.id",
    "staging/adapter.safetensors",
];

struct Lab {
    scratch: Scratch,
    core: Core,
    project: Project,
}

impl Lab {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), no_worker()));
        let project = core
            .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
            .unwrap();
        fs::create_dir_all(project.folder.join("runs")).unwrap();
        Self {
            scratch,
            core,
            project,
        }
    }

    fn runs(&self) -> PathBuf {
        self.project.folder.join("runs")
    }

    fn run(&self, name: &str) -> PathBuf {
        self.runs().join(name)
    }

    /// The folder of the run `name` with `files`, each of ten bytes.
    fn make(&self, name: &str, files: &[&str]) -> PathBuf {
        let run = self.run(name);
        fs::create_dir_all(&run).unwrap();
        for file in files {
            put(&run.join(file));
        }
        run
    }

    fn remove(&self, name: &str) -> Result<RunRemoval, CoreError> {
        self.core.remove_run(&self.project, name)
    }

    fn uses(&self, names: &[&str]) -> Result<RunUse, CoreError> {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        self.core.run_use(&self.project, &names, &|| false)
    }

    /// The names in the folder of the runs, sorted.
    fn names(&self) -> Vec<String> {
        names_in(&self.runs())
    }

    /// Writes the recipe `name`, a copy of the one of the template that starts from `run`.
    fn recipe(&mut self, name: &str, run: Option<&str>) {
        let recipe = self
            .core
            .load_recipe(&self.project, "recipes/default.json")
            .unwrap();
        let recipe = Recipe {
            start: run.map(|run| StartWeights::Run {
                run: run.to_owned(),
                step: None,
            }),
            ..recipe
        };
        let file = self.project.folder.join("recipes").join(name);
        fs::write(file, recipe.to_json().unwrap()).unwrap();
        self.project = self.core.open_project(&self.project.folder).unwrap();
    }
}

/// Writes ten bytes to `path`, and makes the folders it lies in.
fn put(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"ten bytes.").unwrap();
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// `result` was refused with `code`; its message.
#[track_caller]
fn refused<T: std::fmt::Debug>(result: Result<T, CoreError>, code: &str) -> String {
    match result {
        Ok(done) => panic!("it was not refused: {done:?}"),
        Err(error) => {
            assert_eq!(error.code(), code, "{error}");
            error.to_string()
        }
    }
}

/// Protects `path` against changes, or takes the protection away again.
fn protect(path: &Path, protected: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(protected);
    fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn a_run_goes_with_every_file_it_can_have_and_nothing_else_goes() {
    let lab = Lab::new("run-removal-files");
    lab.make("run-1", EVERY_FILE);
    fs::create_dir_all(lab.run("run-1").join("checkpoints/part13")).unwrap();
    let other = lab.make("run-2", &["manifest.json", "notes.txt"]);
    let before = names_in(&lab.project.folder);

    let bytes = 10 * EVERY_FILE.len() as u64;
    let expected = RunUse {
        bytes,
        ..RunUse::default()
    };
    assert_eq!(lab.uses(&["run-1"]).unwrap(), expected);
    let removal = lab.remove("run-1").unwrap();
    assert_eq!(
        removal,
        RunRemoval {
            bytes,
            left: Vec::new(),
            used: expected,
        }
    );
    assert_eq!(lab.names(), ["run-2"]);
    assert_eq!(names_in(&other), ["manifest.json", "notes.txt"]);
    assert_eq!(names_in(&lab.project.folder), before);
    assert!(lab.project.folder.join("graphs/main.json").is_file());

    // It is not there any more, so there is nothing to remove.
    refused(lab.remove("run-1"), "EL-CORE-006");
}

#[test]
fn a_folder_without_any_file_goes_too() {
    let lab = Lab::new("run-removal-empty");
    lab.make("run-1", &[]);
    let removal = lab.remove("run-1").unwrap();
    assert_eq!((removal.bytes, removal.left), (0, Vec::new()));
    assert!(lab.names().is_empty());
}

#[test]
fn what_does_not_belong_to_a_run_keeps_the_whole_run_and_is_named() {
    let lab = Lab::new("run-removal-foreign");
    let itself = "";
    // The file, and what is named for it if that is not the file itself: the first folder on the
    // way to it that a run does not have.
    for (file, folder) in [
        ("notes.txt", itself),
        ("manifest.json.bak", itself),
        ("Recipe.json", itself),
        ("events.torn-.jsonl", itself),
        ("events.torn-1a.jsonl", itself),
        (".manifest.json.4711.3.tmp.kept", itself),
        (".notes.txt.4711.3.tmp", itself),
        ("blocks/my notes.toml", itself),
        ("blocks/more/my.relu.toml", "blocks/more"),
        ("checkpoints/step10.safetensors", itself),
        ("checkpoints/part1/best.safetensors", itself),
        (
            "checkpoints/part01/step10.safetensors",
            "checkpoints/part01",
        ),
        (
            "checkpoints/part1/more/step10.safetensors",
            "checkpoints/part1/more",
        ),
        ("files/part1/step10.safetensors", itself),
        ("files/part1/adapter.safetensors.bak", itself),
        ("remote/part1.txt", itself),
        ("remote/notes.json", itself),
        ("staging/plan.txt", itself),
        ("more/manifest.json", "more"),
    ] {
        let run = lab.make("run-1", &["manifest.json", "events.jsonl", file]);
        let before = names_in(&run);
        let named = if folder.is_empty() { file } else { folder };
        let named = format!("\"runs/run-1/{named}\"");
        let said = refused(lab.uses(&["run-1"]), "EL-CORE-193");
        assert!(said.contains(&named), "{file}: {said}");
        let said = refused(lab.remove("run-1"), "EL-CORE-193");
        assert!(said.contains(&named), "{file}: {said}");
        assert_eq!(names_in(&run), before, "{file}");
        assert!(run.join(file).is_file(), "{file}");
        fs::remove_dir_all(&run).unwrap();
    }
}

#[test]
fn a_folder_in_the_place_of_a_file_and_a_file_in_the_place_of_a_folder_are_not_of_a_run() {
    let lab = Lab::new("run-removal-kinds");
    for (name, inside) in [
        ("folder", "manifest.json/notes.txt"),
        ("file", "checkpoints"),
    ] {
        let run = lab.make(name, &[inside]);
        refused(lab.remove(name), "EL-CORE-193");
        assert!(run.join(inside).is_file(), "{name}");
    }
}

/// Finder, Explorer and drives without room for the extra data of macOS put files of their own
/// into every folder somebody opens. They hold no work, and nobody sees them.
#[test]
fn what_the_system_puts_into_a_folder_keeps_no_run() {
    let lab = Lab::new("run-removal-system");
    lab.make(
        "run-1",
        &[
            "manifest.json",
            "._manifest.json",
            ".DS_Store",
            "Thumbs.db",
            "desktop.ini",
            "checkpoints/.DS_Store",
            "checkpoints/part1/.DS_Store",
            "checkpoints/part1/._step10.safetensors",
        ],
    );
    let removal = lab.remove("run-1").unwrap();
    assert_eq!((removal.bytes, removal.left), (80, Vec::new()));
    assert!(lab.names().is_empty());
}

#[test]
fn a_link_in_a_run_is_not_followed_and_keeps_the_run() {
    let lab = Lab::new("run-removal-link");
    let outside = lab.scratch.path("outside");
    put(&outside.join("part1/step10.safetensors"));
    put(&outside.join("step10.safetensors"));
    for link in ["checkpoints", "checkpoints/part1", "staging", "more"] {
        let run = lab.make("run-1", &["manifest.json"]);
        fs::create_dir_all(run.join(link).parent().unwrap()).unwrap();
        links::link_folder(&run.join(link), &outside);
        let said = refused(lab.remove("run-1"), "EL-CORE-193");
        assert!(said.contains(&format!("runs/run-1/{link}")), "{said}");
        assert!(run.join("manifest.json").is_file(), "{link}");
        assert!(links::is_link(&run.join(link)), "{link}");
        assert!(outside.join("part1/step10.safetensors").is_file());
        assert!(outside.join("step10.safetensors").is_file());
        links::remove_link(&run.join(link));
        fs::remove_dir_all(&run).unwrap();
    }
}

#[test]
fn a_link_in_the_place_of_a_run_or_of_all_runs_is_refused() {
    let lab = Lab::new("run-removal-link-run");
    let outside = lab.scratch.path("outside");
    put(&outside.join("manifest.json"));
    put(&outside.join("run-2/manifest.json"));
    links::link_folder(&lab.run("run-1"), &outside);
    refused(lab.remove("run-1"), "EL-IR-303");
    assert!(outside.join("manifest.json").is_file());
    links::remove_link(&lab.run("run-1"));
    fs::remove_dir(lab.runs()).unwrap();
    links::link_folder(&lab.runs(), &outside);
    refused(lab.remove("run-2"), "EL-IR-303");
    // Neither does what clears away earlier removals go there.
    let _ = lab.core.finish_run_removals(&lab.project);
    assert!(outside.join("run-2/manifest.json").is_file());
    links::remove_link(&lab.runs());
}

#[test]
fn a_file_protected_against_changes_keeps_the_run_and_is_named() {
    let lab = Lab::new("run-removal-protected");
    let run = lab.make(
        "run-1",
        &["manifest.json", "checkpoints/part1/step10.safetensors"],
    );
    let file = run.join("checkpoints/part1/step10.safetensors");
    protect(&file, true);
    let said = refused(lab.remove("run-1"), "EL-CORE-194");
    assert!(
        said.contains("runs/run-1/checkpoints/part1/step10.safetensors"),
        "{said}"
    );
    refused(lab.uses(&["run-1"]), "EL-CORE-194");
    assert_eq!(names_in(&run), ["checkpoints", "manifest.json"]);
    protect(&file, false);
    assert_eq!(lab.remove("run-1").unwrap().bytes, 20);
    assert!(lab.names().is_empty());
}

/// On Unix nobody removes a file out of a folder that may not be changed; Windows gives a folder
/// the same mark for its look alone, where it protects nothing.
#[test]
fn a_folder_protected_against_changes_keeps_the_run_where_that_protects_it() {
    let lab = Lab::new("run-removal-protected-folder");
    let run = lab.make("run-1", &["checkpoints/part1/step10.safetensors"]);
    let folder = run.join("checkpoints/part1");
    protect(&folder, true);
    if cfg!(windows) {
        assert_eq!(lab.remove("run-1").unwrap().left, Vec::<String>::new());
    } else {
        let said = refused(lab.remove("run-1"), "EL-CORE-194");
        assert!(said.contains("runs/run-1/checkpoints/part1"), "{said}");
        protect(&folder, false);
        lab.remove("run-1").unwrap();
    }
    assert!(lab.names().is_empty());
}

/// Windows and macOS find a folder also under a name that differs in case. The groups and the
/// recipes name the run as it is written, so such a name is none of a run.
#[test]
fn only_the_name_of_the_run_as_it_is_written_removes_it() {
    let lab = Lab::new("run-removal-names");
    lab.make("run-1", &["manifest.json"]);
    fs::write(lab.run("run-2"), b"a file, no run").unwrap();
    for name in [
        "RUN-1",
        "Run-1",
        "run-2",
        "run-3",
        "",
        ".",
        "..",
        "../runs/run-1",
        "run-1/",
        "run-1.",
        ".removed-1-run-1",
    ] {
        refused(lab.remove(name), "EL-CORE-006");
        refused(lab.uses(&[name]), "EL-CORE-006");
    }
    assert_eq!(lab.names(), ["run-1", "run-2"]);
    assert!(lab.run("run-1").join("manifest.json").is_file());
}

#[test]
fn the_recipes_that_start_from_a_run_are_told_and_stay() {
    let mut lab = Lab::new("run-removal-recipes");
    lab.make("run-1", &["manifest.json"]);
    lab.make("run-2", &["manifest.json"]);
    lab.make("run-3", &["manifest.json"]);
    lab.recipe("mine.json", Some("run-1"));
    lab.recipe("theirs.json", Some("run-2"));
    lab.recipe("other.json", Some("run-3"));
    lab.recipe("plain.json", None);
    // One nobody can read says nothing, and keeps nobody from removing the run.
    fs::write(lab.project.folder.join("recipes/broken.json"), b"{").unwrap();
    lab.project = lab.core.open_project(&lab.project.folder).unwrap();
    assert_eq!(lab.uses(&["run-1"]).unwrap().recipes, ["recipes/mine.json"]);
    let both = lab.uses(&["run-2", "run-1"]).unwrap();
    assert_eq!(both.recipes, ["recipes/mine.json", "recipes/theirs.json"]);
    assert_eq!(both.bytes, 20);
    let removal = lab.remove("run-1").unwrap();
    assert_eq!(removal.used.recipes, ["recipes/mine.json"]);
    assert!(lab.project.folder.join("recipes/mine.json").is_file());
}

/// Anybody can write into a file that a run began with another one. Runs that name each other
/// lead to no third one, and nobody waits for an answer about it.
#[test]
fn runs_that_begin_with_each_other_lead_nowhere() {
    let mut lab = Lab::new("run-removal-circle");
    lab.make("run-1", &["manifest.json"]);
    for (run, other) in [("run-2", "run-3"), ("run-3", "run-2")] {
        lab.recipe("circle.json", Some(other));
        let recipe = lab.project.folder.join("recipes/circle.json");
        fs::copy(recipe, lab.make(run, &[]).join("recipe.json")).unwrap();
    }
    let used = lab.uses(&["run-1"]).unwrap();
    assert_eq!((used.needed_by, used.built_on_by), (Vec::new(), Vec::new()));
}

/// The first of several runs that cannot be removed is named before anything is asked.
#[test]
fn one_run_that_cannot_be_removed_is_told_for_all_that_were_chosen() {
    let lab = Lab::new("run-removal-several");
    lab.make("run-1", &["manifest.json"]);
    lab.make("run-2", &["manifest.json", "notes.txt"]);
    lab.make("run-3", &["manifest.json"]);
    let said = refused(lab.uses(&["run-3", "run-2", "run-1"]), "EL-CORE-193");
    assert!(said.contains("run-2"), "{said}");
    assert_eq!(lab.uses(&["run-3", "run-1"]).unwrap().bytes, 20);
}

#[test]
fn a_folder_open_for_reading_only_keeps_its_runs() {
    let lab = Lab::new("run-removal-reading");
    lab.make("run-1", &["manifest.json"]);
    lab.make(".removed-1-run-0", &["manifest.json"]);
    // The same folder as one from elsewhere: another user, who approved nothing.
    let other = Core::new(config(&lab.scratch.path("other settings"), no_worker()));
    let project = other.open_project(&lab.project.folder).unwrap();
    assert!(project.effective.profile().is_none());
    let names = ["run-1".to_owned()];
    assert_eq!(
        other.run_use(&project, &names, &|| false).unwrap().bytes,
        10
    );
    refused(other.remove_run(&project, "run-1"), "EL-IR-321");
    refused(other.finish_run_removals(&project), "EL-IR-321");
    assert_eq!(lab.names(), [".removed-1-run-0", "run-1"]);
}

/// What a removal that was ended in the middle leaves goes with the next one, or once somebody
/// opens the project. No reader takes it for a run.
#[test]
fn what_an_earlier_removal_left_is_cleared_away() {
    let lab = Lab::new("run-removal-rest");
    let rests = [
        ".removed-1-run-1",
        ".removed-2-run-1",
        ".removed-17-run-20261223-015100-2",
    ];
    for (rest, files) in rests.iter().zip([EVERY_FILE, &["manifest.json"], &[]]) {
        lab.make(rest, files);
    }
    assert!(lab.core.runs(&lab.project).unwrap().is_empty());
    lab.core.finish_run_removals(&lab.project).unwrap();
    assert!(lab.names().is_empty());

    lab.make(rests[0], EVERY_FILE);
    lab.make("run-2", &["manifest.json"]);
    // What went with it is not counted as what this removal made free.
    assert_eq!(lab.remove("run-2").unwrap().bytes, 10);
    assert!(lab.names().is_empty());
}

/// A name that only looks like the one of a removed run, and what somebody put into a rest,
/// belong to somebody else.
#[test]
fn clearing_away_removes_nothing_but_what_a_run_had() {
    let lab = Lab::new("run-removal-rest-foreign");
    let kept = [
        ".removed-run-1",
        ".removed--run-1",
        ".removed-1-",
        ".removed-1-..",
        ".removed-x-run-1",
        ".removed-1-my run",
        ".trash-1-run-1",
    ];
    for name in kept {
        // Windows takes no name that ends in dots.
        if name.ends_with('.') && cfg!(windows) {
            continue;
        }
        lab.make(name, &["manifest.json"]);
    }
    fs::write(lab.run(".removed-9-run-1"), b"a file").unwrap();
    let before = lab.names();
    let rest = lab.make(".removed-3-run-1", &["manifest.json", "notes.txt"]);
    let outside = lab.scratch.path("outside");
    put(&outside.join("part1/step10.safetensors"));
    links::link_folder(&rest.join("checkpoints"), &outside);
    lab.core.finish_run_removals(&lab.project).unwrap();
    assert_eq!(names_in(&rest), ["checkpoints", "notes.txt"]);
    assert!(outside.join("part1/step10.safetensors").is_file());
    links::remove_link(&rest.join("checkpoints"));
    fs::remove_dir_all(&rest).unwrap();
    assert_eq!(lab.names(), before);
}

/// A link under the name of a rest leads elsewhere, and is left alone.
#[test]
fn a_link_under_the_name_of_a_rest_is_not_followed() {
    let lab = Lab::new("run-removal-rest-link");
    let outside = lab.scratch.path("outside");
    put(&outside.join("manifest.json"));
    let link = lab.run(".removed-1-run-1");
    links::link_folder(&link, &outside);
    lab.core.finish_run_removals(&lab.project).unwrap();
    assert!(outside.join("manifest.json").is_file());
    assert!(links::is_link(&link));
    links::remove_link(&link);
}

#[test]
fn a_project_without_runs_has_nothing_to_clear_away() {
    let lab = Lab::new("run-removal-none");
    fs::remove_dir(lab.runs()).unwrap();
    lab.core.finish_run_removals(&lab.project).unwrap();
    refused(lab.remove("run-1"), "EL-CORE-006");
    assert!(!lab.runs().exists());
}

#[test]
fn looking_what_uses_a_run_ends_when_it_is_cancelled() {
    let mut lab = Lab::new("run-removal-cancelled");
    lab.make("run-1", &["manifest.json"]);
    lab.recipe("mine.json", Some("run-1"));
    let names = ["run-1".to_owned()];
    let looked = lab.core.run_use(&lab.project, &names, &|| true).unwrap();
    assert!(looked.recipes.is_empty(), "{looked:?}");
}

/// The run is gone once its folder has another name. A file that does not go then, because
/// another program took hold of it at that moment, is told, and goes the next time.
#[test]
fn a_file_that_does_not_go_is_told_and_goes_the_next_time() {
    let lab = Lab::new("run-removal-stays");
    let (kept, more) = (
        "checkpoints/part1/step10.safetensors",
        "checkpoints/part1/step20.safetensors",
    );
    lab.make("run-1", &["manifest.json", kept, more]);
    let holding = FileSystem {
        remove: Box::new(|path| {
            if path.ends_with("step10.safetensors") {
                let reason = "another program holds it";
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
            }
            fs::remove_file(path)
        }),
        ..FileSystem::default()
    };
    let removal = on_this_thread(holding, || lab.remove("run-1")).unwrap();
    assert_eq!(removal.bytes, 20);
    assert_eq!(removal.used.bytes, 30);
    assert_eq!(removal.left, [format!("runs/.removed-1-run-1/{kept}")]);
    assert!(lab.core.runs(&lab.project).unwrap().is_empty());
    assert!(!lab.run("run-1").exists());

    // A run of the same name can be removed beside what is left of the first one.
    lab.make("run-1", &["manifest.json"]);
    assert_eq!(lab.remove("run-1").unwrap().bytes, 10);
    assert!(lab.names().is_empty());
}

#[test]
fn two_that_remove_one_run_at_the_same_moment_remove_it_once() {
    let lab = Lab::new("run-removal-together");
    for round in 0..6 {
        lab.make("run-1", EVERY_FILE);
        let start = Barrier::new(2);
        let ends: Vec<Result<RunRemoval, CoreError>> = thread::scope(|scope| {
            let threads = [(), ()].map(|()| {
                scope.spawn(|| {
                    start.wait();
                    lab.remove("run-1")
                })
            });
            threads.map(|thread| thread.join().unwrap()).into()
        });
        assert!(ends.iter().any(Result::is_ok), "round {round}: {ends:?}");
        for error in ends.iter().filter_map(|end| end.as_ref().err()) {
            // The other one holds it, or it is gone already.
            let code = error.code();
            assert!(["EL-CORE-005", "EL-CORE-006"].contains(&code), "{error}");
        }
        assert!(!lab.run("run-1").exists(), "round {round}");
        lab.core.finish_run_removals(&lab.project).unwrap();
        assert!(lab.names().is_empty(), "round {round}: {:?}", lab.names());
    }
}
