//! What the opener of the program lets through: the web pages the program itself names and
//! the folders EasyLabs made for the entries of its library and for the last export. Everything
//! else is refused.
//! Nothing is opened in these tests: only the checks run, no opener is started.

mod common;

use common::{home, scratch_folder};
use easylabs_components::{CatalogLimits, LibraryCatalog};
use easylabs_gui::{openable_export, openable_folder, openable_page, openable_pages};
use easylabs_update::ReleaseSource;
use std::fs;
use std::path::{Path, PathBuf};

/// The library that ships with the program.
fn shipped() -> LibraryCatalog {
    LibraryCatalog::built_in(&CatalogLimits {
        max_catalog_bytes: 1024 * 1024,
        max_entries: 256,
        max_files_per_entry: 64,
        max_file_bytes: 8 * 1024 * 1024 * 1024,
        max_dependencies: 8,
        max_name_bytes: 128,
        max_path_bytes: 512,
        max_text_bytes: 4096,
    })
    .unwrap()
}

#[track_caller]
fn refused_page(address: &str) {
    let error = openable_page(address).expect_err(address);
    assert_eq!(error.code(), "EL-GUI-014", "{address}: {error}");
}

#[test]
fn an_address_the_program_does_not_name_itself_is_refused() {
    for address in [
        "",
        "https://",
        "https://example.org/",
        "https://huggingface.co/",
        "https://huggingface.co/someone/else",
        "https://www.apache.org/",
        "file:///C:/Windows/System32/calc.exe",
        r"C:\Windows\System32\calc.exe",
        r"\\server\share\program.exe",
        "javascript:alert(1)",
        "ms-settings:privacy",
        "--help",
    ] {
        refused_page(address);
    }
}

/// An address is compared as a whole: nothing before, after or inside a known one passes.
#[test]
fn a_known_address_with_a_change_is_refused() {
    for page in openable_pages() {
        for changed in [
            format!("{page}/"),
            format!("{page}?next=https://other.example/"),
            format!("{page}#part"),
            format!("{page} "),
            format!(" {page}"),
            format!("{page}\u{202E}"),
            format!("{page}\" --other-argument"),
            page.replacen("https://", "http://", 1),
            page.replacen("https://", "HTTPS://", 1),
            page.replacen("https://", "https://user@", 1),
            page.replacen("https://", "https://other.example/", 1),
            page.to_uppercase(),
        ] {
            refused_page(&changed);
        }
    }
}

#[test]
fn the_pages_are_those_of_the_shipped_library_and_all_https() {
    let catalog = shipped();
    let pages = openable_pages();
    assert!(!catalog.entries().is_empty());
    for entry in catalog.entries() {
        for address in [entry.source.page(), entry.license.url.clone()] {
            assert!(pages.contains(&address), "{address} is missing");
            assert_eq!(openable_page(&address).unwrap(), address);
        }
    }
    for page in &pages {
        assert!(page.starts_with("https://"), "{page}");
    }
    // The page of the releases belongs to them once its address is set up. An address that is
    // not, a host under `.invalid`, is never opened.
    if let Ok(source) = ReleaseSource::project() {
        assert!(pages.contains(&source.releases_page()), "{pages:?}");
    }
    assert!(
        pages.iter().all(|page| !page.contains(".invalid")),
        "{pages:?}"
    );
}

/// The folder of the loaded entry `id` in the library below `scratch`, as a load leaves it.
fn loaded(scratch: &Path, id: &str) -> PathBuf {
    let entry = home(scratch)
        .root()
        .join("library")
        .join("installed")
        .join(id);
    fs::create_dir_all(entry.join("files")).unwrap();
    fs::write(entry.join("receipt.json"), "{}").unwrap();
    entry.join("files")
}

#[track_caller]
fn refused_folder(scratch: &Path, folder: &Path) {
    let error = openable_folder(&home(scratch), folder).expect_err("refused");
    assert_eq!(error.code(), "EL-GUI-013", "{}: {error}", folder.display());
    let text = error.to_string();
    let above = scratch.to_string_lossy();
    assert!(!text.contains(above.as_ref()), "names the path: {text}");
}

#[test]
fn a_folder_easylabs_did_not_make_is_refused() {
    let scratch = scratch_folder("openable-refused");
    let files = loaded(&scratch, "data.stories");
    let root = home(&scratch).root().to_owned();
    let library = root.join("library");
    let foreign = library.join("installed").join("foreign").join("files");
    fs::create_dir_all(&foreign).unwrap();
    fs::create_dir_all(files.join("inside")).unwrap();
    fs::write(files.join("train.txt"), "text").unwrap();
    fs::create_dir_all(scratch.join("elsewhere")).unwrap();
    let mut folders = vec![
        PathBuf::new(),
        PathBuf::from("files"),
        PathBuf::from("installed/data.stories/files"),
        scratch.join("elsewhere"),
        root.clone(),
        library.clone(),
        library.join("installed"),
        library.join("installed").join("data.stories"),
        library.join("installed").join("missing").join("files"),
        files.join("inside"),
        files.join("train.txt"),
        files.join("..").join("files"),
        // In the right place, but without the receipt every load leaves.
        foreign,
    ];
    if cfg!(windows) {
        folders.push(PathBuf::from(r"\\server.invalid\share\files"));
        folders.push(PathBuf::from(r"C:\Windows"));
    } else {
        folders.push(PathBuf::from("/usr/bin"));
    }
    for folder in folders {
        refused_folder(&scratch, &folder);
    }
}

#[test]
fn no_folder_is_shown_while_there_is_no_library() {
    let scratch = scratch_folder("openable-no-library");
    let folder = scratch.join("home").join("library").join("installed");
    refused_folder(&scratch, &folder.join("data.stories").join("files"));
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_folder_of_the_library_is_refused() {
    let scratch = scratch_folder("openable-link");
    let files = loaded(&scratch, "data.stories");
    let elsewhere = scratch.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::remove_dir(&files).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &files).unwrap();
    refused_folder(&scratch, &files);
}

#[test]
fn the_folder_of_a_loaded_entry_passes_as_a_plain_path() {
    let scratch = scratch_folder("openable-loaded");
    let files = loaded(&scratch, "data.stories");
    let shown = openable_folder(&home(&scratch), &files).unwrap();
    assert!(shown.is_absolute());
    assert!(shown.ends_with(Path::new("installed").join("data.stories").join("files")));
    assert!(!shown.to_string_lossy().starts_with(r"\\"));
}

/// The folder `name` in `scratch` as an export leaves it, with every link on the way resolved.
fn exported(scratch: &Path, name: &str) -> PathBuf {
    let folder = scratch.join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("easylabs-export.json"), "{}").unwrap();
    let real = fs::canonicalize(&folder).unwrap();
    // As the opener writes paths on a local disk.
    match real.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(plain) => PathBuf::from(plain),
        None => real,
    }
}

#[track_caller]
fn refused_export(made: Option<&Path>, folder: &Path) {
    let error = openable_export(made, folder).expect_err("refused");
    assert_eq!(error.code(), "EL-GUI-013", "{}: {error}", folder.display());
}

#[test]
fn only_the_folder_of_the_last_export_passes() {
    let scratch = scratch_folder("openable-export");
    let made = exported(&scratch, "last");
    let earlier = exported(&scratch, "earlier");
    assert_eq!(openable_export(Some(&made), &made).unwrap(), made);
    refused_export(None, &made);
    refused_export(Some(&made), &earlier);
    fs::create_dir_all(made.join("inside")).unwrap();
    for other in [
        made.join("inside"),
        made.join("..").join("last"),
        made.join("easylabs-export.json"),
        made.parent().unwrap().to_owned(),
        PathBuf::from("last"),
    ] {
        refused_export(Some(&made), &other);
    }
    // The rule for the library stays as it is.
    refused_folder(&scratch, &made);
}

#[test]
fn a_folder_that_is_no_export_any_more_is_refused() {
    let scratch = scratch_folder("openable-export-gone");
    let made = exported(&scratch, "model");
    fs::remove_file(made.join("easylabs-export.json")).unwrap();
    refused_export(Some(&made), &made);
    fs::remove_dir_all(&made).unwrap();
    refused_export(Some(&made), &made);
    if cfg!(windows) {
        let share = Path::new(r"\\server.invalid\share\model");
        refused_export(Some(share), share);
    }
}

#[cfg(unix)]
#[test]
fn a_link_put_in_place_of_the_last_export_is_refused() {
    let scratch = scratch_folder("openable-export-link");
    let made = exported(&scratch, "model");
    let elsewhere = exported(&scratch, "elsewhere");
    fs::remove_dir_all(&made).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &made).unwrap();
    refused_export(Some(&made), &made);
}
