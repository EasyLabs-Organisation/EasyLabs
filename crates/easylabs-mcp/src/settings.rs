//! What the program around the server decides: limits, releases, identity.
//!
//! The crate holds no limit of its own. Every bound comes from [`Limits`], which the caller
//! fills in, and every kind of content beyond descriptions and figures stays closed until
//! the caller releases it in [`Settings::released`].

use crate::{answer::smallest_limit, error::SetupError};
use easylabs_ir::{MAX_JSON_BYTES, check_relative_path};
use std::collections::{BTreeMap, BTreeSet};

/// The bounds of one session. Every message from the client is untrusted; these limits
/// decide how much of it the server reads and how much it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// The longest line the server reads, in bytes, without the line break. A longer line
    /// is answered with a parse error and skipped. At most [`MAX_JSON_BYTES`], the bound
    /// of the JSON reader of `easylabs-ir`.
    pub max_line_bytes: usize,
    /// How deep arrays and objects may be nested in one message.
    pub max_depth: usize,
    /// The longest id of a request, in bytes of the JSON the server writes back. A request
    /// with a longer id is refused with the id `null`. Together with
    /// [`Limits::max_response_bytes`] it bounds every answer: see [`Settings::check`].
    pub max_id_bytes: usize,
    /// How many messages a session may send; after the last one the session ends.
    pub max_messages: u64,
    /// How many tool calls a session may make; further calls are refused.
    pub max_tool_calls: u64,
    /// The longest answer the server writes, in bytes. A longer answer is replaced by an
    /// error that holds no content and always fits.
    pub max_response_bytes: usize,
    /// The longest path inside the project folder, in bytes.
    pub max_path_bytes: usize,
    /// The longest text argument, in bytes.
    pub max_text_bytes: usize,
    /// The largest file the server or a command reads through [`crate::Project`], in bytes.
    pub max_file_bytes: u64,
    /// The largest proposal file, in bytes.
    pub max_proposal_bytes: usize,
    /// How many files one proposal may refer to.
    pub max_proposal_targets: usize,
    /// How many proposals one listing returns; [`crate::list_proposals`] goes on from a
    /// cursor.
    pub max_proposals_listed: usize,
    /// How many proposals the proposal folder may hold, over every session. A proposal that
    /// would pass it is refused; a listing looks at no more proposals than this.
    pub max_stored_proposals: usize,
    /// How many bytes the files of the proposals may hold together, over every
    /// session. A proposal that would pass it is refused. While a proposal is carried out,
    /// what its files held before is kept there on top of this.
    pub max_stored_proposal_bytes: u64,
    /// How many entries the audit log of a session keeps. When it is full, further tool
    /// calls are refused until the program takes the entries ([`crate::Server::take_audit`]).
    pub max_audit_entries: usize,
    /// How many entries one listing of a folder returns ([`crate::Project::list`]).
    pub max_folder_entries: usize,
}

/// A kind of content that goes beyond descriptions and figures. A command that reveals a
/// kind is only offered when the kind is released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Disclosure {
    /// Rows, texts or pictures from datasets.
    DatasetSamples,
    /// The raw text of logs and event files.
    LogText,
    /// The values of environment variables.
    Environment,
    /// Keys, tokens, passwords and other secrets.
    Secrets,
    /// Files and folders whose name starts with `.`, such as `.env` or `.git`, and on
    /// Windows those with the attribute hidden or system. Without this release a path
    /// argument with a part that starts with `.` is refused, and an entry with such an
    /// attribute does not exist for a tool.
    HiddenPaths,
}

/// How the server introduces itself in `initialize`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerIdentity {
    /// The name of the program, such as `easylabs`.
    pub name: String,
    /// The version of the program.
    pub version: String,
    /// A name for people, if any.
    pub title: Option<String>,
}

/// Everything the server needs to know besides the commands and the project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// How the server introduces itself.
    pub identity: ServerIdentity,
    /// The bounds of a session.
    pub limits: Limits,
    /// The kinds of content the user has released for agents, each on its own. Empty
    /// means: descriptions and figures only.
    pub released: BTreeSet<Disclosure>,
    /// The folders inside the project, written with `/`, whose files are of a kind beyond
    /// descriptions and figures, such as `data` for [`Disclosure::DatasetSamples`]. A tool
    /// reads in such a folder only if the kind is released and the tool declares it in
    /// [`crate::ToolHandler::reveals`]; to every other tool the folder and all in it do not
    /// exist. Names are compared without regard to case. Files outside every area count as
    /// descriptions and figures.
    pub areas: BTreeMap<String, Disclosure>,
    /// The folder inside the project, written with `/`, where proposals are stored. It is
    /// created when the first proposal is stored.
    pub proposal_folder: String,
    /// Text for the client on how to use the server, sent with `initialize`, if any. It
    /// follows the fixed sentences on content of the project
    /// ([`crate::PROJECT_DATA_NOTE`]), which every greeting opens with.
    pub instructions: Option<String>,
}

impl Settings {
    /// Refuses settings that cannot work: a limit of zero, a line limit above
    /// [`MAX_JSON_BYTES`], an empty name or version, a proposal folder or an area that is
    /// not a path inside a folder, and an answer limit too small for the answer to
    /// `initialize` or for the error that replaces an answer over the limit, each with an
    /// id of [`Limits::max_id_bytes`] bytes. So every answer the server writes fits the
    /// limit.
    pub fn check(&self) -> Result<(), SetupError> {
        let invalid = |reason: String| SetupError::Settings { reason };
        let limits = &self.limits;
        let sizes = [
            ("max_line_bytes", limits.max_line_bytes),
            ("max_depth", limits.max_depth),
            ("max_id_bytes", limits.max_id_bytes),
            ("max_response_bytes", limits.max_response_bytes),
            ("max_path_bytes", limits.max_path_bytes),
            ("max_text_bytes", limits.max_text_bytes),
            ("max_proposal_bytes", limits.max_proposal_bytes),
            ("max_proposal_targets", limits.max_proposal_targets),
            ("max_proposals_listed", limits.max_proposals_listed),
            ("max_stored_proposals", limits.max_stored_proposals),
            ("max_audit_entries", limits.max_audit_entries),
            ("max_folder_entries", limits.max_folder_entries),
        ];
        for (name, value) in sizes {
            if value == 0 {
                return Err(invalid(format!("{name} is 0")));
            }
        }
        let counts = [
            ("max_messages", limits.max_messages),
            ("max_tool_calls", limits.max_tool_calls),
            ("max_file_bytes", limits.max_file_bytes),
            (
                "max_stored_proposal_bytes",
                limits.max_stored_proposal_bytes,
            ),
        ];
        for (name, value) in counts {
            if value == 0 {
                return Err(invalid(format!("{name} is 0")));
            }
        }
        if limits.max_line_bytes > MAX_JSON_BYTES {
            return Err(invalid(format!(
                "max_line_bytes is {}, the JSON reader accepts at most {MAX_JSON_BYTES}",
                limits.max_line_bytes
            )));
        }
        if self.identity.name.trim().is_empty() || self.identity.version.trim().is_empty() {
            return Err(invalid(
                "the name or the version of the server is empty".to_owned(),
            ));
        }
        let needed = smallest_limit(self);
        if limits.max_response_bytes < needed {
            return Err(invalid(format!(
                "max_response_bytes is {}, the answer to initialize or the error for an \
                 answer over the limit needs {needed}",
                limits.max_response_bytes
            )));
        }
        for folder in self.areas.keys() {
            check_relative_path(folder, limits.max_path_bytes)
                .map_err(|error| invalid(format!("areas: {error}")))?;
        }
        check_relative_path(&self.proposal_folder, limits.max_path_bytes)
            .map_err(|error| invalid(format!("proposal_folder: {error}")))
    }

    /// Whether `kind` is released.
    pub fn is_released(&self, kind: Disclosure) -> bool {
        self.released.contains(&kind)
    }
}
