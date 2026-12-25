//! EasyLabs removes only what it can prove it created itself. A folder or file that merely
//! looks like what an import or a split leaves behind is someone else's: it is never
//! removed, and the user is told why.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, ImportRequest, import_dataset, list_datasets, load_manifest,
    remove_left_over, remove_unfinished,
};
use easylabs_ir::{DatasetFormat, TEMPORARY_SUFFIX};
use std::fs;

fn import(scratch: &Scratch, name: &str) -> Result<(), DataError> {
    let source = scratch.source(&format!("{name}.jsonl"), b"{\"a\":1}\n{\"a\":2}\n");
    import_dataset(
        &ImportRequest {
            source: &source,
            project: &scratch.project,
            name,
            split: "train",
            format: DatasetFormat::JsonLines,
            content: &Content::Any,
        },
        &limits(),
        &mut go,
    )
    .map(|_| ())
}

fn code(result: Result<impl std::fmt::Debug, DataError>) -> String {
    match result {
        Ok(value) => format!("Ok({value:?})"),
        Err(error) => error.code().to_owned(),
    }
}

#[test]
fn a_folder_of_the_user_that_looks_like_an_import_is_foreign_and_never_removed() {
    let scratch = Scratch::new("own-foreign");
    let notes = scratch.project.join("data/my_notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("ideas.txt"), b"important ideas\n").unwrap();
    fs::write(notes.join("diary.jsonl"), b"not even json\xFF\xFE").unwrap();
    // An empty folder proves nothing either.
    fs::create_dir_all(scratch.project.join("data/empty")).unwrap();
    // Nor does a file where the folder of a dataset would be.
    fs::write(scratch.project.join("data/a_file"), b"user data").unwrap();
    let before = scratch.project_tree();

    let list = list_datasets(&scratch.project, &limits()).unwrap();
    for listed in &list.datasets {
        let error = listed.manifest.as_ref().unwrap_err();
        assert_eq!(error.code(), "EL-DATA-026", "{}: {error:?}", listed.name);
    }
    for name in ["my_notes", "empty", "a_file"] {
        assert_eq!(
            code(remove_unfinished(&scratch.dataset(name), &limits())),
            "EL-DATA-026",
            "{name}"
        );
        assert_eq!(code(import(&scratch, name)), "EL-DATA-026", "{name}");
    }
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn temporary_looking_files_without_a_journal_are_left_alone() {
    let scratch = Scratch::new("own-left-over");
    import(&scratch, "done").unwrap();
    let data = scratch.project.join("data");
    fs::write(
        data.join(format!("done/.train.jsonl.99999.0{TEMPORARY_SUFFIX}")),
        b"completely unrelated user content",
    )
    .unwrap();
    fs::write(
        data.join(format!(".done.json.99999.1{TEMPORARY_SUFFIX}")),
        b"another user file",
    )
    .unwrap();
    fs::write(
        data.join(format!(".ghost.json.1.0{TEMPORARY_SUFFIX}")),
        b"{",
    )
    .unwrap();
    let before = scratch.project_tree();
    assert_eq!(
        code(remove_left_over(&scratch.dataset("done"), &limits())),
        "Ok(0)"
    );
    assert_eq!(
        code(remove_unfinished(&scratch.dataset("ghost"), &limits())),
        "Ok(0)"
    );
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn a_name_that_differs_only_in_case_is_the_same_name_on_every_system() {
    let scratch = Scratch::new("own-case");
    import(&scratch, "MixedCase").unwrap();
    // What a stopped import of another name in another case would look like.
    let upper = scratch.project.join("data/MyFolder");
    fs::create_dir_all(&upper).unwrap();
    fs::write(upper.join("train.txt"), b"x").unwrap();
    fs::write(
        scratch
            .project
            .join(format!("data/.MyFolder.json.1.0{TEMPORARY_SUFFIX}")),
        b"{",
    )
    .unwrap();
    // Names that differ only in case are listed as such, and not even the one spelled as
    // in the manifest is read while the other is there.
    let other = scratch.project.join("data/.mixedcase.journal");
    fs::write(&other, b"").unwrap();
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    for name in ["MixedCase", "mixedcase"] {
        let listed = list
            .datasets
            .iter()
            .find(|listed| listed.name == name)
            .unwrap();
        assert_eq!(code(listed.manifest.clone()), "EL-DATA-027", "{name}");
    }
    assert_eq!(
        code(load_manifest(&scratch.dataset("MixedCase"), &limits())),
        "EL-DATA-027"
    );
    fs::remove_file(&other).unwrap();
    assert_eq!(
        code(load_manifest(&scratch.dataset("MixedCase"), &limits()).map(|_| ())),
        "Ok(())"
    );
    let before = scratch.project_tree();
    for name in ["mixedcase", "MIXEDCASE", "myfolder"] {
        assert_eq!(code(import(&scratch, name)), "EL-DATA-027", "{name}");
        assert_eq!(
            code(remove_unfinished(&scratch.dataset(name), &limits())),
            "EL-DATA-027",
            "{name}"
        );
        assert_eq!(
            code(remove_left_over(&scratch.dataset(name), &limits())),
            "EL-DATA-027",
            "{name}"
        );
        assert_eq!(
            code(load_manifest(&scratch.dataset(name), &limits())),
            "EL-DATA-027",
            "{name}"
        );
    }
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}
