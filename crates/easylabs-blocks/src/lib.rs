//! Blocks of a project folder: formula and script blocks as files, their acceptance,
//! variants of other blocks, and the one-way bridge from a formula to a script.
//!
//! # Files
//!
//! A project keeps its own blocks in the folder `blocks`:
//!
//! | File | Content |
//! |---|---|
//! | `blocks/<id>.block.json` | the description, a [`BlockManifest`] |
//! | `blocks/<id>.formula` or `blocks/<id>.rhai` | the source the description names, with its SHA-256 |
//! | `blocks/<id>.<ext>.origin` | for a variant: the copy of its starting point, never changed |
//! | `blocks/<id>.<ext>.next` | a new source while it is being saved |
//! | `blocks/<id>.<ext>.<n>-<n>.next` | the source of a new block while it is being made |
//!
//! Every file belongs to exactly one block, and its name says which: a description that
//! names another file as its source or starting point is refused, so that changing or
//! discarding one block never touches the files of another. A file with the name of a file
//! of a new block that no description names is not replaced ([`BlocksError::FileInTheWay`]).
//!
//! A description names its source by a plain file name directly inside `blocks`; a name
//! with a separator, `..`, a drive or a Windows device name is refused, and so is a link.
//! The source has to have the checksum the description states; a source changed in
//! another editor is accepted by writing it through [`write_source`], or with
//! [`accept_source`], which leaves the file of the editor alone.
//!
//! # Loading
//!
//! [`load_project`] reads every description and source, compiles them with
//! `easylabs-formula` or `easylabs-script`, and runs the acceptance check
//! ([`check_block`](easylabs_api::check_block)). Each block ends in one [`BlockState`]:
//! a draft (read, not compiled), a block whose gradient is unchecked, accepted, or
//! rejected with code, file, line and column. An accepted block runs and is consistent;
//! that it computes what its title says is only shown if its values were compared with a
//! second calculation, which its state tells apart ([`ValueCheck`]). One faulty block never
//! keeps the others from loading. Only accepted blocks enter a registry
//! ([`ProjectBlocks::register_into`]) and a run ([`ProjectBlocks::run_sources`]), which
//! records the description and the source of each ([`RunSource`]). [`block_files`] reads both
//! files for the copies a run keeps, and [`load_blocks`] loads only the blocks it names,
//! from the project or from those copies.
//!
//! A project from elsewhere is loaded with [`Trust::Foreign`]: every source is read and
//! can be shown, but only a block the caller approved for this project, by the
//! [`approval_fingerprint`] of its current description and source, is compiled and run.
//!
//! # Variants
//!
//! [`create_variant`] copies a formula or script block — a built-in one from a registry
//! ([`Original::from_block`]) or one of the project ([`Original::from_project`]) — under a
//! new id and records its origin; [`variant_diff`], [`reset_variant`] and
//! [`discard_variant`] work on it, and [`discard_remains`] ends a discarding that was broken
//! off. The origin is a claim of the project: [`variant_diff`]
//! holds it to the source the named block really has and says whether it is confirmed
//! ([`OriginCheck`]). A native block has no source to copy;
//! [`editability`] says so beforehand, and a [`Replica`] script can be the starting
//! point instead ([`Original::from_replica`]). [`formula_to_script`] and
//! [`convert_to_script`] turn a formula into a script once.
//!
//! # Bounds and errors
//!
//! Every bound comes from the caller through [`BlockLimits`]. A load compiles and runs
//! programs of the project; it has a time limit for all of it, and the caller can end it at
//! any time with a [`CancelSignal`]. It does not belong on the thread of a user interface.
//!
//! Every error is a [`BlocksError`] with a stable code `EL-BLOCKS-001` to `EL-BLOCKS-036`; a
//! [`Rejection`] is the same as data.

mod build;
mod convert;
mod create;
mod diff;
mod error;
mod example;
mod files;
mod limits;
mod manifest;
mod metered;
mod names;
mod origin;
mod paths;
mod project;
mod room;
mod rules;
mod save;
mod state;
mod text;
mod variant;
mod watch;

#[cfg(test)]
mod save_tests;

pub use convert::{convert_to_script, formula_to_script};
pub use create::{Created, NewBlock, create_block};
pub use diff::{DiffLine, LineChange, SourceDiff, diff_lines};
pub use error::{BlocksError, Rejection};
pub use files::{BlockFiles, accept_source, block_files};
pub use limits::BlockLimits;
pub use manifest::{
    BLOCKS_FOLDER, BlockManifest, ExampleFile, ExampleTensorFile, InputFile, MANIFEST_SUFFIX,
    OriginFile, OriginKind, OutputFile, ParamFile, RangeFile, SourceLanguage, SourceRef,
};
pub use names::check_own_id;
pub use origin::{OriginCheck, OriginDoubt, OriginPlace, VariantDiff};
pub use project::{ProjectBlocks, RegisterReport, RunSource, load_blocks, load_project};
pub use save::{block_version, write_source};
pub use state::{
    Approval, BlockState, DraftReason, LoadedBlock, Trust, ValueCheck, approval_fingerprint,
};
pub use variant::{
    Editability, Original, Replica, Replicas, create_variant, discard_remains, discard_variant,
    editability, reset_variant, variant_diff,
};
pub use watch::CancelSignal;
