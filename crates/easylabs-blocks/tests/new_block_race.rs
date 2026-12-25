//! A new block while someone else works in the same folder: a file saved under the name of
//! its source meanwhile, and a second window that makes a block of the same name.

mod common;

use common::*;
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{SourceLanguage, create_block};
use easylabs_ir::faults::{FileSystem, on_this_thread};
use std::{fs, sync::mpsc::channel, time::Duration};

/// "A file of the new block that no description names is never replaced", also one that is
/// saved after the names were looked at.
#[test]
fn a_file_saved_under_the_name_of_the_new_source_meanwhile_is_kept() {
    let project = TempProject::new("race-source-name");
    let source = project.path("blocks/a.formula");
    let file_system = FileSystem {
        // The description gets its name: the moment before the source gets its own.
        link: Box::new(move |from, to| {
            fs::write(&source, b"the work of someone else")?;
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let block = new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x");
    let made = on_this_thread(file_system, || {
        create_block(&project.root, &block, &limits(), &Registry::new())
    });
    assert_eq!(
        project.read("blocks/a.formula"),
        "the work of someone else",
        "the file was replaced; making the block answered {:?}",
        made.map(|created| created.left_over)
    );
}

/// Two windows make a block of the same name at the same moment: the second begins while the
/// first is giving its description the name. The lock of a change makes it wait, and then
/// the name is taken. One of them wins; a window that is told its block was made has to find
/// its source.
#[test]
fn of_two_windows_that_make_one_block_the_winner_keeps_its_source() {
    let project = TempProject::new("race-two-windows");
    let (first_names, second_may_start) = channel::<()>();
    let root = project.root.clone();
    let second = std::thread::spawn({
        let root = root.clone();
        move || {
            second_may_start
                .recv_timeout(Duration::from_secs(20))
                .expect("the first window names its description");
            let block = new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x + 2");
            create_block(&root, &block, &limits(), &Registry::new()).map(|_| ())
        }
    });
    let file_system = FileSystem {
        link: Box::new(move |from, to| {
            // Only the first link counts; the other window has ended when nobody listens.
            let _ = first_names.send(());
            // Time for the other window to come up to the lock.
            std::thread::sleep(Duration::from_millis(100));
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let block = new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x + 1");
    let first = on_this_thread(file_system, || {
        create_block(&root, &block, &limits(), &Registry::new()).map(|_| ())
    });
    let second = second.join().unwrap();
    assert!(
        first.is_ok() && second.is_err(),
        "first {first:?}, second {second:?}"
    );
    let kept = ["blocks/a.formula", "blocks/a.formula.next"]
        .iter()
        .filter(|name| project.exists(name))
        .map(|name| project.read(name))
        .collect::<Vec<_>>();
    assert_eq!(kept, ["x + 1"], "the source of the window that won");
}
