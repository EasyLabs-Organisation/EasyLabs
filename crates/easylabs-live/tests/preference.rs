//! Datasets of preference pairs, as the window asks for them.

mod common;

use common::{Scratch, live, new_project_from};
use easylabs_workbench::{Core, TaskContext, chosen_longer_share};
use std::fs;

#[test]
fn datasets_of_pairs_are_found_and_described() {
    let scratch = Scratch::new("preference-datasets");
    let core = live(&scratch.path("home"));
    // The dataset of the template is made of token ids.
    let project = new_project_from(&core, &scratch.path("lab"), "tiny-mlp");
    let task = TaskContext::detached();
    let none = core.preference_datasets(&project, &task).unwrap();
    assert!(none.is_empty(), "{none:?}");

    let file = scratch.path("answers.jsonl");
    let pairs = "{\"prompt\":\"a\",\"chosen\":\"long answer\",\"rejected\":\"no\"}\n\
                 {\"prompt\":\"b\",\"chosen\":\"x\",\"rejected\":\"yes\"}\n";
    fs::write(&file, pairs).unwrap();
    let imported = core.import_dataset(&project, &file, None, &task).unwrap();
    let name = imported.dataset.manifest.name;
    let found = core.preference_datasets(&project, &task).unwrap();
    assert_eq!(found, std::slice::from_ref(&name));
    let info = core.describe_preferences(&project, &name, &task).unwrap();
    assert_eq!(info.dataset, name);
    let split = info.split("train").unwrap();
    assert_eq!(split.pairs, 2);
    assert_eq!(chosen_longer_share(split), Some(0.5));

    let missing = core.describe_preferences(&project, "nothing", &task);
    assert!(missing.is_err());
    let cancelled = TaskContext::detached();
    cancelled.cancel();
    let refused = core.preference_datasets(&project, &cancelled);
    assert!(refused.unwrap_err().is_cancelled());
}
