//! The library: open models, tokenizers and datasets that EasyLabs loads, with one click
//! each, from where their publishers keep them.
//!
//! No such file is part of EasyLabs. The program carries only a list, the
//! [`LibraryCatalog`] (`catalog/library.json`): for each entry its name, kind, publisher,
//! the original source with a fixed revision, every file with size and SHA-256 checksum,
//! the licence with its duties, the total size, a short description in English and
//! German, and notes. A value nobody has verified at the source yet stands there as
//! `"unverified"`, and such an entry is shown but never loaded
//! ([`LibraryState::NotReleased`]); so is an entry whose publisher wants an account or
//! consent.
//!
//! One click, as the window runs it:
//!
//! 1. [`Library::offer`] gives what to show before the click: licence, duties, size,
//!    source and notes. The person agrees ([`LibraryOffer::agree`]).
//! 2. [`Library::start_load`] (or [`Library::load`] on a thread of the caller) checks the
//!    size against the limits and the free space, loads every file at the fixed revision
//!    through a [`Transport`] with progress and cancelling, goes on after a stop where it
//!    stopped, checks each file against size and checksum, and only then moves the files
//!    into place.
//! 3. [`Library::view`] shows the state of every entry and the space taken;
//!    [`Library::delete`] removes one again.
//!
//! "Kept current from the source" means: [`Library::check_source`] asks the source which
//! revision it offers now and shows it ([`SourceCheck::Moved`]). Loading always takes the
//! revision the catalog lists with its checksums; a newer one comes with a newer catalog,
//! which ships with the program.
//!
//! The library opens no connection itself: the program hands it a [`Transport`], tests
//! hand it one that answers from memory. See [`net`] for what every address has to be.

mod error;
mod fetch;
mod format;
#[cfg(feature = "gzip")]
mod gzip;
#[cfg(feature = "https")]
mod https;
mod job;
mod manager;
pub mod net;
#[cfg(feature = "system-space")]
mod space;
mod view;

pub use error::LibraryError;
pub use format::{
    Claimed, Hold, LIBRARY_SCHEMA_VERSION, LibraryCatalog, LibraryEntry, LibraryFile, LibraryKind,
    License, Note, Obligation, Origin, SourceKind,
};
#[cfg(feature = "gzip")]
pub use gzip::GzipReader;
#[cfg(feature = "https")]
pub use https::{HttpsSettings, HttpsTransport, USER_AGENT};
pub use job::LoadJob;
pub use manager::{Agreement, Deleted, FreeSpace, Library, LibraryLimits, LibraryOffer, Loaded};
pub use net::{HttpRequest, HttpResponse, HttpsUrl, Transport, TransportError, get_following};
#[cfg(feature = "system-space")]
pub use space::SystemFreeSpace;
pub use view::{
    LIBRARY_TEXTS, LibraryRow, LibraryState, LibraryView, LoadPhase, LoadProgress, SourceCheck,
    library_text_keys,
};
