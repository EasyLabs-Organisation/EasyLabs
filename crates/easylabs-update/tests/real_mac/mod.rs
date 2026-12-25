//! Puts a program of a Mac together as `tools/package/package-macos.sh` does, with the tools of the
//! system: a real signature over everything in it, and a real disk image.

use crate::{
    let_it_start,
    support::{Content, files_below, list_of},
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

/// The program with the window, which only the signature seals, and the list of the other files.
const WINDOW: &str = "Contents/MacOS/easylabs-gui";
const LIST: &str = "Contents/Resources/easylabs-files.json";

/// Makes `EasyLabs.app` of the version `version` in the folder `place`, which must not exist yet, and
/// returns it. Each of its programs is `program`, and `files` are the other files in it, by their
/// paths.
pub fn app(place: &Path, version: &str, program: &[u8], files: &[(&str, &str)]) -> PathBuf {
    let app = place.join("EasyLabs.app");
    let write = |path: &str, content: &[u8]| {
        let file = app.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, content).unwrap();
        file
    };
    for name in ["easylabs-gui", "easylabs", "easylabs-worker"] {
        let_it_start(&write(&format!("Contents/MacOS/{name}"), program));
    }
    write("Contents/Info.plist", description(version).as_bytes());
    for (path, content) in files {
        write(path, content.as_bytes());
    }
    // From the inside out: the whole seals what lies in it, the list included.
    for name in ["easylabs", "easylabs-worker"] {
        let identifier = format!("org.example.{name}");
        let file = app.join("Contents/MacOS").join(name);
        run(Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--identifier", &identifier])
            .arg(file));
    }
    let mut listed = files_below(&app);
    listed.remove(WINDOW).unwrap();
    let listed: Vec<Content<'_>> = listed
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_slice()))
        .collect();
    write(LIST, list_of(version, "macos-arm64", &listed).as_bytes());
    run(Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&app));
    app
}

/// What the system reads about the program first.
fn description(version: &str) -> String {
    let lines: String = [
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleIdentifier", "org.example.easylabs"),
        ("CFBundleName", "EasyLabs"),
        ("CFBundleExecutable", "easylabs-gui"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
    ]
    .iter()
    .map(|(name, value)| format!("<key>{name}</key><string>{value}</string>\n"))
    .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\n{lines}</dict></plist>\n"
    )
}

/// The bytes of a disk image with everything in the folder `place`, made as the file `to`.
pub fn image(place: &Path, to: &Path) -> Vec<u8> {
    for _ in 0..5 {
        let made = Command::new("/usr/bin/hdiutil")
            .args(["create", "-volname", "EasyLabs", "-fs", "HFS+"])
            // As it is: packing whole programs takes long here.
            .args(["-format", "UDRO", "-srcfolder"])
            .args([place, to])
            .status()
            .unwrap();
        if made.success() {
            return fs::read(to).unwrap();
        }
        // While the system still looks at the new files it can say "Resource busy".
        let _ = fs::remove_file(to);
        thread::sleep(Duration::from_secs(5));
    }
    panic!("the disk image could not be made");
}

fn run(command: &mut Command) {
    let done = command.output().unwrap();
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{command:?}: {said}");
}
