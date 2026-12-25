//! The core of EasyLabs: project folders, runs, the job service and the worker process
//! under its cap.
//!
//! The core never computes. It prepares a run (its folder, the copies it is computed from,
//! the limits of the safety profile in effect), starts `easylabs-worker` as a child process
//! under `easylabs-caps` and talks to it through the line protocol of [`protocol`]. Every
//! line the worker writes is untrusted: the core checks each event against the rules of a
//! run and is the only writer of the event log and the manifest of a run.
//!
//! A project folder holds, beside the files `easylabs-ir` describes:
//!
//! | Folder | Content |
//! |---|---|
//! | `graphs/`, `recipes/`, `data/` | graphs, recipes, dataset manifests and their files |
//! | `graphs/<name>.layout.json` | where the nodes of a graph stand ([`LayoutFile`]) |
//! | `blocks/<id>.toml` | a block of the project, one formula ([`project_blocks`]) |
//! | `blocks/<id>.block.json`, `.formula`, `.rhai` | a block of the project, a formula or a script (`easylabs-blocks`) |
//! | `runs/<run_id>/` | one folder per run, see [`RUNS_FOLDER`] |
//! | `data/<name>.json`, `data/<name>/` | also datasets of pictures, sounds and videos ([`MediaDatasetList`]) |
//! | `groups/<group_id>.json` | a group of runs that differ only in their seed ([`SeedGroup`]) |
//! | `models.lock.toml`, `models/<name>/` | the models a run can start from ([`Core::take_model`]) |
//! | `proposals/<id>.json` | a change an agent proposes, for a person to decide on ([`PROPOSALS_FOLDER`]) |
//!
//! Every request goes through [`Core`]. Its errors name a path inside a project relative to
//! the project, a project folder the caller named as the caller wrote it, and every other
//! path as the caller gave it; never a folder only the file system resolved
//! ([`name_folder`]).

#![warn(missing_docs)]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

mod agent;
mod clock;
mod commands;
mod config;
#[cfg(feature = "crash-points")]
pub mod crash_points;
#[cfg(not(feature = "crash-points"))]
mod crash_points;
mod dataset_removal;
mod datasets;
mod elsewhere;
mod error;
mod evaluate;
mod export;
mod file_mark;
mod graph_files;
mod graph_layout;
mod hosted;
mod import;
mod job;
mod log_rules;
mod log_scan;
mod media;
mod new_block;
mod old_project;
mod own_blocks;
mod own_files;
mod project;
pub mod project_blocks;
mod project_new;
mod project_write;
pub mod protocol;
mod publish;
mod recipe_files;
mod request;
mod run_away;
mod run_folder;
mod run_removal;
mod run_start;
mod runs;
mod saved_file;
mod seed_group;
mod segment_rules;
mod service;
mod settings_folder;
mod shown_paths;
mod spare_checkpoints;
mod start;
mod start_offers;
mod template;
mod text;
mod tokens;
mod train_job;
mod training_kind;
mod trust_store;
mod try_job;
mod try_out;
mod unusable;
mod variants;
mod worker_process;
mod worker_rules;

pub use agent::{
    AcceptedProposal, AgentCall, AgentCallEnd, AgentError, AgentFileState, AgentOverview,
    AgentProposal, AgentRelease, AgentSender, AgentSession, AgentSessionEnd, AgentTimes,
    BrokenOffChange, PROPOSALS_FOLDER, ProposedChange, agent_client_entry,
};
pub use commands::{DEFAULT_TEMPLATE, command_specs};
pub use config::{CoreConfig, RunOptions, WorkerProgram, WorkerTimes};
pub use error::{CoreError, Failure};
pub use evaluate::{
    EvaluateOptions, EvaluationError, EvaluationProgress, EvaluationReport, PairsReport,
};
pub use export::{
    EXPORT_DESCRIPTION_FILE, ExportNaming, ExportOptions, ExportProgress, ExportReport,
};
pub use import::ImportReport;
pub use job::{JobEnd, JobHandle, JobId, JobMessage};
pub use log_scan::{CheckpointRecord, LogSummary, scan_log};
pub use new_block::{BlockMade, BlockRequest};
pub use own_blocks::{block_limits, described_twice, is_description, not_allowed};
pub use project::{PROJECT_FILE, Project};
pub use run_folder::RUNS_FOLDER;
pub use run_removal::{RunRemoval, RunRemovalError, RunUse};
pub use run_start::ChangedInput;
pub use runs::{RunDetail, RunState, RunSummary};
pub use seed_group::{
    GROUPS_FOLDER, GroupEnd, GroupProgress, GroupRunOptions, MAX_SEEDS_PER_GROUP, SeedGroup,
    SeedGroupError, SeedGroupMember, parse_seeds,
};
pub use service::Core;
pub use shown_paths::{
    KnownFolders, PROGRAM_FOLDER, SETTINGS_FOLDER, TEMP_FOLDER, USER_FOLDER, name_folder,
};
pub use spare_checkpoints::{CheckpointRemoval, SpareCheckpoints};
pub use start::{
    MODELS_FOLDER, MODELS_LOCK_FILE, ModelFile, ModelToTake, StartError, StartFile, StartFileKind,
    TakenModel,
};
pub use start_offers::{LearnedIds, ModelOffer, RunOffer, StartOffers};
pub use template::{TemplateInfo, templates};
pub use text::clean_text;
pub use train_job::is_same_device;
pub use training_kind::TrainingKindError;
pub use try_out::{
    MAX_TRY_OUT_LENGTH, TryOutChance, TryOutCheckpoint, TryOutError, TryOutExample, TryOutInput,
    TryOutModel, TryOutOptions, TryOutOutput, TryOutReason, TryOutSettings,
};
pub use worker_process::deadline_after;
// Runs whose segments another machine computes.
pub use easylabs_caps::free_disk_bytes;
pub use elsewhere::{
    AwayEnd, AwayError, AwayLink, AwaySegment, Elsewhere, Left, MachineNews, MachineReport,
    MachineUse, PartKind, PartToSend, RemotePlace, Wish,
};
pub use run_away::{Agreed, GivenUp, PartSize};
// Computing a segment on a machine without a core, for the worker program there.
pub use hosted::{OrderTimes, SegmentOrder, SegmentRecord, compute_segment};

// What the window needs beyond the command line: graphs, datasets, variants, a project
// made with its language and profile, and the one settings folder.
pub use dataset_removal::{DatasetRemoval, DatasetUse};
pub use datasets::{
    DatasetFailure, DatasetImport, DatasetSample, DatasetState, MAX_PREVIEW_ITEM_BYTES,
    MAX_PREVIEW_ITEMS, SplitState, data_limits,
};
pub use easylabs_data::{
    DataError, FEW_HELD_OUT_PAIRS, HeldOut, HeldParts, HoldOut, MediaDescription,
    MediaImportReport, MediaKind, MediaLabels, PartReport, Progress, SplitUnit, Stage,
};
pub use graph_files::{GRAPHS_FOLDER, GraphWrite, LAYOUT_SUFFIX};
pub use graph_layout::{GraphBase, GraphFile, GraphSaved, LayoutFile};
pub use media::{MediaDatasetList, MediaDatasetState, MediaFolderState, MediaImportChoice};
pub use own_files::{own_files, own_program};
pub use project_new::ProjectRequest;
pub use recipe_files::{RECIPES_FOLDER, RecipeSaved};
pub use settings_folder::{
    HOME_VARIABLE, TakeOver, earlier_settings_folder_with, settings_folder, settings_folder_with,
    take_over_settings,
};
pub use unusable::{DamagedDataset, UnusableDatasets};
pub use variants::{BlockText, ORIGIN_SUFFIX, VariantChanges, VariantMade};
// Taking a project of the earlier application over; what became of its files, in the words of
// `easylabs-legacy-import`.
pub use easylabs_legacy_import as old_files;
pub use old_project::{NewFolder, NoProject, OldProject, OldProjectError, OldProjectTaken};
// How a variant differs from its original, in the words of `easylabs-blocks`.
pub use easylabs_blocks::{DiffLine, LineChange, OriginCheck, OriginDoubt, SourceDiff};
// What a new block can be.
pub use easylabs_std::STARTING_KINDS;
