//! Files are handed out only once their size and checksum match the record.

mod common;

use common::{learning_limits, scratch_folder};
use easylabs_ir::{
    BlockId, BlockSource, DatasetManifest, DatasetSplit, FileKind, FormatError, LockedFile,
    LockedModel, ModelsLock, SCHEMA_VERSION, VerifyError, fingerprint, read_verified, verify_file,
};
use std::{fs, io::Read};

const CONTENT: &[u8] = b"the quick brown fox\n";
const OTHER: &[u8] = b"the quick brown cat\n";
const LIMIT: u64 = 1_024;

fn length(content: &[u8]) -> u64 {
    content.len() as u64
}

#[test]
fn a_file_that_matches_its_record_is_handed_out_from_its_start() {
    let folder = scratch_folder("verify-match");
    let path = folder.join("train.txt");
    fs::write(&path, CONTENT).unwrap();
    let sha256 = fingerprint(CONTENT);

    let mut verified = verify_file(&path, &sha256, Some(length(CONTENT)), LIMIT).unwrap();
    assert_eq!(verified.size(), length(CONTENT));
    assert_eq!(verified.sha256(), sha256);
    let mut read = Vec::new();
    verified.read_to_end(&mut read).unwrap();
    assert_eq!(read, CONTENT);
    drop(verified);

    assert_eq!(read_verified(&path, &sha256, None, LIMIT).unwrap(), CONTENT);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_that_was_changed_or_replaced_is_refused() {
    let folder = scratch_folder("verify-changed");
    let path = folder.join("train.txt");
    fs::write(&path, OTHER).unwrap();
    let recorded = fingerprint(CONTENT);
    for error in [
        verify_file(&path, &recorded, Some(length(CONTENT)), LIMIT).unwrap_err(),
        read_verified(&path, &recorded, None, LIMIT).unwrap_err(),
    ] {
        assert!(
            matches!(error, VerifyError::ChecksumMismatch { .. }),
            "{error:?}"
        );
        assert_eq!(error.code(), "EL-IR-314");
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_of_another_size_is_refused() {
    let folder = scratch_folder("verify-size");
    let path = folder.join("train.txt");
    fs::write(&path, CONTENT).unwrap();
    let sha256 = fingerprint(CONTENT);
    for recorded in [length(CONTENT) - 1, length(CONTENT) + 1] {
        let error = verify_file(&path, &sha256, Some(recorded), LIMIT).unwrap_err();
        assert_eq!(
            error,
            VerifyError::SizeMismatch {
                path: path.display().to_string(),
                shown: "train.txt".to_owned(),
                expected: recorded,
                found: length(CONTENT),
            }
        );
        assert_eq!(error.code(), "EL-IR-313");
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_over_the_limit_is_refused_without_reading_it_whole() {
    let folder = scratch_folder("verify-large");
    let path = folder.join("model.bin");
    fs::write(&path, CONTENT).unwrap();
    let sha256 = fingerprint(CONTENT);
    let limit = length(CONTENT) - 1;
    for error in [
        verify_file(&path, &sha256, None, limit).unwrap_err(),
        verify_file(&path, &sha256, Some(length(CONTENT)), limit).unwrap_err(),
        read_verified(&path, &sha256, None, limit).unwrap_err(),
    ] {
        assert!(matches!(error, VerifyError::TooLarge { .. }), "{error:?}");
        assert_eq!(error.code(), "EL-IR-312");
    }
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_record_that_is_not_a_checksum_matches_nothing() {
    let folder = scratch_folder("verify-record");
    let path = folder.join("train.txt");
    fs::write(&path, CONTENT).unwrap();
    for recorded in ["nix", "", &fingerprint(CONTENT).to_uppercase()] {
        let error = verify_file(&path, recorded, None, LIMIT).unwrap_err();
        assert!(matches!(error, VerifyError::Expected { .. }), "{error:?}");
        assert_eq!(error.code(), "EL-IR-315");
    }
    let error =
        verify_file(&folder.join("absent"), &fingerprint(CONTENT), None, LIMIT).unwrap_err();
    assert_eq!(error.code(), "EL-IR-311");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn splits_model_files_and_block_sources_are_checked_where_they_are_read() {
    let project = scratch_folder("verify-formats");
    let limits = learning_limits();
    fs::create_dir_all(project.join("data")).unwrap();
    fs::create_dir_all(project.join("models").join("tiny")).unwrap();
    fs::create_dir_all(project.join("runs").join("run-1").join("blocks")).unwrap();
    fs::write(project.join("data").join("train.txt"), CONTENT).unwrap();
    fs::write(
        project.join("models").join("tiny").join("weights.bin"),
        CONTENT,
    )
    .unwrap();
    fs::write(project.join("runs/run-1/blocks/my.loss.formula"), CONTENT).unwrap();

    let split = DatasetSplit {
        name: "train".into(),
        file: "data/train.txt".into(),
        sha256: fingerprint(CONTENT),
        bytes: length(CONTENT),
    };
    let model_file = LockedFile {
        path: "weights.bin".into(),
        sha256: fingerprint(CONTENT),
        bytes: length(CONTENT),
    };
    let source = BlockSource {
        id: BlockId::new("my.loss"),
        file: "blocks/my.loss.formula".into(),
        sha256: fingerprint(CONTENT),
    };
    assert_eq!(
        split.open_verified(&project, &limits).unwrap().size(),
        length(CONTENT)
    );
    assert_eq!(
        model_file
            .open_verified(&project, "models/tiny", &limits)
            .unwrap()
            .size(),
        length(CONTENT)
    );
    assert_eq!(
        source
            .read_verified(&project, "runs/run-1", &limits)
            .unwrap(),
        CONTENT
    );

    let tampered = |record: &mut String| *record = fingerprint(OTHER);
    let mut split_changed = split.clone();
    tampered(&mut split_changed.sha256);
    let mut model_changed = model_file.clone();
    tampered(&mut model_changed.sha256);
    let mut source_changed = source.clone();
    tampered(&mut source_changed.sha256);
    let codes = [
        split_changed
            .open_verified(&project, &limits)
            .unwrap_err()
            .code(),
        model_changed
            .open_verified(&project, "models/tiny", &limits)
            .unwrap_err()
            .code(),
        source_changed
            .read_verified(&project, "runs/run-1", &limits)
            .unwrap_err()
            .code(),
    ];
    assert_eq!(codes, ["EL-IR-314"; 3]);

    let mut outside = split.clone();
    outside.file = "../secret.txt".into();
    assert_eq!(
        outside.open_verified(&project, &limits).unwrap_err().code(),
        "EL-IR-301"
    );
    fs::remove_dir_all(&project).unwrap();
}

#[test]
fn a_recorded_size_over_the_limit_is_refused_by_the_check() {
    let limits = learning_limits();
    let too_large = limits.files.max_streamed_bytes + 1;
    let dataset = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: "tiny-text".into(),
        title: None,
        format: easylabs_ir::DatasetFormat::Text,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: vec![DatasetSplit {
            name: "train".into(),
            file: "data/train.txt".into(),
            sha256: fingerprint(CONTENT),
            bytes: too_large,
        }],
    };
    let error = dataset.check(&limits).unwrap_err();
    assert!(
        matches!(&error, FormatError::Invalid { file: FileKind::Dataset, field, .. } if field == "splits[0].bytes"),
        "{error:?}"
    );

    let lock = ModelsLock {
        schema_version: SCHEMA_VERSION,
        models: vec![LockedModel {
            name: "tiny".into(),
            source: "local".into(),
            revision: "1".into(),
            files: vec![LockedFile {
                path: "weights.bin".into(),
                sha256: fingerprint(CONTENT),
                bytes: too_large,
            }],
        }],
    };
    let error = lock.check(&limits).unwrap_err();
    assert!(
        matches!(&error, FormatError::Invalid { file: FileKind::ModelsLock, field, .. } if field == "models[0].files[0].bytes"),
        "{error:?}"
    );
}
