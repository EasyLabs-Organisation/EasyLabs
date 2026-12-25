//! Error messages name places below the root of the components, never the folders above
//! it, which hold the name of the person's account.

mod common;

use common::{Published, catalog, computer, entry, limits, open, scratch_folder};
use easylabs_components::{CancelSignal, Catalog, Components, InstallOptions};
use std::fs;

#[test]
fn errors_of_the_disk_name_paths_below_the_root_only() {
    let folder = scratch_folder("messages");
    let root = folder.join("store");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("installed"), b"a file where a folder belongs").unwrap();
    let document = catalog(1, vec![entry("model", "1", &[("m", b"m")], &[])]);
    let catalog = Catalog::from_json(&common::bytes_of(&document), &limits()).unwrap();
    let error = Components::open(&root, catalog, limits()).unwrap_err();
    let text = error.to_string();
    assert!(text.contains("\"installed\""), "{text}");
    assert!(!text.contains(&*folder.to_string_lossy()), "{text}");

    let root = folder.join("second");
    let published = Published::new(folder.join("source"));
    published.put("model", "1", "m", b"m");
    let components = open(&root, &document);
    let files = components.files_folder("model").unwrap();
    fs::create_dir_all(files.join("m")).unwrap();
    let error = components
        .install(
            &components.offer("model").unwrap(),
            &published.source(),
            &InstallOptions {
                profile: computer(),
                allow_unsuitable: false,
            },
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    let text = error.to_string();
    assert!(text.contains("\"files/m\""), "{text}");
    assert!(!text.contains(&*folder.to_string_lossy()), "{text}");
    fs::remove_dir_all(folder).unwrap();
}
