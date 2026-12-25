//! What a run needs of the blocks it uses: both files read without running anything, a copy
//! of them that loads like the original, only the blocks that are named, and a source an
//! editor changed taken into the description.

mod common;

use common::*;
use easylabs_api::{BlockKind, CheckSettings, Ops, OpsError, RefOps};
use easylabs_blocks::{
    BlockState, BlocksError, CancelSignal, SourceLanguage, Trust, accept_source, block_files,
    block_version, load_blocks, write_source,
};
use easylabs_ir::{BlockId, fingerprint};
use std::fs;

const LEAKY: &str = "param slope = 0.2  # The slope below zero.\nrelu(x) - slope * relu(-x)\n";

fn layer(project: &TempProject, id: &str, source: &str) -> BlockId {
    create(
        project,
        &new_block(id, BlockKind::Layer, SourceLanguage::Formula, source),
    );
    BlockId::new(id)
}

/// Loads only `ids` with the reference operations.
fn load_named(project: &TempProject, ids: &[BlockId]) -> easylabs_blocks::ProjectBlocks {
    let mut make_ops =
        |seed: u64| -> Result<Box<dyn Ops>, OpsError> { Ok(Box::new(RefOps::new(seed))) };
    load_blocks(
        &project.root,
        ids,
        &limits(),
        &Trust::Own,
        &mut make_ops,
        &CheckSettings::default(),
        &CancelSignal::new(),
    )
    .expect("the project loads")
}

#[test]
fn the_copies_of_both_files_are_the_block_again() {
    let project = TempProject::new("run-files");
    let id = layer(&project, "my.leaky", LEAKY);
    let files = block_files(&project.root, &id, &limits())
        .unwrap()
        .expect("the project has the block");
    let record = &files.record;
    assert_eq!(record.file, "blocks/my.leaky.formula");
    assert_eq!(record.description_file, "blocks/my.leaky.block.json");
    assert_eq!(files.source, LEAKY);
    assert_eq!(record.sha256, fingerprint(LEAKY.as_bytes()));
    assert_eq!(record.description_sha256, fingerprint(&files.description));
    assert_eq!(record.entry().file, record.description_file);

    let copy = TempProject::new("run-files-copy");
    copy.write(&record.file, &files.source);
    copy.write(
        &record.description_file,
        std::str::from_utf8(&files.description).unwrap(),
    );
    // The project goes on changing; the copy does not.
    project.write("blocks/my.leaky.formula", "x * 7");
    let loaded = copy.load(&Trust::Own);
    let block = loaded.get(&id).unwrap();
    assert!(block.state.is_usable(), "{:?}", block.state);
    assert_eq!(block.source.as_deref(), Some(LEAKY));
    assert_eq!(
        block.approval_fingerprint.as_deref(),
        Some(record.fingerprint.as_str())
    );
}

#[test]
fn a_block_the_project_does_not_describe_has_no_files() {
    let project = TempProject::new("run-files-none");
    let find = |id: &str| block_files(&project.root, &BlockId::new(id), &limits());
    assert_eq!(find("my.leaky"), Ok(None), "there is no folder blocks");
    layer(&project, "my.leaky", LEAKY);
    assert_eq!(find("my.other"), Ok(None));
    // An id of the program is never a block of the project, whatever lies in the folder.
    let text = project.read("blocks/my.leaky.block.json");
    project.write("blocks/std.linear.block.json", &text);
    assert_eq!(find("std.linear"), Ok(None));
}

#[test]
fn a_source_changed_elsewhere_has_no_files_for_a_run_until_it_is_accepted() {
    let project = TempProject::new("run-files-changed");
    let id = layer(&project, "my.leaky", LEAKY);
    let changed = LEAKY.replace("slope", "bend");
    project.write("blocks/my.leaky.formula", &changed);
    let error = block_files(&project.root, &id, &limits()).unwrap_err();
    assert!(
        matches!(error, BlocksError::SourceChanged { .. }),
        "{error}"
    );

    assert_eq!(accept_source(&project.root, &id, &limits()), Ok(true));
    let files = block_files(&project.root, &id, &limits()).unwrap().unwrap();
    assert_eq!(files.source, changed);
    let loaded = project.load(&Trust::Own);
    let block = loaded.get(&id).unwrap();
    assert!(block.state.is_usable(), "{:?}", block.state);
    let params = &block.manifest.as_ref().unwrap().params;
    assert_eq!(params[0].name, "bend", "the parameters follow the formula");
    assert_eq!(accept_source(&project.root, &id, &limits()), Ok(false));
}

/// An editor may save again while its last text is taken: the file is the editor's, so
/// taking a text never writes it.
#[test]
fn accepting_a_source_leaves_the_file_of_the_editor_alone() {
    let project = TempProject::new("accept-alone");
    let id = layer(&project, "my.leaky", LEAKY);
    let path = project.path("blocks/my.leaky.formula");
    project.write("blocks/my.leaky.formula", "relu(x) * 2");
    let before = easylabs_ir::OwnFile::of_name(&path).unwrap();
    assert_eq!(accept_source(&project.root, &id, &limits()), Ok(true));
    assert_eq!(easylabs_ir::OwnFile::of_name(&path).unwrap(), before);
    assert_eq!(fs::read_to_string(&path).unwrap(), "relu(x) * 2");
    assert!(!project.exists("blocks/my.leaky.formula.next"));
}

/// A source that does not compile is taken too: the block then shows the fault with its
/// place instead of a checksum.
#[test]
fn a_faulty_source_is_accepted_and_shows_its_fault() {
    let project = TempProject::new("accept-faulty");
    let id = layer(&project, "my.leaky", LEAKY);
    project.write("blocks/my.leaky.formula", "relu(x");
    assert_eq!(accept_source(&project.root, &id, &limits()), Ok(true));
    match &project.load(&Trust::Own).get(&id).unwrap().state {
        BlockState::Rejected { rejection } => {
            assert_eq!(rejection.code, "EL-BLOCKS-008", "{}", rejection.message);
            assert_eq!(rejection.line, Some(1));
            assert!(rejection.column.is_some());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn only_the_named_blocks_are_loaded() {
    let project = TempProject::new("load-named");
    let leaky = layer(&project, "my.leaky", LEAKY);
    let double = layer(&project, "my.double", "x * 2");
    let loaded = load_named(&project, std::slice::from_ref(&double));
    let ids: Vec<&BlockId> = loaded.blocks().iter().map(|block| &block.id).collect();
    assert_eq!(ids, [&double]);
    assert!(
        load_named(&project, &[BlockId::new("my.none")])
            .blocks()
            .is_empty()
    );
    assert_eq!(load_named(&project, &[leaky, double]).blocks().len(), 2);
}

/// A comment at a parameter may hold a tab, a space that does not break or an emoji, as they
/// come with a text that was pasted or typed in an editor. The description holds none of them;
/// the block is made, saved and accepted all the same.
#[test]
fn a_comment_with_tabs_and_pasted_spaces_keeps_no_formula_from_being_saved() {
    let source = "param slope = 0.2\t# The\tslope\u{a0}below zero \u{2714}\u{fe0f}\n\
                  param cut = 1 # \u{200b}\n\
                  relu(x) - slope * relu(cut * -x)\n";
    let summaries = |project: &TempProject, id: &BlockId| -> Vec<String> {
        let loaded = project.load(&Trust::Own);
        let block = loaded.get(id).unwrap();
        assert!(block.state.is_usable(), "{:?}", block.state);
        assert_eq!(block.source.as_deref(), Some(source));
        let params = &block.manifest.as_ref().unwrap().params;
        params.iter().map(|param| param.summary.clone()).collect()
    };
    let wanted = [
        "The slope below zero \u{2714}",
        "The parameter \"cut\" of the formula.",
    ];

    let project = TempProject::new("comment-tabs");
    let made = layer(&project, "my.made", source);
    assert_eq!(summaries(&project, &made), wanted);

    let edited = layer(&project, "my.edited", LEAKY);
    project.write("blocks/my.edited.formula", source);
    assert_eq!(accept_source(&project.root, &edited, &limits()), Ok(true));
    assert_eq!(summaries(&project, &edited), wanted);

    let saved = layer(&project, "my.saved", LEAKY);
    let base = block_version(&project.root, &saved, &limits()).unwrap();
    write_source(&project.root, &saved, source, &base, &limits()).unwrap();
    assert_eq!(summaries(&project, &saved), wanted);
}
