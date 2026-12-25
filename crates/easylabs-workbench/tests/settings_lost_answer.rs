//! A save whose last step was carried out although it reported an error must not throw away
//! the only copy of the settings it replaced.

mod common;

use common::{names_in, scratch_folder};
use easylabs_ir::faults::{FileSystem, on_this_thread};
use easylabs_workbench::{AppSettings, EasyLabsHome};
use std::{fs, io};

/// The settings of a newer version are copied aside before they are replaced. The rename
/// onto `settings.json` takes effect, and the answer gets lost, as on a network drive whose
/// connection drops: the newer settings then have to be there still, under either name.
#[test]
fn the_newer_settings_survive_a_save_that_took_effect_and_reported_an_error() {
    let home = EasyLabsHome::at(scratch_folder("lost-answer").join("EasyLabs"));
    fs::create_dir_all(home.root()).unwrap();
    let newer = br#"{"schema_version": 999, "written_by": "a newer version"}"#;
    fs::write(home.settings_file(), newer).unwrap();
    let file_system = FileSystem {
        rename: Box::new(|from, to| {
            fs::rename(from, to)?;
            // ERROR_UNEXP_NET_ERR
            Err(io::Error::from_raw_os_error(59))
        }),
        ..FileSystem::default()
    };
    let result = on_this_thread(file_system, || AppSettings::default().save(&home));
    let names = names_in(home.root());
    let kept = names
        .iter()
        .any(|name| fs::read(home.root().join(name)).is_ok_and(|bytes| bytes == newer));
    assert!(
        kept,
        "the newer settings are gone; the folder holds {names:?}, the save answered {result:?}"
    );
}
