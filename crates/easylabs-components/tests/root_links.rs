//! Nothing is written, read or deleted outside the folder of the components: not when a
//! folder of it is a link or junction, and not when the folder itself or a folder above it
//! is replaced by one after it was opened.

mod common;

use common::{
    Published, catalog, computer, entry, files_below, folder_link, folder_link_to_go_through,
    limits, open, scratch_folder,
};
use easylabs_components::{
    CancelSignal, Catalog, Components, EntryState, InstallOptions, Progress,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

fn document() -> serde_json::Value {
    catalog(
        1,
        vec![entry("model", "1", &[("m", b"m1"), ("sub/c", b"c1")], &[])],
    )
}

fn published(folder: &Path) -> Published {
    let published = Published::new(folder.join("source"));
    published.set_catalog(&document());
    published.put("model", "1", "m", b"m1");
    published.put("model", "1", "sub/c", b"c1");
    published
}

fn built_in() -> Catalog {
    Catalog::from_json(&common::bytes_of(&document()), &limits()).unwrap()
}

fn install(components: &Components, published: &Published) -> Result<(), String> {
    let offer = components
        .offer("model")
        .map_err(|error| error.to_string())?;
    components
        .install(
            &offer,
            &published.source(),
            &options(),
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Every file below `folder` with its content.
fn snapshot(folder: &Path) -> Vec<(String, Vec<u8>)> {
    files_below(folder)
        .into_iter()
        .map(|path| {
            let bytes = fs::read(folder.join(&path)).unwrap();
            (path, bytes)
        })
        .collect()
}

#[test]
fn a_folder_of_the_store_that_is_a_link_is_refused_and_nothing_is_written_outside() {
    for name in [
        "installed",
        "staging",
        "journal",
        "locks",
        "downloads",
        "checks",
    ] {
        let folder = scratch_folder(&format!("link-{name}"));
        let published = published(&folder);
        let outside = folder.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), b"keep").unwrap();
        let root = folder.join("store");
        fs::create_dir_all(&root).unwrap();
        folder_link(&root.join(name), &outside);

        match Components::open(&root, built_in(), limits()) {
            Ok(components) => {
                let installed = install(&components, &published);
                let removed = components.remove("model").map(|_| ());
                let cleaned = components.clean_up().map(|_| ());
                panic!(
                    "\"{name}\" as a link was taken: {installed:?} {removed:?} {cleaned:?}; outside: {:?}",
                    files_below(&outside)
                );
            }
            Err(error) => {
                let message = error.to_string();
                assert!(message.contains("link"), "{name}: {message}");
                assert!(
                    !message.contains(&*folder.to_string_lossy()),
                    "{name}: the message names a folder of the computer: {message}"
                );
            }
        }
        assert_eq!(files_below(&outside), ["keep.txt"], "{name}");
        fs::remove_dir_all(folder).unwrap();
    }
}

#[test]
fn a_store_reached_through_a_link_works_only_in_the_folder_it_leads_to() {
    let folder = scratch_folder("link-root");
    let published = published(&folder);
    let real = folder.join("real");
    fs::create_dir_all(&real).unwrap();
    let link = folder.join("store");
    if !folder_link_to_go_through(&link, &real) {
        fs::remove_dir_all(folder).unwrap();
        return;
    }
    let components = Components::open(&link, built_in(), limits()).unwrap();
    install(&components, &published).unwrap();
    assert_eq!(
        fs::canonicalize(components.layout().root()).unwrap(),
        fs::canonicalize(&real).unwrap()
    );
    assert_eq!(
        fs::read(real.join("installed").join("model").join("files").join("m")).unwrap(),
        b"m1"
    );
    // Pointing the link elsewhere afterwards changes nothing about where it works.
    let elsewhere = folder.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    easylabs_ir::test_links::remove_link(&link);
    assert!(folder_link_to_go_through(&link, &elsewhere));
    components.remove("model").unwrap();
    assert!(files_below(&elsewhere).is_empty());
    assert!(!real.join("installed").join("model").exists());
    drop(components);
    fs::remove_dir_all(folder).unwrap();
}

/// The store `folder/above/store` with `model` installed, then `above` moved aside and
/// replaced by a junction to `folder/elsewhere`, which holds a copy of the store. Returns
/// the components opened before the swap and the copy.
fn swapped_above(test: &str) -> (PathBuf, Published, Components, PathBuf) {
    let folder = scratch_folder(test);
    let published = published(&folder);
    let above = folder.join("above");
    let root = above.join("store");
    fs::create_dir_all(&root).unwrap();
    let components = open(&root, &document());
    install(&components, &published).unwrap();
    // The copy holds the same files, so that a step that went there would find its entry.
    let elsewhere = folder.join("elsewhere");
    for path in files_below(&above) {
        let target = elsewhere.join(&path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(above.join(&path), target).unwrap();
    }
    for name in [
        "installed",
        "staging",
        "journal",
        "locks",
        "downloads",
        "checks",
    ] {
        fs::create_dir_all(elsewhere.join("store").join(name)).unwrap();
    }
    fs::rename(&above, folder.join("above-moved")).unwrap();
    folder_link(&above, &elsewhere);
    (folder, published, components, elsewhere)
}

#[test]
fn a_folder_above_the_store_swapped_for_a_link_after_opening_stops_every_step() {
    let (folder, published, components, elsewhere) = swapped_above("link-above");
    let before = snapshot(&elsewhere);
    assert!(install(&components, &published).is_err());
    assert!(components.remove("model").is_err());
    assert!(components.verify("model").is_err());
    assert!(components.open_for_use("model").is_err());
    assert!(components.clean_up().is_err());
    assert!(components.leftovers().is_err());
    assert!(!matches!(
        components.status("model", &computer()).unwrap().state,
        EntryState::Installed { .. }
    ));
    assert_eq!(snapshot(&elsewhere), before);
    drop(components);
    fs::remove_dir_all(folder).unwrap();
}

/// A store folder that is a link that cannot be followed, as every link in a session that
/// may not go through one, or one whose target is gone, is refused with the reason the
/// system gives for not reaching it, not as a folder that could not be created because it
/// is already there. Nothing is made in its place.
#[test]
fn a_store_reached_through_a_link_that_cannot_be_followed_says_why() {
    let folder = scratch_folder("link-root-not-followed");
    let gone = folder.join("gone");
    fs::create_dir_all(&gone).unwrap();
    let link = folder.join("store");
    folder_link(&link, &gone);
    fs::remove_dir(&gone).unwrap();
    let reason = fs::canonicalize(&link).unwrap_err().to_string();
    let error = Components::open(&link, built_in(), limits()).unwrap_err();
    let easylabs_components::StoreError::Io {
        operation,
        path,
        detail,
    } = &error;
    assert_eq!(
        (*operation, path.as_str(), detail.as_str()),
        ("resolving", ".", reason.as_str()),
        "{error}"
    );
    assert!(fs::symlink_metadata(&gone).is_err(), "nothing was made");
    easylabs_ir::test_links::remove_link(&link);
    fs::remove_dir_all(folder).unwrap();
}
