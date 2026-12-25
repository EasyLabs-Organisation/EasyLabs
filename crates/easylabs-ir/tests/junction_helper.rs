//! The helper that makes links to folders for the tests tells success from failure by the
//! result, never by the message of `mklink`, which is in the language of the system, and it
//! sees a link without following it.

mod common;

use common::links::{Link, is_link, rights_bind, try_link_folder};
use common::scratch_folder;
use std::fs;

#[test]
fn a_link_that_was_made_is_a_success() {
    let base = scratch_folder("junction-made");
    let target = base.join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("inside.txt"), b"inside").unwrap();
    let link = base.join("link");
    let made = try_link_folder(&link, &target);
    assert!(
        matches!(made, Ok(Link::Followed | Link::NotFollowed)),
        "{made:?}"
    );
    assert!(is_link(&link));
    if made == Ok(Link::Followed) {
        assert_eq!(fs::read(link.join("inside.txt")).unwrap(), b"inside");
    }
    fs::remove_dir_all(&base).unwrap();
    assert!(fs::symlink_metadata(&base).is_err());
}

/// The answer comes from the owner of the file; what a write finds is the same.
#[test]
fn rights_bind_where_a_write_is_refused() {
    let base = scratch_folder("write-protection");
    let file = base.join("protected.txt");
    fs::write(&file, b"as it is").unwrap();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions.clone()).unwrap();
    let refused = fs::OpenOptions::new().append(true).open(&file).is_err();
    let binds = rights_bind(&file);
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();
    fs::remove_dir_all(&base).unwrap();
    assert_eq!(binds, refused);
}

#[test]
fn a_link_that_could_not_be_made_is_a_failure() {
    let base = scratch_folder("junction-refused");
    let target = base.join("target");
    fs::create_dir_all(&target).unwrap();
    // The place of the link is taken by a folder: the link is not made.
    let taken = base.join("taken");
    fs::create_dir_all(&taken).unwrap();
    let error = try_link_folder(&taken, &target).unwrap_err();
    assert!(error.contains(&taken.display().to_string()), "{error}");
    assert!(!is_link(&taken));
    // The folder that should hold the link does not exist.
    let nowhere = base.join("missing").join("link");
    assert!(try_link_folder(&nowhere, &target).is_err());
    assert!(fs::symlink_metadata(&nowhere).is_err());
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_link_to_a_folder_that_does_not_exist_is_a_failure() {
    let base = scratch_folder("junction-dangling");
    let link = base.join("link");
    // The link may be made, but it leads nowhere: not the link the test asked for.
    let made = try_link_folder(&link, &base.join("absent"));
    assert!(made.is_err(), "{made:?}");
    if is_link(&link) {
        remove_link(&link);
    }
    fs::remove_dir_all(&base).unwrap();
}

/// A link whose target is gone cannot be followed, like any link in a session that may not
/// go through one. Every call that follows it says that nothing is there; only a call that
/// does not follow it sees it. A test that checks that a link stays where it is has to use
/// the second kind of call.
#[test]
fn a_link_that_cannot_be_followed_is_seen_only_without_following_it() {
    let base = scratch_folder("junction-not-followed");
    let target = base.join("target");
    fs::create_dir_all(&target).unwrap();
    let link = base.join("link");
    try_link_folder(&link, &target).unwrap();
    fs::remove_dir(&target).unwrap();
    assert!(!link.exists());
    assert!(!link.is_dir());
    assert!(fs::metadata(&link).is_err());
    assert!(is_link(&link));
    assert!(fs::symlink_metadata(&link).is_ok());
    remove_link(&link);
    assert!(fs::symlink_metadata(&link).is_err());
    fs::remove_dir_all(&base).unwrap();
}

/// Removes the link `link` itself, never what it leads to.
fn remove_link(link: &std::path::Path) {
    #[cfg(windows)]
    fs::remove_dir(link).unwrap();
    #[cfg(not(windows))]
    fs::remove_file(link).unwrap();
}
