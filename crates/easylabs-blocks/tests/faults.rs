//! Description files and sources that are broken, missing, changed or point out of the
//! project: each one rejects its block and no other.

mod common;

use common::*;
use easylabs_api::BlockKind;
use easylabs_blocks::{BlockState, Rejection, SourceLanguage, Trust};
use easylabs_ir::fingerprint;

/// A description of the layer `my.relu` with the source file `file` and its checksum.
fn description(file: &str, sha256: &str) -> String {
    format!(
        r#"{{
  "schema_version": 1,
  "id": "my.relu",
  "kind": "layer",
  "title": "Relu",
  "summary": "Keeps positive values.",
  "source": {{ "language": "formula", "file": "{file}", "sha256": "{sha256}" }},
  "params": [],
  "inputs": [{{ "name": "x", "summary": "The values.", "from": "node" }}],
  "outputs": [{{ "name": "out", "summary": "The result." }}],
  "example": null,
  "origin": null
}}
"#
    )
}

fn only_rejection(project: &TempProject) -> Rejection {
    let blocks = project.load(&Trust::Own);
    assert_eq!(blocks.blocks().len(), 1);
    match &blocks.blocks()[0].state {
        BlockState::Rejected { rejection } => rejection.clone(),
        other => panic!("the block is not rejected: {other:?}"),
    }
}

#[test]
fn a_hand_written_description_with_a_matching_source_is_accepted() {
    let project = TempProject::new("hand-written");
    project.write("blocks/my.relu.formula", "relu(x)");
    let sha = fingerprint(b"relu(x)");
    project.write(
        "blocks/my.relu.block.json",
        &description("my.relu.formula", &sha),
    );
    let blocks = project.load(&Trust::Own);
    assert!(
        blocks.blocks()[0].state.is_usable(),
        "{:?}",
        blocks.blocks()[0].state
    );
}

#[test]
fn a_damaged_description_is_rejected_with_its_position() {
    let project = TempProject::new("damaged");
    project.write("blocks/my.relu.formula", "relu(x)");
    let sha = fingerprint(b"relu(x)");
    let text = description("my.relu.formula", &sha)
        .replace("\"params\": [],", "\"params\": [],\n  \"colour\": \"red\",");
    project.write("blocks/my.relu.block.json", &text);
    let rejection = only_rejection(&project);
    assert_eq!(rejection.code, "EL-BLOCKS-002");
    assert!(
        rejection.message.contains("colour"),
        "{}",
        rejection.message
    );
    assert_eq!(rejection.file.as_deref(), Some("blocks/my.relu.block.json"));
    assert_eq!(rejection.line, Some(9));

    project.write(
        "blocks/my.relu.block.json",
        "{\"schema_version\": 1, \"schema_version\": 1}",
    );
    assert_eq!(only_rejection(&project).code, "EL-BLOCKS-002");

    let newer = description("my.relu.formula", &sha)
        .replace("\"schema_version\": 1", "\"schema_version\": 7");
    project.write("blocks/my.relu.block.json", &newer);
    assert_eq!(only_rejection(&project).code, "EL-BLOCKS-003");

    let renamed =
        description("my.relu.formula", &sha).replace("\"id\": \"my.relu\"", "\"id\": \"my.other\"");
    project.write("blocks/my.relu.block.json", &renamed);
    let rejection = only_rejection(&project);
    assert_eq!(rejection.code, "EL-BLOCKS-004");
    assert!(
        rejection.message.contains("my.other"),
        "{}",
        rejection.message
    );
}

#[test]
fn a_missing_source_is_rejected() {
    let project = TempProject::new("missing-source");
    let sha = fingerprint(b"relu(x)");
    project.write(
        "blocks/my.relu.block.json",
        &description("my.relu.formula", &sha),
    );
    let rejection = only_rejection(&project);
    assert_eq!(rejection.code, "EL-BLOCKS-006");
    assert_eq!(rejection.file.as_deref(), Some("blocks/my.relu.formula"));
}

#[test]
fn a_source_that_does_not_match_its_checksum_is_rejected() {
    let project = TempProject::new("checksum");
    project.write("blocks/my.relu.formula", "relu(x) * 2");
    let sha = fingerprint(b"relu(x)");
    project.write(
        "blocks/my.relu.block.json",
        &description("my.relu.formula", &sha),
    );
    let rejection = only_rejection(&project);
    assert_eq!(rejection.code, "EL-BLOCKS-007");
    assert!(rejection.message.contains(&sha), "{}", rejection.message);
    assert!(
        rejection.message.contains(&fingerprint(b"relu(x) * 2")),
        "{}",
        rejection.message
    );

    let blocks = project.load(&Trust::Own);
    assert_eq!(
        blocks.blocks()[0].source.as_deref(),
        Some("relu(x) * 2"),
        "the changed source can still be shown"
    );
}

#[test]
fn a_source_path_that_leaves_the_blocks_folder_is_rejected_without_reading_it() {
    let project = TempProject::new("outside");
    project.write("secret.formula", "relu(x)");
    let sha = fingerprint(b"relu(x)");
    for file in [
        "../secret.formula",
        "..\\\\secret.formula",
        "sub/my.relu.formula",
        "C:/secret.formula",
        "/secret.formula",
        "con.formula",
        "my.relu.formula.",
        "",
    ] {
        project.write("blocks/my.relu.block.json", &description(file, &sha));
        let rejection = only_rejection(&project);
        assert_eq!(
            rejection.code, "EL-BLOCKS-005",
            "{file}: {}",
            rejection.message
        );
    }
    let blocks = project.load(&Trust::Own);
    assert_eq!(blocks.blocks()[0].source, None, "nothing outside was read");
}

#[test]
fn a_description_that_does_not_fit_its_formula_is_rejected() {
    let project = TempProject::new("mismatch");
    project.write(
        "blocks/my.relu.formula",
        "param slope = 0.2\nrelu(x) - slope * relu(-x)",
    );
    let sha = fingerprint(b"param slope = 0.2\nrelu(x) - slope * relu(-x)");
    project.write(
        "blocks/my.relu.block.json",
        &description("my.relu.formula", &sha),
    );
    let rejection = only_rejection(&project);
    assert_eq!(rejection.code, "EL-BLOCKS-010");
    assert!(rejection.message.contains("slope"), "{}", rejection.message);
}

#[test]
fn a_script_block_without_an_example_is_refused_when_written_and_rejected_when_read() {
    let project = TempProject::new("no-example");
    let source = "fn loss(prediction, target) { mean(square(prediction - target)) }";
    let block = new_block("my.loss", BlockKind::Loss, SourceLanguage::Script, source);
    let taken = easylabs_api::Registry::new();
    let error = easylabs_blocks::create_block(&project.root, &block, &limits(), &taken)
        .expect_err("a script needs an example");
    assert_eq!(error.code(), "EL-BLOCKS-004");
    assert!(
        !project.exists("blocks/my.loss.rhai"),
        "nothing was written"
    );

    let with_example = easylabs_blocks::NewBlock {
        example: Some(comparison_example()),
        ..block
    };
    create(&project, &with_example);
    let text = project.read("blocks/my.loss.block.json");
    let start = text.find("\"example\": {").expect("the example is written");
    let end = text[start..].find("\n  },").expect("the example ends") + start + 5;
    project.write(
        "blocks/my.loss.block.json",
        &format!("{}\"example\": null,{}", &text[..start], &text[end..]),
    );
    let rejection = only_rejection(&project);
    assert_eq!(rejection.code, "EL-BLOCKS-004");
    assert!(
        rejection.message.contains("example"),
        "{}",
        rejection.message
    );
}

/// A project with the script loss `my.huber`, whose parameter `delta` goes from 0.1 to 10.
fn ranged_huber() -> TempProject {
    let project = TempProject::new("range");
    let mut block = new_block(
        "my.huber",
        BlockKind::Loss,
        SourceLanguage::Script,
        easylabs_script::examples::HUBER,
    );
    block.params = vec![easylabs_blocks::ParamFile {
        range: Some(easylabs_blocks::RangeFile {
            min: 0.1,
            max: 10.0,
        }),
        ..easylabs_blocks::ParamFile::from(&float_param("delta", 1.0))
    }];
    block.example = Some(comparison_example());
    create(&project, &block);
    project
}

/// The script loss is checked and holds the range of its parameter.
#[test]
fn a_parameter_outside_its_range_is_refused_when_the_block_is_built() {
    let project = ranged_huber();
    let blocks = project.load_reference(&Trust::Own);
    assert!(
        matches!(
            blocks.blocks()[0].state,
            BlockState::GradientUnchecked { .. }
        ),
        "{:?}",
        blocks.blocks()[0].state
    );
    let block = blocks.blocks()[0]
        .block()
        .expect("a checked block can be built");
    let given = std::collections::BTreeMap::from([(
        "delta".to_owned(),
        easylabs_ir::ParamValue::Float(20.0),
    )]);
    let error = block
        .build_loss(&given)
        .err()
        .expect("20 is outside the range");
    match &error {
        easylabs_api::UseError::Rejected { source, .. } => {
            assert_eq!(source.code(), "EL-API-101");
            assert!(source.to_string().contains("from 0.1 to 10"), "{source}");
        }
        other => panic!("expected a refused parameter: {other}"),
    }
    assert!(block.build_loss(&std::collections::BTreeMap::new()).is_ok());
}

/// The range holds for a script whose kind needs no reference.
#[test]
fn a_parameter_of_a_script_optimizer_outside_its_range_is_refused_when_it_is_built() {
    let project = TempProject::new("optimizer-range");
    let mut block = new_block(
        "my.momentum",
        BlockKind::Optimizer,
        SourceLanguage::Script,
        easylabs_script::examples::MOMENTUM,
    );
    block.params = vec![easylabs_blocks::ParamFile {
        range: Some(easylabs_blocks::RangeFile {
            min: 0.1,
            max: 0.95,
        }),
        ..easylabs_blocks::ParamFile::from(&float_param("momentum", 0.9))
    }];
    block.example = Some(easylabs_blocks::ExampleFile::from(&optimizer_example(&[])));
    create(&project, &block);
    let blocks = project.load_reference(&Trust::Own);
    assert!(
        blocks.blocks()[0].state.is_usable(),
        "{:?}",
        blocks.blocks()[0].state
    );
    let block = blocks.blocks()[0]
        .block()
        .expect("a checked block can be built");
    let given = std::collections::BTreeMap::from([(
        "momentum".to_owned(),
        easylabs_ir::ParamValue::Float(2.0),
    )]);
    let error = block
        .build_optimizer(&given)
        .err()
        .expect("2 is outside the range");
    match &error {
        easylabs_api::UseError::Rejected { source, .. } => {
            assert_eq!(source.code(), "EL-API-101");
            assert!(source.to_string().contains("from 0.1 to 0.95"), "{source}");
        }
        other => panic!("expected a refused parameter: {other}"),
    }
    assert!(
        block
            .build_optimizer(&std::collections::BTreeMap::new())
            .is_ok()
    );
}

#[test]
fn a_default_outside_its_range_is_refused_when_the_block_is_created() {
    let project = TempProject::new("default-range");
    let mut outside = new_block(
        "my.other",
        BlockKind::Loss,
        SourceLanguage::Script,
        easylabs_script::examples::HUBER,
    );
    outside.params = vec![easylabs_blocks::ParamFile {
        range: Some(easylabs_blocks::RangeFile {
            min: 2.0,
            max: 10.0,
        }),
        ..easylabs_blocks::ParamFile::from(&float_param("delta", 1.0))
    }];
    outside.example = Some(comparison_example());
    let taken = easylabs_api::Registry::new();
    let error = easylabs_blocks::create_block(&project.root, &outside, &limits(), &taken)
        .expect_err("a default outside the range is refused");
    assert_eq!(error.code(), "EL-BLOCKS-004");
}

/// A temporary file of the description that cannot be removed is never passed over: the
/// new block names it, by its path inside the project, and it can be removed later.
#[test]
fn a_temporary_file_of_a_new_block_that_cannot_be_removed_is_named() {
    use easylabs_ir::{
        RetryLimits,
        faults::{FileSystem, on_this_thread},
        remove_left_over,
    };
    let project = TempProject::new("left-over");
    let block = new_block(
        "my.relu",
        BlockKind::Layer,
        SourceLanguage::Formula,
        "max(x, 0)",
    );
    let taken = easylabs_api::Registry::new();
    let created = on_this_thread(FileSystem::keeping_temporary_files("held open"), || {
        easylabs_blocks::create_block(&project.root, &block, &limits(), &taken)
    })
    .expect("the block is written");
    let left = created.left_over.expect("the temporary file is named");
    assert!(
        left.shown.starts_with("blocks/.my.relu.block.json."),
        "{}",
        left.shown
    );
    assert!(left.reason.contains("held open"), "{}", left.reason);
    assert!(project.exists(&left.shown));
    assert_eq!(created.manifest.id.as_str(), "my.relu");
    let cleanup = remove_left_over(
        &project.root.join("blocks/my.relu.block.json"),
        &RetryLimits::default(),
    )
    .expect("clean up");
    assert_eq!(cleanup.removed.len(), 1, "{cleanup:?}");
    assert!(!project.exists(&left.shown));
}

/// Creates the block `my.relu` while the temporary file of its description cannot be
/// removed, and returns the path of that file inside the project. The description then has
/// two names, that of the temporary file and its own.
fn create_leaving_a_temporary_file(project: &TempProject) -> String {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let block = new_block(
        "my.relu",
        BlockKind::Layer,
        SourceLanguage::Formula,
        "max(x, 0)",
    );
    let taken = easylabs_api::Registry::new();
    let created = on_this_thread(FileSystem::keeping_temporary_files("held open"), || {
        easylabs_blocks::create_block(&project.root, &block, &limits(), &taken)
    })
    .expect("the block is written");
    let left = created
        .left_over
        .expect("the temporary file is named")
        .shown;
    assert!(project.exists(&left));
    left
}

/// A new block is usable at once, also while the temporary file of its description is still
/// there: that second name is EasyLabs' own.
#[test]
fn a_block_whose_temporary_file_stayed_loads() {
    let project = TempProject::new("left-over-loads");
    let left = create_leaving_a_temporary_file(&project);
    let blocks = project.load(&Trust::Own);
    assert!(
        blocks.blocks()[0].state.is_usable(),
        "{:?}",
        blocks.blocks()[0].state
    );
    assert!(project.exists(&left), "loading only reads");
}

/// The next change of the block removes the temporary file with it, and discarding leaves
/// nothing behind.
#[test]
fn a_change_removes_the_temporary_file_that_stayed() {
    let project = TempProject::new("left-over-change");
    let left = create_leaving_a_temporary_file(&project);
    let id = easylabs_ir::BlockId::new("my.relu");
    easylabs_blocks::write_source(
        &project.root,
        &id,
        "max(x, 0) * 2",
        &version_in(&project.root, &id, &limits()),
        &limits(),
    )
    .expect("the block can be changed");
    assert!(!project.exists(&left));
    let blocks = project.load(&Trust::Own);
    assert!(blocks.blocks()[0].state.is_usable());
    assert_eq!(blocks.blocks()[0].source.as_deref(), Some("max(x, 0) * 2"));
}

/// Only names EasyLabs gave itself are passed over: a description that is also a file
/// outside the folder stays refused, with a temporary file beside it too.
#[test]
fn a_name_outside_the_folder_is_not_excused_by_a_temporary_file() {
    let project = TempProject::new("left-over-outside");
    create_leaving_a_temporary_file(&project);
    std::fs::hard_link(
        project.path("blocks/my.relu.block.json"),
        project.path("someone-elses.json"),
    )
    .unwrap();
    assert_eq!(only_rejection(&project).code, "EL-BLOCKS-032");
}

/// A file that only looks like a temporary file of the description, but is another file,
/// excuses nothing.
#[test]
fn a_foreign_file_with_the_name_of_a_temporary_file_excuses_nothing() {
    let project = TempProject::new("left-over-foreign");
    let left = create_leaving_a_temporary_file(&project);
    std::fs::rename(project.path(&left), project.path("someone-elses.json")).unwrap();
    project.write(&left, "{}");
    assert_eq!(only_rejection(&project).code, "EL-BLOCKS-032");
}
