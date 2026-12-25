//! The package for Linux, a `tar.gz` file: what its list says is what comes out of it, and
//! whatever else a tar file can hold is refused, whether it would do harm or not.

mod support;

use easylabs_components::CancelSignal;
use easylabs_ir::verify_file;
use easylabs_update::{
    InstallError, LIST_FILE, PackageList, Statement, System, UpdateError, unpack,
};
use support::{
    Content, Scratch, TAR_BLOCK, Tar, TestSignatures, gzip, linux_package, list_of, package,
    sha256, statement_for, tar_header,
};

const VERSION: &str = "0.2.0";
const SYSTEM: &str = "linux-x86_64";
const LIST: &str = "EasyLabs/easylabs-files.json";

/// The files of a small package.
const FILES: [Content<'static>; 6] = [
    ("LICENSE", b"MIT\n"),
    (
        "assets/fonts/font.ttf",
        b"letters, letters, letters, letters",
    ),
    ("easylabs", b"the command line"),
    ("easylabs-gui", b"the window"),
    ("easylabs-worker", b"the worker"),
    ("remote/linux-x86_64/easylabs-worker", b"the worker"),
];

/// Unpacks `bytes`, a package of [`VERSION`], to the folder `new` of `scratch`, and tells `told`
/// how far it is.
fn unpacked_with(
    scratch: &Scratch,
    bytes: &[u8],
    stop: &CancelSignal,
    told: &mut dyn FnMut(u64, u64),
) -> Result<PackageList, InstallError> {
    let signed = statement_for(SYSTEM, VERSION, bytes);
    let statement = Statement::read(&signed, &TestSignatures::OURS).unwrap();
    let path = scratch.write("package.tar.gz", bytes);
    let package = verify_file(&path, &sha256(bytes), Some(bytes.len() as u64), 1 << 30).unwrap();
    let into = scratch.path("new");
    unpack(package, &statement, &System::LINUX, &into, stop, told)
}

fn unpacked(scratch: &Scratch, bytes: &[u8]) -> Result<PackageList, InstallError> {
    unpacked_with(scratch, bytes, &CancelSignal::new(), &mut |_, _| {})
}

/// What is there beside the package and the folder it is unpacked to.
fn outside(scratch: &Scratch) -> Vec<String> {
    let is_other = |name: &String| name != "package.tar.gz" && !name.starts_with("new/");
    scratch.files("").into_keys().filter(is_other).collect()
}

/// The error of a package that is ours and cannot be used, which left nothing beside `new`.
fn refused(bytes: &[u8]) -> InstallError {
    let scratch = Scratch::new("tar-refused");
    let error = unpacked(&scratch, bytes).unwrap_err();
    assert_eq!(outside(&scratch), Vec::<String>::new());
    error
}

#[track_caller]
fn assert_damaged(bytes: &[u8], what: &str) {
    let error = refused(bytes);
    let is_damaged = matches!(error, InstallError::Damaged { .. });
    assert!(is_damaged, "{what}: {error}");
}

/// A package that begins as it should: with its folder and the list of `listed`.
fn begun(listed: &[Content<'_>]) -> Tar {
    let mut tar = Tar::default();
    tar.folder("EasyLabs/");
    tar.file(LIST, list_of(VERSION, SYSTEM, listed).as_bytes());
    tar
}

#[test]
fn a_package_comes_out_as_its_list_says() {
    let scratch = Scratch::new("tar-whole");
    let mut told = Vec::new();
    let bytes = linux_package(VERSION, &FILES);
    let list = unpacked_with(
        &scratch,
        &bytes,
        &CancelSignal::new(),
        &mut |done, total| {
            told.push((done, total));
        },
    )
    .unwrap();
    let found = scratch.files("new");
    assert_eq!(found.len(), FILES.len() + 1);
    for (path, content) in FILES {
        assert_eq!(found[path], content, "{path}");
    }
    let of_list = list.files().iter().find(|file| file.path == LIST_FILE);
    assert_eq!(of_list.unwrap().sha256, sha256(&found[LIST_FILE]));
    assert_eq!(list.files().len(), found.len());
    assert_eq!(list.version().to_string(), VERSION);
    assert_eq!(list.system(), SYSTEM);
    // The progress only grows and ends at the whole.
    let total: u64 = list.files().iter().map(|file| file.bytes).sum();
    assert!(told.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    assert_eq!(told.last(), Some(&(total, total)));
}

/// What `package.sh` makes, byte for byte: written by GNU tar and gzip.
#[test]
fn a_package_written_by_the_script_is_read() {
    let hex = include_str!("script_package_linux.hex").replace(['\r', '\n'], "");
    let bytes: Vec<u8> = (0..hex.len() / 2)
        .map(|index| u8::from_str_radix(&hex[2 * index..2 * index + 2], 16).unwrap())
        .collect();
    let scratch = Scratch::new("tar-script");
    let list = unpacked(&scratch, &bytes).unwrap();
    assert_eq!(list.files().len(), 6);
    let found = scratch.files("new");
    assert_eq!(found["easylabs-gui"], "the window ".repeat(6).as_bytes());
    assert_eq!(found["easylabs"], "the command line ".repeat(4).as_bytes());
    let worker = "the worker ".repeat(5);
    assert_eq!(found["easylabs-worker"], worker.as_bytes());
    let for_machines = &found["remote/linux-x86_64/easylabs-worker"];
    assert_eq!(for_machines, worker.as_bytes());
    assert_eq!(found["assets/empty.txt"], b"");
}

/// The three programs and the worker for other machines can be started, and nothing else can,
/// whatever the archive says about it.
#[cfg(unix)]
#[test]
fn only_programs_may_be_started() {
    use std::os::unix::fs::PermissionsExt;
    let mut tar = begun(&FILES);
    for folder in ["assets", "assets/fonts", "remote", "remote/linux-x86_64"] {
        tar.folder(&format!("EasyLabs/{folder}/"));
    }
    for (path, content) in FILES {
        let mut header = tar_header(&format!("EasyLabs/{path}"), b'0', content.len());
        let rights = if path == "LICENSE" {
            b"0007777"
        } else {
            b"0000000"
        };
        header[100..107].copy_from_slice(rights);
        tar.entry(header, content);
    }
    let scratch = Scratch::new("tar-rights");
    let list = unpacked(&scratch, &tar.finish()).unwrap();
    for file in list.files() {
        let place = scratch.path(&format!("new/{}", file.path));
        let rights = std::fs::metadata(place).unwrap().permissions().mode();
        let is_program = file
            .path
            .rsplit('/')
            .next()
            .unwrap()
            .starts_with("easylabs")
            && file.path != LIST_FILE;
        assert_eq!(rights & 0o111 != 0, is_program, "{}: {rights:o}", file.path);
        assert_eq!(rights & 0o7000, 0, "{}: {rights:o}", file.path);
        assert_ne!(rights & 0o400, 0, "{}: {rights:o}", file.path);
    }
}

/// Names that lead out of the folder, in the list and in the archive.
#[test]
fn no_name_leads_out_of_the_folder() {
    for name in [
        "../evil.txt",
        "assets/../../evil.txt",
        "/evil.txt",
        "//server/share/evil.txt",
        "C:/evil.txt",
        "..\\evil.txt",
        "./evil.txt",
        "nul",
        "assets//evil.txt",
        "evil.txt.",
        "",
    ] {
        let mut files = FILES.to_vec();
        files.push((name, b"evil"));
        let list = list_of(VERSION, SYSTEM, &files).replace('\\', "\\\\");
        let mut tar = Tar::default();
        tar.folder("EasyLabs/");
        tar.file(LIST, list.as_bytes());
        tar.files(&FILES);
        tar.file(&format!("EasyLabs/{name}"), b"evil");
        assert_damaged(&tar.finish(), &format!("{name:?} in both"));

        // A name only the archive has is not in the list.
        for entry in [format!("EasyLabs/{name}"), name.to_owned()] {
            let mut tar = begun(&FILES);
            tar.files(&FILES);
            tar.file(&entry, b"evil");
            assert_damaged(&tar.finish(), &format!("the file {entry:?}"));
            let mut tar = begun(&FILES);
            tar.files(&FILES);
            tar.folder(&format!("{entry}/"));
            assert_damaged(&tar.finish(), &format!("the folder {entry:?}"));
        }
    }
}

#[test]
fn the_files_are_exactly_those_of_the_list() {
    let of = |listed: &[Content<'_>], packed: &[Content<'_>]| {
        let mut tar = begun(listed);
        tar.files(packed);
        tar.finish()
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
    for (what, package) in [
        ("one is missing", of(&FILES, &FILES[1..])),
        ("one is not listed", of(&FILES[1..], &FILES)),
        ("another content", of(&FILES, &other)),
        ("more than listed", of(&FILES, &longer)),
        ("less than listed", of(&FILES, &shorter)),
        ("twice in the archive", of(&FILES, &twice)),
        ("twice in both", of(&twice, &twice)),
        ("one name in two cases", of(&other_case, &other_case)),
        ("no worker", of(&FILES[..4], &FILES[..4])),
        ("nothing", of(&[], &[])),
    ] {
        assert_damaged(&package, what);
    }
}

/// A folder comes once, before or after what is in it, and only if a file of the list lies there.
#[test]
fn the_folders_are_those_the_files_lie_in() {
    let mut tar = begun(&FILES);
    for (path, content) in FILES {
        tar.file(&format!("EasyLabs/{path}"), content);
    }
    tar.folder("EasyLabs/assets/fonts/");
    let scratch = Scratch::new("tar-folders");
    unpacked(&scratch, &tar.finish()).unwrap();
    for name in [
        "EasyLabs/",
        "EasyLabs/more/",
        "EasyLabs/assets/fonts/more/",
        "EasyLabs/LICENSE/",
        "EasyLabs/assets/",
        "EasyLabs//",
        "EasyLabs/assets//",
    ] {
        let mut tar = begun(&FILES);
        tar.files(&FILES);
        tar.folder(name);
        assert_damaged(&tar.finish(), name);
    }
    // One with a content, and one without the slash.
    for header in [
        tar_header("EasyLabs/assets/", b'5', 4),
        tar_header("EasyLabs/assets", b'5', 0),
    ] {
        let mut tar = begun(&FILES);
        tar.entry(header, b"");
        for (path, content) in FILES {
            tar.file(&format!("EasyLabs/{path}"), content);
        }
        assert_damaged(&tar.finish(), "a folder that is none");
    }
}

/// Links, devices, long names, notes for all files, files with holes and whatever else a tar file
/// has a letter for. Each of them stands where a file of the list is due.
#[test]
fn nothing_but_plain_files_and_folders_is_taken() {
    for kind in (0..=u8::MAX).filter(|kind| !b"05".contains(kind)) {
        for name in ["EasyLabs/LICENSE", "././@LongLink"] {
            let mut tar = begun(&FILES);
            tar.entry(tar_header(name, kind, 4), b"MIT\n");
            tar.files(&FILES[1..]);
            assert_damaged(&tar.finish(), &format!("the kind {kind} of {name}"));
        }
    }
    // A link names the file it leads to, and has no content.
    for (kind, target) in [
        (b'1', "EasyLabs/easylabs-worker"),
        (b'2', "../../.profile"),
        (b'0', "EasyLabs/easylabs-worker"),
    ] {
        let mut tar = begun(&FILES);
        tar.files(&FILES[..5]);
        tar.folder("EasyLabs/remote/");
        tar.folder("EasyLabs/remote/linux-x86_64/");
        let bytes: &[u8] = if kind == b'0' { FILES[5].1 } else { b"" };
        let mut header = tar_header(&format!("EasyLabs/{}", FILES[5].0), kind, bytes.len());
        header[157..157 + target.len()].copy_from_slice(target.as_bytes());
        tar.entry(header, bytes);
        assert_damaged(&tar.finish(), &format!("a link of the kind {kind}"));
    }
}

/// A header that is not what GNU tar writes for a plain file.
#[test]
fn a_header_is_read_to_the_last_byte() {
    let with = |change: &dyn Fn(&mut [u8; TAR_BLOCK])| {
        let mut header = tar_header("EasyLabs/LICENSE", b'0', 4);
        change(&mut header);
        let mut tar = begun(&FILES);
        tar.entry(header, b"MIT\n");
        tar.files(&FILES[1..]);
        tar.finish()
    };
    let scratch = Scratch::new("tar-header");
    unpacked(&scratch, &with(&|_| {})).unwrap();
    let put = |header: &mut [u8; TAR_BLOCK], at: usize, part: &[u8]| {
        header[at..at + part.len()].copy_from_slice(part);
    };
    for (what, package) in [
        ("POSIX", with(&|header| put(header, 257, b"ustar\x0000"))),
        ("no magic", with(&|header| put(header, 257, &[0; 8]))),
        (
            "a size in bytes",
            with(&|header| put(header, 124, b"\x80\0\0\0\0\0\0\0\0\0\0\x04")),
        ),
        ("no size", with(&|header| put(header, 124, &[0; 12]))),
        (
            "a size with a sign",
            with(&|header| put(header, 124, b"-0000000004\0")),
        ),
        (
            "a front part of the name",
            with(&|header| put(header, 345, b"..")),
        ),
        (
            "a file with holes",
            with(&|header| put(header, 386, b"00000000000\0")),
        ),
        ("a last byte", with(&|header| put(header, 511, b"x"))),
        (
            "a name behind the name",
            with(&|header| put(header, 17, b"/../../evil")),
        ),
    ] {
        assert_damaged(&package, what);
    }
    // One wrong bit in it, or in what fills a content up, and the archive is not read on.
    let mut tar = begun(&FILES);
    let start = tar.bytes.len();
    tar.files(&FILES);
    let whole = tar.unpacked();
    for at in [start, start + 130, start + 150, start + 500, start + 516] {
        let mut changed = whole.clone();
        changed[at] ^= 1;
        assert_damaged(&gzip(&changed), &format!("the byte {}", at - start));
    }
}

/// Whoever reads the list first knows every file before it is written.
#[test]
fn the_list_comes_first() {
    let list = list_of(VERSION, SYSTEM, &FILES);
    let mut late = Tar::default();
    late.folder("EasyLabs/");
    late.files(&FILES);
    late.file(LIST, list.as_bytes());
    assert_damaged(&late.finish(), "the list at the end");
    let mut none = Tar::default();
    none.folder("EasyLabs/");
    none.files(&FILES);
    assert_damaged(&none.finish(), "no list");
    let mut no_folder = Tar::default();
    no_folder.file(LIST, list.as_bytes());
    no_folder.files(&FILES);
    assert_damaged(&no_folder.finish(), "no folder");
    let mut file_as_folder = Tar::default();
    file_as_folder.file("EasyLabs/", b"");
    file_as_folder.file(LIST, list.as_bytes());
    file_as_folder.files(&FILES);
    assert_damaged(&file_as_folder.finish(), "a file called like the folder");
    let mut twice = begun(&FILES);
    twice.file(LIST, list.as_bytes());
    twice.files(&FILES);
    assert_damaged(&twice.finish(), "the list twice");
    assert_damaged(&Tar::default().finish(), "an empty archive");

    // An endless list is not read to its end.
    let mut long = Tar::default();
    long.folder("EasyLabs/");
    let filled = format!("{list}{}", " ".repeat(1 << 20));
    long.file(LIST, filled.as_bytes());
    long.files(&FILES);
    assert_damaged(&long.finish(), "a list of more than a MiB");
}

/// Behind the last file comes the end, and behind the end nothing.
#[test]
fn nothing_stands_behind_the_end() {
    let whole = || {
        let mut tar = begun(&FILES);
        tar.files(&FILES);
        tar
    };
    let entries = whole().bytes.len();
    // The end as short as it can be: two empty headers.
    let short = whole().unpacked()[..entries + 2 * TAR_BLOCK].to_vec();
    let scratch = Scratch::new("tar-end");
    unpacked(&scratch, &gzip(&short)).unwrap();
    let with = |more: &[u8]| {
        let mut bytes = short.clone();
        bytes.extend_from_slice(more);
        gzip(&bytes)
    };
    let mut second = Tar::default();
    second.file("EasyLabs/evil.txt", b"evil");
    for (what, package) in [
        ("no end", gzip(&short[..entries])),
        ("half an end", gzip(&short[..entries + TAR_BLOCK])),
        ("a byte", with(b"x")),
        ("a second archive", with(&second.unpacked())),
        ("zeros without an end", with(&vec![0; 1 << 20])),
    ] {
        assert_damaged(&package, what);
    }
    let mut parts = gzip(&short);
    parts.extend_from_slice(&gzip(b"more"));
    assert_damaged(&parts, "a second packed part");
    let mut bytes = gzip(&short);
    bytes.push(0);
    assert_damaged(&bytes, "a byte behind the packed part");
}

/// A file that unpacks to far more than its size in the list is not even begun.
#[test]
fn a_file_never_gets_larger_than_the_list_says() {
    let much = vec![0_u8; 32 << 20];
    let mut tar = begun(&FILES);
    tar.files(&FILES[1..]);
    tar.file("EasyLabs/LICENSE", &much);
    let scratch = Scratch::new("tar-much");
    let error = unpacked(&scratch, &tar.finish()).unwrap_err();
    assert!(matches!(error, InstallError::Damaged { .. }), "{error}");
    let written = scratch.files("new");
    assert!(!written.contains_key("LICENSE"));
    assert!(written.values().map(Vec::len).sum::<usize>() < 1 << 20);
}

/// The version stands in the signed text, in the list and in the programs: one that differs is an
/// old release under a new name.
#[test]
fn a_package_of_another_version_or_system_is_not_this_release() {
    let other_version = linux_package("0.1.0", &FILES);
    assert_eq!(refused(&other_version), InstallError::OtherRelease);
    // Whole, and for Windows.
    let files: [Content<'_>; 3] = [
        ("easylabs-gui.exe", b"the window"),
        ("easylabs-worker.exe", b"the worker"),
        ("easylabs.exe", b"the command line"),
    ];
    let list = list_of(VERSION, "windows-x86_64", &files);
    let mut tar = Tar::default();
    tar.folder("EasyLabs/");
    tar.file(LIST, list.as_bytes());
    tar.files(&files);
    assert_eq!(refused(&tar.finish()), InstallError::OtherRelease);
    // A ZIP file is no package for Linux at all.
    assert_damaged(&package(VERSION, &files), "a ZIP file");
}

/// The archive cut short anywhere, and one byte of it changed in many places: an answer each
/// time, never a crash, and never a file beside the folder.
#[test]
fn a_broken_package_is_refused_and_breaks_nothing() {
    let whole = linux_package(VERSION, &FILES);
    for end in 1..whole.len() {
        assert_damaged(&whole[..end], &format!("cut to {end} bytes"));
    }
    for index in 0..whole.len() {
        let mut changed = whole.clone();
        changed[index] ^= 0xff;
        let scratch = Scratch::new("tar-changed");
        // Bytes that say nothing, such as a time, may change; what comes out is right then.
        if unpacked(&scratch, &changed).is_ok() {
            let found = scratch.files("new");
            for (path, content) in FILES {
                assert_eq!(found[path], content, "byte {index}, {path}");
            }
        }
        assert_eq!(outside(&scratch), Vec::<String>::new(), "byte {index}");
    }
}

#[test]
fn unpacking_stops_when_it_is_not_wanted_any_more() {
    let scratch = Scratch::new("tar-stopped");
    let stop = CancelSignal::new();
    let bytes = linux_package(VERSION, &FILES);
    let stopped = unpacked_with(&scratch, &bytes, &stop.clone(), &mut |done, _| {
        if done > 0 {
            stop.cancel();
        }
    });
    let error = stopped.unwrap_err();
    let is_stopped = matches!(error, InstallError::Net(UpdateError::Cancelled));
    assert!(is_stopped, "{error}");
    assert!(scratch.files("new").len() < FILES.len() + 1);
}

/// The program asks for a file of the very name the script gives it.
#[test]
fn the_script_gives_the_package_the_name_the_program_asks_for() {
    let version = easylabs_update::Version::parse("0.2.0-alpha.1").unwrap();
    let name = System::LINUX.package_name(&version);
    assert_eq!(name, "EasyLabs-0.2.0-alpha.1-linux-x86_64.tar.gz");
    let script = include_str!("../../../tools/package/package.sh");
    assert!(script.contains("name=EasyLabs-$version-linux-x86_64\n"));
    assert!(script.contains("archive=$folder.tar.gz\n"));
}
