//! Asks whether a newer version of EasyLabs has been published, says so in plain words, and
//! puts that version in the place of this one when the person wants it.
//!
//! Nothing goes out unless the program asks for it: after a click, or at start when the person
//! switched that on.
//!
//! - **Where:** the list of releases of the public project, in the format of the public
//!   releases interface of GitHub (`/repos/<owner>/<name>/releases`), and the files of a
//!   release on its pages. Both addresses come from the one constant [`RELEASES_URL`]. While
//!   it holds its placeholder (a host under `.invalid`), every check ends with
//!   [`UpdateError::NotSetUp`] before anything is sent.
//! - **What is sent:** a `GET` over HTTPS with the certificate checked by the system, a
//!   `User-Agent` that names the program and its version, and nothing else: no token, no
//!   cookie, nothing about the person or the computer.
//! - **What comes back is not trusted:** the size of the answer and the number of entries
//!   are bounded, every text is shortened and freed of control characters and of marks
//!   that change the direction of writing, unknown fields are ignored, and every fault of
//!   the answer or the connection becomes one calm [`UpdateError`] with a code.
//! - **Versions** are compared by Semantic Versioning 2.0.0 ([`Version`]). Drafts are
//!   skipped, pre-releases too unless asked for, and names that are not versions are
//!   skipped and counted.
//! - **Whose release it is** says a signature alone. Beside its package each release has a small
//!   text file signed by the owner of the project ([`Statement`]); [`Keys`] holds the public
//!   keys whose signature counts. [`Releases`] loads that text first, and a package only with it.
//! - **A package** counts only as a whole: it is the file the signed text names, the one people
//!   load themselves, and every file comes out as the list in it says, or none is used. For Windows
//!   it is a ZIP file, for Linux a `tar.gz` file ([`unpack`]), for a Mac a disk image, which the
//!   system opens.
//! - **An exchange** is whole or did not happen. [`Installation::prepare`] gets the new version
//!   ready beside the old one while the person goes on working. [`Prepared::exchange`] puts its
//!   files in place once the window is closed, and opens the new window. Until that window says
//!   that it is open the old version counts, and comes back after every failure and every power
//!   cut: every program begins with [`Installation::begin`], which looks after that first. On a Mac
//!   the two versions exchange their places as a whole, because one signature lies over all their
//!   files.
//! - **What belongs to the person** in the folder of the program is never touched: only files
//!   the list of a package names are ours, and one of those the person changed is kept.
//! - **The download page** is built from the constant and the checked version name, never
//!   taken from the answer: an answer cannot send the person to another address.
//!
//! # Error codes
//!
//! [`UpdateError`] has the stable codes `EL-UPDATE-001` to `EL-UPDATE-043`, and [`InstallError`],
//! which says why a release cannot take the place of this program, `EL-UPDATE-050` to
//! `EL-UPDATE-082`.

#![warn(missing_docs)]

mod answer;
mod bundle;
mod check;
#[cfg(not(feature = "crash-points"))]
mod crash_points;
#[cfg(feature = "crash-points")]
pub mod crash_points;
mod error;
mod folder;
mod image;
mod install_error;
mod keys;
mod load;
mod lock;
mod machine;
mod package;
mod prepare;
mod signature;
mod source;
mod start;
mod statement;
mod swap;
mod system;
mod tar;
mod text;
mod version;
mod window;

pub use answer::{Coverage, Finding, NewRelease, ReleaseDate, Report, Skipped, judge};
pub use check::{
    CheckOptions, Clock, MAX_BODY_BYTES, MAX_REDIRECTS, RELEASES_ASKED, SystemClock, WHOLE_TIME,
    check, check_with, classify_transport_error, https_settings, https_transport,
};
pub use error::UpdateError;
pub use folder::Installation;
pub use install_error::InstallError;
pub use keys::{Keys, Signatures};
pub use load::{MAX_PACKAGE_BYTES, PACKAGE_TIME, Releases, package_settings, package_transport};
pub use lock::InUse;
pub use machine::{AFTER_UPDATE, Machine, Opened, ThisMachine};
pub use package::{LIST_FILE, PackageFile, PackageList, unpack};
pub use prepare::{Failed, Prepared, Progress};
pub use source::{RELEASES_URL, ReleaseSource};
pub use start::Begun;
pub use statement::{MAX_STATEMENT_BYTES, Statement, StatementFault};
pub use system::System;
pub use text::{
    Cleaned, MAX_NOTES_CHARS, MAX_NOTES_LINES, MAX_TITLE_CHARS, clean_block, clean_line,
};
pub use version::{Version, VersionFault};
pub use window::{Note, Open};

/// The `User-Agent` of the question: the program and its version, nothing else.
pub use easylabs_components::library::USER_AGENT;

/// The version of this program, as written in its manifest.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
