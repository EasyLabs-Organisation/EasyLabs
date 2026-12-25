//! Files taken in as datasets, and parts held back for checking, in [`FakeCore`]. It reads
//! no file and writes none.

use super::{FakeCore, builder::made_up_split, state::not_found};
use crate::{
    CoreFailure, CoreMethod, DatasetAdded, DatasetInfo, HeldOut, HeldParts, HoldOut, PartReport,
    ProjectInfo, SplitIntegrity, SplitUnit, TaskContext, WbError, dataset_name,
};
use easylabs_data::{TRAIN_SPLIT, VALIDATION_SPLIT, split_file};
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, SCHEMA_VERSION};
use std::path::{Path, PathBuf};

/// How many entries every dataset has whose parts are made up, and the bytes of each.
const MADE_UP: (u64, u64) = (1_000, 10);

/// What [`FakeCore`] does with a part to hold back. By default it makes both parts up: of
/// 1,000 entries, as many are held back as the share says.
///
/// - Too small or too large to be divided: `answer`.
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::ImportDataset`] or
///   [`CoreMethod::HoldOutPart`].
/// - Failure: [`FakeCore::set_failure`].
#[derive(Debug, Clone, Default)]
pub struct FakeHoldOut {
    /// What becomes of the part of a file that is taken in with one to hold back.
    pub answer: Option<HeldOut>,
    /// The files taken in, in order, each with what was asked for.
    pub imports: Vec<(PathBuf, Option<HoldOut>)>,
    /// The datasets a part was taken from, in order, each with the name of the new one.
    pub parts: Vec<(String, String, HoldOut)>,
}

impl FakeCore {
    /// Takes the name of the dataset from the file name and its format from the ending.
    pub(super) fn answer_import_dataset(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        let asked = (file.to_path_buf(), hold_out);
        self.planned().hold_out.imports.push(asked);
        self.enter(CoreMethod::ImportDataset, Some(task))?;
        self.refuse_when_read_only(project)?;
        if file.file_name().is_none() {
            return Err(not_found("file", &file.display()));
        }
        let name = dataset_name(file);
        let pairs = file
            .extension()
            .is_some_and(|ending| ending.eq_ignore_ascii_case("jsonl"));
        let format = if pairs {
            DatasetFormat::JsonLines
        } else {
            DatasetFormat::Text
        };
        let planned = self.planned().hold_out.answer.clone();
        let held_out = hold_out.map(|asked| planned.unwrap_or_else(|| made_up(format, asked)));
        self.add_dataset(project, &name, format, held_out, task)
    }

    pub(super) fn answer_hold_out_part(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        let asked = (dataset.to_owned(), name.to_owned(), hold_out);
        self.planned().hold_out.parts.push(asked);
        self.enter(CoreMethod::HoldOutPart, Some(task))?;
        self.refuse_when_read_only(project)?;
        let format = self
            .lock()
            .project(&project.folder)?
            .datasets
            .iter()
            .find(|known| known.manifest.name == dataset)
            .map(|known| known.manifest.format)
            .ok_or_else(|| not_found("dataset", dataset))?;
        self.add_dataset(project, name, format, Some(made_up(format, hold_out)), task)
    }

    /// Adds the dataset `name`, with the parts `held_out` names.
    fn add_dataset(
        &self,
        project: &ProjectInfo,
        name: &str,
        format: DatasetFormat,
        held_out: Option<HeldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        self.refuse_held_name(name)?;
        for done in 0..2 {
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            task.report(done, Some(2), None);
        }
        let mut state = self.lock();
        let known = state.project_mut(&project.folder)?;
        if known
            .datasets
            .iter()
            .any(|dataset| dataset.manifest.name == name)
        {
            return Err(WbError::AlreadyExists {
                what: "dataset",
                name: name.to_owned(),
            }
            .into());
        }
        let parts = match &held_out {
            Some(HeldOut::Parts(parts)) => vec![
                (TRAIN_SPLIT, parts.train.bytes),
                (VALIDATION_SPLIT, parts.validation.bytes),
            ],
            _ => vec![(TRAIN_SPLIT, 0)],
        };
        let splits = parts.iter().map(|(split, bytes)| DatasetSplit {
            file: split_file(name, split, format),
            bytes: *bytes,
            ..made_up_split(name, split)
        });
        let states = parts
            .iter()
            .map(|(split, _)| ((*split).to_owned(), SplitIntegrity::NotChecked));
        let dataset = DatasetInfo {
            file: format!("data/{name}.json"),
            manifest: DatasetManifest {
                schema_version: SCHEMA_VERSION,
                name: name.to_owned(),
                title: None,
                format,
                vocabulary: Vec::new(),
                classes: Vec::new(),
                splits: splits.collect(),
            },
            splits: states.collect(),
        };
        known.datasets.push(dataset.clone());
        Ok(DatasetAdded { dataset, held_out })
    }
}

/// Both parts of a dataset of [`MADE_UP`] entries.
fn made_up(format: DatasetFormat, hold_out: HoldOut) -> HeldOut {
    let (entries, bytes) = MADE_UP;
    let held_back = u64::from(hold_out.per_mille).min(entries);
    let (unit, together) = match format {
        DatasetFormat::Text => (SplitUnit::Lines(4), 4),
        DatasetFormat::JsonLines => (SplitUnit::Field("prompt".to_owned()), 1),
    };
    let part = |entries: u64| PartReport {
        units: entries.div_ceil(together),
        entries,
        bytes: entries * bytes,
    };
    HeldOut::Parts(HeldParts {
        unit,
        train: part(entries - held_back),
        validation: part(held_back),
    })
}
