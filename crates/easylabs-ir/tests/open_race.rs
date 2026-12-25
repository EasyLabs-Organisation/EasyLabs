//! A folder of the project that is swapped for a junction while a file is read.
//!
//! One thread keeps swapping the folder `data` of a project between a real folder and a
//! junction to a folder outside the project; the other reads `data/train.txt`. A reader
//! that checks the path and then opens it by name can read the file outside.

#![cfg(windows)]

mod common;

use common::{links, scratch_folder};
use easylabs_ir::read_in_project;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const SECRET: &[u8] = b"the secret outside the project, longer than the data";

/// How long the race may run before the test gives up waiting for a good read.
const HANG: Duration = Duration::from_secs(120);

#[test]
fn a_folder_swapped_for_a_junction_while_reading_never_leaks_the_file_outside() {
    let base = scratch_folder("open-race");
    let project = base.join("project");
    let outside = base.join("home");
    fs::create_dir_all(project.join("data-real")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(project.join("data-real").join("train.txt"), b"data").unwrap();
    fs::write(outside.join("train.txt"), SECRET).unwrap();
    // The race checks that the file outside is never read, which does not need to go through
    // the link: it runs the same in a session that may not go through one.
    links::link_folder(&project.join("data-link"), &outside);

    let stop = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (project, stop) = (project.clone(), Arc::clone(&stop));
        thread::spawn(move || {
            let data = project.join("data");
            while !stop.load(Ordering::Relaxed) {
                for parked in ["data-real", "data-link"] {
                    let parked = project.join(parked);
                    if fs::rename(&parked, &data).is_ok() {
                        let _ = fs::rename(&data, &parked);
                    }
                }
            }
        })
    };

    let started = Instant::now();
    let (mut leaks, mut reads, mut refusals) = (0, 0, 0);
    // The race runs for three seconds at least, and on a busy computer until it has read the
    // real file once; the long limit only keeps a broken reader from hanging the test.
    while started.elapsed() < Duration::from_secs(3) || (reads == 0 && started.elapsed() < HANG) {
        match read_in_project(&project, "data/train.txt", 4_096, 1_000) {
            Ok(bytes) if bytes == SECRET => leaks += 1,
            Ok(_) => reads += 1,
            Err(_) => refusals += 1,
        }
    }
    stop.store(true, Ordering::Relaxed);
    swapper.join().unwrap();
    fs::remove_dir_all(&base).unwrap();
    assert!(
        reads > 0,
        "the race never read the real file ({refusals} refusals)"
    );
    assert_eq!(
        leaks, 0,
        "{leaks} reads got the file outside the project ({reads} good, {refusals} refused)"
    );
}
