//! The package of a release: what its list says is what comes out of it, file by file, and
//! nothing ever lands outside the folder it is unpacked to.

mod support;

use easylabs_components::CancelSignal;
use easylabs_ir::{VerifiedFile, verify_file};
use easylabs_update::{
    InstallError, LIST_FILE, PackageList, Statement, System, UpdateError, unpack,
};
use support::{
    Content, Scratch, TestSignatures, Zip, list_of, package, sha256, statement_for, statement_of,
};

const VERSION: &str = "0.2.0";

/// The files of a small package.
const FILES: [Content<'static>; 5] = [
    ("LICENSE", b"MIT\n"),
    (
        "assets/fonts/font.ttf",
        b"letters, letters, letters, letters",
    ),
    ("easylabs-gui.exe", b"the window"),
    ("easylabs-worker.exe", b"the worker"),
    ("easylabs.exe", b"the command line"),
];

/// Writes `bytes` to `scratch` and opens it as the package that was signed.
fn checked(scratch: &Scratch, bytes: &[u8]) -> VerifiedFile {
    let path = scratch.write("package.zip", bytes);
    verify_file(&path, &sha256(bytes), Some(bytes.len() as u64), 1 << 30).unwrap()
}

/// Unpacks `bytes`, a package of [`VERSION`], to the folder `new` of `scratch`.
fn unpacked(scratch: &Scratch, bytes: &[u8]) -> Result<PackageList, InstallError> {
    let signed = statement_of(VERSION, bytes);
    let statement = Statement::read(&signed, &TestSignatures::OURS).unwrap();
    let zip = checked(scratch, bytes);
    unpack(
        zip,
        &statement,
        &System::WINDOWS,
        &scratch.path("new"),
        &CancelSignal::new(),
        &mut |_, _| {},
    )
}

/// The error of a package that is ours and cannot be used, with a folder that got nothing
/// beside `new`.
fn refused(bytes: &[u8]) -> InstallError {
    let scratch = Scratch::new("refused");
    let error = unpacked(&scratch, bytes).unwrap_err();
    let outside: Vec<String> = scratch
        .files("")
        .into_keys()
        .filter(|name| name != "package.zip" && !name.starts_with("new/"))
        .collect();
    assert!(outside.is_empty(), "{outside:?}");
    error
}

fn is_damaged(error: &InstallError) -> bool {
    matches!(error, InstallError::Damaged { .. })
}

#[test]
fn a_package_comes_out_as_its_list_says() {
    let scratch = Scratch::new("whole");
    let mut told = Vec::new();
    let bytes = package(VERSION, &FILES);
    let signed = statement_of(VERSION, &bytes);
    let statement = Statement::read(&signed, &TestSignatures::OURS).unwrap();
    let list = unpack(
        checked(&scratch, &bytes),
        &statement,
        &System::WINDOWS,
        &scratch.path("new"),
        &CancelSignal::new(),
        &mut |done, total| told.push((done, total)),
    )
    .unwrap();
    let found = scratch.files("new");
    assert_eq!(found.len(), FILES.len() + 1);
    for (path, content) in FILES {
        assert_eq!(found[path], content, "{path}");
    }
    // The list is a file of the package like the others and stands in what was read.
    let of_list = list.files().iter().find(|file| file.path == LIST_FILE);
    assert_eq!(of_list.unwrap().sha256, sha256(&found[LIST_FILE]));
    assert_eq!(list.files().len(), found.len());
    assert_eq!(list.version().to_string(), VERSION);
    // The progress only grows and ends at the whole.
    let total: u64 = list.files().iter().map(|file| file.bytes).sum();
    assert!(told.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert_eq!(told.last(), Some(&(total, total)));
}

/// Where a file needs a right to be started, the programs get it, and nothing else does.
#[cfg(unix)]
#[test]
fn only_the_programs_of_a_package_may_be_started() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("rights");
    let list = unpacked(&scratch, &package(VERSION, &FILES)).unwrap();
    for file in list.files() {
        let path = scratch.path(&format!("new/{}", file.path));
        let rights = std::fs::metadata(path).unwrap().permissions().mode();
        let is_program = System::WINDOWS.programs().contains(&file.path.as_str());
        assert_eq!(rights & 0o111 != 0, is_program, "{}: {rights:o}", file.path);
    }
}

/// What `package.ps1` makes, byte for byte: written by the ZIP writer of .NET.
#[test]
fn a_package_written_by_the_script_is_read() {
    let hex = include_str!("script_package.hex").replace(['\r', '\n'], "");
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .map(|index| u8::from_str_radix(&hex[2 * index..2 * index + 2], 16).unwrap())
        .collect();
    let scratch = Scratch::new("script");
    let list = unpacked(&scratch, &bytes).unwrap();
    assert_eq!(list.files().len(), 5);
    let found = scratch.files("new");
    assert_eq!(
        found["easylabs-gui.exe"],
        "the window ".repeat(6).as_bytes()
    );
    assert_eq!(
        found["easylabs.exe"],
        "the command line ".repeat(4).as_bytes()
    );
    assert_eq!(found["assets/empty.txt"], b"");
}

#[test]
fn a_file_may_also_stand_in_the_package_as_it_is() {
    let list = list_of(VERSION, "windows-x86_64", &FILES);
    let mut zip = Zip::default();
    zip.store("EasyLabs/easylabs-files.json", list.as_bytes());
    for (path, content) in FILES {
        zip.store(&format!("EasyLabs/{path}"), content);
    }
    let scratch = Scratch::new("stored");
    unpacked(&scratch, &zip.finish()).unwrap();
    assert_eq!(scratch.files("new")["LICENSE"], b"MIT\n");
}

/// Names that lead out of the folder, in the list and in the ZIP file.
#[test]
fn no_name_leads_out_of_the_folder() {
    for name in [
        "../evil.txt",
        "assets/../../evil.txt",
        "/evil.txt",
        "//server/share/evil.txt",
        "C:/evil.txt",
        "C:evil.txt",
        "..\\evil.txt",
        "evil.txt:stream",
        "./evil.txt",
        "nul",
        "assets//evil.txt",
        "evil.txt.",
        "evil ",
        "",
    ] {
        let mut files = FILES.to_vec();
        files.push((name, b"evil"));
        // As the script would write it if it let such a name through: a backslash doubled.
        let list = list_of(VERSION, "windows-x86_64", &files).replace('\\', "\\\\");
        let mut zip = Zip::default();
        for (path, content) in &files {
            zip.add(&format!("EasyLabs/{path}"), content);
        }
        zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
        assert!(is_damaged(&refused(&zip.finish())), "{name:?} in both");

        // A name only the ZIP file has is not in the list.
        let list = list_of(VERSION, "windows-x86_64", &FILES);
        for entry in [format!("EasyLabs/{name}"), name.to_owned()] {
            let mut zip = Zip::default();
            for (path, content) in FILES {
                zip.add(&format!("EasyLabs/{path}"), content);
            }
            zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
            zip.add(&entry, b"evil");
            assert!(is_damaged(&refused(&zip.finish())), "{entry:?} in the ZIP");
        }
    }
}

#[test]
fn the_files_are_exactly_those_of_the_list() {
    let of = |listed: &[Content<'_>], packed: &[Content<'_>]| {
        let list = list_of(VERSION, "windows-x86_64", listed);
        let mut zip = Zip::default();
        for (path, content) in packed {
            zip.add(&format!("EasyLabs/{path}"), content);
        }
        zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
        zip.finish()
    };
    let mut other = FILES;
    other[0].1 = b"mit\n";
    let mut longer = FILES;
    longer[0].1 = b"MIT, and more than the list says\n";
    let mut shorter = FILES;
    shorter[0].1 = b"M";
    let mut twice = FILES.to_vec();
    twice.push(FILES[0]);
    let mut other_case = FILES.to_vec();
    other_case.push(("license", b"MIT\n"));
    let mut below_a_file = FILES.to_vec();
    below_a_file.push(("LICENSE/more", b"x"));
    for (what, package) in [
        ("one is missing", of(&FILES, &FILES[1..])),
        ("one is not listed", of(&FILES[1..], &FILES)),
        ("another content", of(&FILES, &other)),
        ("more than listed", of(&FILES, &longer)),
        ("less than listed", of(&FILES, &shorter)),
        ("twice in the ZIP", of(&FILES, &twice)),
        ("twice in both", of(&twice, &twice)),
        ("one name in two cases", of(&other_case, &other_case)),
        ("a file as a folder", of(&below_a_file, &below_a_file)),
        (
            "no worker",
            of(
                &[FILES[0], FILES[2], FILES[4]],
                &[FILES[0], FILES[2], FILES[4]],
            ),
        ),
        ("nothing", of(&[], &[])),
    ] {
        assert!(is_damaged(&refused(&package)), "{what}");
    }
    // No list at all, as in the packages of the first versions.
    let mut zip = Zip::default();
    for (path, content) in FILES {
        zip.add(&format!("EasyLabs/{path}"), content);
    }
    assert!(is_damaged(&refused(&zip.finish())));
}

/// The list keeps to itself what EasyLabs keeps in the folder for an update.
#[test]
fn the_list_names_no_file_of_the_update_itself() {
    for name in [
        "easylabs-update/journal.json",
        "EasyLabs-Update/x",
        "easylabs-files.json",
        "Easylabs-Files.json",
    ] {
        let mut files = FILES.to_vec();
        files.push((name, b"x"));
        let list = list_of(VERSION, "windows-x86_64", &files);
        assert!(PackageList::parse(list.as_bytes()).is_err(), "{name}");
    }
}

#[test]
fn a_list_of_another_form_is_told_from_a_wrong_one() {
    let list = list_of(VERSION, "windows-x86_64", &FILES);
    assert!(PackageList::parse(list.as_bytes()).is_ok());
    let newer = list.replace(
        "\"schema_version\": 1",
        "\"schema_version\": 2, \"more\": []",
    );
    assert!(matches!(
        PackageList::parse(newer.as_bytes()),
        Err(InstallError::NewerForm)
    ));
    for wrong in [
        String::new(),
        "[]".to_owned(),
        list.replace("schema_version", "schema"),
        list.replace("\"bytes\": 4", "\"bytes\": -4"),
        list.replace("\"bytes\": 4", "\"bytes\": 4, \"more\": 1"),
        list.replace(VERSION, "newest"),
        list.replace(&sha256(b"MIT\n"), "00"),
        list.replace(&sha256(b"MIT\n"), &sha256(b"MIT\n").to_uppercase()),
        list.replace("\"bytes\": 4", "\"bytes\": 18446744073709551615"),
        list.replace("\"bytes\": 4", "\"bytes\": 9000000000"),
    ] {
        let error = PackageList::parse(wrong.as_bytes()).unwrap_err();
        assert!(is_damaged(&error), "{wrong}: {error}");
    }
}

/// The version stands in the signed text, in the list and in the programs: one that differs
/// is an old release under a new name.
#[test]
fn a_package_of_another_version_or_system_is_not_this_release() {
    let scratch = Scratch::new("other");
    let error = unpacked(&scratch, &package("0.1.0", &FILES)).unwrap_err();
    assert!(matches!(error, InstallError::OtherRelease), "{error}");
    let list = list_of(VERSION, "linux-x86_64", &FILES);
    let mut zip = Zip::default();
    for (path, content) in FILES {
        zip.add(&format!("EasyLabs/{path}"), content);
    }
    zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
    let scratch = Scratch::new("other-system");
    let error = unpacked(&scratch, &zip.finish()).unwrap_err();
    assert!(matches!(error, InstallError::OtherRelease), "{error}");
}

/// The signed text names one package by its size and its checksum. Another one, however whole
/// it is and whatever version it carries, is not unpacked in its place.
#[test]
fn only_the_package_the_signed_text_names_is_unpacked() {
    let mut other_content = FILES;
    other_content[0].1 = b"mit\n";
    let mut one_more = FILES.to_vec();
    one_more.push(("more.txt", b"more"));
    let signed = statement_of(VERSION, &package(VERSION, &FILES));
    let statement = Statement::read(&signed, &TestSignatures::OURS).unwrap();
    for other in [
        package(VERSION, &other_content),
        package(VERSION, &one_more),
    ] {
        let scratch = Scratch::new("not-the-named-one");
        let error = unpack(
            checked(&scratch, &other),
            &statement,
            &System::WINDOWS,
            &scratch.path("new"),
            &CancelSignal::new(),
            &mut |_, _| {},
        )
        .unwrap_err();
        assert_eq!(error, InstallError::OtherFile);
        assert_eq!(scratch.files("").len(), 1, "something was unpacked");
    }
}

/// On a Mac the signature over the whole program seals the list, and is itself in two files. The list
/// cannot name those, and says nothing more than it can know.
#[test]
fn the_list_of_a_mac_leaves_out_what_only_the_signature_seals() {
    let line = "Contents/MacOS/easylabs";
    let worker = "Contents/MacOS/easylabs-worker";
    let files: [Content<'_>; 2] = [(line, b"the command line"), (worker, b"the worker")];
    let list_of_a_mac = |files: &[Content<'_>]| list_of(VERSION, "macos-arm64", files);
    let list = list_of_a_mac(&files);
    let read = PackageList::parse(list.as_bytes()).unwrap();
    let names: Vec<&str> = read.files().iter().map(|file| file.path.as_str()).collect();
    assert_eq!(names, [line, worker, System::MACOS.list_file()]);
    // The two others are still needed, whatever else is there.
    for missing in files {
        let error = PackageList::parse(list_of_a_mac(&[missing]).as_bytes()).unwrap_err();
        assert!(is_damaged(&error), "{error}");
    }
    // A list that names one of the two, or itself, was not made by our script.
    for own in [
        "Contents/MacOS/easylabs-gui",
        "Contents/_CodeSignature/CodeResources",
        "Contents/Resources/easylabs-files.json",
        "contents/resources/EasyLabs-Files.json",
    ] {
        let list = list_of_a_mac(&[files[0], files[1], (own, b"own")]);
        let error = PackageList::parse(list.as_bytes()).unwrap_err();
        assert!(is_damaged(&error), "{own}: {error}");
    }
}

/// Nothing but a Mac opens a disk image, and nobody takes one for a package of another kind.
#[test]
fn a_disk_image_is_not_unpacked_like_the_others() {
    let bytes = package(VERSION, &FILES);
    let signed = statement_for("macos-arm64", VERSION, &bytes);
    let statement = Statement::read(&signed, &TestSignatures::OURS).unwrap();
    let scratch = Scratch::new("image");
    let error = unpack(
        checked(&scratch, &bytes),
        &statement,
        &System::MACOS,
        &scratch.path("new"),
        &CancelSignal::new(),
        &mut |_, _| {},
    )
    .unwrap_err();
    assert!(is_damaged(&error), "{error}");
    assert_eq!(scratch.files("").len(), 1, "something was unpacked");
}

/// The three programs have other names on another system, so its list is no broken one.
#[test]
fn a_list_for_another_system_names_the_programs_of_that_system() {
    let files: [Content<'_>; 3] = [
        ("easylabs", b"the command line"),
        ("easylabs-gui", b"the window"),
        ("easylabs-worker", b"the worker"),
    ];
    let list = list_of(VERSION, "linux-x86_64", &files);
    let read = PackageList::parse(list.as_bytes()).unwrap();
    assert_eq!(read.system(), "linux-x86_64");
    // The same names are not enough where the programs end in .exe.
    let list = list_of(VERSION, "windows-x86_64", &files);
    assert!(is_damaged(
        &PackageList::parse(list.as_bytes()).unwrap_err()
    ));
    // A package for the other system stays what it is: whole, and not for this one.
    let refused_with = |list: &str| {
        let mut zip = Zip::default();
        for (path, content) in files {
            zip.add(&format!("EasyLabs/{path}"), content);
        }
        zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
        refused(&zip.finish())
    };
    let error = refused_with(&list_of(VERSION, "linux-x86_64", &files));
    assert_eq!(error, InstallError::OtherRelease);
    // One for this system without its programs is damaged, whatever version it says it is.
    for version in [VERSION, "0.1.0"] {
        let error = refused_with(&list_of(version, "windows-x86_64", &files));
        assert!(is_damaged(&error), "{version}: {error}");
    }
}

/// Kinds of ZIP files the script never writes.
#[test]
fn other_kinds_of_zip_files_are_refused() {
    let list = list_of(VERSION, "windows-x86_64", &FILES);
    for (what, flags, method) in [("encrypted", 1, 0), ("bzip2", 0, 12), ("Zstandard", 0, 93)] {
        let mut zip = Zip::default();
        zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
        for (path, content) in &FILES[1..] {
            zip.add(&format!("EasyLabs/{path}"), content);
        }
        zip.entry("EasyLabs/LICENSE", flags, method, b"MIT\n", 4);
        assert!(is_damaged(&refused(&zip.finish())), "{what}");
    }
}

/// A file that unpacks to far more than its size in the list stops at that size.
#[test]
fn a_file_never_gets_larger_than_the_list_says() {
    let much = vec![0_u8; 32 << 20];
    let list = list_of(VERSION, "windows-x86_64", &FILES);
    let mut zip = Zip::default();
    zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
    for (path, content) in &FILES[1..] {
        zip.add(&format!("EasyLabs/{path}"), content);
    }
    zip.add("EasyLabs/LICENSE", &much);
    let scratch = Scratch::new("much");
    assert!(is_damaged(&unpacked(&scratch, &zip.finish()).unwrap_err()));
    let written: usize = scratch.files("new").values().map(Vec::len).sum();
    assert!(written < 1 << 20, "{written} bytes were written");
}

/// The ZIP file cut short anywhere, and one byte of it changed in many places: an answer each
/// time, never a crash, and never a file beside the folder.
#[test]
fn a_broken_package_is_refused_and_breaks_nothing() {
    let whole = package(VERSION, &FILES);
    for end in 1..whole.len() {
        assert!(is_damaged(&refused(&whole[..end])), "cut to {end} bytes");
    }
    for index in (0..whole.len()).step_by(5) {
        let mut changed = whole.clone();
        changed[index] ^= 0xff;
        let scratch = Scratch::new("changed");
        // Bytes that say nothing, such as a time, may change; what comes out is right then.
        if unpacked(&scratch, &changed).is_ok() {
            let found = scratch.files("new");
            for (path, content) in FILES {
                assert_eq!(found[path], content, "byte {index}, {path}");
            }
        }
        for name in scratch.files("").into_keys() {
            assert!(
                name == "package.zip" || name.starts_with("new/"),
                "byte {index}: {name}"
            );
        }
    }
}

#[test]
fn unpacking_stops_when_it_is_not_wanted_any_more() {
    let scratch = Scratch::new("stopped");
    let bytes = package(VERSION, &FILES);
    let signed = statement_of(VERSION, &bytes);
    let statement = Statement::read(&signed, &TestSignatures::OURS).unwrap();
    let stop = CancelSignal::new();
    let error = unpack(
        checked(&scratch, &bytes),
        &statement,
        &System::WINDOWS,
        &scratch.path("new"),
        &stop.clone(),
        &mut |done, _| {
            if done > 0 {
                stop.cancel();
            }
        },
    )
    .unwrap_err();
    assert!(
        matches!(error, InstallError::Net(UpdateError::Cancelled)),
        "{error}"
    );
    assert!(scratch.files("new").len() < FILES.len() + 1);
}

#[test]
fn the_list_of_a_folder_says_whether_it_came_from_a_package() {
    let scratch = Scratch::new("folder");
    assert!(PackageList::of_folder(scratch.folder()).unwrap().is_none());
    let list = list_of("0.1.0", "windows-x86_64", &FILES);
    scratch.write(LIST_FILE, list.as_bytes());
    let read = PackageList::of_folder(scratch.folder()).unwrap().unwrap();
    assert_eq!(read.version().to_string(), "0.1.0");
    scratch.write(LIST_FILE, b"something else");
    assert!(PackageList::of_folder(scratch.folder()).is_err());
}
