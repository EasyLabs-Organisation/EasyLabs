//! The editor never changes a file outside the project through another name of the same
//! file (a hard link): on Unix such a file is refused; on Windows, where the number of names
//! cannot be read, the opener gives the file a name of its own first. Nothing is started.

mod common;

use common::scratch_folder;
use std::fs;
use std::path::Path;

#[test]
fn a_file_with_a_second_name_outside_the_project_is_kept_apart() {
    let scratch = scratch_folder("opener-names");
    let project = scratch.join("project");
    fs::create_dir_all(&project).unwrap();
    let outside = scratch.join("outside.txt");
    fs::write(&outside, "outside").unwrap();
    fs::hard_link(&outside, project.join("alias.txt")).unwrap();

    let checked = easylabs_gui::editable_file(&project, Path::new("alias.txt"));
    if cfg!(unix) {
        let error = checked.expect_err("refused on Unix");
        assert_eq!(error.code(), "EL-GUI-011");
        return;
    }
    let file = checked.unwrap();
    easylabs_gui::separate_from_other_names(&file).unwrap();
    // What an editor does: it writes the file in place.
    fs::write(&file, "changed in the editor").unwrap();
    assert_eq!(fs::read_to_string(&outside).unwrap(), "outside");
    assert_eq!(
        fs::read_to_string(project.join("alias.txt")).unwrap(),
        "changed in the editor"
    );
    // Nothing of the work is left over.
    let left: Vec<_> = fs::read_dir(&project)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["alias.txt"]);
}

#[test]
fn a_file_with_one_name_keeps_its_content() {
    let scratch = scratch_folder("opener-one-name");
    fs::write(scratch.join("notes.txt"), "notes").unwrap();
    easylabs_gui::separate_from_other_names(&scratch.join("notes.txt")).unwrap();
    assert_eq!(
        fs::read_to_string(scratch.join("notes.txt")).unwrap(),
        "notes"
    );
}

#[test]
fn a_file_that_has_the_name_of_the_helper_file_already_is_never_touched() {
    let scratch = scratch_folder("opener-name-taken");
    fs::write(scratch.join("notes.txt"), "notes").unwrap();
    // A file of the project, a rest of an earlier run, or another opening at this moment.
    for taken in [".notes.txt.easylabs-edit", ".notes.txt.0.easylabs-edit"] {
        fs::write(scratch.join(taken), "kept").unwrap();
    }
    easylabs_gui::separate_from_other_names(&scratch.join("notes.txt")).unwrap();
    for taken in [".notes.txt.easylabs-edit", ".notes.txt.0.easylabs-edit"] {
        assert_eq!(fs::read_to_string(scratch.join(taken)).unwrap(), "kept");
    }
    assert_eq!(
        fs::read_to_string(scratch.join("notes.txt")).unwrap(),
        "notes"
    );
    let mut left: Vec<_> = fs::read_dir(&scratch)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            ".notes.txt.0.easylabs-edit",
            ".notes.txt.easylabs-edit",
            "notes.txt"
        ]
    );
}

#[test]
fn a_file_nobody_may_write_is_left_as_it_is() {
    let scratch = scratch_folder("opener-read-only");
    let file = scratch.join("read_only.txt");
    fs::write(&file, "fixed").unwrap();
    let before = fs::metadata(&file).unwrap().modified().unwrap();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions.clone()).unwrap();

    easylabs_gui::separate_from_other_names(&file).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "fixed");
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), before);
    assert_eq!(
        fs::read_dir(&scratch).unwrap().count(),
        1,
        "no helper file is left"
    );

    // Writable again, so that the scratch folder can be cleaned.
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();
}

#[test]
fn the_time_of_the_last_change_stays() {
    let scratch = scratch_folder("opener-time");
    let file = scratch.join("notes.txt");
    fs::write(&file, "notes").unwrap();
    let long_ago =
        std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    easylabs_gui::separate_from_other_names(&file).unwrap();
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), long_ago);
    assert_eq!(fs::read_to_string(&file).unwrap(), "notes");
}
