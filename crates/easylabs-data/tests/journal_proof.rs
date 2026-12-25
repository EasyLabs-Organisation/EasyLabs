//! A journal proves that EasyLabs made a file only with every mark the step writes: a mark
//! that this file system keeps but the journal leaves out proves nothing, and cleaning up
//! touches only the temporary files of the step, named exactly as the step names them.

mod common;

use common::{Scratch, limits, sha256};
use easylabs_data::{remove_left_over, remove_unfinished};
use easylabs_ir::DatasetFormat;
use std::fs;

const HEADER: &str = "{\"journal\":{\"version\":1,\"dataset\":\"d\"}}\n";

fn code(result: Result<u64, easylabs_data::DataError>) -> String {
    match result {
        Ok(count) => format!("Ok({count})"),
        Err(error) => error.code().to_owned(),
    }
}

/// Whether the file system of the temporary folder keeps the creation time of a file.
fn keeps_creation_times(scratch: &Scratch) -> bool {
    let probe = scratch.outside.join("probe");
    fs::write(&probe, b"").unwrap();
    fs::metadata(&probe).unwrap().created().is_ok()
}

#[test]
fn a_journal_without_the_creation_time_the_file_system_keeps_proves_nothing() {
    for content in [&b"PRECIOUS USER DATA NOT MADE BY EASYLABS"[..], b""] {
        let scratch = Scratch::new("proof-birth");
        let folder = scratch.project.join("data/d");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(".train.txt.1.0.tmp"), content).unwrap();
        fs::write(
            scratch.project.join("data/.d.journal"),
            format!(
                "{HEADER}{{\"folder\":{{\"path\":\"data/d\"}}}}\n\
                 {{\"opened\":{{\"path\":\"data/d/.train.txt.1.0.tmp\",\"birth\":null}}}}\n"
            ),
        )
        .unwrap();
        let before = scratch.project_tree();
        let result = remove_unfinished(&scratch.dataset("d"), &limits());
        if keeps_creation_times(&scratch) || !content.is_empty() {
            // Where creation times are kept, a journal without one is no proof; where they
            // are not, a file that is no longer empty can only be proven by its size and
            // checksum once it is complete.
            assert_eq!(code(result), "EL-DATA-025", "{content:?}");
            assert_eq!(scratch.project_tree(), before, "{content:?}");
        } else {
            assert_eq!(code(result), "Ok(2)");
        }
        scratch.remove();
    }
}

#[test]
fn a_final_name_is_proven_only_with_the_complete_file_it_was_given() {
    // The journal names an empty split file as the new name of a temporary file that it
    // never states as complete.
    let scratch = Scratch::new("proof-name");
    let folder = scratch.project.join("data/d");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("train.txt"), b"").unwrap();
    fs::write(
        scratch.project.join("data/.d.journal"),
        format!(
            "{HEADER}{{\"folder\":{{\"path\":\"data/d\"}}}}\n\
             {{\"name\":{{\"path\":\"data/d/train.txt\",\"from\":\"data/d/.train.txt.1.0.tmp\"}}}}\n"
        ),
    )
    .unwrap();
    let before = scratch.project_tree();
    assert_eq!(
        code(remove_unfinished(&scratch.dataset("d"), &limits())),
        "EL-DATA-025"
    );
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn removing_left_overs_touches_only_temporary_files_of_the_step() {
    let scratch = Scratch::new("proof-left-over");
    scratch.import("d", DatasetFormat::JsonLines, b"{\"a\":1}\n");
    let folder = scratch.project.join("data/d");
    // A split file of the user that the manifest does not name, and a temporary file of the
    // step with the same content.
    let content = b"user split not in the manifest\n";
    fs::write(folder.join("extra.jsonl"), content).unwrap();
    fs::write(folder.join(".extra.jsonl.1.0.tmp"), content).unwrap();
    let temporary = "data/d/.extra.jsonl.1.0.tmp";
    fs::write(
        scratch.project.join("data/.d.journal"),
        format!(
            "{HEADER}{{\"written\":{{\"path\":\"{temporary}\",\"bytes\":{},\"sha256\":\"{}\"}}}}\n\
             {{\"name\":{{\"path\":\"data/d/extra.jsonl\",\"from\":\"{temporary}\"}}}}\n",
            content.len(),
            sha256(content)
        ),
    )
    .unwrap();
    // The temporary file and the journal go; the split file of the user stays.
    assert_eq!(
        code(remove_left_over(&scratch.dataset("d"), &limits())),
        "Ok(2)"
    );
    assert_eq!(fs::read(folder.join("extra.jsonl")).unwrap(), content);
    assert!(!folder.join(".extra.jsonl.1.0.tmp").exists());
    assert!(!scratch.project.join("data/.d.journal").exists());
    scratch.remove();
}
