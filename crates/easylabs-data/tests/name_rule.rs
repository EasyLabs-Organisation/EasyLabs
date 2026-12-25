//! The rule for the names of datasets is decided in one place: listing the datasets and every
//! call on one dataset give the same verdict for the same state of the folder `data`.
//!
//! The test builds many states of `data` (names in other case, endings in other case, a file
//! where a folder would be, a manifest or a journal missing, names that clash) and checks,
//! under several limits for the number of entries, that the listing agrees with
//! `load_manifest`, `check_dataset`, `import_dataset`, `remove_unfinished` and
//! `remove_left_over` for every name.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    AnyManifest, Content, DataError, DataLimits, DatasetListing, ImportRequest, check_dataset,
    import_dataset, list_datasets, load_manifest, load_media_manifest, remove_left_over,
    remove_unfinished,
};
use easylabs_ir::DatasetFormat;
use std::{fs, path::Path};

/// One thing in `data`.
#[derive(Debug, Clone, Copy)]
enum Item {
    /// A finished dataset of this name, with its manifest and its file.
    Dataset(&'static str),
    /// A folder.
    Folder(&'static str),
    /// A file with this content.
    File(&'static str, &'static [u8]),
    /// The journal of a stopped step of the dataset, under this file name.
    Journal(&'static str, &'static str),
}

const POOL: [&[Item]; 13] = [
    &[Item::Dataset("poems")],
    &[Item::Dataset("x")],
    &[Item::Folder("Poems")],
    &[Item::File("Poems", b"user data")],
    &[Item::File("poems.JSON", b"{")],
    &[Item::File("Poems.json", b"{")],
    &[Item::Journal(".poems.journal", "poems")],
    &[Item::Journal(".POEMS.JOURNAL", "POEMS")],
    &[Item::Folder("notes")],
    &[Item::File("README.md", b"user")],
    // A stopped step that held the name of its manifest with an empty file.
    &[Item::Journal(".y.journal", "y"), Item::File("y.json", b"")],
    &[Item::Folder("q.json")],
    &[Item::Folder("X")],
];

/// Names that are asked for in every state, listed or not.
const PROBES: [&str; 12] = [
    "poems",
    "Poems",
    "POEMS",
    "x",
    "X",
    "notes",
    "README.md",
    "y",
    "Y",
    "q",
    "q.json",
    "z",
];

/// Every state: each item of the pool alone, every pair, and a few triples.
fn states() -> Vec<Vec<Item>> {
    let mut states = Vec::new();
    for (index, one) in POOL.iter().enumerate() {
        states.push(one.to_vec());
        for other in &POOL[index + 1..] {
            states.push([*one, *other].concat());
        }
    }
    for [a, b, c] in [[0, 2, 6], [0, 4, 7], [1, 12, 9], [3, 6, 10]] {
        states.push([POOL[a], POOL[b], POOL[c]].concat());
    }
    states
}

/// The finished datasets every state copies its datasets from.
struct Golden {
    scratch: Scratch,
}

impl Golden {
    fn new() -> Self {
        let scratch = Scratch::new("name-rule-golden");
        for name in ["poems", "x"] {
            scratch.import(name, DatasetFormat::JsonLines, b"{\"a\":1}\n{\"a\":2}\n");
        }
        Self { scratch }
    }

    fn copy(&self, name: &str, project: &Path) -> std::io::Result<()> {
        let from = self.scratch.project.join("data");
        let to = project.join("data");
        fs::create_dir(to.join(name))?;
        fs::copy(
            from.join(name).join("train.jsonl"),
            to.join(name).join("train.jsonl"),
        )?;
        fs::copy(
            from.join(format!("{name}.json")),
            to.join(format!("{name}.json")),
        )?;
        Ok(())
    }
}

/// Builds `state` in the empty project of `scratch`. A state that this file system cannot
/// hold (two names that are one name here) is `Err`.
fn build(scratch: &Scratch, golden: &Golden, state: &[Item]) -> std::io::Result<()> {
    let data = scratch.project.join("data");
    let _ = fs::remove_dir_all(&data);
    fs::create_dir(&data)?;
    for item in state {
        match *item {
            Item::Dataset(name) => golden.copy(name, &scratch.project)?,
            Item::Folder(name) => fs::create_dir(data.join(name))?,
            Item::File(name, bytes) => new_file(&data.join(name), bytes)?,
            Item::Journal(file, dataset) => new_file(
                &data.join(file),
                format!("{{\"journal\":{{\"version\":1,\"dataset\":\"{dataset}\"}}}}\n").as_bytes(),
            )?,
        }
    }
    Ok(())
}

/// Writes `bytes` to the new file `path`; what is there already is not replaced.
fn new_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(bytes)
}

fn with_entries(most: usize) -> DataLimits {
    let mut limits = limits();
    limits.project.files.max_entries = most;
    limits
}

/// Whether `error` is a verdict on the state of the name, which every call gives alike.
fn is_state_verdict(error: &DataError) -> bool {
    matches!(
        error,
        DataError::NameCase { .. } | DataError::Unfinished { .. } | DataError::Foreign { .. }
    )
}

fn import(scratch: &Scratch, name: &str, limits: &DataLimits) -> Result<(), DataError> {
    let source = scratch.outside.join("source.jsonl");
    fs::write(&source, b"{\"b\":1}\n").unwrap();
    import_dataset(
        &ImportRequest {
            source: &source,
            project: &scratch.project,
            name,
            split: "train",
            format: DatasetFormat::JsonLines,
            content: &Content::Any,
        },
        limits,
        &mut go,
    )
    .map(|_| ())
}

/// Where a state is built.
#[derive(Clone, Copy)]
struct Place<'a> {
    scratch: &'a Scratch,
    golden: &'a Golden,
    state: &'a [Item],
}

/// Checks every call on `name` against `listed`, what the complete listing says of it
/// (`None`: it is not listed). Calls that change the project are undone by building the
/// state again.
fn agree(
    place: Place<'_>,
    name: &str,
    listed: Option<&Result<easylabs_ir::DatasetManifest, DataError>>,
    other_spelling_listed: bool,
    limits: &DataLimits,
    destructive: bool,
) {
    let Place {
        scratch,
        golden,
        state,
    } = place;
    let at = format!(
        "{state:?}, {name}, {} entries",
        limits.project.files.max_entries
    );
    let dataset = scratch.dataset(name);
    let loaded = load_manifest(&dataset, limits);
    // A name that is not listed while another spelling of it is: it is taken, and every
    // call refuses it alike.
    let taken = match &loaded {
        Err(error @ DataError::NameCase { name: refused, .. })
            if listed.is_none() && other_spelling_listed && refused == name =>
        {
            Some(Err(error.clone()))
        }
        _ => {
            assert!(
                listed.is_some() || !other_spelling_listed,
                "load_manifest: {at}: {loaded:?}"
            );
            None
        }
    };
    let listed = listed.or(taken.as_ref());
    let checked = check_dataset(&dataset, &Content::Any, limits, &mut go).map(|_| ());
    match listed {
        Some(verdict) => {
            assert_eq!(&loaded, verdict, "load_manifest: {at}");
            // A media manifest is judged by the same rule for the state of the name.
            if let Err(error) = verdict
                && is_state_verdict(error)
            {
                assert_eq!(
                    load_media_manifest(&dataset, limits).map(|_| ()),
                    Err(error.clone()),
                    "load_media_manifest: {at}"
                );
            }
            match verdict {
                Ok(_) => {}
                Err(error) => assert_eq!(checked, Err(error.clone()), "check_dataset: {at}"),
            }
        }
        None => {
            let error = loaded.as_ref().expect_err(&at);
            assert!(!is_state_verdict(error), "load_manifest: {at}: {error:?}");
            assert_eq!(
                checked.as_ref().map_err(DataError::code),
                Err(error.code()),
                "check_dataset: {at}"
            );
        }
    }
    if !destructive {
        return;
    }
    let before = scratch.project_tree();
    let again = |scratch: &Scratch| {
        if scratch.project_tree() != before {
            build(scratch, golden, state).unwrap();
        }
    };

    let imported = import(scratch, name, limits);
    match listed {
        Some(Err(error)) if is_state_verdict(error) => {
            assert_eq!(imported, Err(error.clone()), "import: {at}");
        }
        Some(_) => assert!(
            matches!(imported, Err(DataError::Exists { .. })),
            "import: {at}: {imported:?}"
        ),
        None => match &loaded {
            // A name no dataset can have is refused alike everywhere.
            Err(error @ DataError::InvalidRequest { .. }) => {
                assert_eq!(imported, Err(error.clone()), "import: {at}");
            }
            _ => {
                if let Err(error) = &imported {
                    assert!(!is_state_verdict(error), "import: {at}: {error:?}");
                }
            }
        },
    }
    again(scratch);

    let removed = remove_unfinished(&dataset, limits);
    match listed {
        Some(Err(error @ DataError::Unfinished { .. })) => assert!(
            match &removed {
                Ok(_) => true,
                Err(found) => !is_state_verdict(found) && found != error,
            },
            "remove_unfinished: {at}: {removed:?}"
        ),
        Some(Err(error)) if is_state_verdict(error) => {
            assert_eq!(removed, Err(error.clone()), "remove_unfinished: {at}");
        }
        Some(_) => assert!(
            matches!(removed, Err(DataError::Exists { .. })),
            "remove_unfinished: {at}: {removed:?}"
        ),
        None => match &loaded {
            Err(error @ DataError::InvalidRequest { .. }) => {
                assert_eq!(removed, Err(error.clone()), "remove_unfinished: {at}");
            }
            _ => assert_eq!(removed, Ok(0), "remove_unfinished: {at}"),
        },
    }
    again(scratch);

    let left_over = remove_left_over(&dataset, limits);
    match listed {
        Some(Ok(_)) => assert!(left_over.is_ok(), "remove_left_over: {at}: {left_over:?}"),
        Some(Err(error)) => assert_eq!(left_over, Err(error.clone()), "remove_left_over: {at}"),
        None => assert_eq!(
            left_over.map_err(|error| error.code()),
            Err(loaded.unwrap_err().code()),
            "remove_left_over: {at}"
        ),
    }
    again(scratch);
}

#[test]
fn the_listing_and_every_call_on_one_dataset_give_the_same_verdict_part_1_of_4() {
    give_the_same_verdict(0, 4);
}

#[test]
fn the_listing_and_every_call_on_one_dataset_give_the_same_verdict_part_2_of_4() {
    give_the_same_verdict(1, 4);
}

#[test]
fn the_listing_and_every_call_on_one_dataset_give_the_same_verdict_part_3_of_4() {
    give_the_same_verdict(2, 4);
}

#[test]
fn the_listing_and_every_call_on_one_dataset_give_the_same_verdict_part_4_of_4() {
    give_the_same_verdict(3, 4);
}

/// Checks every state whose number is `part` modulo `parts`: the parts are tests of their own,
/// which run beside each other.
fn give_the_same_verdict(part: usize, parts: usize) {
    let golden = Golden::new();
    let scratch = Scratch::new("name-rule");
    let mut built = 0;
    let mut checked = 0;
    for state in states().into_iter().skip(part).step_by(parts) {
        if build(&scratch, &golden, &state).is_err() {
            // Two names that are one name on this file system.
            continue;
        }
        built += 1;
        let full = list_datasets(&scratch.project, &with_entries(64)).unwrap();
        assert!(!full.more, "{state:?}");
        for most in [1, 2, 3, 64] {
            let limits = with_entries(most);
            // A shorter listing is the start of the complete one, with the same verdicts.
            let short = list_datasets(&scratch.project, &limits).unwrap();
            let kept = full.datasets.len().min(most);
            assert_eq!(
                short.datasets.as_slice(),
                &full.datasets[..kept],
                "{state:?}, {most} entries"
            );
            assert_eq!(short.more, full.datasets.len() > most, "{state:?}, {most}");
            let mut names: Vec<&str> = PROBES.to_vec();
            names.extend(full.datasets.iter().map(|listed| listed.name.as_str()));
            names.sort_unstable();
            names.dedup();
            for name in names {
                let listed = full
                    .datasets
                    .iter()
                    .find(|listed: &&DatasetListing| listed.name == name)
                    .map(|listed| as_text(&listed.manifest));
                // The calls that change the project are run under every limit only for
                // names the state has; for the others once.
                let other_spelling_listed = full
                    .datasets
                    .iter()
                    .any(|listed| listed.name != name && listed.name.eq_ignore_ascii_case(name));
                let destructive = listed.is_some() || other_spelling_listed || most == 64;
                agree(
                    Place {
                        scratch: &scratch,
                        golden: &golden,
                        state: &state,
                    },
                    name,
                    listed.as_ref(),
                    other_spelling_listed,
                    &limits,
                    destructive,
                );
                checked += 1;
            }
        }
    }
    // Most states exist on every file system; those with two names in other case only where
    // case counts.
    println!("{built} states, {checked} names checked");
    assert!(built >= 60 / parts, "{built}");
    assert!(checked >= built * 4 * PROBES.len(), "{checked}");
    scratch.remove();
    golden.scratch.remove();
}

#[test]
fn names_that_differ_only_in_case_are_judged_alike() {
    let golden = Golden::new();
    let scratch = Scratch::new("name-rule-case");
    let code = |result: &Result<AnyManifest, DataError>| match result {
        Ok(_) => "Ok".to_owned(),
        Err(error) => error.code().to_owned(),
    };
    // A manifest whose ending is in upper case takes the name.
    build(&scratch, &golden, &[Item::File("extcase.JSON", b"{}")]).unwrap();
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    assert_eq!(list.datasets.len(), 1, "{list:?}");
    assert_eq!(code(&list.datasets[0].manifest), "EL-DATA-027");
    // A file where the folder of a dataset would be, next to the journal of the name in
    // other case.
    build(
        &scratch,
        &golden,
        &[
            Item::File("Poems", b"user data"),
            Item::Journal(".poems.journal", "poems"),
        ],
    )
    .unwrap();
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    for listed in &list.datasets {
        assert_eq!(code(&listed.manifest), "EL-DATA-027", "{}", listed.name);
    }
    assert_eq!(list.datasets.len(), 2, "{list:?}");
    // A listing cut to one entry still sees the other spelling.
    if build(
        &scratch,
        &golden,
        &[Item::Folder("Poems"), Item::File("poems.json", b"{}")],
    )
    .is_ok()
    {
        let list = list_datasets(&scratch.project, &with_entries(1)).unwrap();
        assert!(list.more);
        assert_eq!(code(&list.datasets[0].manifest), "EL-DATA-027", "{list:?}");
    }
    scratch.remove();
    golden.scratch.remove();
}

/// The verdict of the listing on a dataset of text, as `load_manifest` gives it. The states of
/// this test hold no media dataset.
fn as_text(
    listed: &Result<AnyManifest, DataError>,
) -> Result<easylabs_ir::DatasetManifest, DataError> {
    match listed {
        Ok(AnyManifest::Text(manifest)) => Ok(manifest.clone()),
        Ok(AnyManifest::Media(manifest)) => panic!("a media dataset was listed: {manifest:?}"),
        Err(error) => Err(error.clone()),
    }
}
