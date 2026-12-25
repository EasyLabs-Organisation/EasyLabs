//! The components of EasyLabs that are added after installation.
//!
//! The basic installation runs without network. Everything else (a compute path for a
//! graphics card maker, an open model, a larger dataset, an extension) is an entry of a
//! [`Catalog`] that the user adds with one click. This crate is the logic behind that area
//! of the settings; it has no interface. Only its feature `https` opens a network connection,
//! to download the files of an entry the user chose.
//!
//! - **Catalog.** [`Catalog::from_json`] reads a catalog and checks every value against the
//!   [`CatalogLimits`] of the caller: ids, versions and file paths that could leave the
//!   installation folder, sizes, checksums, unknown fields, duplicate ids, unknown
//!   dependencies and circles. [`Catalog::built_in`] is the list that ships with the
//!   program.
//! - **Fit.** [`assess`] holds the [`Requirements`] of an entry against the
//!   [`HardwareProfile`] the caller detected and gives every [`Mismatch`] as data; the
//!   state of an entry and its installation hold the needs of its dependencies too, and
//!   [`assess_space`] the free disk space against what is still to be loaded.
//! - **Sources.** A [`Source`] delivers a catalog and files as streams of known length;
//!   [`LocalFolderSource`] reads a folder. A download over the network implements the same
//!   trait.
//! - **Components.** [`Components`] manages the installed entries below one root folder
//!   (see [`Layout`]): the [`EntryState`] of each entry, computed from the folder and the
//!   catalog; [`Components::install`] with checks while writing, progress and cancelling;
//!   [`Components::remove`]; [`Components::verify`]; [`Components::check_for_updates`];
//!   and [`Components::clean_up`] for what a crash left behind.
//! - **Library.** [`Library`] loads the open models, tokenizers and datasets of a
//!   [`LibraryCatalog`] from their original sources, one click each, through a
//!   [`Transport`](library::Transport) the program supplies, and shows their state for the
//!   window ([`LibraryView`]).
//!
//! Features add what a program needs besides: `https` the transport over HTTPS
//! (`library::HttpsTransport`), `system-space` the free space of a disk
//! (`library::SystemFreeSpace`) and `gzip` a reader for packed files that bounds what
//! they unpack to (`library::GzipReader`).
//!
//! Errors carry stable codes `EL-COMP-<NNN>` through their `code()` method.

mod catalog;
mod claim;
mod cleanup;
mod components;
mod errors;
mod hardware;
mod in_use;
mod install;
mod install_error;
mod journal;
mod json;
mod layout;
pub mod library;
mod limits;
mod load;
mod lock;
mod names;
mod offer;
mod owned;
mod pin;
#[cfg(test)]
mod pin_tests;
mod progress;
mod receipt;
mod record;
mod remedy;
mod remove;
mod replace;
mod source;
mod update;

pub use catalog::{
    Availability, CATALOG_SCHEMA_VERSION, Catalog, CatalogError, Category, Entry, FileSpec,
    LocalizedText,
};
pub use cleanup::CleanUp;
pub use components::{CatalogOrigin, Components, EntryState, EntryStatus};
pub use errors::{InstallError, RemoveError, StoreError, UpdateError, VerifyError};
pub use hardware::{
    Arch, Fit, GpuVendor, HardwareProfile, Mismatch, Os, Requirements, assess, assess_space,
};
pub use in_use::InUse;
pub use install::{InstallOptions, Installed};
pub use layout::Layout;
pub use library::{
    Agreement, Claimed, Deleted, FreeSpace, Hold, LIBRARY_SCHEMA_VERSION, Library, LibraryCatalog,
    LibraryEntry, LibraryError, LibraryFile, LibraryKind, LibraryLimits, LibraryOffer, LibraryRow,
    LibraryState, LibraryView, License, LoadJob, LoadPhase, LoadProgress, Loaded, Note, Obligation,
    Origin, SourceCheck, SourceKind,
};
pub use limits::CatalogLimits;
pub use names::{NameFault, PathFault, check_entry_id, check_relative_path, check_version};
pub use offer::Offer;
pub use progress::{CancelSignal, Progress};
pub use receipt::Damage;
pub use record::Checked;
pub use remedy::{Reinstall, Remedy};
pub use remove::{Removal, Verified};
pub use source::{Download, LocalFolderSource, Source, SourceError};
pub use update::CatalogUpdate;
