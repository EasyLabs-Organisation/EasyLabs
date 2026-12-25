//! Every template that comes with EasyLabs becomes a project through the one way the core
//! writes files: the files lie where the core looks for them and can be read, the `README.md`
//! is in the language of the project, nothing that exists is written to, and a project that
//! cannot be made leaves nothing behind. None of it needs a worker.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{Core, PROJECT_FILE, ProjectRequest, command_specs, templates};
use easylabs_ir::{
    DatasetManifest, JsonFile, Language, ProjectFile, SafetyProfile, TomlFile, fingerprint,
};
use easylabs_std::{Library, README_FILE};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn core(scratch: &Scratch) -> Core {
    Core::new(config(&scratch.path("settings"), no_worker()))
}

fn request(folder: PathBuf, template: &str, language: Language) -> ProjectRequest {
    ProjectRequest {
        folder,
        name: "My first model".to_owned(),
        template: template.to_owned(),
        language,
        profile: SafetyProfile::Learning,
        asks_for: SafetyProfile::Learning,
    }
}

/// Every file below `folder`, relative to it and written with `/`, sorted.
fn files_below(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let inside = path.strip_prefix(folder).unwrap();
                found.push(inside.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn the_core_offers_every_template_that_comes_with_easylabs() {
    let library = Library::builtin().unwrap();
    let listed = templates().unwrap();
    assert_eq!(listed.len(), library.templates().len());
    for (listed, template) in listed.iter().zip(library.templates()) {
        assert_eq!(listed.id, template.id());
        assert_eq!(listed.level, template.level());
        for language in [Language::En, Language::De] {
            assert_eq!(listed.title.get(language), template.title(language));
            assert_eq!(
                listed.description.get(language),
                template.description(language)
            );
        }
    }
    let ids: Vec<&str> = listed.iter().map(|template| template.id).collect();
    for id in [
        "simple-sentences",
        "tiny-bytes",
        "tiny-mlp",
        "tiny-transformer",
        "char-lm",
        "signal-classifier",
        "moe-experts",
    ] {
        assert!(ids.contains(&id), "{id} is missing from {ids:?}");
    }
}

#[test]
fn the_help_of_the_command_new_names_every_template() {
    let specs = command_specs();
    let new = specs.iter().find(|spec| spec.id == "new").unwrap();
    let argument = new
        .arguments
        .iter()
        .find(|argument| argument.name == "template")
        .unwrap();
    for template in templates().unwrap() {
        assert!(
            argument.summary.contains(template.id),
            "{} is missing from \"{}\"",
            template.id,
            argument.summary
        );
    }
}

#[test]
fn every_template_becomes_a_project_whose_files_the_core_reads() {
    let scratch = Scratch::new("template-projects");
    let core = core(&scratch);
    let templates = Library::builtin().unwrap().templates().iter();
    let projects = templates.flat_map(|one| [(one, Language::En), (one, Language::De)]);
    for (template, language) in projects {
        let id = template.id();
        let folder = scratch.path(&format!("{id}-{language:?}"));
        let made = core
            .create_project_as(&request(folder.clone(), id, language))
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(made.graphs, ["graphs/main.json"], "{id}");
        assert_eq!(made.recipes, ["recipes/default.json"], "{id}");
        assert_eq!(made.datasets, [template.recipe().data.as_str()], "{id}");
        assert!(made.left_over.is_empty(), "{id}: {:?}", made.left_over);
        assert_eq!(core.open_project(&folder).unwrap(), made, "{id}");

        let file = ProjectFile::load(&folder.join(PROJECT_FILE), 64 * 1024).unwrap();
        assert_eq!(file.name, "My first model", "{id}");
        assert_eq!(file.language, language, "{id}");

        let recipe = core.load_recipe(&made, "recipes/default.json").unwrap();
        assert_eq!(&recipe, template.recipe(), "{id}");
        let graph = core.load_graph(&made, &recipe.graph).unwrap();
        assert_eq!(&graph, template.graph(), "{id}");
        let manifest = DatasetManifest::load(&folder.join(&recipe.data)).unwrap();
        assert_eq!(&manifest, template.dataset(language), "{id}");
        for split in &manifest.splits {
            let bytes = fs::read(folder.join(&split.file)).unwrap();
            assert_eq!(bytes.len() as u64, split.bytes, "{id}: {}", split.file);
            assert_eq!(fingerprint(&bytes), split.sha256, "{id}: {}", split.file);
            // The way a run opens it, within the limits of the project.
            split
                .open_verified(&made.folder, &made.limits)
                .unwrap_or_else(|error| panic!("{id}: {error}"));
        }

        // The files of the template, the two written for the project, and nothing else.
        let mut expected: Vec<String> = template
            .files(language)
            .iter()
            .map(|file| file.path.to_owned())
            .chain([PROJECT_FILE.to_owned(), README_FILE.to_owned()])
            .collect();
        expected.sort();
        assert_eq!(files_below(&folder), expected, "{id}");
    }
}

/// The first model of a person writes in their language: the project holds the sentences of the
/// language it is made in, and no file of the other one.
#[test]
fn the_first_template_gives_a_project_the_sentences_of_its_language() {
    let scratch = Scratch::new("template-sentences");
    let core = core(&scratch);
    let first = templates().unwrap()[0].id;
    for (language, own, other) in [
        (Language::En, "The ", "Der "),
        (Language::De, "Der ", "The "),
    ] {
        let folder = scratch.path(&format!("{language:?}"));
        core.create_project_as(&request(folder.clone(), first, language))
            .unwrap();
        for part in ["train", "validation"] {
            let file = folder.join(format!("data/sentences/{part}.txt"));
            let text = fs::read_to_string(file).unwrap();
            let begins = |word: &str| text.lines().any(|line| line.starts_with(word));
            assert!(begins(own) && !begins(other), "{part}: {text}");
        }
    }
}

#[test]
fn the_readme_is_written_in_the_language_of_the_project() {
    let scratch = Scratch::new("template-readme");
    let core = core(&scratch);
    for template in Library::builtin().unwrap().templates() {
        let id = template.id();
        for (language, other) in [(Language::En, Language::De), (Language::De, Language::En)] {
            let folder = scratch.path(&format!("{id}-{language:?}"));
            core.create_project_as(&request(folder.clone(), id, language))
                .unwrap();
            let readme = fs::read_to_string(folder.join(README_FILE)).unwrap();
            assert_eq!(readme, template.readme(language), "{id}");
            assert!(readme.contains(template.title(language)), "{readme}");
            assert!(!readme.contains(template.title(other)), "{readme}");
            for step in template.next_steps(language) {
                assert!(readme.contains(step), "{readme}");
            }
        }
    }
    // The short way makes a project in the language of a new project file.
    let folder = scratch.path("short");
    let project = core.create_project(&folder, "", "tiny-mlp").unwrap();
    let readme = fs::read_to_string(folder.join(README_FILE)).unwrap();
    let template = Library::builtin().unwrap().template("tiny-mlp").unwrap();
    assert_eq!(readme, template.readme(project.file.language));
}

#[test]
fn what_exists_is_never_written_to() {
    let scratch = Scratch::new("template-exists");
    let core = core(&scratch);
    let taken = scratch.path("taken");
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join(README_FILE), b"mine").unwrap();
    let file = scratch.path("file");
    fs::write(&file, b"a file").unwrap();
    for template in templates().unwrap() {
        let error = core
            .create_project_as(&request(taken.clone(), template.id, Language::En))
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-003", "{error}");
        assert!(error.to_string().contains("taken"), "{error}");
        assert_eq!(fs::read(taken.join(README_FILE)).unwrap(), b"mine");
        assert_eq!(files_below(&taken), [README_FILE]);

        // A file of the name of the folder is left as it is, too.
        let error = core
            .create_project_as(&request(file.clone(), template.id, Language::En))
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-022", "{error}");
        assert_eq!(fs::read(&file).unwrap(), b"a file");
    }
}

/// A drive that is gone or a folder nobody may write into is no wrong value of the user: the
/// error is the one whose explanation names such reasons.
#[test]
fn a_folder_the_system_refuses_to_make_is_told_as_that() {
    let scratch = Scratch::new("template-no-folder");
    let core = core(&scratch);
    let file = scratch.path("file");
    fs::write(&file, b"a file").unwrap();
    // No folder can be made below a file, on any system.
    let error = core
        .create_project_as(&request(file.join("lab"), "tiny-bytes", Language::En))
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-001", "{error}");
    let message = error.to_string();
    assert!(
        message.starts_with("creating the folder \"lab\" failed: "),
        "{message}"
    );
    assert_eq!(fs::read(&file).unwrap(), b"a file");
}

#[test]
fn a_project_that_cannot_be_made_leaves_nothing_behind() {
    let scratch = Scratch::new("template-refused");
    // The settings cannot be written: where their folder belongs is a file. So approving
    // the folder fails, after every file of the project was written.
    fs::write(scratch.path("settings"), b"no folder").unwrap();
    let core = core(&scratch);
    let empty = scratch.path("empty");
    fs::create_dir(&empty).unwrap();
    for template in templates().unwrap() {
        let folder = scratch.path("outer").join("lab");
        core.create_project_as(&request(folder, template.id, Language::En))
            .unwrap_err();
        assert!(!scratch.path("outer").exists(), "{}", template.id);

        // An empty folder of the user stays, empty.
        core.create_project_as(&request(empty.clone(), template.id, Language::En))
            .unwrap_err();
        assert!(empty.is_dir(), "{}", template.id);
        assert_eq!(fs::read_dir(&empty).unwrap().count(), 0, "{}", template.id);
    }
}

#[test]
fn a_name_that_cannot_be_used_leaves_nothing_behind() {
    let scratch = Scratch::new("template-names");
    let core = core(&scratch);
    let long = "x".repeat(1 << 20);
    for name in ["line\nbreak", "bell\u{7}", long.as_str()] {
        let folder = scratch.path("lab");
        let mut asked = request(folder.clone(), "tiny-mlp", Language::En);
        asked.name = name.to_owned();
        let error = core.create_project_as(&asked).unwrap_err();
        assert_eq!(error.code(), "EL-IR-203", "{error}");
        assert!(!folder.exists());
    }
    // Without a name, the project is called like its folder.
    for name in ["", "   "] {
        let folder = scratch.path(&format!("named-{}", name.len()));
        let mut asked = request(folder.clone(), "tiny-mlp", Language::En);
        asked.name = name.to_owned();
        let made = core.create_project_as(&asked).unwrap();
        assert_eq!(made.file.name, format!("named-{}", name.len()));
    }
}

/// The names of the packages the crate `name` of this workspace needs to be built, tests
/// left out: the entries of its tables of dependencies and of build dependencies, also of
/// those for one system only.
fn needed_by(name: &str) -> Vec<String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(name)
        .join("Cargo.toml");
    let text = fs::read_to_string(&manifest)
        .unwrap_or_else(|error| panic!("{}: {error}", manifest.display()));
    let manifest: toml::Table = toml::from_str(&text).unwrap();
    let mut places = vec![&manifest];
    if let Some(systems) = manifest.get("target").and_then(toml::Value::as_table) {
        places.extend(systems.values().filter_map(toml::Value::as_table));
    }
    places
        .into_iter()
        .flat_map(|place| ["dependencies", "build-dependencies"].map(|table| place.get(table)))
        .flatten()
        .filter_map(toml::Value::as_table)
        .flat_map(|table| table.keys().cloned())
        .collect()
}

/// Every package the crate `name` of this workspace needs, directly or through other crates
/// of the workspace.
fn reached_from(name: &str) -> BTreeSet<String> {
    let mut reached = BTreeSet::new();
    let mut open = vec![name.to_owned()];
    while let Some(next) = open.pop() {
        if reached.insert(next.clone()) && next.starts_with("easylabs-") {
            open.extend(needed_by(&next));
        }
    }
    reached
}

#[test]
fn neither_the_core_nor_the_window_needs_the_engine() {
    let is_engine = |name: &str| name == "easylabs-engine" || name.starts_with("burn");
    for name in ["easylabs-core", "easylabs-live", "easylabs-gui"] {
        let reached = reached_from(name);
        // The walk found the crate the templates come from, so it follows the tables.
        assert!(reached.contains("easylabs-std"), "{name}: {reached:?}");
        let engine: Vec<&String> = reached.iter().filter(|found| is_engine(found)).collect();
        assert!(engine.is_empty(), "{name} needs {engine:?}");
    }
    // The worker computes: here the same walk does find the engine.
    assert!(
        reached_from("easylabs-worker")
            .iter()
            .any(|name| is_engine(name))
    );
}
