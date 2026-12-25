//! A fault at every step of every change of the folder `blocks`: writing a source,
//! creating a block, creating and discarding a variant. After each fault the project
//! loads, every block in it is whole and usable, the changed block is as it was before
//! (the change failed) or as it was meant to be (the change succeeded), and the change can
//! be made again.
//!
//! A step is one write, rename or removal of a file (see `paths::forced`). Each step is
//! made to fail in three ways: it does nothing and fails, it takes effect and reports a
//! failure, and the program stops before it.

use crate::{
    BlockLimits, CancelSignal, NewBlock, Original, Replicas, SourceLanguage, Trust, create_block,
    create_variant, discard_variant, load_project, names,
    paths::forced::{self, Fault},
    variant_diff, write_source,
};
use easylabs_api::{BlockKind, CheckSettings, Ops, OpsError, RefOps, Registry};
use easylabs_ir::{BlockId, Hardware, SafetyProfile};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

const OLD: &str = "lr * 0.5";
const NEW: &str = "lr * 0.25";
const NEWER: &str = "lr * 0.125";

#[path = "../tests/common/script_limits.rs"]
mod script_limits;

fn limits() -> BlockLimits {
    let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 8_192 });
    BlockLimits::new(
        &limits,
        script_limits::script_limits(),
        script_limits::MAX_LOAD_MILLIS,
    )
}

/// A project folder that removes itself.
struct Project {
    root: PathBuf,
}

impl Project {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        // Directly in the temporary folder: a shared parent folder would stay behind.
        let root = std::env::temp_dir().join(format!(
            "easylabs-blocks-unit-{name}-{}-{number}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("the project folder is created");
        Self { root }
    }

    /// The text and usability of every block, by id.
    fn blocks(&self) -> Vec<(String, Option<String>, bool)> {
        let mut make_ops =
            |seed: u64| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(RefOps::new(seed))) };
        let blocks = load_project(
            &self.root,
            &limits(),
            &Trust::Own,
            &mut make_ops,
            &CheckSettings::default(),
            &CancelSignal::new(),
        )
        .expect("the project loads");
        blocks
            .blocks()
            .iter()
            .map(|block| {
                (
                    block.id.to_string(),
                    block.source.clone(),
                    block.state.is_usable(),
                )
            })
            .collect()
    }

    /// Whether the block `id` is listed, and then that it is usable with the source `text`.
    fn holds(&self, id: &str, text: &str) -> bool {
        let blocks = self.blocks();
        let Some((_, source, usable)) = blocks.iter().find(|(found, ..)| found == id) else {
            return false;
        };
        assert!(*usable, "{id} is not usable: {blocks:?}");
        assert_eq!(source.as_deref(), Some(text), "{id}: {blocks:?}");
        true
    }

    /// The files of the folder `blocks`, sorted.
    fn files(&self) -> Vec<String> {
        let mut files: Vec<String> = fs::read_dir(self.root.join("blocks"))
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        files
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn schedule(id: &str, source: &str) -> NewBlock {
    NewBlock {
        id: BlockId::new(id),
        kind: BlockKind::Schedule,
        title: format!("Block {id}"),
        summary: "A block of the tests.".to_owned(),
        language: SourceLanguage::Formula,
        source: source.to_owned(),
        params: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        example: None,
    }
}

/// The version of the block `id` a change names; empty if it cannot be read.
fn version_in(root: &Path, id: &BlockId, limits: &BlockLimits) -> String {
    crate::block_version(root, id, limits).unwrap_or_default()
}

fn create(root: &Path, block: &NewBlock) {
    if let Err(error) = create_block(root, block, &limits(), &Registry::new()) {
        panic!("{} {error}", error.code());
    }
}

/// Makes the fault for a step.
type MakeFault = fn(usize) -> Fault;

/// Runs `change` with every fault at every step, in a new project made by `prepare`
/// each time, and hands the outcome to `check`. Stops when a fault is planned for a step
/// the change does not reach any more.
fn at_every_fault<T>(
    name: &str,
    prepare: impl Fn(&Project),
    change: impl Fn(&Path) -> Result<T, crate::BlocksError>,
    check: impl Fn(&Project, Result<T, crate::BlocksError>, &str),
) {
    let kinds: [(&str, MakeFault); 3] = [
        ("fails", Fault::Fails),
        ("fails after", Fault::FailsAfter),
        ("stops at", Fault::StopsAt),
    ];
    for (kind, fault) in kinds {
        for step in 0.. {
            let project = Project::new(name);
            prepare(&project);
            forced::plan(Some(fault(step)));
            let outcome = change(&project.root);
            let reached = forced::steps();
            forced::plan(None);
            check(&project, outcome, &format!("{kind} step {step}"));
            if step >= reached {
                assert!(step >= 2, "{name}: only {reached} steps");
                break;
            }
        }
    }
}

#[test]
fn a_source_is_saved_whole_or_not_at_all() {
    at_every_fault(
        "save",
        |project| create(&project.root, &schedule("s", OLD)),
        |root| {
            write_source(
                root,
                &BlockId::new("s"),
                NEW,
                &version_in(root, &BlockId::new("s"), &limits()),
                &limits(),
            )
        },
        |project, outcome, fault| {
            let expected = if outcome.is_ok() { NEW } else { OLD };
            assert!(project.holds("s", expected), "{fault}");
            write_source(
                &project.root,
                &BlockId::new("s"),
                NEWER,
                &version_in(&project.root, &BlockId::new("s"), &limits()),
                &limits(),
            )
            .unwrap_or_else(|error| panic!("{fault}: saving again: {error}"));
            assert!(project.holds("s", NEWER), "{fault}");
            assert_eq!(
                project.files(),
                vec!["s.block.json", "s.formula"],
                "{fault}: a save without fault leaves the files in their place"
            );
        },
    );
}

#[test]
fn a_new_block_is_created_whole_or_not_at_all() {
    at_every_fault(
        "create",
        |project| create(&project.root, &schedule("keep", OLD)),
        |root| create_block(root, &schedule("n", NEW), &limits(), &Registry::new()),
        |project, outcome, fault| {
            assert!(project.holds("keep", OLD), "{fault}");
            let listed = project.holds("n", NEW);
            assert_eq!(listed, outcome.is_ok(), "{fault}: {:?}", outcome.err());
            if !listed {
                create(&project.root, &schedule("n", NEW));
                assert!(project.holds("n", NEW), "{fault}");
            }
        },
    );
}

#[test]
fn a_variant_is_created_whole_or_not_at_all() {
    at_every_fault(
        "variant",
        |project| create(&project.root, &schedule("orig", OLD)),
        |root| {
            let original = Original::from_project(root, &BlockId::new("orig"), &limits())?;
            create_variant(
                root,
                &original,
                &BlockId::new("v"),
                &limits(),
                &Registry::new(),
            )
        },
        |project, outcome, fault| {
            assert!(project.holds("orig", OLD), "{fault}");
            let listed = project.holds("v", OLD);
            assert_eq!(listed, outcome.is_ok(), "{fault}: {:?}", outcome.err());
            if !listed {
                let original =
                    Original::from_project(&project.root, &BlockId::new("orig"), &limits())
                        .unwrap();
                create_variant(
                    &project.root,
                    &original,
                    &BlockId::new("v"),
                    &limits(),
                    &Registry::new(),
                )
                .unwrap_or_else(|error| panic!("{fault}: again: {} {error}", error.code()));
            }
            let compared = variant_diff(
                &project.root,
                &BlockId::new("v"),
                &limits(),
                &Registry::new(),
                &Replicas::new(),
            )
            .unwrap_or_else(|error| panic!("{fault}: {} {error}", error.code()));
            assert!(compared.is_original(), "{fault}: {compared:?}");
        },
    );
}

#[test]
fn a_variant_is_discarded_whole_or_not_at_all() {
    at_every_fault(
        "discard",
        |project| {
            create(&project.root, &schedule("orig", OLD));
            let original =
                Original::from_project(&project.root, &BlockId::new("orig"), &limits()).unwrap();
            create_variant(
                &project.root,
                &original,
                &BlockId::new("v"),
                &limits(),
                &Registry::new(),
            )
            .unwrap();
        },
        |root| {
            discard_variant(
                root,
                &BlockId::new("v"),
                &version_in(root, &BlockId::new("v"), &limits()),
                &limits(),
            )
        },
        |project, outcome, fault| {
            assert!(project.holds("orig", OLD), "{fault}");
            let listed = project.holds("v", OLD);
            match &outcome {
                Ok(()) => assert!(!listed, "{fault}"),
                Err(error) if error.code() == "EL-BLOCKS-025" => {
                    assert!(!listed, "{fault}: {error}");
                }
                Err(error) => assert!(listed, "{fault}: {} {error}", error.code()),
            }
            if listed {
                discard_variant(
                    &project.root,
                    &BlockId::new("v"),
                    &version_in(&project.root, &BlockId::new("v"), &limits()),
                    &limits(),
                )
                .unwrap_or_else(|error| panic!("{fault}: again: {error}"));
            }
            let left: Vec<String> = names::all(&BlockId::new("v"))
                .into_iter()
                .filter(|name| project.files().contains(name))
                .collect();
            match outcome {
                Err(error) if error.code() == "EL-BLOCKS-025" => {
                    for name in &left {
                        assert!(error.to_string().contains(name.as_str()), "{fault}: {name}");
                    }
                }
                _ => assert!(left.is_empty(), "{fault}: {left:?}"),
            }
            assert!(
                project
                    .files()
                    .iter()
                    .all(|name| !name.starts_with("v.") || left.contains(name)),
                "{fault}"
            );
        },
    );
}

/// Another program swaps the folder `blocks`, or a file in it, for a link to a folder outside
/// the project at the worst moment: between the check of a path and its use.
mod swapped {
    use super::*;
    use crate::paths::forced::meddle_with;

    /// Makes `link` a link to the folder `target`: a junction on Windows, which needs no
    /// rights, a symbolic link elsewhere. Judged by its result.
    fn folder_link(link: &Path, target: &Path) {
        easylabs_ir::test_links::link_folder(link, target);
    }

    /// A folder outside the project, next to it, that is removed when dropped.
    struct Outside(PathBuf);

    impl Outside {
        fn new(project: &Project) -> Self {
            let mut name = project.root.file_name().unwrap().to_os_string();
            name.push("-outside");
            let path = project.root.with_file_name(name);
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn files(&self) -> Vec<String> {
            let mut files: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            files.sort();
            files
        }
    }

    impl Drop for Outside {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// While a change writes, the folder it holds can be neither renamed nor swapped: the
    /// save lands inside the project.
    #[cfg(windows)]
    #[test]
    fn a_held_folder_cannot_be_swapped_while_a_change_writes() {
        use std::sync::{Arc, Mutex};

        let project = Project::new("swap-held");
        create(&project.root, &schedule("s", OLD));
        let outside = Outside::new(&project);
        let base = version_in(&project.root, &BlockId::new("s"), &limits());
        let renamed = Arc::new(Mutex::new(Vec::new()));
        let (seen, blocks, target) = (
            Arc::clone(&renamed),
            project.root.join("blocks"),
            outside.0.clone(),
        );
        meddle_with(Some(Box::new(move |path: &Path| {
            if path.ends_with("s.formula.next") {
                let moved = fs::rename(&blocks, blocks.with_file_name("blocks-old"));
                if moved.is_ok() {
                    folder_link(&blocks, &target);
                }
                seen.lock().unwrap().push(moved.is_ok());
            }
        })));
        let saved = write_source(&project.root, &BlockId::new("s"), NEW, &base, &limits());
        meddle_with(None);
        saved.expect("the save is made");
        assert_eq!(
            *renamed.lock().unwrap(),
            vec![false],
            "the held folder stays"
        );
        assert!(project.holds("s", NEW));
        assert!(outside.files().is_empty(), "{:?}", outside.files());
    }

    /// Elsewhere a held folder can be swapped all the same, and the one file that is just
    /// written goes through the link. The next step notices it: the save is refused, the
    /// block stays as it was, and no file that was outside the project is changed.
    #[cfg(not(windows))]
    #[test]
    fn a_folder_swapped_while_a_change_writes_stops_the_change() {
        let project = Project::new("swap-held");
        create(&project.root, &schedule("s", OLD));
        let outside = Outside::new(&project);
        for name in ["s.formula", "s.block.json"] {
            fs::write(outside.0.join(name), "theirs").unwrap();
        }
        let base = version_in(&project.root, &BlockId::new("s"), &limits());
        let blocks = project.root.join("blocks");
        let aside = blocks.with_file_name("blocks-old");
        let mut swap = Some((blocks.clone(), aside.clone(), outside.0.clone()));
        meddle_with(Some(Box::new(move |path: &Path| {
            if path.ends_with("s.formula.next")
                && let Some((blocks, aside, target)) = swap.take()
            {
                fs::rename(&blocks, &aside).unwrap();
                folder_link(&blocks, &target);
            }
        })));
        let saved = write_source(&project.root, &BlockId::new("s"), NEW, &base, &limits());
        meddle_with(None);
        let error = saved.expect_err("the folder is a link now");
        assert_eq!(error.code(), "EL-BLOCKS-001", "{error}");
        assert!(error.to_string().contains("link"), "{error}");
        for name in ["s.formula", "s.block.json"] {
            let theirs = fs::read_to_string(outside.0.join(name)).unwrap();
            assert_eq!(theirs, "theirs", "{name}");
        }
        easylabs_ir::test_links::remove_link(&blocks);
        fs::rename(&aside, &blocks).unwrap();
        assert!(project.holds("s", OLD), "the block is as it was");
    }

    /// A folder swapped after it was checked and before it is opened is noticed on the
    /// opened handle: the change is refused, and nothing is written outside the project.
    #[test]
    fn a_folder_swapped_before_it_is_held_is_refused() {
        let project = Project::new("swap-folder");
        create(&project.root, &schedule("s", OLD));
        let outside = Outside::new(&project);
        for entry in fs::read_dir(project.root.join("blocks")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), outside.0.join(entry.file_name())).unwrap();
        }
        let copied = outside.files();
        let base = version_in(&project.root, &BlockId::new("s"), &limits());
        let (blocks, target) = (project.root.join("blocks"), outside.0.clone());
        let mut done = false;
        meddle_with(Some(Box::new(move |path: &Path| {
            if !done && path == blocks {
                done = true;
                fs::rename(&blocks, blocks.with_file_name("blocks-old")).unwrap();
                folder_link(&blocks, &target);
            }
        })));
        let saved = write_source(&project.root, &BlockId::new("s"), NEW, &base, &limits());
        meddle_with(None);
        let error = saved.expect_err("the folder is a link now");
        assert_eq!(error.code(), "EL-BLOCKS-001", "{error}");
        assert!(error.to_string().contains("link"), "{error}");
        assert_eq!(outside.files(), copied, "nothing was written outside");
        assert_eq!(
            fs::read_to_string(outside.0.join("s.formula")).unwrap(),
            OLD,
            "the file outside is unchanged"
        );
    }

    /// A source swapped for a link after it was checked and before it is opened is not read
    /// through.
    #[test]
    fn a_file_swapped_before_it_is_read_is_refused() {
        let project = Project::new("swap-file");
        create(&project.root, &schedule("s", OLD));
        let outside = Outside::new(&project);
        let (source, target) = (
            project.root.join("blocks").join("s.formula"),
            outside.0.clone(),
        );
        let mut done = false;
        meddle_with(Some(Box::new(move |path: &Path| {
            if !done && path == source {
                done = true;
                fs::remove_file(&source).unwrap();
                folder_link(&source, &target);
            }
        })));
        let read = Original::from_project(&project.root, &BlockId::new("s"), &limits());
        meddle_with(None);
        let error = read.expect_err("the source is a link now");
        assert_eq!(error.code(), "EL-BLOCKS-001", "{error}");
        assert!(error.to_string().contains("plain file"), "{error}");
    }
}

/// Ids that differ in case only are found in any order and any number; other ids are not.
#[test]
fn ids_that_differ_in_case_only_are_found() {
    // Sorted, as the folder is listed.
    let mut names: Vec<String> = [
        "A.block.json",
        "a.block.json",
        "b.block.json",
        "x.Y.block.json",
        "X.y.block.json",
        "X.Y.block.json",
    ]
    .iter()
    .map(|name| (*name).to_owned())
    .collect();
    names.sort();
    let found = crate::project::collisions(&names);
    let pairs: Vec<(&str, &str)> = found
        .iter()
        .map(|(name, other)| (name.as_str(), other.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("A.block.json", "a"),
            ("X.Y.block.json", "X.y"),
            ("X.y.block.json", "X.Y"),
            ("a.block.json", "A"),
            ("x.Y.block.json", "X.Y"),
        ]
    );
}
