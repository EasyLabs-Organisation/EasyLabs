//! Carrying a whole old project folder into a new one.

use crate::{
    CLASSIC_FORMAT, FileFacts, Handling, ImportReport, JOB_FORMATS, LegacyError, LegacyLimits,
    Progress, RecipeTargets, Stage, StageRecipe, Survey, SurveyEntry, WEIGHT_FORMATS, Watch, carry,
    names::{NewName, Reserved},
    parse_json, plan,
    redact::{Redaction, redact},
    report::ReportBudget,
    resume::check_new_folder,
    source::OldFolder,
    survey::survey_folder,
    target::{PENDING, PROJECT, REPORT, Target},
    watch::{nobody, tell},
};
use easylabs_ir::{JsonFile, LeftOver, OwnFile, ProjectFile, TomlFile};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path},
};

/// The folder of the new project that holds what the import keeps of the old one.
pub const IMPORT_FOLDER: &str = "legacy-import";

/// The file of the new project that holds the whole [`Migration`], written with `/`.
pub const REPORT_FILE: &str = "legacy-import/report.json";

/// The folder of the new project that holds the summaries of the old files.
pub(crate) const SUMMARY_FOLDER: &str = "legacy-import/summaries";

/// Why a new folder is refused that lies in the old one or around it.
const INSIDE_EACH_OTHER: &str = "the old and the new folder may not lie inside each other";

/// What the caller decides for a migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationOptions {
    /// The name of the project, for `easylabs.toml`.
    pub name: String,
    /// The number of logical processors of the machine, to turn the old processor budget
    /// into a share; `None` if not known.
    pub logical_processors: Option<u32>,
}

/// Why a file was not carried over, or not completely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileProblem {
    /// The stable code of the error.
    pub code: String,
    /// The message.
    pub message: String,
}

impl From<LegacyError> for FileProblem {
    fn from(error: LegacyError) -> Self {
        Self {
            code: error.code().to_owned(),
            message: error.to_string(),
        }
    }
}

/// What the migration did with one file of the old folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileOutcome {
    /// The path inside the old folder, written with `/`.
    pub path: String,
    /// The format, if the catalog knows it.
    pub format: Option<String>,
    /// Where the unchanged copy is, or `None` if there is none; then
    /// [`FileOutcome::not_copied`] says why.
    pub copied_to: Option<String>,
    /// Why the file was not copied, or `None` if it was: it is larger than
    /// [`LegacyLimits::max_copy_bytes`] and stays where it is, or the copy failed (see
    /// [`FileOutcome::problems`]).
    pub not_copied: Option<String>,
    /// The files made from it, inside the new folder.
    pub made: Vec<String>,
    /// The reports of every import of the file.
    pub reports: Vec<ImportReport>,
    /// What went wrong, in order. A file with problems is still copied where it can be.
    pub problems: Vec<FileProblem>,
}

/// What the user has to know before the new project is passed on.
const BEFORE_SHARING: &str = "Before you pass this project on, look into its folder legacy-import: it holds unchanged copies of every old file and summaries of their values, which may include passwords, access keys and private texts. You can delete the folder; only datasets whose manifest in the folder data names a file in it need that file.";

/// What a migration did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Migration {
    /// One text for the user: that the folder `legacy-import` holds everything of the old
    /// project, also what is private, and may be deleted. The first entry of the report.
    pub before_sharing: &'static str,
    /// The survey of the old folder.
    pub survey: Survey,
    /// One outcome for every file of the survey, in its order.
    pub files: Vec<FileOutcome>,
    /// Every file written into the new folder, in order. `legacy-import/report.json`, which
    /// holds this value, is written last and not listed; `easylabs.toml` is listed where its
    /// content was written, and published after the report.
    pub written: Vec<String>,
    /// The part files in `legacy-import/temp/`, and the waiting project file, that could not
    /// be removed at the end, each with the reason, named by their paths inside the new
    /// folder, also in `path`. The migration is complete all the same; they hold nothing the
    /// project needs and can be deleted once no other program holds them. Usually empty. Not
    /// part of the report file, which is written before.
    #[serde(skip)]
    pub left_over: Vec<LeftOver>,
}

/// Carries the old project folder `old` into the folder `new`.
///
/// `old` is only read. `new` has to exist, and to be empty or hold nothing but a migration that
/// stopped part way; any other folder is refused before anything is written, a finished project
/// above all (see [`check_new_folder`]). Neither folder may lie inside the other.
///
/// The project file `easylabs.toml` is published last, after the report: the folder looks like
/// a project only once its migration is complete. Until then it waits as
/// `legacy-import/easylabs.toml`.
///
/// The report `legacy-import/report.json` is written last but for the project file and
/// marks the migration as finished ([`migration_state`](crate::migration_state)). While it
/// runs, the migration holds the file `legacy-import/lock` locked, and a second migration into
/// the same folder is refused ([`LegacyError::Busy`]). Every file is written whole to a part
/// file first and then published under its name, and the journal `legacy-import/journal.jsonl`
/// names each file before it is published. A migration that stopped part way is rolled back by
/// the next one: every file the journal names that still has the content written is
/// removed, and the migration starts again.
///
/// A file that another program puts into the folder while the migration runs is not replaced.
/// Where it has the name of a new file, that one is not written, which is a problem of its old
/// file; where it is `easylabs.toml`, the migration stops ([`LegacyError::Exists`]) and is not
/// complete.
///
/// Every file of the [`survey`] is copied unchanged to `legacy-import/original/<path>` (up
/// to [`LegacyLimits::max_copy_bytes`]; a larger one stays where it is and the outcome says
/// so) and carried as far as its format allows: graphs to `graphs/`, recipes to
/// `recipes/`, dataset manifests and made data files to `data/`, weights as safetensors to
/// `weights/`, the loss trace of an old run to `legacy-import/traces/` (it is no run that
/// EasyLabs could show or continue), settings to `legacy-import/settings/`, and a summary of
/// every JSON file of a known format to `legacy-import/summaries/`. A file that cannot be
/// carried is recorded in its outcome; the others go on. The whole [`Migration`] is written to
/// `legacy-import/report.json`, in at most [`LegacyLimits::max_report_bytes`] and half of
/// [`LegacyLimits::max_output_bytes`] (at least 16 KiB) whatever the number of files: what does
/// not fit is left out from the end and counted in its field `left_out` (first entries of the
/// reports, then files). The entries of the reports keep the first of these bounds already
/// while they are made, and an entry past it is counted in [`ImportReport::omitted`].
///
/// A graph is written only if [`easylabs_ir::order`] accepts it within the bounds of `limits`;
/// otherwise nothing new is made of its old file, and the problem `EL-LEGACY-008` says why.
///
/// Every file is copied before any is carried, and the names of the new files are handed
/// out once per old file, so two old files never write to the same new path. A name keeps to
/// [`LegacyLimits::max_name_bytes`] with all that is added to it: a longer one is cut and ends
/// in the start of the checksum of the old path. A name that stands for another file in
/// EasyLabs (`x.layout`, `x.json`) is changed. Both are reported as `(file name)`. A recipe or
/// dataset manifest is written only if every file it names was written by this migration
/// with the content it names: a recipe needs its graph and its manifest, a manifest the
/// copies or made files of its splits with the checksums and sizes it states. Otherwise it
/// is left out with a problem `EL-LEGACY-014`, and the report of its old file lists it as
/// `(<path>)` together with the old field that named the missing file.
///
/// Texts that an error, the report and the summaries show (previews, field names, problem
/// messages, damage found by the survey, errors of lower layers) name the old folder, the
/// new folder, the home folder, the folders for temporary files and for the data of
/// programs only as `<old folder>`, `<new folder>`, `<home>`, `<temp>` and `<app data>`,
/// the folders above the old and the new folder (up to the root of the drive) as
/// `<above the old folder>` and `<above the new folder>`,
/// and the name of the user and of the computer, where it stands as a word of its own, as
/// `<user>` and `<computer>`. Where they name a field or a format of an old file, its fixed name
/// stays, also if a word of it is the name of the user (`runner_sha256`). The path of another
/// folder keeps what stands below such a label,
/// but for the words that the names of the old and the new folder and of the folders above
/// them hold as well. An error names a file by its path inside the old or the new
/// folder only. Every file written about the old files (the report, the summaries) passes
/// one last pass that holds this rule as a whole. The copies and the carried files keep
/// their texts unchanged; every field of a carried file that holds such a place or name is
/// listed in [`ImportReport::places`] of its old file. Every other entry point of this crate
/// keeps the same rule for its errors and messages: the places and names of this machine
/// always, and the folder it reads from where it is given one.
///
/// A drive that is full stops the migration ([`LegacyError::DriveFull`]) instead of being
/// recorded for one file after the other. What was written so far stays, and the next
/// migration into the folder rolls it back and starts again.
pub fn migrate(
    old: &Path,
    new: &Path,
    options: &MigrationOptions,
    limits: &LegacyLimits,
) -> Result<Migration, LegacyError> {
    migrate_watched(old, new, options, limits, &mut nobody)
}

/// [`migrate`], with `watch` told how far it is before each old file of each [`Stage`].
///
/// `watch` can stop it until the report is written ([`LegacyError::Cancelled`]). Stopped
/// during the survey, nothing was written yet. Stopped later, what was written so far stays
/// and the folder is [`Incomplete`](crate::MigrationState::Incomplete): it looks like no
/// project, and the next migration into it rolls that back and starts again.
pub fn migrate_watched(
    old: &Path,
    new: &Path,
    options: &MigrationOptions,
    limits: &LegacyLimits,
    watch: &mut Watch<'_>,
) -> Result<Migration, LegacyError> {
    let given_old = old;
    // Texts of the old files and errors may name these places; every error, the report and
    // the summaries show labels instead. The guards live until the report is written.
    let _given = Redaction::install(&[(given_old, "<old folder>"), (new, "<new folder>")]);
    let old = OldFolder::new(old)?;
    let old_root = old.root();
    // As the old folder: the new one is the folder named, not a link that leads elsewhere.
    let named = fs::symlink_metadata(new).map_err(|error| LegacyError::Read {
        path: crate::error::Place::described("(the new folder)"),
        detail: error.to_string().into(),
    })?;
    if crate::source::is_link(&named) {
        return Err(LegacyError::Path {
            path: crate::error::Place::described("(the new folder)"),
            reason: "the new project has to be a folder, not a link".into(),
        });
    }
    let new_root = fs::canonicalize(new).map_err(|error| LegacyError::Read {
        path: crate::error::Place::described("(the new folder)"),
        detail: error.to_string().into(),
    })?;
    if lies_in(old_root, &new_root, on_disk) || lies_in(&new_root, old_root, on_disk) {
        return Err(LegacyError::Path {
            path: crate::error::Place::described("(the new folder)"),
            reason: INSIDE_EACH_OTHER.into(),
        });
    }
    if !new_root.is_dir() {
        return Err(LegacyError::Path {
            path: crate::error::Place::described("(the new folder)"),
            reason: "the new project has to be an existing folder".into(),
        });
    }
    if options.name.trim().is_empty() || options.name.len() > limits.max_text_bytes {
        return Err(LegacyError::Path {
            path: crate::error::Place::inside("easylabs.toml"),
            reason: "the name of the project is empty or longer than a text may be".into(),
        });
    }
    // The folders as the file system resolved them.
    let _resolved = Redaction::install(&[
        (old_root, "<old folder>"),
        (new_root.as_path(), "<new folder>"),
    ]);
    // Before the old files are looked at, which can take a while and is in vain for a folder
    // that will not do.
    check_new_folder(&new_root, limits)?;
    let survey = survey_folder(&old, limits, watch)?;
    let mut target = Target::begin(&new_root, limits)?;
    // The project file is written first, while the budget for output is untouched, but
    // under a name of its own; it becomes `easylabs.toml` only after the report.
    let waiting = format!("{IMPORT_FOLDER}/{PENDING}");
    if let Err(error) = write_project_file(&mut target, options, &waiting) {
        // The part files that stay are named with the error.
        return Err(error.leaving(target.abandon()));
    }
    let mut files: Vec<FileOutcome> = Vec::with_capacity(survey.files.len());
    for entry in &survey.files {
        if let Err(error) = tell(watch, at(Stage::Copy, files.len(), &survey)) {
            return Err(error.leaving(target.abandon()));
        }
        files.push(copy_file(&old, entry, &mut target, limits));
        if let Err(error) = target.check_room() {
            return Err(error.leaving(target.abandon()));
        }
    }
    let copies: BTreeMap<String, FileFacts> = survey
        .files
        .iter()
        .zip(&files)
        .filter_map(|(entry, outcome)| {
            let facts = target.facts(outcome.copied_to.as_deref()?)?;
            Some((entry.path.clone(), facts.clone()))
        })
        .collect();
    let names = reserve_names(&survey.files, limits);
    // The entries of all reports together keep a bound of their own, whatever the number of
    // files. Those about the fields of the files take at most half the budget for output too,
    // those of one file at most what its summary may take and at most a few times the file.
    let mut report_left = limits.max_output_bytes / 2;
    let mut entries_left = limits.max_report_bytes;
    let carried = survey.files.iter().zip(&mut files).zip(&names);
    for (done, ((entry, outcome), name)) in carried.enumerate() {
        if let Err(error) = tell(watch, at(Stage::Convert, done, &survey)) {
            return Err(error.leaving(target.abandon()));
        }
        let shared = Shared {
            old: &old,
            copies: &copies,
            options,
            limits,
        };
        let allowed = entry
            .bytes
            .saturating_mul(REPORT_PER_FILE_BYTE)
            .saturating_add(REPORT_ALLOWANCE)
            .min(limits.max_summary_bytes)
            .min(report_left);
        let budget = ReportBudget::install(allowed, entries_left);
        convert_file(&shared, entry, name.as_ref(), &mut target, outcome);
        let (file_left, all_left) = budget.left();
        report_left = report_left.saturating_sub(allowed.saturating_sub(file_left));
        entries_left = all_left;
        drop(budget);
        if let Err(error) = target.check_room() {
            return Err(error.leaving(target.abandon()));
        }
    }
    if let Err(error) = tell(watch, at(Stage::Finish, survey.files.len(), &survey)) {
        return Err(error.leaving(target.abandon()));
    }
    // The project file is listed where it was written, under the name it gets.
    let written = target
        .written()
        .iter()
        .map(|path| {
            if *path == waiting {
                PROJECT.to_owned()
            } else {
                path.clone()
            }
        })
        .collect();
    let mut migration = Migration {
        before_sharing: BEFORE_SHARING,
        survey,
        files,
        written,
        left_over: Vec::new(),
    };
    let report = match report_bytes(&migration, report_bound(limits)) {
        Ok(report) => report,
        // The part files that stay are named with the error.
        Err(error) => return Err(error.leaving(target.abandon())),
    };
    migration.left_over = target.finish(&report)?;
    Ok(migration)
}

/// How far a migration of the files of `survey` is: `done` of them in `stage`.
fn at(stage: Stage, done: usize, survey: &Survey) -> Progress {
    Progress {
        stage,
        files: done,
        all_files: Some(survey.files.len()),
    }
}

/// Checks that the old project folder `old` and the folder `new` do not lie inside each
/// other, as [`migrate`] demands it, also for a folder `new` that does not exist yet: so a
/// caller can make it without ever making a folder inside the old project.
///
/// Links on the way to `new` are followed as far as the path exists; the rest may not hold a
/// `..`. An error names no place of this machine.
pub fn check_apart(old: &Path, new: &Path) -> Result<(), LegacyError> {
    let _given = Redaction::install(&[(old, "<old folder>"), (new, "<new folder>")]);
    let old = OldFolder::new(old)?;
    let refused = |reason: &str| LegacyError::Path {
        path: crate::error::Place::described("(the new folder)"),
        reason: reason.into(),
    };
    let mut existing = new;
    let root = loop {
        match fs::canonicalize(existing) {
            Ok(root) => break root,
            Err(error) if easylabs_ir::nothing_at(existing, &error) => {
                let last = existing.components().next_back();
                if !matches!(last, Some(Component::Normal(_))) {
                    return Err(refused("its path leads nowhere or holds \"..\""));
                }
                // The parent of a name alone is the empty path: the current folder.
                existing = match existing.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => parent,
                    _ => Path::new("."),
                };
            }
            Err(error) => {
                return Err(LegacyError::Read {
                    path: crate::error::Place::described("(the new folder)"),
                    detail: error.to_string().into(),
                });
            }
        }
    };
    // A folder that does not exist yet holds nothing, so the old one is not in it.
    let around = existing == new && lies_in(old.root(), &root, on_disk);
    if around || lies_in(&root, old.root(), on_disk) {
        return Err(refused(INSIDE_EACH_OTHER));
    }
    Ok(())
}

/// Whether the folder `inner` is `outer` or lies in it. Both paths are resolved.
///
/// One folder can have several paths that no resolving makes equal, such as the letter of a
/// drive and a share of the same folder. So `identity` decides as well: what tells a folder
/// from every other on its drive, or none where the system does not say. A folder above
/// `inner` that cannot be looked at is judged by its path alone.
fn lies_in<I: PartialEq>(
    inner: &Path,
    outer: &Path,
    identity: impl Fn(&Path) -> Option<I>,
) -> bool {
    if inner.starts_with(outer) {
        return true;
    }
    let Some(sought) = identity(outer) else {
        return false;
    };
    inner
        .ancestors()
        .any(|folder| identity(folder).is_some_and(|found| found == sought))
}

/// What tells the folder `folder` from every other one, if the system says it.
fn on_disk(folder: &Path) -> Option<OwnFile> {
    OwnFile::of_name(folder).ok()
}

/// Writes the project file under the name `waiting`.
fn write_project_file(
    target: &mut Target,
    options: &MigrationOptions,
    waiting: &str,
) -> Result<(), LegacyError> {
    let text = ProjectFile::new(options.name.clone())
        .to_toml()
        .map_err(|error| LegacyError::Write {
            path: crate::error::Place::inside(PROJECT),
            detail: format!("{error} ({})", error.code()).into(),
        })?;
    target.write(waiting, text.as_bytes())
}

/// The least bound of `legacy-import/report.json`, in bytes: room to say what was left out.
const MIN_REPORT_BYTES: u64 = 16 * 1024;

/// The bound of `legacy-import/report.json`, in bytes: half the budget for output and at most
/// [`LegacyLimits::max_report_bytes`], at least [`MIN_REPORT_BYTES`].
fn report_bound(limits: &LegacyLimits) -> u64 {
    let bound = limits.max_report_bytes.min(limits.max_output_bytes / 2);
    bound.max(MIN_REPORT_BYTES)
}

/// The text of `legacy-import/report.json`: `migration` as JSON, every text and key passed
/// through the last pass of the module `redact`, in at most `bound` bytes.
///
/// Where the whole migration does not fit, the end is left out and counted, whatever the
/// number of files: first entries of the reports of the files (every report keeps the
/// same number of its first entries of each kind and counts the others in its `omitted`),
/// then, if that is not enough, files (the lists `files`, `survey.files`,
/// `survey.skipped` and `written` keep the same number of their first entries). The field
/// `left_out` says how many of each were left out; it is counted in the bound too.
fn report_bytes(migration: &Migration, bound: u64) -> Result<Vec<u8>, LegacyError> {
    let failed = |error: serde_json::Error| LegacyError::Write {
        path: crate::error::Place::inside(&format!("{IMPORT_FOLDER}/{REPORT}")),
        detail: error.to_string().into(),
    };
    let whole = serde_json::to_value(migration).map_err(failed)?;
    let lists: [&[&str]; 4] = [
        &["files"],
        &["survey", "files"],
        &["survey", "skipped"],
        &["written"],
    ];
    let render = |entries: usize, files: usize| -> Result<Vec<u8>, LegacyError> {
        let mut value = whole.clone();
        let mut left_out = serde_json::Map::new();
        let mut cut: u64 = 0;
        let outcomes = value.get_mut("files").and_then(Value::as_array_mut);
        for outcome in outcomes.into_iter().flatten() {
            let reports = outcome.get_mut("reports").and_then(Value::as_array_mut);
            for report in reports.into_iter().flatten() {
                for kind in ["lost", "assumed", "elsewhere", "places"] {
                    let removed =
                        report
                            .get_mut(kind)
                            .and_then(Value::as_array_mut)
                            .map_or(0, |list| {
                                let removed = list.len().saturating_sub(entries);
                                list.truncate(entries);
                                u64::try_from(removed).unwrap_or(u64::MAX)
                            });
                    if removed > 0 {
                        cut = cut.saturating_add(removed);
                        if let Some(count) = report.pointer_mut(&format!("/omitted/{kind}")) {
                            *count =
                                Value::from(count.as_u64().unwrap_or(0).saturating_add(removed));
                        }
                    }
                }
            }
        }
        if cut > 0 {
            left_out.insert("report_entries".to_owned(), Value::from(cut));
        }
        for path in lists {
            let pointer: String = path.iter().map(|key| format!("/{key}")).collect();
            if let Some(list) = value.pointer_mut(&pointer).and_then(Value::as_array_mut) {
                let removed = list.len().saturating_sub(files);
                list.truncate(files);
                if removed > 0 {
                    left_out.insert(path.join("."), Value::from(removed));
                }
            }
        }
        if !left_out.is_empty()
            && let Some(map) = value.as_object_mut()
        {
            map.insert("left_out".to_owned(), Value::Object(left_out));
        }
        crate::redact::scrub(&mut value);
        let mut bytes = serde_json::to_vec_pretty(&value).map_err(failed)?;
        bytes.push(b'\n');
        Ok(bytes)
    };
    let fits = |bytes: &[u8]| u64::try_from(bytes.len()).unwrap_or(u64::MAX) <= bound;
    let all = render(usize::MAX, usize::MAX)?;
    if fits(&all) {
        return Ok(all);
    }
    let most = |pointer: &str| {
        whole
            .pointer(pointer)
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
    };
    let most_entries = migration
        .files
        .iter()
        .flat_map(|outcome| &outcome.reports)
        .map(|report| {
            report
                .lost
                .len()
                .max(report.assumed.len())
                .max(report.elsewhere.len())
                .max(report.places.len())
        })
        .max()
        .unwrap_or(0);
    let most_files = lists
        .iter()
        .map(|path| most(&path.iter().map(|key| format!("/{key}")).collect::<String>()))
        .max()
        .unwrap_or(0);
    // The largest number from 0 to `top` for which `holds` is true, if it is for 0: the
    // sizes grow with the number, so a halving search finds it.
    let largest = |top: usize, holds: &dyn Fn(usize) -> Result<bool, LegacyError>| {
        if !holds(0)? {
            return Ok::<_, LegacyError>(None);
        }
        let (mut low, mut high) = (0, top);
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            if holds(middle)? {
                low = middle;
            } else {
                high = middle - 1;
            }
        }
        Ok(Some(low))
    };
    if let Some(entries) = largest(most_entries, &|n| Ok(fits(&render(n, usize::MAX)?)))? {
        return render(entries, usize::MAX);
    }
    if let Some(files) = largest(most_files, &|n| Ok(fits(&render(0, n)?)))? {
        return render(0, files);
    }
    Err(LegacyError::Limit {
        what: "bytes of the report",
        limit: bound,
    })
}

/// The bytes the report entries of an old file may take for each byte of the file.
const REPORT_PER_FILE_BYTE: u64 = 4;
/// The bytes the report entries of an old file may take besides, so that a small file
/// can still say everything about itself.
const REPORT_ALLOWANCE: u64 = 64 * 1024;

/// What every conversion of one migration shares.
struct Shared<'a> {
    old: &'a OldFolder,
    copies: &'a BTreeMap<String, FileFacts>,
    options: &'a MigrationOptions,
    limits: &'a LegacyLimits,
}

/// Copies the old file of `entry` unchanged to `legacy-import/original/<path>`, if it is
/// not larger than [`LegacyLimits::max_copy_bytes`].
fn copy_file(
    old: &OldFolder,
    entry: &SurveyEntry,
    target: &mut Target,
    limits: &LegacyLimits,
) -> FileOutcome {
    let mut outcome = FileOutcome {
        path: entry.path.clone(),
        format: entry.format.clone(),
        copied_to: None,
        not_copied: None,
        made: Vec::new(),
        reports: Vec::new(),
        problems: Vec::new(),
    };
    if entry.bytes > limits.max_copy_bytes {
        outcome.not_copied = Some(format!(
            "it holds {} bytes, more than the {} bytes a copy may hold; it stays in the old folder",
            entry.bytes, limits.max_copy_bytes
        ));
        return outcome;
    }
    let copy = format!("{IMPORT_FOLDER}/original/{}", entry.path);
    match old
        .open(&entry.path)
        .and_then(|(mut file, _)| target.write_from(&copy, &mut file, limits.max_copy_bytes))
    {
        Ok(_) => outcome.copied_to = Some(copy),
        Err(error) => {
            outcome.not_copied = Some(format!("the copy failed ({})", error.code()));
            fail(&mut outcome, error);
        }
    }
    outcome
}

/// Whether the migration makes new files of `entry`.
fn convertible(entry: &SurveyEntry) -> bool {
    matches!(
        entry.handling,
        Handling::Full { .. } | Handling::Partial { .. } | Handling::ViewOnly { .. }
    ) && entry.format.is_some()
}

/// What the import adds to the name of a file of `format` for the datasets and recipes it
/// makes of it.
fn endings(format: &str) -> &'static [&'static str] {
    if is_job(format) || format == "easylabs-curated-text-dataset-v1" {
        &["-pretraining", "-midtraining", "-sft"]
    } else {
        &[]
    }
}

/// The base of the names of the new files of every file of `entries`, each handed out once:
/// two old files never share a new file name, even where their paths make the same identifier
/// (`a/b.json`, `a_b.json`) or differ in case only. `None` where no name fits into the bound
/// for names.
fn reserve_names(entries: &[SurveyEntry], limits: &LegacyLimits) -> Vec<Option<NewName>> {
    let mut names = Reserved::default();
    entries
        .iter()
        .map(|entry| {
            let format = entry.format.as_deref().filter(|_| convertible(entry))?;
            names.name(&entry.path, endings(format), limits.max_name_bytes)
        })
        .collect()
}

/// Makes the new files of `entry` and writes them, each file that names others only once
/// those are written with the content meant.
fn convert_file(
    shared: &Shared<'_>,
    entry: &SurveyEntry,
    name: Option<&NewName>,
    target: &mut Target,
    outcome: &mut FileOutcome,
) {
    let Some(format) = entry.format.as_deref().filter(|_| convertible(entry)) else {
        return;
    };
    let Some(name) = name else {
        let error = LegacyError::Path {
            path: crate::error::Place::inside(&entry.path),
            reason: "no name for the new files can be made of it within the bound for names".into(),
        };
        not_converted(
            outcome,
            format,
            &format!("it was not converted ({})", error.code()),
        );
        fail(outcome, error);
        return;
    };
    let context = carry::Context {
        old: shared.old,
        entry,
        stem: &name.stem,
        copies: shared.copies,
        options: shared.options,
        limits: shared.limits,
    };
    let lower = entry.path.to_ascii_lowercase();
    let made = if format == crate::SAFETENSORS_FORMAT {
        carry::safetensors(&context)
    } else if lower.ends_with(".json") || lower.ends_with(".ipynb") {
        // A notebook is JSON too.
        shared
            .old
            .read(&entry.path, shared.limits.json_bytes())
            .and_then(|bytes| parse_json(&bytes))
            .and_then(|value| carry::json(&context, format, &value))
    } else {
        // No new file is made of this format: its copy carries it, or nothing does.
        let mut report = ImportReport::new(format);
        let copied_to = outcome.copied_to.as_deref().map(redact);
        match (&copied_to, &entry.handling) {
            (Some(copy), Handling::Full { .. }) => report.elsewhere(
                "(file)",
                &serde_json::Value::from("every field"),
                &format!("the unchanged copy {copy}; EasyLabs makes no other file of this format"),
            ),
            (Some(copy), _) => report.lose_shown(
                "(file)",
                "every field".to_owned(),
                &format!("EasyLabs makes no new file of this format; only the unchanged copy {copy} keeps it"),
            ),
            (None, _) => report.lose_shown(
                "(file)",
                "every field".to_owned(),
                &format!(
                    "EasyLabs makes no new file of this format, and the file was not copied: {}",
                    outcome.not_copied.as_deref().unwrap_or("there is no copy")
                ),
            ),
        }
        outcome.reports.push(report);
        return;
    };
    match made {
        Ok(made) => {
            outcome.reports = made.reports;
            outcome.problems.extend(made.problems);
            plan::publish(made.files, format, target, outcome);
            if let Some(why) = name.changed.filter(|_| !outcome.made.is_empty()) {
                let mut report = ImportReport::new(format);
                report.assume_shown("(file name)", name.stem.clone(), why);
                outcome.reports.push(report);
            }
        }
        Err(error) => {
            not_converted(
                outcome,
                format,
                &format!("it could not be converted ({})", error.code()),
            );
            fail(outcome, error);
        }
    }
}

/// Reports every field of the file of `outcome` as lost, because `why`; the unchanged
/// copy keeps them where there is one.
fn not_converted(outcome: &mut FileOutcome, format: &str, why: &str) {
    let mut report = ImportReport::new(format);
    let reason = match outcome.copied_to.as_deref().map(redact) {
        Some(copy) => format!("{why}; only the unchanged copy {copy} keeps it"),
        None => format!(
            "{why}, and the file was not copied: {}",
            outcome.not_copied.as_deref().unwrap_or("there is no copy")
        ),
    };
    report.lose_shown("(file)", "every field".to_owned(), &reason);
    outcome.reports.push(report);
}

fn fail(outcome: &mut FileOutcome, error: LegacyError) {
    outcome.problems.push(error.into());
}

/// The recipes of `recipes` as files `recipes/<stem>[-<stage>].json`.
pub(crate) fn recipe_files(
    stem: &str,
    recipes: &[StageRecipe],
) -> Result<Vec<(String, Vec<u8>)>, LegacyError> {
    recipes
        .iter()
        .map(|stage| {
            let name = if recipes.len() == 1 {
                format!("recipes/{stem}.json")
            } else {
                format!("recipes/{stem}-{}.json", stage.stage)
            };
            let bytes = stage.recipe.to_json().map_err(|error| LegacyError::Write {
                path: crate::error::Place::inside(&name),
                detail: format!("{error} ({})", error.code()).into(),
            })?;
            Ok((name, bytes))
        })
        .collect()
}

/// Where the new files of the file `stem` go.
pub(crate) fn targets(stem: &str) -> RecipeTargets {
    RecipeTargets {
        graph: format!("graphs/{stem}.json"),
        data: format!("data/{stem}-pretraining.json"),
        sft_data: format!("data/{stem}-sft.json"),
    }
}

/// Whether `format` is one whose graph [`crate::import_graph`] reads.
pub(crate) fn is_graph(format: &str) -> bool {
    matches!(
        format,
        "ai-studio-project-v1" | "easy-labs-tensor-graph-v1" | "studio-architecture-a01"
    ) || format == CLASSIC_FORMAT
}

/// Whether `format` is a job, order or receipt.
pub(crate) fn is_job(format: &str) -> bool {
    JOB_FORMATS.contains(&format)
}

/// Whether `format` holds weights in JSON.
pub(crate) fn is_weights(format: &str) -> bool {
    WEIGHT_FORMATS.contains(&format)
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::{Hardware, SafetyProfile};

    /// The user and the computer can be called as a field of an old file is: `runner` is the user
    /// of many machines that run tests.
    #[test]
    fn the_report_names_every_field_whatever_the_user_is_called() {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/architektur/Lauf_Transformer_A01/report.json");
        let root = std::env::temp_dir().join(format!(
            "easylabs-legacy-names-of-fields-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let (old, new) = (root.join("old"), root.join("new"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::copy(sample, old.join("runner.json")).unwrap();
        fs::write(old.join("twice.json"), r#"{"graph": 1, "graph": 2}"#).unwrap();
        let options = MigrationOptions {
            name: "Demo".to_owned(),
            logical_processors: Some(4),
        };
        let hardware = Hardware { memory_mib: 16_384 };
        let limits = LegacyLimits::from_limits(&SafetyProfile::Standard.limits(&hardware));
        let names = ["runner", "graph", "seconds"].map(|name| (name.to_owned(), "<user>"));
        let redaction = Redaction::install_with(&[], &names);
        let migration = migrate(&old, &new, &options, &limits).unwrap();
        drop(redaction);
        let report = fs::read_to_string(new.join(REPORT_FILE)).unwrap();
        let _ = fs::remove_dir_all(&root);

        let lost: Vec<&str> = migration
            .files
            .iter()
            .flat_map(|file| &file.reports)
            .flat_map(ImportReport::lost_fields)
            .collect();
        for field in ["runner_sha256", "graph", "seconds"] {
            assert!(lost.contains(&field), "{field} is not in {lost:?}");
            let written = format!("\"field\": \"{field}\"");
            assert!(report.contains(&written), "{field} is not in {report}");
        }
        let twice = r#"the top field \"graph\" appears twice"#;
        assert!(report.contains(twice), "{report}");
        // The name of a file is no field.
        assert!(report.contains(r#""path": "<user>.json""#), "{report}");
        assert!(!report.contains("runner.json"), "{report}");
    }

    /// The number of a folder on a disk that shows its folder 1 under two paths.
    fn number(folder: &Path) -> Option<u32> {
        match folder.to_str()? {
            "/disk/lab" | "/share" => Some(1),
            "/disk/lab/old" | "/share/old" => Some(2),
            "/disk/lab/new" | "/share/new" => Some(3),
            "/disk" => Some(4),
            _ => None,
        }
    }

    #[test]
    fn a_folder_is_known_by_what_it_is_and_not_only_by_its_path() {
        let lies = |inner: &str, outer: &str| lies_in(Path::new(inner), Path::new(outer), number);
        assert!(lies("/share/old", "/disk/lab/old"), "the same folder");
        assert!(lies("/share/old/new", "/disk/lab/old"), "a folder in it");
        assert!(lies("/disk/lab/old", "/share"), "a folder around it");
        assert!(!lies("/share/new", "/disk/lab/old"), "one beside it");
        assert!(!lies("/share", "/disk/lab/old"), "the other way round");
        // Where the system tells nothing, the paths still do.
        assert!(lies("/other/old/new", "/other/old"));
        assert!(!lies("/other/new", "/other/old"));
    }

    #[test]
    fn a_folder_on_the_disk_is_told_from_the_one_beside_it() {
        let given = Path::new(env!("CARGO_MANIFEST_DIR"));
        let source = fs::canonicalize(given.join("src")).unwrap();
        // The same folder under a path that is no part of the other one.
        let around = given.join("tests/..");
        assert!(!source.starts_with(&around));
        assert!(lies_in(&source, &around, on_disk));
        assert!(!lies_in(&source, &given.join("tests"), on_disk));
        assert_ne!(on_disk(&source), on_disk(&given.join("tests")));
    }
}
