//! Models of a project: taking one from files on this machine, listing it, and finding the
//! files a run starts from, without a worker.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_components::{
    Arch, CancelSignal, Catalog, CatalogLimits, Components, FreeSpace, HardwareProfile,
    InstallOptions, LocalFolderSource, Os,
};
use easylabs_core::{
    Core, CoreError, GROUPS_FOLDER, MODELS_LOCK_FILE, ModelFile, ModelToTake, PROJECT_FILE,
    Project, RUNS_FOLDER, RunOptions, StartFileKind,
};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, JsonFile, LoraSpec, LoraTarget, PreferenceSpec, ProjectFile,
    Recipe, RequestedProfile, SafetyProfile, StartWeights, TomlFile,
    faults::{FileSystem, on_this_thread},
    fingerprint,
};
use std::{
    fs,
    path::Path,
    sync::{Arc, Barrier},
    thread,
};

const CONFIG: &[u8] = br#"{ "model_type": "llama" }"#;
const WEIGHTS: &[u8] = b"the numbers of a model";

/// A project and, beside it, a folder of installed files with a model.
struct Shelf {
    scratch: Scratch,
    core: Core,
    project: Project,
}

impl Shelf {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), no_worker()));
        let project = core
            .create_project(&scratch.path("lab"), "lab", "tiny-mlp")
            .unwrap();
        fs::create_dir_all(scratch.path("library/tiny")).unwrap();
        fs::write(scratch.path("library/tiny/config.json"), CONFIG).unwrap();
        fs::write(scratch.path("library/tiny/model.safetensors"), WEIGHTS).unwrap();
        Self {
            scratch,
            core,
            project,
        }
    }

    /// A file of the model as the library recorded it.
    fn file(&self, path: &str, content: &[u8]) -> ModelFile {
        ModelFile {
            path: path.to_owned(),
            from: self.scratch.path("library/tiny").join(path),
            sha256: fingerprint(content),
            bytes: content.len() as u64,
        }
    }

    fn model(&self, name: &str) -> ModelToTake {
        ModelToTake {
            name: name.to_owned(),
            source: "https://example.org/tiny".to_owned(),
            revision: "main@1".to_owned(),
            files: vec![
                self.file("config.json", CONFIG),
                self.file("model.safetensors", WEIGHTS),
            ],
        }
    }

    fn inside(&self, relative: &str) -> std::path::PathBuf {
        self.project.folder.join(relative)
    }

    /// Describes the dataset of token ids in the file `ids` a second time, as plain text, and
    /// returns the file of that description.
    fn as_text(&self, ids: &str) -> String {
        let described = fs::read(self.inside(ids)).unwrap();
        let mut dataset = DatasetManifest::from_json(&described).unwrap();
        assert_eq!(dataset.format, DatasetFormat::JsonLines);
        dataset.format = DatasetFormat::Text;
        dataset.vocabulary = Vec::new();
        dataset.classes = Vec::new();
        let file = "data/text.json";
        fs::write(self.inside(file), dataset.to_json().unwrap()).unwrap();
        file.to_owned()
    }

    /// The project in the standard profile, which starts from models of the library.
    fn standard(&self) -> Project {
        let path = self.inside(PROJECT_FILE);
        let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
        file.safety_profile = RequestedProfile::new(SafetyProfile::Standard);
        fs::write(&path, file.to_toml().unwrap()).unwrap();
        let project = self
            .core
            .trust_project(&self.project.folder, SafetyProfile::Standard)
            .unwrap();
        assert_eq!(project.effective.profile(), Some(SafetyProfile::Standard));
        project
    }

    /// Requires `error` to have `code` and not to name a folder of the machine.
    fn refused(&self, error: &CoreError, code: &str) {
        assert_eq!(error.code(), code, "{error}");
        let message = error.to_string();
        for folder in [&self.scratch.root, &std::env::temp_dir()] {
            let shown = folder.display().to_string();
            assert!(!message.contains(&shown), "{message}");
        }
    }
}

/// The names in `folder`, sorted.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_model_is_taken_into_the_project_and_found_again() {
    let shelf = Shelf::new("take");
    assert!(shelf.core.models(&shelf.project).unwrap().is_empty());
    let taken = shelf
        .core
        .take_model(&shelf.project, &shelf.model("tiny"))
        .unwrap();
    assert_eq!(taken.linked, 2, "the folder for tests has hard links");
    assert!(taken.left_over.is_empty());
    assert_eq!(
        shelf.core.models(&shelf.project).unwrap(),
        std::slice::from_ref(&taken.model)
    );
    assert_eq!(
        names(&shelf.inside("models/tiny")),
        ["config.json", "model.safetensors"]
    );
    let start = shelf.core.model_weights(&shelf.project, "tiny").unwrap();
    assert_eq!(start.file, "models/tiny/model.safetensors");
    assert_eq!(start.sha256, fingerprint(WEIGHTS));
    assert_eq!(
        start.kind,
        StartFileKind::Model {
            name: "tiny".to_owned(),
            config: "models/tiny/config.json".to_owned(),
            config_sha256: fingerprint(CONFIG),
        }
    );
    // The project does not hang on the library: without it the model is still whole.
    fs::remove_dir_all(shelf.scratch.path("library")).unwrap();
    assert!(shelf.core.model_weights(&shelf.project, "tiny").is_ok());
    // The list and its folder say nothing about where the files were on this machine.
    let list = fs::read_to_string(shelf.inside(MODELS_LOCK_FILE)).unwrap();
    assert!(!list.contains("library"), "{list}");
    assert!(
        !list.contains(&*shelf.scratch.root.to_string_lossy()),
        "{list}"
    );
}

#[test]
fn a_model_is_copied_where_the_file_system_has_no_hard_links() {
    let shelf = Shelf::new("copy");
    let taken = on_this_thread(FileSystem::without_hard_links(), || {
        shelf
            .core
            .take_model(&shelf.project, &shelf.model("tiny"))
            .unwrap()
    });
    assert_eq!(taken.linked, 0);
    fs::write(
        shelf.scratch.path("library/tiny/model.safetensors"),
        b"changed later",
    )
    .unwrap();
    assert!(shelf.core.model_weights(&shelf.project, "tiny").is_ok());
}

#[test]
fn taking_the_same_model_again_changes_nothing_and_another_one_is_refused() {
    let shelf = Shelf::new("again");
    let model = shelf.model("tiny");
    shelf.core.take_model(&shelf.project, &model).unwrap();
    let list = fs::read(shelf.inside(MODELS_LOCK_FILE)).unwrap();
    let again = shelf.core.take_model(&shelf.project, &model).unwrap();
    assert_eq!(again.linked, 0);
    assert_eq!(fs::read(shelf.inside(MODELS_LOCK_FILE)).unwrap(), list);
    // A lost file comes back.
    fs::remove_file(shelf.inside("models/tiny/config.json")).unwrap();
    assert_eq!(
        shelf
            .core
            .take_model(&shelf.project, &model)
            .unwrap()
            .linked,
        1
    );
    // Another revision, and a name that is the same folder on some systems.
    let mut other = shelf.model("tiny");
    other.revision = "main@2".to_owned();
    let error = shelf.core.take_model(&shelf.project, &other).unwrap_err();
    shelf.refused(&error, "EL-CORE-136");
    let error = shelf
        .core
        .take_model(&shelf.project, &shelf.model("TINY"))
        .unwrap_err();
    shelf.refused(&error, "EL-CORE-136");
    assert_eq!(fs::read(shelf.inside(MODELS_LOCK_FILE)).unwrap(), list);
    // A second model joins the first.
    shelf
        .core
        .take_model(&shelf.project, &shelf.model("second"))
        .unwrap();
    assert_eq!(shelf.core.models(&shelf.project).unwrap().len(), 2);
}

#[test]
fn a_file_that_is_not_the_recorded_one_leaves_the_project_as_it_was() {
    let shelf = Shelf::new("changed");
    let mut wrong = WEIGHTS.to_vec();
    wrong[0] ^= 1;
    fs::write(shelf.scratch.path("library/tiny/model.safetensors"), &wrong).unwrap();
    let error = shelf
        .core
        .take_model(&shelf.project, &shelf.model("tiny"))
        .unwrap_err();
    shelf.refused(&error, "EL-IR-314");
    // The configuration was placed before the weights were found changed; it is gone again.
    assert!(!shelf.inside("models/tiny").exists());
    assert!(!shelf.inside(MODELS_LOCK_FILE).exists());
    // The library keeps its files.
    assert_eq!(
        fs::read(shelf.scratch.path("library/tiny/config.json")).unwrap(),
        CONFIG
    );
    fs::remove_file(shelf.scratch.path("library/tiny/model.safetensors")).unwrap();
    let error = shelf
        .core
        .take_model(&shelf.project, &shelf.model("tiny"))
        .unwrap_err();
    shelf.refused(&error, "EL-IR-311");
}

#[test]
fn a_file_of_the_user_in_the_place_of_a_model_file_is_kept() {
    let shelf = Shelf::new("mine");
    fs::create_dir_all(shelf.inside("models/tiny")).unwrap();
    fs::write(shelf.inside("models/tiny/model.safetensors"), b"mine").unwrap();
    let error = shelf
        .core
        .take_model(&shelf.project, &shelf.model("tiny"))
        .unwrap_err();
    shelf.refused(&error, "EL-CORE-137");
    assert_eq!(names(&shelf.inside("models/tiny")), ["model.safetensors"]);
    assert_eq!(
        fs::read(shelf.inside("models/tiny/model.safetensors")).unwrap(),
        b"mine"
    );
    assert!(shelf.core.models(&shelf.project).unwrap().is_empty());
}

#[test]
fn a_model_changed_in_the_project_does_not_start_a_run() {
    let shelf = Shelf::new("tampered");
    shelf
        .core
        .take_model(&shelf.project, &shelf.model("tiny"))
        .unwrap();
    for (file, content) in [("config.json", CONFIG), ("model.safetensors", WEIGHTS)] {
        let path = shelf.inside("models/tiny").join(file);
        let mut changed = content.to_vec();
        *changed.last_mut().unwrap() ^= 1;
        fs::write(&path, &changed).unwrap();
        let error = shelf
            .core
            .model_weights(&shelf.project, "tiny")
            .unwrap_err();
        shelf.refused(&error, "EL-IR-314");
        assert!(error.to_string().contains(&format!("models/tiny/{file}")));
        fs::write(&path, content).unwrap();
    }
    assert!(shelf.core.model_weights(&shelf.project, "tiny").is_ok());
}

#[test]
fn a_model_needs_a_configuration_and_one_weight_file() {
    let shelf = Shelf::new("parts");
    let error = shelf
        .core
        .model_weights(&shelf.project, "tiny")
        .unwrap_err();
    shelf.refused(&error, "EL-CORE-134");
    let whole = shelf.model("tiny");
    let mut second = shelf.file("model.safetensors", WEIGHTS);
    second.path = "more.safetensors".to_owned();
    for files in [
        vec![whole.files[0].clone()],
        vec![whole.files[1].clone()],
        vec![whole.files[0].clone(), whole.files[1].clone(), second],
    ] {
        let model = ModelToTake {
            files,
            ..whole.clone()
        };
        let error = shelf.core.take_model(&shelf.project, &model).unwrap_err();
        shelf.refused(&error, "EL-CORE-135");
    }
    assert!(!shelf.inside("models").exists());
}

#[test]
fn a_name_or_path_that_leaves_the_models_is_refused_before_a_folder_is_made() {
    let shelf = Shelf::new("paths");
    for name in ["../tiny", "", "CON", ".taking.lock"] {
        assert!(
            shelf
                .core
                .take_model(&shelf.project, &shelf.model(name))
                .is_err(),
            "{name}"
        );
    }
    let mut model = shelf.model("tiny");
    model.files.push(ModelFile {
        path: "../../easylabs.toml".to_owned(),
        ..model.files[0].clone()
    });
    assert!(shelf.core.take_model(&shelf.project, &model).is_err());
    assert!(!shelf.inside("models").exists());
    assert!(!shelf.inside(MODELS_LOCK_FILE).exists());
}

/// Requires that a start, a check and a group of `recipe` are refused with `code` before
/// anything is written, and returns the message of the start.
fn refused_everywhere(shelf: &Shelf, project: &Project, recipe: &Recipe, code: &str) -> String {
    let started = shelf
        .core
        .start_run(project, recipe, RunOptions::default())
        .map(|_| ())
        .unwrap_err();
    shelf.refused(&started, code);
    let checked = shelf.core.check(project, recipe).map(|_| ()).unwrap_err();
    shelf.refused(&checked, code);
    fs::write(
        shelf.inside("recipes/start.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();
    let grouped = shelf
        .core
        .create_seed_group(project, "recipes/start.json", &[1, 2])
        .map(|_| ())
        .unwrap_err();
    shelf.refused(&grouped, code);
    for folder in [RUNS_FOLDER, GROUPS_FOLDER] {
        let folder = shelf.inside(folder);
        assert!(
            !folder.exists() || names(&folder).is_empty(),
            "{}",
            folder.display()
        );
    }
    started.to_string()
}

/// In the learning profile an adapter trains up to a certain rank, and preference pairs only
/// with an adapter and a sensible `beta`.
#[test]
fn what_the_learning_profile_does_not_allow_is_refused_before_a_run_is_made() {
    let shelf = Shelf::new("not-connected");
    let mut plain = shelf
        .core
        .load_recipe(&shelf.project, "recipes/default.json")
        .unwrap();
    plain.start = Some(StartWeights::Run {
        run: "run-1".to_owned(),
        step: None,
    });
    let mut adapter = plain.clone();
    let highest = SafetyProfile::Learning.beginner_bounds().max_adapter_rank;
    adapter.adapter = Some(LoraSpec {
        rank: highest + 1,
        alpha: 4.0,
        targets: vec![LoraTarget {
            tensor: "*/weight".to_owned(),
            block: None,
        }],
    });
    let mut preference = plain;
    preference.preference = Some(PreferenceSpec { beta: 0.1 });
    let message = refused_everywhere(&shelf, &shelf.project, &preference, "EL-CORE-152");
    assert!(message.contains("with an adapter only"), "{message}");
    let message = refused_everywhere(&shelf, &shelf.project, &adapter, "EL-CORE-149");
    assert!(message.contains("the rank 17"), "{message}");
    // The highest rank passes: what is missing then is the run to start from.
    if let Some(spec) = &mut adapter.adapter {
        spec.rank = highest;
    }
    let mut both = adapter.clone();
    both.preference = Some(PreferenceSpec { beta: 2.5 });
    let message = refused_everywhere(&shelf, &shelf.project, &both, "EL-CORE-151");
    assert!(message.contains("from 0.05 to 2"), "{message}");
    // Plain text holds no pairs.
    both.preference = Some(PreferenceSpec { beta: 0.1 });
    both.data = shelf.as_text(&both.data);
    refused_everywhere(&shelf, &shelf.project, &both, "EL-CORE-150");
    refused_everywhere(&shelf, &shelf.project, &adapter, "EL-CORE-006");
}

#[test]
fn weights_that_cannot_be_used_are_refused_before_a_run_is_made() {
    let shelf = Shelf::new("start-refused");
    let plain = shelf
        .core
        .load_recipe(&shelf.project, "recipes/default.json")
        .unwrap();
    let from = |start| {
        let mut recipe = plain.clone();
        recipe.start = Some(start);
        recipe
    };
    let missing = from(StartWeights::Run {
        run: "run-1".to_owned(),
        step: None,
    });
    refused_everywhere(&shelf, &shelf.project, &missing, "EL-CORE-006");
    // The learning profile starts from no model of the library, also from one that is there.
    shelf
        .core
        .take_model(&shelf.project, &shelf.model("tiny"))
        .unwrap();
    let model = |name: &str| {
        from(StartWeights::Model {
            name: name.to_owned(),
        })
    };
    assert_eq!(
        shelf.project.effective.profile(),
        Some(SafetyProfile::Learning)
    );
    let message = refused_everywhere(&shelf, &shelf.project, &model("tiny"), "EL-CORE-139");
    assert!(message.contains("standard profile"), "{message}");
    // The standard profile does, if the project has the model and its files are whole.
    let project = shelf.standard();
    refused_everywhere(&shelf, &project, &model("other"), "EL-CORE-134");
    fs::write(shelf.inside("models/tiny/model.safetensors"), b"changed").unwrap();
    refused_everywhere(&shelf, &project, &model("tiny"), "EL-IR-313");
}

/// The worker feeds plain text byte by byte, which a model with word pieces of its own does
/// not understand; ready token ids it does.
#[test]
fn a_model_with_a_tokenizer_starts_no_run_on_plain_text() {
    let shelf = Shelf::new("tokenizer");
    let tokenizer: &[u8] = b"{}";
    fs::write(shelf.scratch.path("library/tiny/tokenizer.json"), tokenizer).unwrap();
    let mut pieces = shelf.model("pieces");
    pieces.files.push(shelf.file("tokenizer.json", tokenizer));
    for model in [pieces, shelf.model("bytes")] {
        shelf.core.take_model(&shelf.project, &model).unwrap();
    }
    let project = shelf.standard();
    let mut recipe = shelf
        .core
        .load_recipe(&project, "recipes/default.json")
        .unwrap();
    let ids = recipe.data.clone();
    let plain = shelf.as_text(&ids);
    let mut from = |model: &str, data: &str| {
        recipe.start = Some(StartWeights::Model {
            name: model.to_owned(),
        });
        recipe.data = data.to_owned();
        recipe.clone()
    };

    let text = from("pieces", &plain);
    let message = refused_everywhere(&shelf, &project, &text, "EL-CORE-129");
    assert!(message.contains("byte by byte"), "{message}");
    // Everything else gets as far as the worker, which this machine does not have.
    for allowed in [from("pieces", &ids), from("bytes", &plain)] {
        let error = shelf.core.check(&project, &allowed).unwrap_err();
        assert_eq!(error.code(), "EL-CORE-009", "{error}");
    }
}

/// A disk with room for every test.
struct Plenty;

impl FreeSpace for Plenty {
    fn available_bytes(&self, _folder: &Path) -> std::io::Result<u64> {
        Ok(1 << 40)
    }
}

/// Installs the model of `shelf` as the entry `model.tiny` of a library, from a folder, and
/// returns the library and the folder of its files.
fn installed(shelf: &Shelf) -> (Components, std::path::PathBuf) {
    let limits = CatalogLimits {
        max_catalog_bytes: 64 * 1024,
        max_entries: 8,
        max_files_per_entry: 8,
        max_file_bytes: 1024 * 1024,
        max_dependencies: 8,
        max_name_bytes: 64,
        max_path_bytes: 200,
        max_text_bytes: 1_000,
    };
    let files: Vec<_> = [("config.json", CONFIG), ("model.safetensors", WEIGHTS)]
        .into_iter()
        .map(|(path, content)| {
            serde_json::json!({
                "path": path, "bytes": content.len(), "sha256": fingerprint(content)
            })
        })
        .collect();
    let catalog = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1, "revision": 1,
        "entries": [{
            "id": "model.tiny", "category": "models",
            "title": { "en": "Tiny", "de": "Winzig" },
            "purpose": { "en": "For tests.", "de": "Für Tests." },
            "version": "rev7", "license": "MIT", "source": "https://example.org/tiny",
            "availability": "published", "files": files,
            "requirements": {
                "os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0
            },
            "depends_on": []
        }]
    }))
    .unwrap();
    let source = LocalFolderSource::new(shelf.scratch.path("published"));
    for (path, content) in [("config.json", CONFIG), ("model.safetensors", WEIGHTS)] {
        let file = source.file_path("model.tiny", "rev7", path).unwrap();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    let components = Components::open(
        shelf.scratch.path("components"),
        Catalog::from_json(&catalog, &limits).unwrap(),
        limits,
    )
    .unwrap();
    let options = InstallOptions {
        profile: HardwareProfile {
            os: Os::Windows,
            arch: Arch::X86_64,
            gpu_vendors: Vec::new(),
            memory_mib: 16_384,
            gpu_memory_mib: None,
            free_disk_mib: None,
        },
        allow_unsuitable: false,
    };
    components
        .install_with_space(
            &components.offer("model.tiny").unwrap(),
            &source,
            &options,
            &Plenty,
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    let folder = components.files_folder("model.tiny").unwrap();
    (components, folder)
}

#[test]
fn a_model_of_the_library_is_taken_with_its_page_and_revision() {
    let shelf = Shelf::new("installed");
    let (components, folder) = installed(&shelf);
    let take = |name| {
        shelf
            .core
            .take_installed_model(&shelf.project, &folder, name)
    };
    let taken = take(None).unwrap().model;
    assert_eq!(taken.name, "model.tiny");
    assert_eq!(taken.source, "https://example.org/tiny");
    assert_eq!(taken.revision, "rev7");
    assert_eq!(take(Some("mine")).unwrap().model.name, "mine");
    assert_eq!(shelf.core.models(&shelf.project).unwrap().len(), 2);
    assert!(shelf.core.model_weights(&shelf.project, "mine").is_ok());
    // The library may lose the entry again: the project has its own names of the files.
    components.remove("model.tiny").unwrap();
    assert!(
        shelf
            .core
            .model_weights(&shelf.project, "model.tiny")
            .is_ok()
    );
    let gone = take(Some("late")).unwrap_err();
    shelf.refused(&gone, "EL-COMP-601");
}

#[test]
fn no_model_is_taken_into_a_project_open_for_reading_only() {
    let shelf = Shelf::new("read-only");
    let (_components, folder) = installed(&shelf);
    let other = Core::new(config(&shelf.scratch.path("other-settings"), no_worker()));
    let project = other.open_project(&shelf.project.folder).unwrap();
    assert_eq!(project.effective.profile(), None);
    let before = names(&shelf.project.folder);
    let error = other
        .take_model(&project, &shelf.model("tiny"))
        .unwrap_err();
    shelf.refused(&error, "EL-IR-321");
    let error = other
        .take_installed_model(&project, &folder, None)
        .unwrap_err();
    shelf.refused(&error, "EL-IR-321");
    assert_eq!(names(&shelf.project.folder), before);
    assert!(other.models(&project).unwrap().is_empty());
}

#[test]
fn only_a_whole_entry_of_the_library_is_taken() {
    let shelf = Shelf::new("not-installed");
    // A folder with the right files that nobody installed.
    let error = shelf
        .core
        .take_installed_model(&shelf.project, &shelf.scratch.path("library/tiny"), None)
        .unwrap_err();
    shelf.refused(&error, "EL-COMP-601");
    let (_components, folder) = installed(&shelf);
    let mut changed = WEIGHTS.to_vec();
    changed[0] ^= 1;
    fs::write(folder.join("model.safetensors"), changed).unwrap();
    let error = shelf
        .core
        .take_installed_model(&shelf.project, &folder, None)
        .unwrap_err();
    shelf.refused(&error, "EL-COMP-603");
    assert!(shelf.core.models(&shelf.project).unwrap().is_empty());
    assert!(!shelf.inside("models/model.tiny").exists());
}

#[test]
fn models_taken_at_the_same_moment_are_all_listed() {
    let shelf = Arc::new(Shelf::new("parallel"));
    let start = Arc::new(Barrier::new(8));
    let threads: Vec<_> = (0..8)
        .map(|number| {
            let (shelf, start) = (Arc::clone(&shelf), Arc::clone(&start));
            thread::spawn(move || {
                let model = shelf.model(&format!("tiny{number}"));
                start.wait();
                loop {
                    match shelf.core.take_model(&shelf.project, &model) {
                        Ok(_) => break,
                        Err(error) => shelf.refused(&error, "EL-CORE-138"),
                    }
                    thread::sleep(std::time::Duration::from_millis(5));
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(shelf.core.models(&shelf.project).unwrap().len(), 8);
}
