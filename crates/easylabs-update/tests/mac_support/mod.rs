//! A program of a Mac as the tests play it: the folder `EasyLabs.app` with the list of its files and
//! a seal over everything in it, the disk image it comes in, and a computer that opens such an image
//! and says whether a seal is whole.
//!
//! The seal is a checksum over every other file, so it breaks like the signature of a real program:
//! with one byte that differs, one file too many or one too few.

#![allow(dead_code)]

use crate::support::{
    Content, FakeMachine, TestSignatures, Window, files_below, list_of, names_below, sha256,
    statement_for,
};
use easylabs_components::CancelSignal;
use easylabs_update::{Machine, Opened, Statement};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The name of the program in a disk image.
pub const APP: &str = "EasyLabs.app";

/// The files with a part of their own in a program of a Mac.
pub const WINDOW: &str = "Contents/MacOS/easylabs-gui";
pub const LIST: &str = "Contents/Resources/easylabs-files.json";
pub const SEAL: &str = "Contents/_CodeSignature/CodeResources";
pub const LICENCE: &str = "Contents/Resources/LICENSE";

/// A version of EasyLabs for a Mac. The file of each program says what that program answers when it
/// is asked for its version.
#[derive(Debug, Clone)]
pub struct App {
    pub version: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl App {
    /// The version `version` with everything a program needs, and a file that says which one it is.
    pub fn new(version: &str) -> Self {
        let mut app = Self {
            version: version.to_owned(),
            files: BTreeMap::new(),
        };
        for program in ["easylabs-gui", "easylabs", "easylabs-worker"] {
            let says = format!("{program} {version}\n");
            app = app.with(&format!("Contents/MacOS/{program}"), &says);
        }
        app.with(
            "Contents/Info.plist",
            &format!("<plist>{version}</plist>\n"),
        )
        .with(LICENCE, "MIT\n")
        .with("Contents/Resources/assets/fonts/letters.ttf", "letters")
        .with(
            "Contents/Resources/remote/linux-x86_64/easylabs-worker",
            &format!("easylabs-worker {version} for Linux\n"),
        )
    }

    /// The same with the file `path`.
    pub fn with(mut self, path: &str, content: &str) -> Self {
        let content = content.as_bytes().to_vec();
        self.files.insert(path.to_owned(), content);
        self
    }

    /// The list of its files, which cannot name the window and the seal.
    pub fn list(&self) -> String {
        let listed = self.files.iter().filter(|(path, _)| *path != WINDOW);
        let listed: Vec<Content<'_>> = listed
            .map(|(path, content)| (path.as_str(), content.as_slice()))
            .collect();
        list_of(&self.version, "macos-arm64", &listed)
    }

    /// Every file of the program, with its list and its seal.
    pub fn folder(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = self.files.clone();
        files.insert(LIST.to_owned(), self.list().into_bytes());
        files.insert(SEAL.to_owned(), seal_of(&files).into_bytes());
        files
    }

    /// Its disk image, with what people find beside the program.
    pub fn image(&self) -> Image {
        let mut image = Image::default();
        for (path, content) in self.folder() {
            let content = String::from_utf8(content).unwrap();
            image.0.push((format!("{APP}/{path}"), Part::File, content));
        }
        image.with("README.txt", Part::File, "Read me\n").with(
            "Applications",
            Part::Link,
            "/Applications",
        )
    }

    /// What the release of this version says about the disk image `image`, signed by us.
    pub fn statement_for(&self, image: &[u8]) -> Statement {
        let signed = statement_for("macos-arm64", &self.version, image);
        Statement::read(&signed, &TestSignatures::OURS).unwrap()
    }
}

/// The seal over `files`, without the file it stands in.
fn seal_of(files: &BTreeMap<String, Vec<u8>>) -> String {
    let sealed = files.iter().filter(|(path, _)| *path != SEAL);
    let lines: String = sealed
        .map(|(path, content)| format!("{} {path}\n", sha256(content)))
        .collect();
    sha256(lines.as_bytes())
}

/// What the seal of the program `app` says about it.
pub fn check_seal(app: &Path) -> Result<(), String> {
    let files = files_below(app);
    let seal = files.get(SEAL).ok_or("code object is not signed at all")?;
    if seal_of(&files).as_bytes() == seal.as_slice() {
        Ok(())
    } else {
        Err("a sealed resource is missing or invalid".to_owned())
    }
}

/// The kinds of things in a disk image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    File,
    Folder,
    /// Its content is the place it leads to.
    Link,
}

/// A disk image as the tests write it: one line for each thing in it.
#[derive(Debug, Clone, Default)]
pub struct Image(pub Vec<(String, Part, String)>);

impl Image {
    /// The same with the thing `path`, in the place of the one of that name.
    pub fn with(self, path: &str, kind: Part, content: &str) -> Self {
        let mut image = self.without(path);
        let part = (path.to_owned(), kind, content.to_owned());
        image.0.push(part);
        image
    }

    /// The same without the thing `path` and without everything below it.
    pub fn without(mut self, path: &str) -> Self {
        let below = format!("{path}/");
        self.0
            .retain(|(there, _, _)| there != path && !there.starts_with(&below));
        self
    }

    /// The bytes of the file.
    pub fn bytes(&self) -> Vec<u8> {
        let parts: Vec<_> = self
            .0
            .iter()
            .map(|(path, kind, content)| serde_json::json!([path, format!("{kind:?}"), content]))
            .collect();
        serde_json::to_vec(&parts).unwrap()
    }

    /// Puts what is in the file `image` into the folder `at`.
    fn open(image: &Path, at: &Path) {
        let bytes = fs::read(image).unwrap();
        let parts: Vec<(String, String, String)> = serde_json::from_slice(&bytes).unwrap();
        for (path, kind, content) in parts {
            let place = at.join(path);
            fs::create_dir_all(place.parent().unwrap()).unwrap();
            match kind.as_str() {
                "File" => fs::write(&place, content).unwrap(),
                "Folder" => fs::create_dir_all(&place).unwrap(),
                _ => link(&content, &place),
            }
        }
    }
}

#[cfg(unix)]
fn link(to: &str, place: &Path) {
    std::os::unix::fs::symlink(to, place).unwrap();
}

#[cfg(not(unix))]
fn link(_to: &str, _place: &Path) {
    panic!("these tests make no links here");
}

/// What happens beside while a window opens, for the program whose window it is.
pub type Meanwhile = Box<dyn Fn(&Path) + Send + Sync>;

/// A Mac of a test.
pub struct FakeMac {
    /// What it has in common with every other computer of a test.
    pub machine: FakeMachine,
    /// What it says instead of opening a disk image.
    pub refuses: Option<&'static str>,
    /// What it was asked for: `open`, `close`, and `check` with the name of the folder around the
    /// program.
    pub asked: Mutex<Vec<String>>,
    /// Happens before a window an exchange opens says anything.
    pub meanwhile: Option<Meanwhile>,
}

impl FakeMac {
    /// A Mac whose windows behave like `window`.
    pub fn new(window: Window) -> Self {
        Self {
            machine: FakeMachine::new(window),
            refuses: None,
            asked: Mutex::default(),
            meanwhile: None,
        }
    }

    /// What it was asked for so far.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn note(&self, what: &str) {
        self.asked.lock().unwrap().push(what.to_owned());
    }
}

impl Machine for FakeMac {
    fn free_bytes(&self, folder: &Path) -> std::io::Result<u64> {
        self.machine.free_bytes(folder)
    }

    fn version(&self, program: &Path, stop: &CancelSignal) -> Result<String, String> {
        self.machine.version(program, stop)
    }

    fn start(&self, program: &Path, arguments: &[OsString]) -> std::io::Result<Box<dyn Opened>> {
        if let Some(meanwhile) = &self.meanwhile {
            meanwhile(&app_of(program));
        }
        self.machine.start(program, arguments)
    }

    fn open_image(&self, image: &Path, at: &Path, _stop: &CancelSignal) -> Result<(), String> {
        self.note("open");
        assert!(names_below(at).is_empty(), "the folder has to be empty");
        if let Some(why) = self.refuses {
            return Err(why.to_owned());
        }
        Image::open(image, at);
        Ok(())
    }

    fn close_image(&self, at: &Path) -> Result<(), String> {
        self.note("close");
        for entry in fs::read_dir(at).map_err(|error| error.to_string())? {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                fs::remove_dir_all(entry.path()).unwrap();
            } else {
                fs::remove_file(entry.path()).unwrap();
            }
        }
        Ok(())
    }

    fn check_seal(&self, app: &Path) -> Result<(), String> {
        let around = app.parent().unwrap().file_name().unwrap();
        self.note(&format!("check in {}", around.to_string_lossy()));
        check_seal(app)
    }
}

/// The program that `program`, one of the programs in it, belongs to.
pub fn app_of(program: &Path) -> PathBuf {
    program.ancestors().nth(3).unwrap().to_path_buf()
}
