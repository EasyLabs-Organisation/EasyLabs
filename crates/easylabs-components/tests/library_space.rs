//! The free space of the disk, asked of the operating system, as the library uses it.

mod library_support;

use easylabs_components::{CancelSignal, FreeSpace, library::SystemFreeSpace};
use library_support::{FakeServer, Reply, catalog, content, entry, file_url, open, scratch_folder};

#[test]
fn the_system_tells_the_free_space_of_the_folder_of_the_library() {
    let root = scratch_folder("space-system");
    let free = SystemFreeSpace.available_bytes(&root).unwrap();
    assert!(free > 0);
    // A folder that does not exist yet is asked through the folder above it.
    let below = root.join("downloads").join("not-yet");
    assert!(SystemFreeSpace.available_bytes(&below).unwrap() > 0);
}

#[test]
fn a_load_checks_the_real_free_space_before_it_starts() {
    let root = scratch_folder("space-load");
    let bytes = content(5_000, 2);
    let library = open(
        &root,
        &catalog(1, vec![entry("data.small", &[("small.txt", &bytes)])]),
    );
    let server = FakeServer::new();
    server.on(&file_url("small.txt"), vec![Reply::File(bytes.clone())]);
    let agreement = library.offer("data.small").unwrap().agree();
    let loaded = library
        .load(
            &agreement,
            server.as_ref(),
            &SystemFreeSpace,
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    assert_eq!(loaded.bytes, 5_000);
}
