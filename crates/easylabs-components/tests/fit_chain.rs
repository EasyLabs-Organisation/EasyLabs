//! An entry fits the computer only if everything it depends on fits too: a model whose
//! runtime needs an NVIDIA card does not fit a computer without one. And it fits only if the
//! disk has room for what is still to be loaded.

mod common;

use common::{Published, catalog, computer, entry, open, scratch_folder};
use easylabs_components::{
    CancelSignal, Checked, EntryState, FreeSpace, HardwareProfile, InstallOptions, Mismatch,
    Progress,
};
use std::{io, path::Path};

#[test]
fn a_model_does_not_fit_when_its_runtime_does_not() {
    let folder = scratch_folder("fit-chain");
    let published = Published::new(folder.join("source"));
    let mut runtime = entry("runtime.cuda", "1", &[("r.bin", b"r")], &[]);
    runtime["requirements"]["gpu_vendor"] = serde_json::json!(["nvidia"]);
    let model = entry("model.small", "1", &[("m.bin", b"m")], &["runtime.cuda"]);
    let document = catalog(1, vec![runtime, model]);
    published.set_catalog(&document);
    published.put("runtime.cuda", "1", "r.bin", b"r");
    published.put("model.small", "1", "m.bin", b"m");
    let components = open(&folder.join("components"), &document);

    let status = components
        .status("model.small", &computer())
        .expect("listed");
    assert!(!status.fit.is_suitable(), "{status:?}");
    assert!(
        matches!(&status.state, EntryState::NotSuitable { mismatches }
            if matches!(mismatches.as_slice(), [Mismatch::GraphicsCard { .. }])),
        "{status:?}"
    );
    let offer = components.offer("model.small").expect("offer");
    let error = components
        .install(
            &offer,
            &published.source(),
            &InstallOptions {
                profile: computer(),
                allow_unsuitable: false,
            },
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        )
        .expect_err("does not fit");
    assert_eq!(error.code(), "EL-COMP-303");
    std::fs::remove_dir_all(folder).expect("clean up");
}

#[test]
fn an_entry_larger_than_the_free_disk_space_does_not_fit_and_is_not_installed() {
    let folder = scratch_folder("fit-space");
    let published = Published::new(folder.join("source"));
    let runtime = entry("runtime.cpu", "1", &[("r.bin", b"r")], &[]);
    let model = entry("model.small", "1", &[("m.bin", b"m")], &["runtime.cpu"]);
    let document = catalog(1, vec![runtime, model]);
    published.set_catalog(&document);
    published.put("runtime.cpu", "1", "r.bin", b"r");
    published.put("model.small", "1", "m.bin", b"m");
    let components = open(&folder.join("components"), &document);
    let full_disk = HardwareProfile {
        free_disk_mib: Some(0),
        ..computer()
    };
    let roomy_disk = HardwareProfile {
        free_disk_mib: Some(10),
        ..computer()
    };

    // The model and the runtime it still needs take room.
    let status = components
        .status("model.small", &full_disk)
        .expect("listed");
    assert_eq!(
        status.state,
        EntryState::NotSuitable {
            mismatches: vec![Mismatch::DiskSpace {
                needed_mib: 1,
                free_mib: 0
            }]
        }
    );
    // A full disk is not overruled by "install anyway": the files could not be written.
    let offer = components.offer("runtime.cpu").expect("offer");
    let error = components
        .install(
            &offer,
            &published.source(),
            &InstallOptions {
                profile: full_disk.clone(),
                allow_unsuitable: true,
            },
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        )
        .expect_err("no room");
    assert_eq!(error.code(), "EL-COMP-303");
    assert!(components.leftovers().unwrap().is_empty());

    let options = InstallOptions {
        profile: roomy_disk,
        allow_unsuitable: false,
    };
    for id in ["runtime.cpu", "model.small"] {
        let offer = components.offer(id).expect("offer");
        components
            .install(
                &offer,
                &published.source(),
                &options,
                &mut |_: &Progress| {},
                &CancelSignal::new(),
            )
            .expect("installed");
    }
    // Installed, nothing is left to load: a full disk does not make it unfit.
    let status = components
        .status("model.small", &full_disk)
        .expect("listed");
    assert!(status.fit.is_suitable(), "{status:?}");
    assert_eq!(
        status.state,
        EntryState::Installed {
            version: "1".to_owned(),
            checked: Checked::Unchanged
        }
    );
    std::fs::remove_dir_all(folder).expect("clean up");
}

/// A disk that tells the bytes free, or nothing.
struct Disk(Option<u64>);

impl FreeSpace for Disk {
    fn available_bytes(&self, _folder: &Path) -> io::Result<u64> {
        self.0
            .ok_or_else(|| io::Error::other("the disk did not answer"))
    }
}

/// The free space an install counts: what the disk tells now, or what the profile names,
/// the smaller if both tell; never an unknown space taken as enough, also not when an
/// unfit entry is to be installed anyway.
#[test]
fn an_install_never_takes_an_unknown_free_space_as_enough() {
    const MIB: u64 = 1024 * 1024;
    let named = |free: Option<u64>| InstallOptions {
        profile: HardwareProfile {
            free_disk_mib: free,
            ..computer()
        },
        allow_unsuitable: true,
    };
    // (named by the profile, told by the disk, the code of the refusal or None)
    let cases: [(Option<u64>, Option<u64>, Option<&str>); 6] = [
        (None, None, Some("EL-COMP-318")),
        (None, Some(0), Some("EL-COMP-303")),
        (Some(10), Some(0), Some("EL-COMP-303")),
        (Some(0), Some(10 * MIB), Some("EL-COMP-303")),
        (Some(10), None, None),
        (None, Some(10 * MIB), None),
    ];
    for (profile, disk, refused) in cases {
        let folder = scratch_folder("fit-unknown-space");
        let published = Published::new(folder.join("source"));
        let document = catalog(1, vec![entry("runtime.cpu", "1", &[("r.bin", b"r")], &[])]);
        published.set_catalog(&document);
        published.put("runtime.cpu", "1", "r.bin", b"r");
        let components = open(&folder.join("components"), &document);
        let offer = components.offer("runtime.cpu").expect("offer");
        let result = components.install_with_space(
            &offer,
            &published.source(),
            &named(profile),
            &Disk(disk),
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        );
        let case = format!("profile {profile:?}, disk {disk:?}");
        match refused {
            Some(code) => {
                let error = result.expect_err(&case);
                assert_eq!(error.code(), code, "{case}: {error}");
                assert!(components.leftovers().unwrap().is_empty(), "{case}");
                assert!(
                    !folder
                        .join("components")
                        .join("installed")
                        .join("runtime.cpu")
                        .exists(),
                    "{case}"
                );
            }
            None => {
                result.unwrap_or_else(|error| panic!("{case}: {error}"));
            }
        }
        std::fs::remove_dir_all(folder).expect("clean up");
    }
}
