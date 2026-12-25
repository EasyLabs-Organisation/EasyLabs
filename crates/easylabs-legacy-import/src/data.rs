//! Dataset manifests from the dataset descriptions and text jobs of the earlier application.

use crate::{
    ImportReport, LegacyError,
    error::Shown,
    fields::{Object, expect_schema, found, is_sha256},
    redact::redact,
};
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, SCHEMA_VERSION};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const PREFERENCE: &str = "easylabs-preference-dataset-v1";
const CURATED: &str = "easylabs-curated-text-dataset-v1";
const HUMAN: &str = "kb-human-preferences-v1";

/// The split of a dataset that a training learns from.
const TRAIN: &str = "train";
/// The split of a dataset that EasyLabs measures on. The earlier application called it `dev`,
/// or `eval` where it had only one.
const VALIDATION: &str = "validation";
/// The split the earlier application kept beside `dev` for the last measurement.
const EVAL: &str = "eval";

/// The checksum and size of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFacts {
    /// The SHA-256 checksum as 64 lower-case hex digits.
    pub sha256: String,
    /// The size in bytes.
    pub bytes: u64,
}

/// A file the import makes, with the path it gets in the new project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFile {
    /// The path inside the new project folder, written with `/`.
    pub path: String,
    /// The content.
    pub bytes: Vec<u8>,
}

/// The dataset manifests made from one old file, and the report of what was done.
#[derive(Debug, Clone, PartialEq)]
pub struct DatasetImport {
    /// The manifests. A text dataset of the earlier application becomes two: the text to
    /// pretrain on (`<name>-pretraining`) and the instruction pairs (`<name>-sft`).
    pub manifests: Vec<DatasetManifest>,
    /// Data files the import makes; the files the manifests name otherwise are the old
    /// files, which keep their names and content.
    pub files: Vec<NewFile>,
    /// What was lost, assumed and carried elsewhere.
    pub report: ImportReport,
}

/// The dataset manifests of an old dataset description: `easylabs-preference-dataset-v1`
/// (`preference-manifest.json`) or `easylabs-curated-text-dataset-v1`
/// (`dataset-manifest.json`).
///
/// The data files are expected under `folder` in the new project folder with their old
/// names; the manifests state the checksums and sizes the old description states, so a
/// file that changed since is refused when it is read
/// ([`DatasetSplit::open_verified`](easylabs_ir::DatasetSplit)).
///
/// * A preference dataset becomes one manifest `name` of JSON lines with the splits
///   `train`, `validation` and `eval`. `provenance.jsonl` is not a split: the report lists it
///   as lost from the manifest, together with the record counts, the policy and the license
///   status.
/// * A curated text dataset becomes `<name>-pretraining` (text, split `train` of
///   `train.txt`) and `<name>-sft` (JSON lines, splits `train`, `validation` and `eval` of
///   `sft.jsonl`, `dev.jsonl` and `eval.jsonl`). `curated.jsonl`, the counts and the policy
///   are listed as lost from the manifests.
///
/// EasyLabs measures on the split `validation`, so the part the old description calls `dev`
/// gets this name, and the report lists it as assumed.
pub fn dataset_from_manifest(
    value: &Value,
    name: &str,
    folder: &str,
) -> Result<DatasetImport, LegacyError> {
    let format = expect_schema(value, &[PREFERENCE, CURATED])?;
    let mut report = ImportReport::new(format);
    let mut file = Object::new(format, value, "")?;
    file.get("schema");
    let manifests = if format == PREFERENCE {
        let listed = preference_files(&mut file)?;
        let wanted = [
            (TRAIN, "train.jsonl"),
            (VALIDATION, "dev.jsonl"),
            (EVAL, "eval.jsonl"),
        ];
        let splits = splits(format, &listed, &wanted, folder)?;
        if let Some(facts) = listed.get("provenance.jsonl") {
            report.lose_shown(
                "files[provenance.jsonl]",
                format!("{} bytes, sha256 {}", facts.bytes, facts.sha256),
                "a manifest has no place for the source of each pair; the file is kept beside the data",
            );
        }
        unused(
            &mut report,
            &listed,
            &["train.jsonl", "dev.jsonl", "eval.jsonl", "provenance.jsonl"],
        );
        vec![manifest(name.to_owned(), DatasetFormat::JsonLines, splits)]
    } else {
        let listed = curated_files(&mut file)?;
        let text = splits(format, &listed, &[(TRAIN, "train.txt")], folder)?;
        let pairs = [
            (TRAIN, "sft.jsonl"),
            (VALIDATION, "dev.jsonl"),
            (EVAL, "eval.jsonl"),
        ];
        let sft = splits(format, &listed, &pairs, folder)?;
        if let Some(facts) = listed.get("curated.jsonl") {
            report.lose_shown(
                "files[curated.jsonl]",
                format!("{} bytes, sha256 {}", facts.bytes, facts.sha256),
                "the cleaned source records are not a split; the file is kept beside the data",
            );
        }
        unused(
            &mut report,
            &listed,
            &[
                "train.txt",
                "sft.jsonl",
                "dev.jsonl",
                "eval.jsonl",
                "curated.jsonl",
            ],
        );
        report.assume(
            "(datasets)",
            &Value::from(format!("{name}-pretraining, {name}-sft")),
            "a manifest has one format; the text and the instruction pairs become two; EasyLabs shows the instruction pairs, but no training can read them yet",
        );
        vec![
            manifest(format!("{name}-pretraining"), DatasetFormat::Text, text),
            manifest(format!("{name}-sft"), DatasetFormat::JsonLines, sft),
        ]
    };
    report.assume(
        "(split)",
        &Value::from(VALIDATION),
        "the old description calls this part dev; EasyLabs measures on the part validation, so it has this name now, and the part eval keeps its own",
    );
    report.assume(
        "(name)",
        &Value::from(name),
        "the old description has no name; the import names the dataset",
    );
    file.finish(
        &mut report,
        "a dataset manifest has no place for it; the copied original keeps it",
    );
    Ok(DatasetImport {
        manifests,
        files: Vec::new(),
        report,
    })
}

/// The dataset of the preference pairs collected by hand (`kb-human-preferences-v1`).
///
/// The pairs become one file `<folder>/pairs.jsonl` of `{"chosen", "prompt", "rejected"}`
/// lines, the form of the prepared preference datasets of the earlier application, and a
/// manifest `name` with the one split `train`: the file has no splits, and a training learns
/// from that one. The source of each pair (always `human_manual`) is reported as lost.
pub fn dataset_from_human_preferences(
    value: &Value,
    name: &str,
    folder: &str,
) -> Result<DatasetImport, LegacyError> {
    expect_schema(value, &[HUMAN])?;
    let mut report = ImportReport::new(HUMAN);
    let mut file = Object::new(HUMAN, value, "")?;
    file.get("schema");
    let pairs = file.list("pairs")?;
    file.finish_strict()?;
    if pairs.is_empty() {
        return Err(LegacyError::malformed(
            HUMAN,
            "pairs",
            "the file holds no pair",
        ));
    }
    let mut lines = Vec::new();
    let mut sources = Vec::new();
    for (index, pair) in pairs.iter().enumerate() {
        let mut pair = Object::new(HUMAN, pair, &format!("pairs[{index}]"))?;
        let line = json!({
            "prompt": pair.text("prompt")?,
            "chosen": pair.text("chosen")?,
            "rejected": pair.text("rejected")?,
        });
        sources.push(Value::from(pair.text("source")?));
        pair.finish_strict()?;
        let mut text = serde_json::to_vec(&line).map_err(|error| {
            LegacyError::malformed(HUMAN, &format!("pairs[{index}]"), error.to_string())
        })?;
        text.push(b'\n');
        lines.extend(text);
    }
    report.lose(
        "pairs[*].source",
        &Value::from(sources),
        "a line of a preference dataset has no source; the copied original keeps it",
    );
    report.assume(
        "(split)",
        &Value::from(TRAIN),
        "the file has no splits; every pair is in the one a training learns from",
    );
    let path = format!("{folder}/pairs.jsonl");
    let facts = facts_of(&lines);
    let split = DatasetSplit {
        name: TRAIN.to_owned(),
        file: path.clone(),
        sha256: facts.sha256,
        bytes: facts.bytes,
    };
    Ok(DatasetImport {
        manifests: vec![manifest(
            name.to_owned(),
            DatasetFormat::JsonLines,
            vec![split],
        )],
        files: vec![NewFile { path, bytes: lines }],
        report,
    })
}

/// The datasets of a text job of the earlier application, whose files lie under `folder`.
///
/// A job states only the checksums of `train.txt`, `sft.jsonl` and `eval.jsonl`; `found`
/// gives the checksum and size of the files beside it, by name. A file that is missing or
/// whose checksum differs is refused: the job was made for other data. The result is
/// `<name>-pretraining` (text, `train`) and `<name>-sft` (JSON lines, `train` and
/// `validation` of `eval.jsonl`: the only part the job held back is the one EasyLabs measures
/// on, which the report lists as assumed).
pub fn dataset_from_text_job(
    job: &Value,
    name: &str,
    folder: &str,
    found: &BTreeMap<String, FileFacts>,
) -> Result<DatasetImport, LegacyError> {
    let format = expect_schema(job, &crate::JOB_FORMATS[..3])?;
    let mut report = ImportReport::new(format);
    let files = job
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| LegacyError::malformed(format, "files", "the job lists no files"))?;
    let names = ["train.txt", "sft.jsonl", "eval.jsonl"];
    if files.len() != names.len() {
        return Err(LegacyError::malformed(
            format,
            "files",
            "expected three checksums",
        ));
    }
    let mut listed = BTreeMap::new();
    for (index, (file_name, checksum)) in names.iter().zip(files).enumerate() {
        let field = format!("files[{index}]");
        let checksum = checksum
            .as_str()
            .filter(|text| is_sha256(text))
            .ok_or_else(|| LegacyError::malformed(format, &field, "expected a checksum"))?;
        let facts = found
            .get(*file_name)
            .ok_or_else(|| LegacyError::Unsupported {
                format: format.into(),
                reason: format!("{file_name}, which the job trains on, is not beside it").into(),
            })?;
        if facts.sha256 != checksum {
            return Err(LegacyError::Checksum {
                format: format.into(),
                field: Shown::field(&field),
            });
        }
        listed.insert((*file_name).to_owned(), facts.clone());
    }
    let text = splits(format, &listed, &[(TRAIN, "train.txt")], folder)?;
    let pairs = splits(
        format,
        &listed,
        &[(TRAIN, "sft.jsonl"), (VALIDATION, "eval.jsonl")],
        folder,
    )?;
    report.assume(
        "(split)",
        &Value::from(VALIDATION),
        "a job calls the part it held back eval; EasyLabs measures on the part validation, so it has this name now",
    );
    report.assume(
        "(datasets)",
        &Value::from(format!("{name}-pretraining, {name}-sft")),
        "a job names no dataset; its text and its instruction pairs become two; EasyLabs shows the instruction pairs, but no training can read them yet",
    );
    Ok(DatasetImport {
        manifests: vec![
            manifest(format!("{name}-pretraining"), DatasetFormat::Text, text),
            manifest(format!("{name}-sft"), DatasetFormat::JsonLines, pairs),
        ],
        files: Vec::new(),
        report,
    })
}

/// The checksum and size of `bytes`.
pub fn facts_of(bytes: &[u8]) -> FileFacts {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    FileFacts {
        sha256: digest.iter().map(|byte| format!("{byte:02x}")).collect(),
        bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
    }
}

fn manifest(name: String, format: DatasetFormat, splits: Vec<DatasetSplit>) -> DatasetManifest {
    DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name,
        title: None,
        format,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits,
    }
}

fn splits(
    format: &str,
    listed: &BTreeMap<String, FileFacts>,
    wanted: &[(&str, &str)],
    folder: &str,
) -> Result<Vec<DatasetSplit>, LegacyError> {
    wanted
        .iter()
        .map(|(split, file_name)| {
            let facts = listed.get(*file_name).ok_or_else(|| {
                LegacyError::malformed(format, "files", format!("{file_name} is not listed"))
            })?;
            Ok(DatasetSplit {
                name: (*split).to_owned(),
                file: format!("{folder}/{file_name}"),
                sha256: facts.sha256.clone(),
                bytes: facts.bytes,
            })
        })
        .collect()
}

/// `files` of a preference manifest: a list of `{name, bytes, sha256}`.
fn preference_files(file: &mut Object<'_>) -> Result<BTreeMap<String, FileFacts>, LegacyError> {
    let mut listed = BTreeMap::new();
    for (index, entry) in file.list("files")?.iter().enumerate() {
        let mut entry = Object::new(PREFERENCE, entry, &format!("files[{index}]"))?;
        let name = entry.text("name")?.to_owned();
        let facts = FileFacts {
            bytes: entry.whole("bytes")?,
            sha256: entry.sha256("sha256")?.to_owned(),
        };
        entry.finish_strict()?;
        if listed.insert(name, facts).is_some() {
            return Err(entry_twice(PREFERENCE, index));
        }
    }
    Ok(listed)
}

/// `files` of a curated manifest: an object of `name: {sha256, bytes}`.
fn curated_files(file: &mut Object<'_>) -> Result<BTreeMap<String, FileFacts>, LegacyError> {
    let value = file.require("files")?;
    let map = value
        .as_object()
        .ok_or_else(|| file.malformed("files", found("an object", value)))?;
    let mut listed = BTreeMap::new();
    for (name, entry) in map {
        let mut entry = Object::new(CURATED, entry, &format!("files.{}", redact(name)))?;
        let facts = FileFacts {
            bytes: entry.whole("bytes")?,
            sha256: entry.sha256("sha256")?.to_owned(),
        };
        entry.finish_strict()?;
        listed.insert(name.clone(), facts);
    }
    Ok(listed)
}

/// Lists every file of `listed` that is not in `used` as lost: a manifest made of the old
/// description has no split for it.
fn unused(report: &mut ImportReport, listed: &BTreeMap<String, FileFacts>, used: &[&str]) {
    for (name, facts) in listed {
        if !used.contains(&name.as_str()) {
            report.lose_shown(
                format!("files[{}]", redact(name)),
                format!("{} bytes, sha256 {}", facts.bytes, facts.sha256),
                "the old description lists this file, but the manifest has no split for it; the copied original keeps the entry",
            );
        }
    }
}

fn entry_twice(format: &str, index: usize) -> LegacyError {
    LegacyError::malformed(
        format,
        &format!("files[{index}]"),
        "the file is listed twice",
    )
}
