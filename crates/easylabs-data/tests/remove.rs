//! Removing a dataset of text: what the import made goes, everything else stays, and
//! anything in doubt keeps the whole dataset.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, HoldOut, ImportRequest, MediaImportRequest, MediaLabels, TRAIN_SPLIT,
    check_dataset, hold_out_part, import_in_parts, import_media, list_datasets, load_manifest,
    remove_dataset, remove_dataset_or_damaged, remove_unfinished,
};
use easylabs_ir::{DatasetFormat, FormatError, JsonFile as _, MigrateError, ReadError};
use std::fs;

fn code(result: Result<impl std::fmt::Debug, DataError>) -> String {
    match result {
        Ok(value) => format!("Ok({value:?})"),
        Err(error) => error.code().to_owned(),
    }
}

/// Imports forty lines as `name`, with a part for checking.
fn import_with_parts(scratch: &Scratch, name: &str) {
    let text: String = (0..40).map(|number| format!("line {number}\n")).collect();
    let source = scratch.source(&format!("{name}.txt"), text.as_bytes());
    let request = ImportRequest {
        source: &source,
        project: &scratch.project,
        name,
        split: TRAIN_SPLIT,
        format: DatasetFormat::Text,
        content: &Content::Any,
    };
    import_in_parts(&request, &HoldOut::default(), &limits(), &mut go).unwrap();
}

#[test]
fn removing_a_dataset_removes_what_the_import_made_and_nothing_else() {
    let scratch = Scratch::new("remove-own");
    fs::create_dir_all(scratch.project.join("data")).unwrap();
    fs::write(scratch.project.join("data/readme.txt"), b"mine").unwrap();
    scratch.import("notes", DatasetFormat::Text, b"kept\n");
    let before = scratch.project_tree();

    import_with_parts(&scratch, "story");
    let source = scratch.outside.join("story.txt");
    let given = fs::read(&source).unwrap();
    // Both parts and the manifest.
    assert_eq!(remove_dataset(&scratch.dataset("story"), &limits()), Ok(3));
    assert_eq!(scratch.project_tree(), before);
    // The file it was taken from and the other dataset are as they were.
    assert_eq!(fs::read(&source).unwrap(), given);
    check_dataset(&scratch.dataset("notes"), &Content::Any, &limits(), &mut go).unwrap();

    // Nothing is left to remove, and the name is free again.
    assert_eq!(remove_dataset(&scratch.dataset("story"), &limits()), Ok(0));
    scratch.import("story", DatasetFormat::JsonLines, b"{\"a\":1}\n");
    check_dataset(&scratch.dataset("story"), &Content::Any, &limits(), &mut go).unwrap();
    scratch.remove();
}

#[test]
fn a_dataset_made_from_the_removed_one_stays_whole() {
    let scratch = Scratch::new("remove-counterpart");
    let text: String = (0..40).map(|number| format!("line {number}\n")).collect();
    scratch.import("story", DatasetFormat::Text, text.as_bytes());
    let story = scratch.dataset("story");
    let parts = scratch.dataset("story_parts");
    let hold_out = HoldOut::default();
    hold_out_part(
        &story,
        TRAIN_SPLIT,
        "story_parts",
        &hold_out,
        &limits(),
        &mut go,
    )
    .unwrap();

    assert_eq!(remove_dataset(&story, &limits()), Ok(2));
    check_dataset(&parts, &Content::Any, &limits(), &mut go).unwrap();
    assert_eq!(
        scratch.project_tree(),
        [
            "data/",
            "data/story_parts.json",
            "data/story_parts/",
            "data/story_parts/train.txt",
            "data/story_parts/validation.txt",
        ]
    );
    scratch.remove();
}

#[test]
fn a_changed_file_or_one_of_the_person_keeps_the_whole_dataset() {
    // The size stays the same, only the content differs.
    let changed = |scratch: &Scratch| {
        fs::write(scratch.project.join("data/story/train.txt"), b"two\none\n").unwrap();
        "data/story/train.txt"
    };
    let longer = |scratch: &Scratch| {
        fs::write(
            scratch.project.join("data/story/train.txt"),
            b"one\ntwo\nmy work\n",
        )
        .unwrap();
        "data/story/train.txt"
    };
    let added = |scratch: &Scratch| {
        fs::write(scratch.project.join("data/story/ideas.txt"), b"mine").unwrap();
        "data/story/ideas.txt"
    };
    let folder = |scratch: &Scratch| {
        fs::create_dir(scratch.project.join("data/story/more")).unwrap();
        "data/story/more"
    };
    let changes: [&dyn Fn(&Scratch) -> &'static str; 4] = [&changed, &longer, &added, &folder];
    for change in changes {
        let scratch = Scratch::new("remove-changed");
        scratch.import("story", DatasetFormat::Text, b"one\ntwo\n");
        let named = change(&scratch);
        let before = scratch.project_tree();
        let error = remove_dataset(&scratch.dataset("story"), &limits()).unwrap_err();
        assert!(
            matches!(&error, DataError::NotOwnFile { path } if path == named),
            "{named}: {error:?}"
        );
        assert_eq!(scratch.project_tree(), before, "{named}");
        assert!(
            load_manifest(&scratch.dataset("story"), &limits()).is_ok(),
            "{named}"
        );
        // Moved out of the way, as the explanation says, the rest can go.
        let path = scratch.project.join(named);
        fs::rename(&path, scratch.outside.join("moved")).unwrap();
        remove_dataset(&scratch.dataset("story"), &limits()).unwrap();
        assert_eq!(scratch.project_tree(), ["data/"], "{named}");
        scratch.remove();
    }
}

#[test]
fn a_dataset_whose_files_are_gone_can_be_removed() {
    let scratch = Scratch::new("remove-missing");
    import_with_parts(&scratch, "story");
    fs::remove_file(scratch.project.join("data/story/validation.txt")).unwrap();
    assert_eq!(remove_dataset(&scratch.dataset("story"), &limits()), Ok(2));
    assert_eq!(scratch.project_tree(), ["data/"]);

    scratch.import("story", DatasetFormat::Text, b"one\n");
    fs::remove_dir_all(scratch.project.join("data/story")).unwrap();
    assert_eq!(remove_dataset(&scratch.dataset("story"), &limits()), Ok(1));
    assert_eq!(scratch.project_tree(), ["data/"]);
    scratch.remove();
}

#[test]
fn files_the_manifest_names_elsewhere_stay() {
    let scratch = Scratch::new("remove-elsewhere");
    scratch.import("story", DatasetFormat::Text, b"one\ntwo\n");
    // As a template or a person lays it out: the file is not in the folder of the dataset.
    let mut manifest = load_manifest(&scratch.dataset("story"), &limits()).unwrap();
    let data = scratch.project.join("data");
    fs::rename(data.join("story/train.txt"), data.join("train.txt")).unwrap();
    fs::remove_dir(data.join("story")).unwrap();
    manifest.splits[0].file = "data/train.txt".to_owned();
    fs::write(data.join("story.json"), manifest.to_json().unwrap()).unwrap();
    check_dataset(&scratch.dataset("story"), &Content::Any, &limits(), &mut go).unwrap();

    assert_eq!(remove_dataset(&scratch.dataset("story"), &limits()), Ok(1));
    assert_eq!(scratch.project_tree(), ["data/", "data/train.txt"]);
    scratch.remove();
}

#[test]
fn what_is_no_finished_dataset_of_text_is_refused_and_stays() {
    let scratch = Scratch::new("remove-refused");
    let folder = scratch.outside.join("pets");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("cat.gif"), b"GIF89a\x04\0\x04\0\0\0\0;").unwrap();
    let request = MediaImportRequest {
        source: &folder,
        project: &scratch.project,
        name: "pets",
        labels: MediaLabels::None,
    };
    import_media(&request, &limits(), &mut go).unwrap();
    scratch.import("Story", DatasetFormat::Text, b"one\n");
    fs::create_dir_all(scratch.project.join("data/notes")).unwrap();
    fs::write(scratch.project.join("data/notes/ideas.txt"), b"mine").unwrap();
    fs::write(
        scratch.project.join("data/.stopped.journal"),
        b"{\"journal\":{\"version\":1,\"dataset\":\"stopped\"}}\n",
    )
    .unwrap();
    let before = scratch.project_tree();
    for (name, expected) in [
        ("pets", "EL-DATA-029"),
        ("notes", "EL-DATA-026"),
        ("stopped", "EL-DATA-019"),
        ("story", "EL-DATA-027"),
        ("../story", "EL-DATA-002"),
        ("nothing", "Ok(0)"),
    ] {
        let removed = remove_dataset(&scratch.dataset(name), &limits());
        assert_eq!(code(removed), expected, "{name}");
        assert_eq!(scratch.project_tree(), before, "{name}");
    }
    scratch.remove();
}

/// Cuts the manifest of `name` off, as a disk that ran full does.
fn damage(scratch: &Scratch, name: &str) {
    let manifest = scratch.project.join(format!("data/{name}.json"));
    fs::write(manifest, b"{\"schema_version\": 1").unwrap();
}

#[test]
fn a_manifest_that_is_only_out_of_reach_is_not_called_damaged() {
    let refused = |source: FormatError| DataError::Manifest {
        file: "data/story.json".to_owned(),
        source,
    };
    let detail = "x".to_owned();
    // Another program holds the file, or a newer EasyLabs wrote it.
    let held = ReadError::File {
        detail: detail.clone(),
    };
    let newer = MigrateError::NewerThanProgram {
        found: 99,
        supported: 1,
    };
    for source in [held.into(), newer.into()] {
        assert!(!refused(source).is_damaged_manifest());
    }
    for source in [
        ReadError::Syntax { detail }.into(),
        MigrateError::VersionNotStated.into(),
    ] {
        assert!(refused(source).is_damaged_manifest());
    }

    let scratch = Scratch::new("remove-newer");
    scratch.import("story", DatasetFormat::Text, b"one\n");
    let manifest = scratch.project.join("data/story.json");
    fs::write(&manifest, b"{\"schema_version\": 99}").unwrap();
    let before = scratch.project_tree();
    let removed = remove_dataset_or_damaged(&scratch.dataset("story"), &limits());
    assert_eq!(code(removed), "EL-IR-211");
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn a_dataset_whose_manifest_is_damaged_goes_when_that_is_asked_for() {
    let scratch = Scratch::new("remove-damaged");
    scratch.import("notes", DatasetFormat::Text, b"kept\n");
    let before = scratch.project_tree();
    import_with_parts(&scratch, "story");
    damage(&scratch, "story");
    let damaged = scratch.project_tree();
    let story = scratch.dataset("story");
    // The usual removal checks every file against the manifest, so it cannot do it.
    let refused = code(remove_dataset(&story, &limits()));
    assert!(refused.starts_with("EL-IR-"), "{refused}");
    assert_eq!(scratch.project_tree(), damaged);

    // Both parts and the manifest.
    assert_eq!(remove_dataset_or_damaged(&story, &limits()), Ok(3));
    assert_eq!(scratch.project_tree(), before);
    assert_eq!(remove_dataset_or_damaged(&story, &limits()), Ok(0));
    // The file it was taken from stays, and the name is free again.
    assert!(scratch.outside.join("story.txt").is_file());
    import_with_parts(&scratch, "story");
    scratch.remove();
}

#[test]
fn a_file_no_import_names_so_keeps_a_damaged_dataset() {
    for named in ["ideas.txt", "train.csv", "train.txt.bak"] {
        let scratch = Scratch::new("remove-damaged-foreign");
        import_with_parts(&scratch, "story");
        damage(&scratch, "story");
        fs::write(scratch.project.join("data/story").join(named), b"mine").unwrap();
        let before = scratch.project_tree();
        let error = remove_dataset_or_damaged(&scratch.dataset("story"), &limits()).unwrap_err();
        assert!(
            matches!(&error, DataError::NotOwnFile { path } if path.ends_with(named)),
            "{named}: {error:?}"
        );
        assert_eq!(scratch.project_tree(), before, "{named}");
        scratch.remove();
    }
}

#[test]
fn a_manifest_that_can_be_read_is_held_to_whoever_asks() {
    let scratch = Scratch::new("remove-damaged-not");
    scratch.import("story", DatasetFormat::Text, b"one\ntwo\n");
    fs::write(scratch.project.join("data/story/train.txt"), b"two\none\n").unwrap();
    let before = scratch.project_tree();
    let removed = remove_dataset_or_damaged(&scratch.dataset("story"), &limits());
    assert_eq!(code(removed), "EL-DATA-025");
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn a_removal_that_was_stopped_is_told_and_finished_like_a_stopped_import() {
    let scratch = Scratch::new("remove-stopped");
    import_with_parts(&scratch, "story");
    // What a removal leaves that is ended right after the manifest is gone: its journal and
    // the files that journal names.
    let manifest = load_manifest(&scratch.dataset("story"), &limits()).unwrap();
    let mut journal = String::from("{\"journal\":{\"version\":1,\"dataset\":\"story\"}}\n");
    journal.push_str("{\"folder\":{\"path\":\"data/story\"}}\n");
    for split in &manifest.splits {
        let from = format!("data/story/.{}.txt.0.0.tmp", split.name);
        journal.push_str(&format!(
            "{{\"written\":{{\"path\":\"{from}\",\"bytes\":{},\"sha256\":\"{}\"}}}}\n\
             {{\"name\":{{\"path\":\"{}\",\"from\":\"{from}\"}}}}\n",
            split.bytes, split.sha256, split.file
        ));
    }
    fs::write(scratch.project.join("data/.story.journal"), journal).unwrap();
    fs::remove_file(scratch.project.join("data/story.json")).unwrap();

    let listed = list_datasets(&scratch.project, &limits()).unwrap();
    let story = &listed.datasets[0];
    assert_eq!(code(story.manifest.clone()), "EL-DATA-019");
    assert_eq!(
        remove_unfinished(&scratch.dataset("story"), &limits()),
        Ok(3)
    );
    assert_eq!(scratch.project_tree(), ["data/"]);
    scratch.remove();
}
