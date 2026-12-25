//! A recipe is saved to its file, and no work of another program is replaced without being
//! asked for.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{Core, GraphBase, Project};
use easylabs_ir::{
    JsonFile, Recipe,
    faults::{FileSystem, on_this_thread},
};
use std::{fs, io::ErrorKind, path::PathBuf};

const DEFAULT: &str = "recipes/default.json";

struct Lab {
    _scratch: Scratch,
    core: Core,
    project: Project,
    folder: PathBuf,
}

fn lab(name: &str) -> Lab {
    let scratch = Scratch::new(name);
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let folder = scratch.path("lab");
    let project = core.create_project(&folder, "lab", "tiny-bytes").unwrap();
    Lab {
        _scratch: scratch,
        core,
        project,
        folder,
    }
}

/// `recipe` with other steps, so that its content differs.
fn stepping(recipe: &Recipe, steps: u64) -> Recipe {
    Recipe {
        steps,
        ..recipe.clone()
    }
}

#[test]
fn a_saved_recipe_is_there_when_the_project_is_opened_again() {
    let lab = lab("recipe-round");
    let read = lab.core.load_recipe(&lab.project, DEFAULT).unwrap();
    let mine = stepping(&read, 77);
    let base = GraphBase::Read(read.fingerprint().unwrap());
    let saved = lab
        .core
        .save_recipe(&lab.project, DEFAULT, &mine, &base)
        .unwrap();
    assert!(saved.left_over.is_none());
    let project = lab.core.open_project(&lab.folder).unwrap();
    assert_eq!(project.recipes, [DEFAULT]);
    let again = lab.core.load_recipe(&project, DEFAULT).unwrap();
    assert_eq!(again, mine);
    // What the save said is what the next read finds, so the next save goes through.
    assert_eq!(again.fingerprint().unwrap(), saved.fingerprint);
    let next = stepping(&read, 78);
    lab.core
        .save_recipe(
            &project,
            DEFAULT,
            &next,
            &GraphBase::Read(saved.fingerprint),
        )
        .unwrap();
}

#[test]
fn a_recipe_changed_by_another_program_is_replaced_only_on_purpose() {
    let lab = lab("recipe-changed");
    let read = lab.core.load_recipe(&lab.project, DEFAULT).unwrap();
    let base = GraphBase::Read(read.fingerprint().unwrap());
    let mine = stepping(&read, 77);
    let others: [Vec<u8>; 2] = [
        stepping(&read, 99).to_json().unwrap(),
        b"half a recipe".to_vec(),
    ];
    for theirs in others {
        fs::write(lab.folder.join(DEFAULT), &theirs).unwrap();
        for base in [&base, &GraphBase::New] {
            let error = lab
                .core
                .save_recipe(&lab.project, DEFAULT, &mine, base)
                .unwrap_err();
            assert_eq!(error.code(), "EL-CORE-029", "{base:?}: {error}");
            assert!(error.to_string().contains(DEFAULT), "{error}");
        }
        assert_eq!(fs::read(lab.folder.join(DEFAULT)).unwrap(), theirs);
    }
    lab.core
        .save_recipe(&lab.project, DEFAULT, &mine, &GraphBase::Any)
        .unwrap();
    assert_eq!(lab.core.load_recipe(&lab.project, DEFAULT).unwrap(), mine);
    // A file that holds the same recipe already is no conflict.
    lab.core
        .save_recipe(&lab.project, DEFAULT, &mine, &GraphBase::New)
        .unwrap();
}

#[test]
fn a_project_without_recipes_gets_its_first_one() {
    let lab = lab("recipe-first");
    let read = lab.core.load_recipe(&lab.project, DEFAULT).unwrap();
    fs::remove_dir_all(lab.folder.join("recipes")).unwrap();
    // Also a recipe no run can start from yet is kept.
    let unfinished = Recipe {
        data: String::new(),
        ..read
    };
    lab.core
        .save_recipe(&lab.project, DEFAULT, &unfinished, &GraphBase::New)
        .unwrap();
    let project = lab.core.open_project(&lab.folder).unwrap();
    assert_eq!(project.recipes, [DEFAULT]);
    assert_eq!(lab.core.load_recipe(&project, DEFAULT).unwrap(), unfinished);
}

#[test]
fn a_recipe_is_written_only_to_a_file_for_recipes() {
    let lab = lab("recipe-name");
    let read = lab.core.load_recipe(&lab.project, DEFAULT).unwrap();
    for path in [
        "graphs/main.json",
        "recipes/../easylabs.json",
        "recipes/a/b.json",
        "recipes/a.toml",
        "../recipes/a.json",
    ] {
        let error = lab
            .core
            .save_recipe(&lab.project, path, &read, &GraphBase::Any)
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-022", "{path}: {error}");
    }
}

#[test]
fn a_full_disk_leaves_the_old_recipe_as_it_was() {
    let lab = lab("recipe-full");
    let read = lab.core.load_recipe(&lab.project, DEFAULT).unwrap();
    let before = fs::read(lab.folder.join(DEFAULT)).unwrap();
    let full = FileSystem {
        rename: Box::new(|_, _| Err(ErrorKind::StorageFull.into())),
        ..FileSystem::default()
    };
    let base = GraphBase::Read(read.fingerprint().unwrap());
    let mine = stepping(&read, 77);
    on_this_thread(full, || {
        lab.core.save_recipe(&lab.project, DEFAULT, &mine, &base)
    })
    .unwrap_err();
    assert_eq!(fs::read(lab.folder.join(DEFAULT)).unwrap(), before);
}
