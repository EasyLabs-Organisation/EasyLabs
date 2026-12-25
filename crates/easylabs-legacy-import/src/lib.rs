//! Carrying the files of the earlier application into EasyLabs. It was never published; only
//! who worked with it has such files.
//!
//! The earlier application wrote far more than the three graph formats that
//! [`easylabs_ir::import_legacy`] reads. This crate knows every format it wrote or read
//! ([`formats`]), tells which one a file is without loading it whole ([`detect`]), and
//! carries what fits into the current formats of `easylabs-ir`. Every import returns an
//! [`ImportReport`] that names each field of the old file that is not carried over as it
//! was, so that nothing is lost without a word.
//!
//! | Old files | Function | Result |
//! |---|---|---|
//! | the graph formats | [`import_graph`] | [`easylabs_ir::Graph`] |
//! | training settings of a graph | [`recipes_from_graph`] | [`easylabs_ir::Recipe`]s |
//! | jobs, orders, receipts | [`import_job`], [`text_job_recipes`] | [`Summary`], graph, recipes |
//! | run reports of the architecture lab | [`import_toy_run`] | [`easylabs_ir::Event`]s |
//! | dataset descriptions, preference pairs | [`dataset_from_manifest`], [`dataset_from_human_preferences`], [`dataset_from_text_job`] | [`easylabs_ir::DatasetManifest`]s |
//! | settings | [`import_settings`] | [`ImportedSettings`] |
//! | weights in JSON, safetensors | [`import_weights`], [`import_safetensors`] | [`NamedTensor`]s |
//! | a whole project folder | [`survey`], [`migrate`] | [`Survey`], [`Migration`] |
//!
//! Work on a whole folder can take a while: [`survey_watched`] and [`migrate_watched`] tell
//! how far they are and can be stopped. [`recognize`] says quickly whether a folder is an old
//! project at all. [`check_apart`] says whether a new folder may be made where it is wanted,
//! and [`check_new_folder`] whether one that is there will do; the migration keeps to both.
//!
//! Old files are untrusted input: they are read with the strict reader of `easylabs-ir`,
//! within bounds the caller sets ([`LegacyLimits`]), and refused with an error that has a
//! stable code ([`LegacyError::code`]) rather than guessed at.

#![deny(missing_docs)]

mod carry;
mod catalog;
mod catalog_table;
mod classic;
mod data;
mod detect;
mod error;
mod field_names;
mod fields;
mod graph;
mod jobs;
mod limits;
mod migrate;
mod names;
mod path;
mod places;
mod plan;
mod probe;
mod recipe;
mod redact;
mod report;
mod resume;
mod settings;
mod source;
mod summary;
mod survey;
mod target;
mod tensors;
mod toy_run;
mod watch;
mod weights;
mod weights_file;

pub use catalog::{FormatSpec, Key, Support, format, formats};
pub use classic::{CLASSIC_FORMAT, import_classic};
pub use data::{
    DatasetImport, FileFacts, NewFile, dataset_from_human_preferences, dataset_from_manifest,
    dataset_from_text_job, facts_of,
};
pub use detect::{Detection, Handling, detect};
pub use error::{LegacyError, Place, Shown};
pub use fields::{parse_json, read_json};
pub use graph::{GraphImport, import_graph};
pub use jobs::{
    BYTE_VOCABULARY, JOB_FORMATS, JobImport, TextTrainingSettings, import_job, text_job_recipes,
};
pub use limits::LegacyLimits;
pub use migrate::{
    FileOutcome, FileProblem, IMPORT_FOLDER, Migration, MigrationOptions, REPORT_FILE, check_apart,
    migrate, migrate_watched,
};
pub use recipe::{
    ADAMW_BLOCK, CONSTANT_BLOCK, LOSS_BLOCK, RecipeImport, RecipeTargets, SGD_BLOCK, StageRecipe,
    recipes_from_graph,
};
pub use report::{ImportReport, Omitted, ReportItem, preview};
pub use resume::{MigrationState, NewFolder, check_new_folder, check_only_ours, migration_state};
pub use settings::{
    ComputeWish, ImportedSettings, InterfaceSettings, SettingsImport, Theme, import_settings,
};
pub use summary::{Summary, SummaryEntry, summarize};
pub use survey::{CopyPlan, SkippedEntry, Survey, SurveyEntry, recognize, survey, survey_watched};
pub use tensors::{
    NamedTensor, SafetensorsHeader, TensorInfo, TensorValues, parse_header, read_safetensors,
    write_safetensors,
};
pub use toy_run::{RunImport, TOY_RUN_FORMAT, import_toy_run};
pub use watch::{Progress, Stage, Watch};
pub use weights::{WEIGHT_FORMATS, import_weights};
pub use weights_file::{Convertibility, SAFETENSORS_FORMAT, WeightsImport, import_safetensors};
