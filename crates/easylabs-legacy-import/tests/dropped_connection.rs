//! A migration in which one file got its name although the step reported an error, as on a
//! network drive whose connection drops for a moment: the file has its name, so the
//! migration goes on and finishes.

mod common;

use common::{limits, put, sample_bytes, scratch};
use easylabs_ir::faults::{FileSystem, on_this_thread};
use easylabs_legacy_import::{IMPORT_FOLDER, MigrationOptions, migrate};
use std::{cell::Cell, ffi::OsStr, fs, io, path::Path};

#[test]
fn a_migration_whose_file_got_its_name_despite_an_error_finishes_whole() {
    let old = scratch("dropped-old");
    for file in ["job.json", "train.txt", "sft.jsonl", "eval.jsonl"] {
        put(
            &old,
            &format!("job/{file}"),
            &sample_bytes(&format!("job/{file}")),
        );
    }
    let new = scratch("dropped-new");
    let options = MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    };
    let first = Cell::new(true);
    let file_system = FileSystem {
        link: Box::new(move |from, to| {
            fs::hard_link(from, to)?;
            let of_the_project =
                to.parent().and_then(Path::file_name) != Some(OsStr::new(IMPORT_FOLDER));
            if of_the_project && first.replace(false) {
                // ERROR_UNEXP_NET_ERR
                return Err(io::Error::from_raw_os_error(59));
            }
            Ok(())
        }),
        ..FileSystem::default()
    };
    let done = on_this_thread(file_system, || migrate(&old, &new, &options, &limits()));
    let done = done
        .map(|migration| migration.left_over)
        .map_err(|error| error.to_string());
    let part_files = new.join(IMPORT_FOLDER).join("temp").exists();
    let project = new.join("easylabs.toml").is_file();
    let _ = fs::remove_dir_all(&new);
    let _ = fs::remove_dir_all(&old);
    assert_eq!(done, Ok(Vec::new()));
    assert!(project, "the project file is there");
    assert!(!part_files, "no part file stays");
}
