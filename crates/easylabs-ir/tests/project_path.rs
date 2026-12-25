//! Paths inside a project folder, resolved against the real folder on disk.

mod common;

use common::{
    links::{self, Link},
    scratch_folder,
};
use easylabs_ir::{
    PathError, WriteOptions, check_relative_path, read_in_project, resolve_in_project,
    write_in_project,
};
use std::{fs, path::Path};

const LONGEST_PATH: usize = 1_024;
const LARGEST_FILE: u64 = 1_024;
const KEEP: WriteOptions = WriteOptions { overwrite: false };

/// A project folder and, beside it, a folder that stands for the rest of the user's files
/// with a secret in it.
fn project_and_home(test: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    let base = scratch_folder(test);
    let project = base.join("project");
    let home = base.join("home");
    fs::create_dir_all(project.join("data")).unwrap();
    fs::create_dir_all(home.join(".ssh")).unwrap();
    fs::write(home.join(".ssh").join("id_ed25519"), b"secret").unwrap();
    (base, project, home)
}

fn assert_link(error: PathError, path: &str) {
    assert!(matches!(error, PathError::Link { .. }), "{path}: {error:?}");
    assert_eq!(error.code(), "EL-IR-303", "{path}");
}

#[test]
fn a_plain_path_resolves_inside_the_project_folder() {
    let (base, project, _) = project_and_home("resolve-plain");
    fs::write(project.join("data").join("train.txt"), b"hello").unwrap();
    let resolved = resolve_in_project(&project, "data/train.txt", LONGEST_PATH).unwrap();
    assert!(resolved.starts_with(fs::canonicalize(&project).unwrap()));
    assert_eq!(fs::read(&resolved).unwrap(), b"hello");
    assert_eq!(
        read_in_project(&project, "data/train.txt", LONGEST_PATH, LARGEST_FILE).unwrap(),
        b"hello"
    );

    // A file that does not exist yet resolves too, so that it can be written.
    let fresh = resolve_in_project(&project, "data/new/recipe.json", LONGEST_PATH).unwrap();
    assert!(fresh.ends_with(Path::new("data").join("new").join("recipe.json")));
    let (written, report) =
        write_in_project(&project, "data/out.json", LONGEST_PATH, b"{}", KEEP).unwrap();
    assert_eq!(report.bytes, 2);
    assert_eq!(report.left_over, None);
    assert_eq!(fs::read(written).unwrap(), b"{}");
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn text_that_is_not_a_path_inside_the_project_is_refused() {
    let (base, project, _) = project_and_home("resolve-text");
    let long = "a".repeat(LONGEST_PATH + 1);
    for path in [
        "",
        "../home/.ssh/id_ed25519",
        "data/../../home",
        "/etc/passwd",
        "C:/Windows/win.ini",
        "\\\\server\\share\\x",
        "//server/share/x",
        "data\\train.txt",
        "data/train.txt:stream",
        "data/nul .json",
        "data/COM0",
        "data/LPT¹.txt",
        "data/a.",
        "data/a ",
        "data/a\u{1b}]0;title\u{7}",
        long.as_str(),
    ] {
        let error = resolve_in_project(&project, path, LONGEST_PATH).unwrap_err();
        assert!(
            matches!(error, PathError::Invalid { .. }),
            "{path:?}: {error:?}"
        );
        assert_eq!(error.code(), "EL-IR-301", "{path:?}");
        assert!(!error.to_string().contains('\u{1b}'), "{error}");
    }
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn the_text_rules_are_public_for_other_crates() {
    for path in ["data/train.txt", "models/smollm2/model.safetensors", "a"] {
        check_relative_path(path, LONGEST_PATH).unwrap();
    }
    for path in [
        "data/a<b",
        "data/a>b",
        "data/a|b",
        "data/a?b",
        "data/a*b",
        "data/a\"b",
        "com0",
        "data/COM0.txt",
        "data/lpt0",
        "LPT0.bin",
        "data/con.tar.gz",
        "../x",
        "",
    ] {
        let error = check_relative_path(path, LONGEST_PATH).unwrap_err();
        assert!(
            matches!(error, PathError::Invalid { .. }),
            "{path:?}: {error:?}"
        );
        assert_eq!(error.code(), "EL-IR-301", "{path:?}");
    }
    let long = "a".repeat(LONGEST_PATH + 1);
    assert!(check_relative_path(&long, LONGEST_PATH).is_err());
}

#[test]
fn a_project_folder_that_does_not_exist_is_refused() {
    let base = scratch_folder("resolve-no-root");
    let error = resolve_in_project(&base.join("absent"), "data/x", LONGEST_PATH).unwrap_err();
    assert!(matches!(error, PathError::Root { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-302");
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_junction_inside_the_project_folder_is_refused_for_reading_and_writing() {
    let (base, project, home) = project_and_home("resolve-junction");
    if links::link_folder(&project.join("models"), &home) == Link::Followed {
        // The gap: the text of the path is harmless, and the file system follows the link.
        assert_eq!(
            fs::read(project.join("models").join(".ssh").join("id_ed25519")).unwrap(),
            b"secret"
        );
    } else {
        links::not_checked(
            "this session may not go through a link to a folder, so the gap the refusals close \
             is not shown; the refusals are checked",
        );
    }

    let path = "models/.ssh/id_ed25519";
    assert_link(
        resolve_in_project(&project, path, LONGEST_PATH).unwrap_err(),
        path,
    );
    assert_link(
        read_in_project(&project, path, LONGEST_PATH, LARGEST_FILE).unwrap_err(),
        path,
    );
    assert_link(
        write_in_project(&project, "models/planted.txt", LONGEST_PATH, b"x", KEEP).unwrap_err(),
        "models/planted.txt",
    );
    assert!(fs::symlink_metadata(home.join("planted.txt")).is_err());
    // The link itself, as the last part of the path.
    assert_link(
        resolve_in_project(&project, "models", LONGEST_PATH).unwrap_err(),
        "models",
    );
    remove_link(&project.join("models"));
    fs::remove_dir_all(&base).unwrap();
}

/// A link that cannot be followed, as every link in a session that may not go through one,
/// or one whose target is gone, is refused as a link, not as a missing or broken path.
#[test]
fn a_link_that_cannot_be_followed_is_refused_as_a_link() {
    let (base, project, home) = project_and_home("resolve-not-followed");
    let gone = base.join("gone");
    fs::create_dir_all(&gone).unwrap();
    links::link_folder(&project.join("models"), &gone);
    fs::remove_dir(&gone).unwrap();
    for path in ["models/settings.json", "models"] {
        assert_link(
            resolve_in_project(&project, path, LONGEST_PATH).unwrap_err(),
            path,
        );
    }
    assert_link(
        read_in_project(&project, "models/settings.json", LONGEST_PATH, LARGEST_FILE).unwrap_err(),
        "models/settings.json",
    );
    assert_link(
        write_in_project(&project, "models/planted.txt", LONGEST_PATH, b"x", KEEP).unwrap_err(),
        "models/planted.txt",
    );
    assert!(fs::symlink_metadata(gone.join("planted.txt")).is_err());
    assert!(fs::symlink_metadata(&gone).is_err());
    assert!(fs::symlink_metadata(home.join("planted.txt")).is_err());
    remove_link(&project.join("models"));
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_junction_that_stays_inside_the_project_folder_is_refused_too() {
    let (base, project, _) = project_and_home("resolve-inner-junction");
    fs::write(project.join("data").join("train.txt"), b"hello").unwrap();
    links::link_folder(&project.join("alias"), &project.join("data"));
    assert_link(
        resolve_in_project(&project, "alias/train.txt", LONGEST_PATH).unwrap_err(),
        "alias/train.txt",
    );
    remove_link(&project.join("alias"));
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_project_folder_reached_through_a_junction_is_accepted() {
    let (base, project, _) = project_and_home("resolve-root-junction");
    fs::write(project.join("data").join("train.txt"), b"hello").unwrap();
    let entrance = base.join("entrance");
    if !links::link_folder_to_go_through(&entrance, &project) {
        remove_link(&entrance);
        fs::remove_dir_all(&base).unwrap();
        return;
    }
    let resolved = resolve_in_project(&entrance, "data/train.txt", LONGEST_PATH).unwrap();
    assert_eq!(fs::read(resolved).unwrap(), b"hello");
    remove_link(&entrance);
    fs::remove_dir_all(&base).unwrap();
}

/// Symbolic links need a right that a normal Windows account lacks. The test is not run by
/// default there, so that the summary of every run shows that it was skipped; run it with
/// `-- --ignored` where the right is given. On other systems it always runs.
#[test]
#[cfg_attr(
    windows,
    ignore = "needs the right to make symbolic links (developer mode or administrator)"
)]
fn a_symbolic_link_inside_the_project_folder_is_refused() {
    let (base, project, home) = project_and_home("resolve-symlink");
    common::make_symbolic_link(&project.join("cache"), &home);
    common::make_symbolic_link(
        &project.join("data").join("train.txt"),
        &home.join(".ssh").join("id_ed25519"),
    );
    for path in ["cache/.ssh/id_ed25519", "data/train.txt", "cache"] {
        assert_link(
            resolve_in_project(&project, path, LONGEST_PATH).unwrap_err(),
            path,
        );
    }
    fs::remove_dir_all(&base).unwrap();
}

/// The plain readers follow links; a file that has to stay inside a folder is read with
/// `read_in_project`, which does not.
#[test]
fn the_plain_readers_follow_a_link_and_read_in_project_does_not() {
    let (base, project, home) = project_and_home("plain-reader-link");
    fs::write(home.join("settings.json"), br#"{"secret":true}"#).unwrap();
    if links::link_folder(&project.join("models"), &home) == Link::Followed {
        let through = project.join("models").join("settings.json");
        assert_eq!(easylabs_ir::load(&through).unwrap()["secret"], true);
        assert!(easylabs_ir::read_bounded(&through, LARGEST_FILE).is_ok());
    } else {
        links::not_checked(
            "this session may not go through a link to a folder, so that the plain readers \
             follow one is not shown; that read_in_project refuses it is checked",
        );
    }
    let error =
        read_in_project(&project, "models/settings.json", LONGEST_PATH, LARGEST_FILE).unwrap_err();
    assert_link(error, "models/settings.json");
    remove_link(&project.join("models"));
    fs::remove_dir_all(&base).unwrap();
}

/// Removes the link `link` itself, never what it leads to.
fn remove_link(link: &Path) {
    #[cfg(windows)]
    fs::remove_dir(link).unwrap();
    #[cfg(not(windows))]
    fs::remove_file(link).unwrap();
}
