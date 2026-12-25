//! Typed file formats of EasyLabs.
//!
//! Every file EasyLabs writes carries the schema version below, so that a later build can
//! tell which upgrade steps a file still needs; [`migrate`] runs them. Files are read with
//! the strict reader of [`parse`], and their identity is the [`fingerprint`] of their
//! canonical form.
//!
//! The model graph is a [`Graph`] of [`Node`]s. [`Graph::from_json`] reads one, [`order`]
//! checks its structure against [`GraphLimits`] and says in which order its nodes run.
//! [`TensorType`] describes what flows along an edge.
//!
//! A project folder holds, beside its graphs:
//!
//! | File | Type | Stored as |
//! |---|---|---|
//! | `easylabs.toml` | [`ProjectFile`] | TOML ([`TomlFile`]) |
//! | `models.lock.toml` | [`ModelsLock`] | TOML |
//! | `data/<name>.json` | [`DatasetManifest`] | JSON ([`JsonFile`]) |
//! | `data/<name>.json` of pictures, sounds or videos | the media manifest of `easylabs-data` | JSON |
//! | the recipe of a run | [`Recipe`] | JSON |
//! | the environment of a run | [`RunManifest`] | JSON |
//! | the events of a run | [`Event`], read as an [`EventLog`] | one JSON line per event |
//!
//! Reading a file checks its form; each format has a `check` for its values. No bound is
//! built in: bounds are fields of [`Limits`], whose values come from the [`SafetyProfile`]
//! of the project. Files are written with [`write_atomic`], a large file from a stream with
//! [`write_atomic_from`] or [`write_atomic_by`]; a step that another program holds up for
//! a moment is tried again for the time of [`RetryLimits`]; an existing file is moved with
//! [`rename_file`]. A file that is kept elsewhere gets a second place with
//! [`link_or_copy`]. A finished folder gets its name with [`rename_folder`], and takes the
//! place of another one with [`exchange_folders`]. A temporary file that a write could not
//! remove is named in [`Written`] or [`WriteError::left_over`], and [`remove_left_over`]
//! removes it later. No other code of EasyLabs gives a file its final name. A file of a
//! project is opened with [`open_in_project`], which checks the opened file and not only its
//! path. Whether a file is not there or cannot be read is told by [`nothing_at`] and
//! [`is_missing`]. The command that gives a folder back which belongs to another account, since
//! EasyLabs was started with `sudo` once, comes from [`command_to_take_back`]. The strict JSON
//! reader takes its size limit from [`JsonLimits`].
//! [`import_legacy`] reads the graph formats of the earlier application.

mod adapter;
mod atomic;
mod came_to;
mod checks;
mod dataset;
mod defaults;
mod disk;
mod event;
#[cfg(feature = "faults")]
pub mod faults;
mod file_format;
mod file_names;
mod fingerprint;
mod flush;
mod folder_name;
mod graph;
mod graph_check;
mod graph_error;
mod graph_limits;
mod held_lock;
mod identifier;
mod import;
mod left_over;
mod loss_measure;
mod migrate;
mod missing;
mod models_lock;
mod named;
mod order;
mod own_file;
mod owner;
mod param;
mod path_rules;
mod place;
mod preference;
mod project;
mod project_open;
mod project_path;
mod recipe;
mod resume;
mod retry;
mod run_file;
mod run_manifest;
mod safety;
mod start;
mod stream_write;
mod strict;
mod tensor_type;
#[cfg(feature = "faults")]
pub mod test_links;
mod toml_levels;
mod trust;
mod verify;
mod write_error;
#[cfg(test)]
mod write_model;

pub use adapter::{LoraSpec, LoraTarget};
pub use atomic::{
    AnnouncedError, TEMPORARY_SUFFIX, WriteOptions, create_temporary_file,
    create_temporary_file_announced, move_over, publish_temporary_file,
    publish_temporary_file_retrying, rename_file, write_atomic, write_atomic_retrying,
};
pub use dataset::{ClassName, DatasetFormat, DatasetManifest, DatasetSplit};
pub use defaults::{
    ADAPTER_EXPORT, AdapterExport, BeginnerBounds, EXPORT_RECORDS_TIME, MODEL_PLACEMENT,
    ModelPlacement, PREFERENCE_TEXT, PreferenceText,
};
pub use event::{Event, EventError, EventLog, Measure, RunStatus};
pub use file_format::{FileKind, FormatError, JsonFile, TomlFile};
pub use file_names::{file_name_key, find_case_collision, is_short_name};
pub use fingerprint::{canonical_bytes, fingerprint, fingerprint_json};
pub use flush::{flush_file, flush_file_data};
pub use folder_name::{exchange_folders, rename_folder};
pub use graph::{Graph, Node, PortRef};
pub use graph_error::{
    GraphError, LimitKind, NameKind, PREVIEW_CHARACTERS, is_hidden, preview, printable,
    short_message,
};
pub use graph_limits::GraphLimits;
pub use held_lock::HeldLock;
pub use identifier::{BlockId, IdentifierFault, NodeId, check_file_identifier, check_identifier};
pub use import::{ImportError, import_legacy};
pub use left_over::{Cleanup, CleanupError, LeftOver, Written, is_temporary_of, remove_left_over};
pub use loss_measure::LossMeasure;
pub use migrate::{MigrateError, migrate, stated_version};
pub use missing::{is_missing, look_at_listed, look_patiently, nothing_at};
pub use models_lock::{LockedFile, LockedModel, ModelsLock};
pub use order::order;
pub use own_file::{OwnFile, OwnRemoval, remove_own};
pub use owner::command_to_take_back;
pub use param::ParamValue;
pub use path_rules::{PortablePathFault, check_portable_path, is_device_name};
pub use place::{PlaceError, Placed, link_or_copy, link_verified};
pub use preference::PreferenceSpec;
pub use project::{Language, ProjectFile};
pub use project_open::{OpenedFile, open_in_project};
pub use project_path::{
    PathError, check_relative_path, is_link, read_in_project, resolve_in_project, write_in_project,
};
pub use recipe::{BlockUse, DeviceChoice, Recipe};
pub use resume::CheckpointRef;
pub use retry::{MAX_INTERRUPTIONS, RetryLimits, read_retrying};
pub use run_file::{RunFileKind, RunFileRecord};
pub use run_manifest::{BlockSource, EngineInfo, RunManifest};
pub use safety::{
    FileLimits, FormulaLimits, Hardware, Limits, SafetyProfile, TrainingLimits, WorkerLimits,
};
pub use start::{StartRecord, StartWeights};
pub use stream_write::{StreamError, WriteLimits, write_atomic_by, write_atomic_from};
pub use strict::{
    JsonLimits, MAX_JSON_BYTES, ReadError, load, load_limited, parse, parse_limited, read_bounded,
};
pub use tensor_type::{DType, Dim, TensorType};
pub use toml_levels::{MAX_TOML_LEVELS, TomlTooDeep, check_toml_levels, read_toml};
pub use trust::{
    EffectiveProfile, FreeConfirmation, ProjectTrust, RequestedProfile, RunIdentity, TrustError,
    opening_limits,
};
pub use verify::{VerifiedFile, VerifyError, read_verified, verify_file};
pub use write_error::{WriteError, WriteStage};

/// Version of the file formats this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use super::SCHEMA_VERSION;

    #[test]
    fn schema_version_is_one() {
        assert_eq!(SCHEMA_VERSION, 1);
    }
}
