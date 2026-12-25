//! Splitting a dataset into a part to train on and a part to validate on.

use crate::{
    Content, DataError, DataLimits, DatasetRef, LeftOver,
    check::scan_split,
    dataset::{
        self, DATA_FOLDER, check_names, check_new_manifest, find_split, load_manifest,
        manifest_file, resolve, split_file,
    },
    progress::{ProgressFn, Stage},
    publish::{Finished, HashingWriter, NewFiles},
    unfinished,
    units::{Action, Grouping, Plan, Step, group, plan},
};
use easylabs_ir::{
    ClassName, DatasetFormat, DatasetManifest, DatasetSplit, JsonFile, SCHEMA_VERSION,
};
use std::path::{Path, PathBuf};

/// The name of the part to train on.
pub const TRAIN_SPLIT: &str = "train";
/// The name of the part to validate on.
pub const VALIDATION_SPLIT: &str = "validation";

/// How to split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitOptions {
    /// The seed the split is drawn from. The same seed and file give the same parts.
    pub seed: u64,
    /// The share of units that go to the validation part, in thousandths, 1 to 999. The
    /// count is rounded, and each part gets at least one unit.
    pub validation_per_mille: u16,
    /// What is kept together.
    pub unit: SplitUnit,
    /// Whether repeats are left out instead of written again: with [`SplitUnit::Entries`]
    /// and [`SplitUnit::Field`] an entry that repeats an earlier entry, white space aside;
    /// with blocks and paragraphs one that repeats an earlier one line for line. Entries of
    /// the same group that differ are all kept.
    ///
    /// White space aside means that two pieces of program code that differ only in their
    /// indentation are repeats too. In Python the indentation is part of the program, so a
    /// caller that offers this switch has to say so (`data_split.deduplicate_hint`).
    pub deduplicate: bool,
}

/// What a split keeps together. Units that are the same, white space aside, always go to
/// the same part, so that no unit is in both parts, also not as a duplicate. Blocks and
/// paragraphs that share a line with content, white space aside, are joined into one group and
/// go to the same part too, because the training reader hands out each line on its own.
///
/// A line that only divides a text has no content: one without a letter or a digit, such as
/// `***`, or one mark as a whole, such as `<|endoftext|>`. It joins nothing and can be in both
/// parts. It stands between all the texts of a collection and would tie them into one group,
/// which cannot be split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitUnit {
    /// Each entry of a JSON Lines file.
    Entries,
    /// All entries of a JSON Lines file whose field of this name holds the same value, for
    /// example all preference pairs with the same `prompt`.
    Field(String),
    /// Blocks of this many lines of a text file, at least 1; blank lines are left out.
    Lines(u64),
    /// Paragraphs of a text file: lines up to the next blank line. In the parts,
    /// paragraphs are separated by one blank line.
    Paragraphs,
}

/// What to split.
#[derive(Debug, Clone)]
pub struct SplitRequest<'a> {
    /// The dataset to split.
    pub source: DatasetRef<'a>,
    /// Its split to split, for example `train`.
    pub split: &'a str,
    /// What its entries have to hold.
    pub content: &'a Content,
    /// The name of the new dataset, in the same project; an identifier.
    pub target: &'a str,
    /// How to split.
    pub options: SplitOptions,
}

/// What one part received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartReport {
    /// The number of groups in the part.
    pub units: u64,
    /// The number of entries written; blank lines of text are left out.
    pub entries: u64,
    /// The size of the file in bytes.
    pub bytes: u64,
}

/// What a split made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitReport {
    /// The manifest of the new dataset, with the splits [`TRAIN_SPLIT`] and
    /// [`VALIDATION_SPLIT`].
    pub manifest: DatasetManifest,
    /// The number of groups in the source: units that have to stay in one part. Different
    /// units are different groups, unless they share a group key or a line with content.
    pub units: u64,
    /// Different blocks or paragraphs that share a line with another one and were therefore
    /// joined into one group: a line with content never ends up in both parts ([`SplitUnit`]).
    pub joined_units: u64,
    /// The part to train on.
    pub train: PartReport,
    /// The number of groups the share asks for, rounded half up, before each part is given at
    /// least one group. It differs from the groups of the validation part only when the
    /// share would leave a part empty.
    pub wanted_validation_units: u64,
    /// The part to validate on.
    pub validation: PartReport,
    /// The number of entries of the source: the entries the training reader hands out.
    pub entries: u64,
    /// Repeats left out: entries that repeat an earlier entry (with [`SplitUnit::Entries`]
    /// and [`SplitUnit::Field`]), or blocks and paragraphs that repeat an earlier one line
    /// for line; 0 without `deduplicate`.
    pub duplicates_dropped: u64,
    /// The number of entries in the repeats left out. The entries of both parts and these
    /// add up to `entries`.
    pub dropped_entries: u64,
    /// Temporary files that could not be removed once the files had their names, for
    /// example because another program held them open, each with the reason.
    /// Each is a second name of a file of the dataset, no part of it, and takes room on the
    /// disk until [`remove_left_over`](crate::remove_left_over) removes it. The journal of the
    /// step stays as their proof, and is listed here itself if it cannot be removed. Usually
    /// empty.
    pub left_over: Vec<LeftOver>,
}

/// Splits the split `split` of `request.source` into the new dataset `request.target`.
///
/// The source is read twice, as a stream, and checked against its manifest each time.
/// The first pass gives every unit a key and joins units that have to stay together into
/// groups: units with the same group key (the same entry, or the same value of the field),
/// and blocks or paragraphs that share a line with content. Each group is ranked by a hash of
/// the seed and its content, and the lowest ranks go to the validation part, but never the
/// group with the most entries: joined units can hold most of a file. Which part a unit goes to
/// therefore depends only on the seed and the content, not on its place in the file.
/// The second pass writes the parts in file order: `data/<target>/train.<ext>` and
/// `validation.<ext>`. The bytes of every line are written unchanged, each followed by a
/// line break that the reader takes off again: `\n`, or `\r\n` after a line that ends in a
/// carriage return. The manifest `data/<target>.json` is written last; it names
/// tokens and answers as the manifest of the source does.
///
/// The share is rounded half up to whole groups and then kept from 1 to groups − 1, so each
/// part gets at least one group; the report states both counts. Fewer than two groups are
/// [`DataError::TooFewUnits`].
///
/// Memory: per unit occurrence its group, identity and count of entries, per different group
/// key or line its key and group, at most [`DataLimits::SPLIT_BYTES_PER_ENTRY`] bytes per
/// entry of the source in all. Nothing is ever replaced: a target with a manifest is
/// [`DataError::Exists`], one with the journal of a stopped step [`DataError::Unfinished`],
/// anything else of its name in `data` [`DataError::Foreign`]. Like an import, a split writes
/// its journal before anything else. After an error or a cancel nothing of the split is
/// left.
pub fn split_dataset(
    request: &SplitRequest<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<SplitReport, DataError> {
    limits.check()?;
    let options = &request.options;
    if !(1..=999).contains(&options.validation_per_mille) {
        return Err(DataError::request(
            "options.validation_per_mille",
            "the share has to be from 1 to 999 thousandths",
        ));
    }
    // The parts hold the same tokens and answers as the source, so they keep their names.
    let source = load_manifest(&request.source, limits)?;
    let found = find_split(&request.source, request.split, limits)?;
    let format = found.format;
    Grouping::new(&options.unit, format)?;
    let target = request.target;
    check_names(target, &[TRAIN_SPLIT, VALIDATION_SPLIT], format, limits)?;
    unfinished::refuse_taken(request.source.project, target, limits)?;

    let division = Division {
        project: request.source.project,
        target,
        found: &found,
        content: request.content,
        options,
        parts: [TRAIN_SPLIT, VALIDATION_SPLIT],
        vocabulary: source.vocabulary,
        classes: source.classes,
    };
    let decided = division.decide(limits, progress)?;
    if decided.units() < 2 {
        return Err(DataError::TooFewUnits {
            file: found.split.file.clone(),
            units: decided.units(),
        });
    }
    division.write(&decided, None, limits, progress)
}

/// A file that is divided, and the new dataset its parts become. Two readings of the file
/// make it: [`Division::decide`] and [`Division::write`].
pub(crate) struct Division<'a> {
    /// The project folder of the new dataset.
    pub(crate) project: &'a Path,
    /// The name of the new dataset, checked and free.
    pub(crate) target: &'a str,
    /// The file, with the size and checksum it has to have each time it is read.
    pub(crate) found: &'a dataset::SplitFile,
    /// What its entries have to hold.
    pub(crate) content: &'a Content,
    /// How it is divided.
    pub(crate) options: &'a SplitOptions,
    /// The names of the part to train on and of the part to validate on.
    pub(crate) parts: [&'a str; 2],
    /// What the manifest says the token ids stand for.
    pub(crate) vocabulary: Vec<String>,
    /// How the manifest names the answers.
    pub(crate) classes: Vec<ClassName>,
}

/// Where every unit of a file goes.
pub(crate) struct Decided {
    actions: Vec<Action>,
    plan: Plan,
}

impl Decided {
    /// The number of groups that can go to different parts. With fewer than two the file
    /// cannot be divided.
    pub(crate) fn units(&self) -> u64 {
        self.plan.units
    }
}

impl Division<'_> {
    /// Reads the file and decides for every unit where it goes. Nothing is written.
    pub(crate) fn decide(
        &self,
        limits: &DataLimits,
        progress: &mut ProgressFn<'_>,
    ) -> Result<Decided, DataError> {
        let unit = &self.options.unit;
        let mut units = group(self.found, self.content, unit, limits, progress)?;
        let (actions, plan) = plan(&mut units, self.options);
        Ok(Decided { actions, plan })
    }

    /// Reads the file again and writes the parts and then the manifest, as [`split_dataset`]
    /// says. `data_folder` is the data folder if this step created it: it goes again if the
    /// step fails.
    pub(crate) fn write(
        self,
        decided: &Decided,
        data_folder: Option<PathBuf>,
        limits: &DataLimits,
        progress: &mut ProgressFn<'_>,
    ) -> Result<SplitReport, DataError> {
        let (project, target, format) = (self.project, self.target, self.found.format);
        let plan = &decided.plan;
        let manifest_shown = manifest_file(target);
        let mut created = NewFiles::begin(project, target, data_folder, limits)?;
        // A temporary file that stays is named with the error of a step that fails.
        let step = (|| -> Result<SplitReport, DataError> {
            let folder_shown = format!("{DATA_FOLDER}/{target}");
            created.create_folder(&resolve(project, &folder_shown, limits)?, &folder_shown)?;
            let [train, validation] = self.parts;
            let mut parts = [
                Part::create(&mut created, project, target, train, format, limits)?,
                Part::create(&mut created, project, target, validation, format, limits)?,
            ];
            let [train_entries, validation_entries] =
                write_parts(&self, limits, progress, &decided.actions, &mut parts)?;
            let [train_part, validation_part] = parts;
            let train_units = plan.units.saturating_sub(plan.validation);
            let (train_split, train) =
                train_part.finish(&mut created, train_units, train_entries)?;
            let (validation_split, validation) =
                validation_part.finish(&mut created, plan.validation, validation_entries)?;
            let manifest = DatasetManifest {
                schema_version: SCHEMA_VERSION,
                name: target.to_owned(),
                // The dataset it is made of keeps its title: two of one could not be told apart.
                title: None,
                format,
                vocabulary: self.vocabulary,
                classes: self.classes,
                splits: vec![train_split, validation_split],
            };
            check_new_manifest(&manifest, limits)?;
            let bytes = manifest.to_json().map_err(|source| DataError::Manifest {
                file: manifest_shown.clone(),
                source,
            })?;
            created.write_small(
                &resolve(project, &manifest_shown, limits)?,
                &bytes,
                &manifest_shown,
            )?;
            Ok(SplitReport {
                manifest,
                units: plan.units,
                joined_units: plan.joined,
                wanted_validation_units: plan.wanted,
                train,
                validation,
                entries: plan.entries,
                duplicates_dropped: plan.dropped,
                dropped_entries: plan.dropped_entries,
                left_over: Vec::new(),
            })
        })();
        match step {
            Ok(mut report) => {
                report.left_over = created.keep()?;
                Ok(report)
            }
            Err(error) => Err(error.leaving(created.abandon())),
        }
    }
}

/// One part being written.
struct Part {
    name: String,
    shown: String,
    path: PathBuf,
    writer: HashingWriter,
}

impl Part {
    /// Starts the part `name` of the dataset `target` in a temporary file.
    fn create(
        created: &mut NewFiles,
        project: &Path,
        target: &str,
        name: &str,
        format: DatasetFormat,
        limits: &DataLimits,
    ) -> Result<Self, DataError> {
        let shown = split_file(target, name, format);
        let path = resolve(project, &shown, limits)?;
        let temporary = created.temporary(&path, &shown)?;
        let writer = HashingWriter::new(temporary.file, temporary.path, temporary.shown);
        Ok(Self {
            name: name.to_owned(),
            shown,
            path,
            writer,
        })
    }

    /// Flushes the part, gives it its name, and describes it.
    fn finish(
        self,
        created: &mut NewFiles,
        units: u64,
        entries: u64,
    ) -> Result<(DatasetSplit, PartReport), DataError> {
        let Finished {
            path: temporary,
            shown: temporary_shown,
            bytes,
            sha256,
        } = self.writer.finish()?;
        created.written(&temporary_shown, bytes, &sha256)?;
        created.publish(&temporary, &temporary_shown, &self.path, &self.shown)?;
        let split = DatasetSplit {
            name: self.name,
            file: self.shown,
            sha256,
            bytes,
        };
        Ok((
            split,
            PartReport {
                units,
                entries,
                bytes,
            },
        ))
    }
}

/// The second pass: writes every line to the part of its unit. Returns the number of
/// entries written to each part.
fn write_parts(
    division: &Division<'_>,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
    actions: &[Action],
    parts: &mut [Part; 2],
) -> Result<[u64; 2], DataError> {
    let (found, unit_of) = (division.found, &division.options.unit);
    let mut grouping = Grouping::new(unit_of, found.format)?;
    let paragraphs = matches!(unit_of, SplitUnit::Paragraphs);
    let mut unit = 0_usize;
    let mut action = Action::Drop;
    let mut written = [0_u64; 2];
    scan_split(
        found,
        division.content,
        limits,
        Stage::Writing,
        progress,
        &mut |line, entry| {
            let step = grouping.step(entry).map_err(|problem| DataError::Entry {
                file: found.split.file.clone(),
                line: line.number,
                problem,
            })?;
            let starts = match step {
                Step::Skip => return Ok(()),
                Step::Continue => false,
                Step::Start(_) => {
                    // A file that changed between the passes can have more units than the
                    // plan; its lines are left out, and the checksum at the end refuses it.
                    action = actions.get(unit).copied().unwrap_or(Action::Drop);
                    unit += 1;
                    true
                }
            };
            let index = match action {
                Action::Train => 0,
                Action::Validation => 1,
                Action::Drop => return Ok(()),
            };
            let (Some(count), Some(Part { writer, .. })) =
                (written.get_mut(index), parts.get_mut(index))
            else {
                return Ok(());
            };
            if paragraphs && starts && !writer.is_empty() {
                writer.write(b"\n")?;
            }
            writer.write(line.content)?;
            writer.write(line_break(line.content))?;
            *count += 1;
            Ok(())
        },
    )?;
    Ok(written)
}

/// The line break written after `content`: `\n`, or `\r\n` when the line ends in a carriage
/// return. The reader takes one `\r` before `\n` as part of the break, so only this way
/// does it read the line back with its last byte.
fn line_break(content: &[u8]) -> &'static [u8] {
    if content.ends_with(b"\r") {
        b"\r\n"
    } else {
        b"\n"
    }
}
