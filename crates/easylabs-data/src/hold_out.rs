//! Holding back a part of a file for checking: the import of a file in two parts, and the
//! same for a dataset that has only the part to train on.
//!
//! Both divide a file with the rules of [`split_dataset`]; how it is divided follows from
//! what it holds ([`HeldParts::unit`]), so that nobody has to choose it:
//!
//! - text in paragraphs if it has enough of them, otherwise in blocks of several lines, so
//!   that lines that follow each other stay together;
//! - JSON Lines whose entries all have a text `prompt`, such as preference pairs, by that
//!   prompt, so that no question is in both parts;
//! - other JSON Lines entry by entry.

use crate::{
    Content, DataError, DataLimits, DatasetRef, ImportRequest, LeftOver, PartReport, SplitOptions,
    SplitReport, SplitRequest, SplitUnit, TRAIN_SPLIT, TextSource, VALIDATION_SPLIT,
    content::EntryChecker,
    dataset::{self, DATA_FOLDER, SplitFile, check_names, find_split, manifest_file},
    import::{import_dataset, outside_file},
    progress::{ProgressFn, Stage},
    scan::{self, Expected, Source},
    split::{Division, split_dataset},
    unfinished,
};
use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit};

/// The field whose value keeps the entries of JSON Lines together.
const PROMPT: &str = "prompt";

/// The fewest paragraphs a text is divided in. With fewer, one of them is too large a piece
/// of the text to be held back.
const FEWEST_PARAGRAPHS: u64 = 10;

/// About how many blocks a text without paragraphs is divided in.
const BLOCKS: u64 = 100;

/// The fewest and the most lines of such a block.
const BLOCK_LINES: (u64, u64) = (4, 16);

/// With fewer held back preference pairs than this, the share a model gets right is only a
/// rough number: one pair more or less moves it by more than two percent.
pub const FEW_HELD_OUT_PAIRS: u64 = 50;

/// How much of a file is held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoldOut {
    /// The seed the part is drawn with. The same file and the same seed give the same parts.
    pub seed: u64,
    /// The share that is held back, in thousandths, 1 to 999, as
    /// [`SplitOptions::validation_per_mille`].
    pub per_mille: u16,
}

impl Default for HoldOut {
    /// A tenth, drawn with the seed 0.
    fn default() -> Self {
        Self {
            seed: 0,
            per_mille: 100,
        }
    }
}

impl HoldOut {
    fn check(self) -> Result<(), DataError> {
        if (1..=999).contains(&self.per_mille) {
            Ok(())
        } else {
            Err(DataError::request(
                "hold_out.per_mille",
                "the share has to be from 1 to 999 thousandths",
            ))
        }
    }
}

/// The two parts of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldParts {
    /// What was kept together.
    pub unit: SplitUnit,
    /// The part to train on.
    pub train: PartReport,
    /// The part that is held back, [`VALIDATION_SPLIT`].
    pub validation: PartReport,
}

/// What became of the wish to hold a part back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeldOut {
    /// The dataset has both parts.
    Parts(HeldParts),
    /// The file has fewer than two pieces that may go to different parts, because it is short
    /// or repeats itself. The dataset holds all of it in its one part.
    TooFew {
        /// The number of such pieces.
        units: u64,
    },
    /// Deciding about so many entries needs more memory than the safety profile gives. The
    /// dataset holds the whole file in its one part.
    TooMany {
        /// The number of entries of the file.
        entries: u64,
        /// The most entries a file may have to be divided
        /// ([`DataLimits::max_split_entries`]).
        most: u64,
    },
}

/// What an import in parts, or holding a part of a dataset back, made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldOutReport {
    /// The manifest of the new dataset, as written.
    pub manifest: DatasetManifest,
    /// The path of the manifest inside the project folder, `data/<name>.json`.
    pub manifest_file: String,
    /// Whether the dataset has two parts, and what is in them.
    pub held_out: HeldOut,
    /// Temporary files that could not be removed, as
    /// [`ImportReport::left_over`](crate::ImportReport::left_over). Usually empty.
    pub left_over: Vec<LeftOver>,
}

impl HeldOutReport {
    fn of(report: SplitReport, unit: SplitUnit) -> Self {
        Self {
            manifest_file: manifest_file(&report.manifest.name),
            manifest: report.manifest,
            held_out: HeldOut::Parts(HeldParts {
                unit,
                train: report.train,
                validation: report.validation,
            }),
            left_over: report.left_over,
        }
    }
}

/// Takes `request.source` into the project like [`import_dataset`], and holds a part of it
/// back: the new dataset has the splits `request.split` and [`VALIDATION_SPLIT`].
///
/// The file is read three times, as a stream: to see what it holds, to decide where each
/// piece goes, and to write the parts. A file that changes between two of the readings is
/// [`DataError::SourceChanged`]. What is kept together and what goes where follows the rules
/// of [`split_dataset`]; the parts hold every line unchanged, but not the blank lines of a
/// text beyond one between paragraphs. Nothing is written before the last reading, and the
/// import has one journal, so that it leaves nothing after an error or a cancel, and after
/// the end of the program only what [`remove_unfinished`](crate::remove_unfinished) removes.
///
/// A file that cannot be divided is taken in whole, as [`import_dataset`] does; the report
/// says so ([`HeldOut::TooFew`], [`HeldOut::TooMany`]).
pub fn import_in_parts(
    request: &ImportRequest<'_>,
    hold_out: &HoldOut,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<HeldOutReport, DataError> {
    limits.check()?;
    hold_out.check()?;
    let ImportRequest {
        source,
        project,
        name,
        split,
        format,
        content,
    } = *request;
    check_names(name, &[split, VALIDATION_SPLIT], format, limits)?;
    let shown = outside_file(source, limits)?;
    unfinished::refuse_taken(project, name, limits)?;

    let file = Source {
        file: scan::open(source, &shown)?,
        shown: &shown,
        expected: None,
        copy: None,
        stage: Stage::Describing,
    };
    let look = Look::at(file, format, content, limits, progress)?;
    let most = limits.max_split_entries();
    let held_out = if look.entries > most {
        HeldOut::TooMany {
            entries: look.entries,
            most,
        }
    } else {
        let options = look.options(format, hold_out);
        let found = SplitFile {
            format,
            split: DatasetSplit {
                name: split.to_owned(),
                file: shown,
                sha256: look.sha256,
                bytes: look.bytes,
            },
            path: source.to_owned(),
        };
        let division = Division {
            project,
            target: name,
            found: &found,
            content,
            options: &options,
            parts: [split, VALIDATION_SPLIT],
            vocabulary: Vec::new(),
            classes: Vec::new(),
        };
        let decided = division.decide(limits, progress).map_err(changed)?;
        if decided.units() >= 2 {
            let (data_folder, made) = dataset::ensure_project_folder(project, DATA_FOLDER, limits)?;
            let report = division
                .write(&decided, made.then_some(data_folder), limits, progress)
                .map_err(changed)?;
            return Ok(HeldOutReport::of(report, options.unit));
        }
        HeldOut::TooFew {
            units: decided.units(),
        }
    };
    let whole = import_dataset(request, limits, progress)?;
    Ok(HeldOutReport {
        manifest: whole.manifest,
        manifest_file: whole.manifest_file,
        held_out,
        left_over: whole.left_over,
    })
}

/// Makes the new dataset `target` of the split `split` of `source`, with a part of it held
/// back: its splits are [`TRAIN_SPLIT`] and [`VALIDATION_SPLIT`]. The source stays as it is.
///
/// The file is read three times as [`import_in_parts`] does, and checked against its
/// manifest each time. One that cannot be divided is [`DataError::TooFewUnits`], one with
/// more entries than [`DataLimits::max_split_entries`] [`DataError::TooManyEntries`]; then no
/// dataset is made, so a report always says [`HeldOut::Parts`]. After an error or a cancel
/// nothing is left, as [`split_dataset`] says.
pub fn hold_out_part(
    source: &DatasetRef<'_>,
    split: &str,
    target: &str,
    hold_out: &HoldOut,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<HeldOutReport, DataError> {
    limits.check()?;
    hold_out.check()?;
    let found = find_split(source, split, limits)?;
    let parts = [TRAIN_SPLIT, VALIDATION_SPLIT];
    check_names(target, &parts, found.format, limits)?;
    unfinished::refuse_taken(source.project, target, limits)?;
    let shown = &found.split.file;
    let file = Source {
        file: scan::open(&found.path, shown)?,
        shown,
        expected: Some(Expected {
            bytes: found.split.bytes,
            sha256: &found.split.sha256,
        }),
        copy: None,
        stage: Stage::Describing,
    };
    let content = &Content::Any;
    let look = Look::at(file, found.format, content, limits, progress)?;
    let most = limits.max_split_entries();
    if look.entries > most {
        return Err(DataError::TooManyEntries {
            file: shown.clone(),
            limit: most,
        });
    }
    let options = look.options(found.format, hold_out);
    let unit = options.unit.clone();
    let request = SplitRequest {
        source: *source,
        split,
        content,
        target,
        options,
    };
    let report = split_dataset(&request, limits, progress)?;
    Ok(HeldOutReport::of(report, unit))
}

/// What the first reading of a file found.
struct Look {
    bytes: u64,
    sha256: String,
    /// The entries, without the blank lines of a text.
    entries: u64,
    /// The paragraphs of a text: runs of lines without a blank one between them.
    paragraphs: u64,
    /// Whether every entry has a text named [`PROMPT`]; no line of a text does.
    prompts: bool,
}

impl Look {
    fn at(
        file: Source<'_>,
        format: DatasetFormat,
        content: &Content,
        limits: &DataLimits,
        progress: &mut ProgressFn<'_>,
    ) -> Result<Self, DataError> {
        let mut checker = EntryChecker::new(format, content, limits.max_line_bytes)?;
        let prompt = TextSource::Field(PROMPT.to_owned());
        let (mut paragraphs, mut in_paragraph, mut prompts) = (0_u64, false, true);
        let summary = scan::scan(file, &mut checker, limits, progress, &mut |_, entry| {
            let blank = entry.is_blank_line();
            if !blank && !in_paragraph {
                paragraphs += 1;
            }
            in_paragraph = !blank;
            prompts = prompts && entry.text_at(&prompt).is_some();
            Ok(())
        })?;
        Ok(Self {
            bytes: summary.bytes,
            sha256: summary.sha256,
            entries: summary.entries,
            paragraphs,
            prompts,
        })
    }

    /// How a file like this is divided, as this module says.
    fn options(&self, format: DatasetFormat, hold_out: &HoldOut) -> SplitOptions {
        // So many paragraphs that the share is at least one of them.
        let share = u64::from(hold_out.per_mille).saturating_mul(self.paragraphs);
        let enough = self.paragraphs >= FEWEST_PARAGRAPHS && share >= 1000;
        let (fewest, most) = BLOCK_LINES;
        let unit = match format {
            DatasetFormat::JsonLines if self.prompts => SplitUnit::Field(PROMPT.to_owned()),
            DatasetFormat::JsonLines => SplitUnit::Entries,
            DatasetFormat::Text if enough => SplitUnit::Paragraphs,
            DatasetFormat::Text => SplitUnit::Lines((self.entries / BLOCKS).clamp(fewest, most)),
        };
        SplitOptions {
            seed: hold_out.seed,
            validation_per_mille: hold_out.per_mille,
            unit,
            deduplicate: false,
        }
    }
}

/// `error` of reading a file outside the project again. Such a file has no manifest: that it
/// is not the one of the first reading means that it changed meanwhile.
fn changed(error: DataError) -> DataError {
    match error {
        DataError::SizeMismatch { file, .. } | DataError::ChecksumMismatch { file, .. } => {
            DataError::SourceChanged { file }
        }
        DataError::LeftBehind { error, left_over } => changed(*error).leaving(left_over),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(format: DatasetFormat, entries: u64, paragraphs: u64, prompts: bool) -> SplitUnit {
        let look = Look {
            bytes: 1,
            sha256: String::new(),
            entries,
            paragraphs,
            prompts,
        };
        look.options(format, &HoldOut::default()).unit
    }

    #[test]
    fn what_is_kept_together_follows_from_what_a_file_holds() {
        use DatasetFormat::{JsonLines, Text};
        for (entries, paragraphs, expected) in [
            (40, 10, SplitUnit::Paragraphs),
            // One of so few paragraphs is more than the share.
            (40, 9, SplitUnit::Lines(4)),
            (8, 1, SplitUnit::Lines(4)),
            (800, 1, SplitUnit::Lines(8)),
            (1_000_000, 2, SplitUnit::Lines(16)),
        ] {
            let found = unit(Text, entries, paragraphs, false);
            assert_eq!(found, expected, "{entries} {paragraphs}");
        }
        assert_eq!(
            unit(JsonLines, 4, 1, true),
            SplitUnit::Field("prompt".to_owned())
        );
        assert_eq!(unit(JsonLines, 4, 1, false), SplitUnit::Entries);
    }

    #[test]
    fn a_share_below_one_paragraph_is_taken_from_lines() {
        let look = Look {
            bytes: 1,
            sha256: String::new(),
            entries: 400,
            paragraphs: 20,
            prompts: false,
        };
        let unit = |per_mille| {
            let hold_out = HoldOut { seed: 0, per_mille };
            look.options(DatasetFormat::Text, &hold_out).unit
        };
        assert_eq!(unit(50), SplitUnit::Paragraphs);
        assert_eq!(unit(49), SplitUnit::Lines(4));
    }

    #[test]
    fn a_file_that_is_not_the_one_read_before_changed() {
        let mismatch = || DataError::SizeMismatch {
            file: "story.txt".to_owned(),
            expected: 1,
            found: 2,
        };
        assert_eq!(changed(mismatch()).code(), "EL-DATA-039");
        let left = LeftOver {
            path: "x.tmp".to_owned(),
            shown: "data/x.tmp".to_owned(),
            reason: "it is in use".to_owned(),
            kind: std::io::ErrorKind::Other,
            os_code: None,
        };
        let kept = changed(mismatch().leaving(vec![left]));
        assert_eq!(kept.code(), "EL-DATA-039");
        assert_eq!(kept.left_over().len(), 1);
        assert_eq!(changed(DataError::Cancelled), DataError::Cancelled);
    }
}
