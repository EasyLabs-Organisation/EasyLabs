//! The record of the environment a run was made in.

use crate::{
    BlockId, FileKind, FileLimits, FormatError, FormulaLimits, GraphLimits, JsonFile, Limits,
    RunFileRecord, SafetyProfile, StartRecord, TrainingLimits, WorkerLimits, checks::Checker,
};
use serde::{Deserialize, Serialize};

/// The copy of one block source that a run keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockSource {
    /// The block.
    pub id: BlockId,
    /// The path of the copy inside the run folder, written with `/`.
    pub file: String,
    /// The SHA-256 checksum of the copy as 64 lower-case hex digits.
    pub sha256: String,
}

/// The engine that computed a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineInfo {
    /// The name of the engine.
    pub name: String,
    /// The version of the engine.
    pub version: String,
}

/// What a run was made with, so that it can be understood and repeated later.
///
/// The seed and every other setting are part of the recipe, which the run folder holds as
/// its own file; the manifest pins that file by its fingerprint.
///
/// A manifest is a record of what applied, never a source of rights: a run folder can come
/// from anywhere, and every field of it can be written by hand. Profile, confirmation and
/// limits of a run that is resumed or repeated come from
/// [`EffectiveProfile::run_limits`](crate::EffectiveProfile::run_limits) on this machine;
/// [`RunManifest::check`] holds the record to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunManifest {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The name of the run and of its folder; an identifier that can be a folder name.
    pub run_id: String,
    /// When the run was created, as the creator wrote it (UTC).
    pub created_utc: String,
    /// The fingerprint of the recipe.
    pub recipe_sha256: String,
    /// The fingerprint of the graph.
    pub graph_sha256: String,
    /// The fingerprint of the dataset manifest.
    pub dataset_sha256: String,
    /// The copies of the sources of every block the run uses that has a source file. Blocks
    /// built into the engine are pinned by the engine version.
    pub blocks: Vec<BlockSource>,
    /// The engine that computes the run.
    pub engine: EngineInfo,
    /// The device the run computes on, as the engine names it.
    pub device: String,
    /// The safety profile the run was started in, as recorded.
    pub profile: SafetyProfile,
    /// Whether the user confirmed the free profile for this run, as recorded. The
    /// confirmation itself is kept outside the project folder
    /// ([`FreeConfirmation`](crate::FreeConfirmation)); this field only repeats it.
    pub free_profile_confirmed: bool,
    /// The bounds the run was started with, as recorded.
    pub limits: Limits,
    /// The weights the run started from; none for a run that started from random numbers.
    /// Left out of a file when there are none, so that manifests without it read and write
    /// as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<StartRecord>,
    /// Files of the run beside its checkpoints. Left out of a file when there are none.
    ///
    /// The manifest is written before the first step and not changed afterwards, so what a
    /// run writes while it computes stands in its log as
    /// [`Event::File`](crate::Event::File) and not here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<RunFileRecord>,
}

impl JsonFile for RunManifest {
    const KIND: FileKind = FileKind::RunManifest;
}

impl RunManifest {
    /// The fingerprint of the whole record: what the run is computed from (the copies of the
    /// recipe, the graph, the dataset and every block source, pinned by their checksums), what
    /// it is computed with (engine, device, profile, confirmation and limits), its name and
    /// its time. The core writes it into every start of the run
    /// ([`Event::Started`](crate::Event::Started)), so that the log binds the run to its
    /// record: a record changed in any field, alone or together with its copies, no longer
    /// matches the log that was written with it.
    pub fn record_fingerprint(&self) -> Result<String, FormatError> {
        JsonFile::fingerprint(self)
    }

    /// Checks the values of the manifest against `allowed`, the limits that apply on this
    /// machine, never against the limits the manifest carries.
    ///
    /// `allowed` comes from [`EffectiveProfile::run_limits`](crate::EffectiveProfile::run_limits).
    /// Every recorded limit has to be at most the allowed one, names and texts are held to
    /// the allowed lengths, and a run recorded in a profile that needs a confirmation has
    /// to record it. A manifest that passes is a consistent record; it grants nothing.
    pub fn check(&self, allowed: &Limits) -> Result<(), FormatError> {
        let checker = Checker::new(Self::KIND);
        check_within(&checker, &self.limits, allowed)?;
        let (names, texts) = (
            allowed.graph.max_identifier_bytes,
            allowed.graph.max_text_bytes,
        );
        checker.file_identifier("run_id", &self.run_id, names)?;
        checker.text("created_utc", &self.created_utc, texts)?;
        checker.sha256("recipe_sha256", &self.recipe_sha256)?;
        checker.sha256("graph_sha256", &self.graph_sha256)?;
        checker.sha256("dataset_sha256", &self.dataset_sha256)?;
        let check_block = |place: &str, block: &BlockSource| {
            checker.identifier(&format!("{place}.id"), block.id.as_str(), names)?;
            checker.relative_path(&format!("{place}.file"), &block.file, texts)?;
            checker.sha256(&format!("{place}.sha256"), &block.sha256)
        };
        let entries = allowed.files.max_entries;
        checker.list(
            "blocks",
            &self.blocks,
            entries,
            ("id", block_id),
            check_block,
        )?;
        checker.text("engine.name", &self.engine.name, texts)?;
        checker.text("engine.version", &self.engine.version, texts)?;
        checker.text("device", &self.device, texts)?;
        if let Some(start) = &self.start {
            start.check(Self::KIND, "start", &allowed.graph)?;
        }
        checker.list(
            "files",
            &self.files,
            entries,
            ("file", run_file),
            |place: &str, file: &RunFileRecord| file.check(Self::KIND, place, allowed),
        )?;
        if self.profile.requires_confirmation() && !self.free_profile_confirmed {
            let reason = "the profile of the run needs a confirmation by the user";
            return Err(checker.invalid("free_profile_confirmed", reason));
        }
        Ok(())
    }
}

fn run_file(file: &RunFileRecord) -> &str {
    &file.file
}

fn block_id(block: &BlockSource) -> &str {
    block.id.as_str()
}

/// Refuses `recorded` if one of its limits is above the same limit of `allowed`. The field
/// of the refusal is `limits.<part>.<limit>`.
///
/// The limits are taken apart field by field without `..`, so that a new field of
/// [`Limits`] does not compile until it is compared here too.
fn check_within(checker: &Checker, recorded: &Limits, allowed: &Limits) -> Result<(), FormatError> {
    let Limits {
        graph,
        worker,
        training,
        formula,
        files,
    } = recorded;
    let GraphLimits {
        max_nodes,
        max_inputs_per_node,
        max_params_per_node,
        max_outputs,
        max_identifier_bytes,
        max_text_bytes,
    } = graph;
    let WorkerLimits {
        cpu_percent,
        memory_mib,
    } = worker;
    let TrainingLimits {
        max_steps,
        max_batch,
        max_parameters,
    } = training;
    let FormulaLimits {
        max_source_bytes,
        max_nodes: max_formula_nodes,
        max_constant,
    } = formula;
    let FileLimits {
        max_file_bytes,
        max_streamed_bytes,
        max_entries,
    } = files;
    let granted = allowed;
    let at_most = |field: &str, found: u64, maximum: u64| {
        checker.at_most(&format!("limits.{field}"), found, maximum)
    };
    let count = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);
    at_most(
        "graph.max_nodes",
        count(*max_nodes),
        count(granted.graph.max_nodes),
    )?;
    at_most(
        "graph.max_inputs_per_node",
        count(*max_inputs_per_node),
        count(granted.graph.max_inputs_per_node),
    )?;
    at_most(
        "graph.max_params_per_node",
        count(*max_params_per_node),
        count(granted.graph.max_params_per_node),
    )?;
    at_most(
        "graph.max_outputs",
        count(*max_outputs),
        count(granted.graph.max_outputs),
    )?;
    at_most(
        "graph.max_identifier_bytes",
        count(*max_identifier_bytes),
        count(granted.graph.max_identifier_bytes),
    )?;
    at_most(
        "graph.max_text_bytes",
        count(*max_text_bytes),
        count(granted.graph.max_text_bytes),
    )?;
    at_most(
        "worker.cpu_percent",
        u64::from(*cpu_percent),
        u64::from(granted.worker.cpu_percent),
    )?;
    at_most(
        "worker.memory_mib",
        u64::from(*memory_mib),
        u64::from(granted.worker.memory_mib),
    )?;
    at_most("training.max_steps", *max_steps, granted.training.max_steps)?;
    at_most(
        "training.max_batch",
        u64::from(*max_batch),
        u64::from(granted.training.max_batch),
    )?;
    at_most(
        "training.max_parameters",
        *max_parameters,
        granted.training.max_parameters,
    )?;
    at_most(
        "formula.max_source_bytes",
        count(*max_source_bytes),
        count(granted.formula.max_source_bytes),
    )?;
    at_most(
        "formula.max_nodes",
        count(*max_formula_nodes),
        count(granted.formula.max_nodes),
    )?;
    at_most(
        "formula.max_constant",
        u64::from(*max_constant),
        u64::from(granted.formula.max_constant),
    )?;
    at_most(
        "files.max_file_bytes",
        *max_file_bytes,
        granted.files.max_file_bytes,
    )?;
    at_most(
        "files.max_streamed_bytes",
        *max_streamed_bytes,
        granted.files.max_streamed_bytes,
    )?;
    at_most(
        "files.max_entries",
        count(*max_entries),
        count(granted.files.max_entries),
    )
}
