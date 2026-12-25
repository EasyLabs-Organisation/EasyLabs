//! Media datasets through the gateway of the window and the real core.

mod common;
#[path = "../../easylabs-core/tests/common/media_files.rs"]
mod media_files;

use common::{Scratch, live, new_project};
use easylabs_ir::SafetyProfile;
use easylabs_live::LiveCore;
use easylabs_workbench::{
    Core, CoreFailure, MediaChoice, MediaKind, MediaLabels, ProjectInfo, TaskContext, WbError,
};
use media_files::{PETS, stop_import, wav, write_large_manifest, write_pets};
use std::{fs, thread};

fn pets() -> MediaChoice {
    MediaChoice {
        name: "pets".to_owned(),
        labels: MediaLabels::FirstFolder,
        depth: None,
    }
}

/// A project and, beside it, the folder `photos`.
fn lab(scratch: &Scratch) -> (LiveCore, ProjectInfo) {
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    write_pets(&scratch.path("photos"));
    (core, project)
}

#[test]
fn the_window_takes_a_folder_in_lists_checks_describes_and_removes_it() {
    let scratch = Scratch::new("media-walk");
    let (core, project) = lab(&scratch);
    let task = &TaskContext::detached();
    let before = core.datasets(&project, task).unwrap();
    assert!(
        core.media_datasets(&project, task)
            .unwrap()
            .datasets
            .is_empty()
    );

    let made = core
        .import_media(&project, &scratch.path("photos"), &pets(), task)
        .unwrap();
    assert_eq!(made.dataset.name, "pets");
    assert_eq!(made.dataset.files, PETS);
    assert_eq!(
        made.dataset.kinds,
        [(MediaKind::Image, 2), (MediaKind::Audio, 2)]
    );
    // Before the import it was counted, with what the profile allows: five files, and the
    // two folders they are in.
    let folder = core
        .inspect_media(&project, &scratch.path("photos"), None, task)
        .unwrap();
    assert_eq!((folder.files, folder.entries), (PETS + 1, PETS + 3));
    let most = SafetyProfile::Learning.max_media_entries() as u64;
    assert_eq!((folder.most, folder.more), (Some(most), false));
    assert!(folder.fits());
    assert_eq!((made.skipped_count, made.unlabeled), (1, 1));
    assert_eq!(made.skipped[0].name, "notes.txt");

    let list = core.media_datasets(&project, task).unwrap();
    assert_eq!(list.datasets, std::slice::from_ref(&made.dataset));
    assert!(list.unfinished.is_empty(), "{list:?}");
    // A recipe cannot use it, so it is not among the datasets to train with.
    assert_eq!(core.datasets(&project, task).unwrap(), before);

    let checked = core.check_media(&project, "pets", task).unwrap();
    assert_eq!((checked.files, checked.bytes), (PETS, made.dataset.bytes));
    let described = core.describe_media(&project, "pets", task).unwrap();
    assert_eq!(described.label_count, 2);
    let removed = core.remove_media(&project, "pets", task).unwrap();
    assert_eq!(removed, PETS + 1);
    let list = core.media_datasets(&project, task).unwrap();
    assert!(list.datasets.is_empty(), "{list:?}");
    assert!(core.take_left_behind().is_empty());
}

#[test]
fn a_broken_dataset_is_listed_with_its_problem_and_a_stopped_import_by_its_name() {
    let scratch = Scratch::new("media-broken");
    let (core, project) = lab(&scratch);
    let task = &TaskContext::detached();
    core.import_media(&project, &scratch.path("photos"), &pets(), task)
        .unwrap();
    let file = scratch.path("lab/data/pets.json");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("\"image\"", "\"video\"")).unwrap();
    stop_import(&scratch.path("lab"), "more");

    let list = core.media_datasets(&project, task).unwrap();
    assert_eq!(list.unfinished, ["more"]);
    assert_eq!(list.datasets.len(), 1, "{list:?}");
    assert_eq!((list.datasets[0].files, list.datasets[0].bytes), (0, 0));
    let problem = list.datasets[0].problem.as_ref().unwrap();
    assert_eq!(problem.code, "EL-DATA-031", "{problem:?}");

    let removed = core.remove_media_leftovers(&project, "more", task);
    assert_eq!(removed.unwrap(), 1);
    let list = core.media_datasets(&project, task).unwrap();
    assert!(list.unfinished.is_empty(), "{list:?}");
}

#[test]
fn a_dataset_larger_than_the_profile_allows_is_listed_with_its_size_and_the_bounds() {
    let scratch = Scratch::new("media-beyond");
    let (core, project) = lab(&scratch);
    let task = &TaskContext::detached();
    let most = SafetyProfile::Standard.max_media_entries();
    write_large_manifest(&scratch.path("lab"), "many", most + 1);
    let list = core.media_datasets(&project, task).unwrap();
    assert_eq!(list.datasets.len(), 1, "{list:?}");
    let many = &list.datasets[0];
    let problem = many.problem.as_ref().unwrap();
    assert_eq!(problem.code, "EL-DATA-042", "{problem:?}");
    let files = most as u64 + 1;
    assert_eq!((many.files, many.bytes), (files, 45 * files));
    assert_eq!(many.beyond.unwrap().files, most as u64);
    // Its pictures are gone, which a check names; the profile is no reason to refuse it.
    let checked = core.check_media(&project, "many", task).unwrap_err();
    assert_eq!(checked.code, "EL-DATA-032", "{checked:?}");
    assert_eq!(core.remove_media(&project, "many", task).unwrap(), 1);
}

/// Cancelled at any moment, an import either was done or left no dataset and nothing else.
#[test]
fn an_import_that_is_cancelled_leaves_nothing_or_was_done() {
    let scratch = Scratch::new("media-cancel");
    let (core, project) = lab(&scratch);
    fs::write(scratch.path("photos/long.wav"), wav(5_000_000)).unwrap();
    let photos = scratch.path("photos");
    let task = TaskContext::detached();
    let answer = thread::scope(|scope| {
        let import = scope.spawn(|| core.import_media(&project, &photos, &pets(), &task));
        // As soon as the import made its journal, it is on its way.
        let journal = scratch.path("lab/data/.pets.journal");
        while !journal.exists() && !import.is_finished() {
            thread::yield_now();
        }
        task.cancel();
        import.join().unwrap()
    });
    let fresh = TaskContext::detached();
    let list = core.media_datasets(&project, &fresh).unwrap();
    assert!(list.unfinished.is_empty(), "{list:?}");
    match answer {
        Ok(made) => assert_eq!(list.datasets, [made.dataset]),
        Err(failure) => {
            assert_eq!(failure.code, WbError::Cancelled.code(), "{failure:?}");
            assert!(list.datasets.is_empty(), "{list:?}");
            assert!(!scratch.path("lab/data/pets").exists());
        }
    }
}

#[test]
fn every_call_ends_at_once_when_it_was_cancelled_before() {
    let scratch = Scratch::new("media-cancelled");
    let (core, project) = lab(&scratch);
    let task = &TaskContext::detached();
    task.cancel();
    let photos = scratch.path("photos");
    let failures: [Option<CoreFailure>; 7] = [
        core.media_datasets(&project, task).err(),
        core.inspect_media(&project, &photos, None, task).err(),
        core.import_media(&project, &photos, &pets(), task).err(),
        core.describe_media(&project, "pets", task).err(),
        core.check_media(&project, "pets", task).err(),
        core.remove_media(&project, "pets", task).err(),
        core.remove_media_leftovers(&project, "pets", task).err(),
    ];
    for failure in failures {
        assert_eq!(failure.unwrap().code, WbError::Cancelled.code());
    }
    assert!(!scratch.path("lab/data/pets.json").exists());
}
