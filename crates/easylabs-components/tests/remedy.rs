//! The state of an entry, as `Components::status` shows it, offers an install or a removal
//! only where it does what it promises: an install puts the listed version in place and
//! keeps every byte of the person, a removal deletes what is provably EasyLabs's. What is
//! not offered changes nothing when it is tried anyway. The table of what is offered is
//! written down here, from what each state is.

mod common;

use common::{Published, catalog, computer, entry, open, scratch_folder};
use easylabs_components::{CancelSignal, Components, EntryState, InstallOptions, Progress};
use std::{
    fs,
    path::{Path, PathBuf},
};

const ID: &str = "model";

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

/// Every regular file below `folder` with its content; a file in its place has no name.
fn contents(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    if folder.is_file() {
        found.push((String::new(), fs::read(folder).unwrap()));
    }
    let mut open = vec![(folder.to_path_buf(), String::new())];
    while let Some((path, prefix)) = open.pop() {
        let Ok(items) = fs::read_dir(&path) else {
            continue;
        };
        for item in items.flatten() {
            let name = format!("{prefix}{}", item.file_name().to_string_lossy());
            if item.file_type().unwrap().is_dir() {
                open.push((item.path(), format!("{name}/")));
            } else {
                found.push((name, fs::read(item.path()).unwrap()));
            }
        }
    }
    found.sort();
    found
}

#[derive(Debug, Clone, Copy)]
enum Made {
    Missing,
    Shortened,
    ChangedFound,
    ChangedUnseen,
    NoReceiptIdentical,
    NoReceiptForeign,
    InvalidReceipt,
    NotAFolder,
    JournalGarbage,
}

/// (install, remove) offered in each state.
fn offered(made: Made) -> (bool, bool) {
    match made {
        Made::Missing | Made::Shortened | Made::ChangedFound => (true, true),
        Made::ChangedUnseen => (false, true),
        Made::NoReceiptIdentical => (true, false),
        Made::NoReceiptForeign | Made::InvalidReceipt | Made::NotAFolder | Made::JournalGarbage => {
            (false, false)
        }
    }
}

struct Case {
    folder: PathBuf,
    published: Published,
    components: Components,
}

impl Case {
    fn new(made: Made) -> Self {
        let folder = scratch_folder(&format!("remedy-{made:?}").to_lowercase());
        let published = Published::new(folder.join("source"));
        let document = catalog(
            1,
            vec![entry(ID, "1", &[("m", b"m1"), ("sub/c", b"c1")], &[])],
        );
        published.set_catalog(&document);
        published.put(ID, "1", "m", b"m1");
        published.put(ID, "1", "sub/c", b"c1");
        let components = open(&folder.join("store"), &document);
        let case = Self {
            folder,
            published,
            components,
        };
        if !matches!(made, Made::NotAFolder) {
            case.install().unwrap();
        }
        let entry_folder = case.entry_folder();
        let m = entry_folder.join("files").join("m");
        match made {
            Made::Missing => fs::remove_file(&m).unwrap(),
            Made::Shortened => fs::write(&m, b"m").unwrap(),
            Made::ChangedFound => {
                fs::write(&m, b"M1").unwrap();
                case.components.verify(ID).unwrap_err();
            }
            Made::ChangedUnseen => fs::write(&m, b"M1").unwrap(),
            Made::NoReceiptIdentical => fs::remove_file(entry_folder.join("receipt.json")).unwrap(),
            Made::NoReceiptForeign => {
                fs::remove_file(entry_folder.join("receipt.json")).unwrap();
                fs::write(&m, b"mine!").unwrap();
            }
            Made::InvalidReceipt => fs::write(entry_folder.join("receipt.json"), b"[").unwrap(),
            Made::NotAFolder => {
                fs::create_dir_all(entry_folder.parent().unwrap()).unwrap();
                fs::write(&entry_folder, b"a file of the person").unwrap();
            }
            Made::JournalGarbage => fs::write(
                case.components
                    .layout()
                    .journal()
                    .join(format!("{ID}.json")),
                b"no journal",
            )
            .unwrap(),
        }
        case
    }

    fn install(&self) -> Result<(), easylabs_components::InstallError> {
        self.components
            .install(
                &self.components.offer(ID).unwrap(),
                &self.published.source(),
                &options(),
                &mut |_: &Progress| {},
                &CancelSignal::new(),
            )
            .map(|_| ())
    }

    fn entry_folder(&self) -> PathBuf {
        self.components.layout().entry_folder(ID).unwrap()
    }

    /// The content of every file of the person: everything in the folder of the entry but
    /// the receipt and the listed files with their listed content.
    fn of_the_person(&self) -> Vec<Vec<u8>> {
        contents(&self.entry_folder())
            .into_iter()
            .filter(|(path, content)| {
                !matches!(
                    (path.as_str(), content.as_slice()),
                    ("receipt.json", _) | ("files/m", b"m1") | ("files/sub/c", b"c1")
                )
            })
            .map(|(_, content)| content)
            .collect()
    }

    fn keeps(&self, person: &[Vec<u8>]) -> bool {
        let now: Vec<Vec<u8>> = contents(&self.entry_folder())
            .into_iter()
            .map(|(_, content)| content)
            .collect();
        person.iter().all(|bytes| now.contains(bytes))
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

const ALL: [Made; 9] = [
    Made::Missing,
    Made::Shortened,
    Made::ChangedFound,
    Made::ChangedUnseen,
    Made::NoReceiptIdentical,
    Made::NoReceiptForeign,
    Made::InvalidReceipt,
    Made::NotAFolder,
    Made::JournalGarbage,
];

#[test]
fn the_status_offers_exactly_what_cures_each_state() {
    let mut wrong = Vec::new();
    for made in ALL {
        let case = Case::new(made);
        let status = case.components.status(ID, &computer()).unwrap();
        let shown = (status.can_install(), status.can_remove());
        if shown != offered(made) {
            wrong.push(format!(
                "{made:?}: offers (install, remove) = {shown:?}, the table says {:?}; {:?}, {:?}",
                offered(made),
                status.state,
                status.remedy
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_install_does_what_the_status_promises() {
    for made in ALL {
        let case = Case::new(made);
        let person = case.of_the_person();
        let before = contents(&case.components.layout().installed());
        let result = case.install();
        if offered(made).0 {
            result.unwrap_or_else(|error| panic!("{made:?}: offered install failed: {error}"));
            case.components.verify(ID).unwrap();
            assert!(
                matches!(
                    case.components.status(ID, &computer()).unwrap().state,
                    EntryState::Installed { .. }
                ),
                "{made:?}"
            );
            assert!(
                case.keeps(&person),
                "{made:?}: bytes of the person were lost"
            );
        } else if !matches!(made, Made::ChangedUnseen) {
            result.expect_err(&format!("{made:?}: an install that is not offered worked"));
            assert_eq!(
                contents(&case.components.layout().installed()),
                before,
                "{made:?}"
            );
        }
    }
}

#[test]
fn a_removal_does_what_the_status_promises() {
    for made in ALL {
        let case = Case::new(made);
        let person = case.of_the_person();
        let before = contents(&case.components.layout().installed());
        let result = case.components.remove(ID);
        if offered(made).1 {
            result.unwrap_or_else(|error| panic!("{made:?}: offered removal failed: {error}"));
            let left = contents(&case.entry_folder());
            assert!(
                !left.iter().any(|(path, content)| matches!(
                    (path.as_str(), content.as_slice()),
                    ("receipt.json", _) | ("files/m", b"m1") | ("files/sub/c", b"c1")
                )),
                "{made:?}: {left:?}"
            );
            assert!(
                case.keeps(&person),
                "{made:?}: bytes of the person were lost"
            );
            let status = case.components.status(ID, &computer()).unwrap();
            assert!(!status.can_remove(), "{made:?}: removing again is offered");
        } else {
            assert_eq!(
                contents(&case.components.layout().installed()),
                before,
                "{made:?}"
            );
        }
    }
}
