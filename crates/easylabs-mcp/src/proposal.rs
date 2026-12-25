//! Proposals: a change an agent asks for, stored as a file for a person to review.
//!
//! A proposal names the files it refers to with the SHA-256 they had when it was made. When
//! one of them changes, the proposal is stale; [`crate::proposal_status`] tells. A person
//! decides on every proposal in the program around this crate, which then calls
//! [`crate::accept_proposal`] or [`crate::reject_proposal`].
//!
//! The file is the canonical JSON (keys in byte order, no spacing) of:
//!
//! ```json
//! {
//!   "format": 1,
//!   "id": "<32 hex digits>",
//!   "created_at": "<time given by the program>",
//!   "tool": "<command id>",
//!   "summary": "<one sentence>",
//!   "base": [{ "path": "graphs/main.json", "sha256": "<64 hex digits or null>" }],
//!   "change": { "...": "what the command proposes, as data" }
//! }
//! ```
//!
//! The id is the first 32 hex digits of the SHA-256 of the canonical JSON without `id` and
//! `created_at`: the same change on the same files is the same proposal, whenever it was
//! made, and a changed file no longer matches its id. [`Proposal::sha256`] is the SHA-256 of
//! the whole file; it binds what a person was shown to what is accepted.
//!
//! No text of a proposal may hold a character that deceives a display (see
//! [`crate::text`]): a character that turns text around, hides it or is not drawn. Only the
//! strings of the change may hold line breaks and tabs, which the display writes as
//! escapes.

use crate::{
    error::shorten,
    failure::ProposalError,
    settings::Settings,
    text::{has_deceptive, is_deceptive, visible_json},
};
use easylabs_ir::{canonical_bytes, check_identifier, check_relative_path, fingerprint};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// The version of the proposal format.
pub const PROPOSAL_FORMAT: u32 = 1;

/// How many hex digits an id has.
const ID_DIGITS: usize = 32;

/// A file a draft refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalTarget {
    /// The file, inside the project and written with `/`. It may not exist yet.
    pub path: String,
    /// The SHA-256 the file had when the agent read it, if known. If the file differs
    /// now, the proposal is refused as stale.
    pub expected_sha256: Option<String>,
}

/// What a command of the level propose returns; the server turns it into a [`Proposal`].
#[derive(Debug, Clone, PartialEq)]
pub struct ProposalDraft {
    /// One sentence on what should change.
    pub summary: String,
    /// The files the change refers to; at least one.
    pub targets: Vec<ProposalTarget>,
    /// The change, as data a person and a program can check.
    pub change: Value,
}

/// A file a proposal refers to, with the state it had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseFile {
    /// The file, inside the project and written with `/`.
    pub path: String,
    /// Its SHA-256 when the proposal was made, or `None` if it did not exist.
    pub sha256: Option<String>,
}

/// The content of a proposal file, as it is read and written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) format: u32,
    pub(crate) id: String,
    pub(crate) created_at: String,
    pub(crate) tool: String,
    pub(crate) summary: String,
    pub(crate) base: Vec<BaseFile>,
    pub(crate) change: Value,
}

/// A proposal that passed every rule of the format.
///
/// It cannot be changed once it is made: its parts are read through methods, and only this
/// crate makes one, from a file it checked or a draft it stored. A change to the file makes
/// another proposal with another [`Proposal::sha256`].
///
/// ```compile_fail
/// fn change(proposal: &mut easylabs_mcp::Proposal) {
///     proposal.change = serde_json::Value::Null;
/// }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    record: Record,
    canonical: Vec<u8>,
    sha256: String,
}

impl Proposal {
    /// Checks `record` against every rule of the format.
    pub(crate) fn from_record(record: Record, settings: &Settings) -> Result<Self, ProposalError> {
        check_record(&record, settings)?;
        let value = serde_json::to_value(&record).map_err(|error| invalid(error.to_string()))?;
        let canonical = canonical_bytes(&value);
        let sha256 = fingerprint(&canonical);
        Ok(Self {
            record,
            canonical,
            sha256,
        })
    }

    /// The id: 32 lower-case hex digits.
    pub fn id(&self) -> &str {
        &self.record.id
    }

    /// When it was first made, as the program gave the time.
    pub fn created_at(&self) -> &str {
        &self.record.created_at
    }

    /// The command that made it.
    pub fn tool(&self) -> &str {
        &self.record.tool
    }

    /// One sentence on what should change, as the command wrote it. It is not checked
    /// against the change: what would be applied is [`Proposal::change`].
    pub fn summary(&self) -> &str {
        &self.record.summary
    }

    /// The files it refers to, with the state they had.
    pub fn base(&self) -> &[BaseFile] {
        &self.record.base
    }

    /// The change, as data: what would be applied.
    pub fn change(&self) -> &Value {
        &self.record.change
    }

    /// The bytes of the proposal file: the canonical JSON of the whole proposal.
    pub fn canonical(&self) -> &[u8] {
        &self.canonical
    }

    /// The SHA-256 of [`Proposal::canonical`], as 64 lower-case hex digits. A person
    /// confirms a proposal by this value ([`crate::confirm_proposal`]).
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The text to show a person: [`Proposal::canonical`] with every character that could
    /// deceive the display written as a JSON escape. It is JSON with the same value, so it
    /// reads back to exactly the bytes of [`Proposal::canonical`] and to the same
    /// [`Proposal::sha256`]. Since a checked proposal holds no such character, the text
    /// is the canonical form itself.
    pub fn display(&self) -> String {
        visible_json(&String::from_utf8_lossy(&self.canonical))
    }
}

/// Whether a proposal still fits the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalStatus {
    /// Every file it refers to is in the state it refers to.
    Current,
    /// These files have changed since; the proposal is out of date.
    Stale {
        /// The changed files.
        changed: Vec<String>,
    },
}

/// Where a proposal in the proposal folder comes from, as far as it is known.
///
/// The proposal folder lies inside the project and travels with it, so a proposal in it is
/// not yet one of an agent of this person: whoever made the project may have put it there.
/// Accepting it takes the same confirmation either way, but the person should know whose
/// change they look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalOrigin {
    /// The audit log of the program says that an agent stored it
    /// ([`crate::recorded_proposals`]).
    Recorded,
    /// The audit log of the program does not know it: it came with the project folder, or
    /// the entry is lost.
    NotRecorded,
}

impl ProposalOrigin {
    /// The origin of the proposal `id`, where `recorded` are the ids of the proposals the
    /// audit log knows ([`crate::recorded_proposals`]).
    ///
    /// The id stands for the change and the state of its files. A proposal from elsewhere
    /// with the id of a recorded one asks for exactly the same change.
    pub fn of(id: &str, recorded: &BTreeSet<String>) -> Self {
        if recorded.contains(id) {
            Self::Recorded
        } else {
            Self::NotRecorded
        }
    }
}

/// One entry of [`crate::list_proposals`].
#[derive(Debug, Clone, PartialEq)]
pub struct ListedProposal {
    /// The id, taken from the file name.
    pub id: String,
    /// Whether an agent of this person made it, as far as the audit log knows.
    pub origin: ProposalOrigin,
    /// The proposal, or why the file was refused.
    pub proposal: Result<Proposal, ProposalError>,
}

/// The answer of [`crate::list_proposals`].
#[derive(Debug, Clone, PartialEq)]
pub struct ProposalListing {
    /// The proposals, ordered by id, at most as many as the listing limit.
    pub entries: Vec<ListedProposal>,
    /// Whether there are more proposals after these.
    pub more: bool,
    /// The cursor for the next page: the id to pass as `after`, if there are more.
    pub next: Option<String>,
    /// Whether every proposal of the folder was looked at. A folder that holds more than
    /// [`crate::Limits::max_stored_proposals`] proposals, or more than
    /// [`crate::MOST_FOLDER_ENTRIES`] entries of any kind, is looked at only so far.
    pub complete: bool,
}

pub(crate) fn invalid(reason: impl Into<String>) -> ProposalError {
    ProposalError::Invalid {
        reason: reason.into(),
    }
}

pub(crate) fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The id of the proposal whose file is called `name`; none for any other file.
pub(crate) fn proposal_named(name: &str) -> Option<&str> {
    name.strip_suffix(".json").filter(|id| is_id(id))
}

pub(crate) fn is_id(text: &str) -> bool {
    text.len() == ID_DIGITS
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The id `record` has to carry: it depends on everything but the id and the time.
pub(crate) fn expected_id(record: &Record) -> Result<String, ProposalError> {
    let mut value = serde_json::to_value(record).map_err(|error| invalid(error.to_string()))?;
    if let Some(object) = value.as_object_mut() {
        object.remove("id");
        object.remove("created_at");
    }
    let mut id = fingerprint(&canonical_bytes(&value));
    id.truncate(ID_DIGITS);
    Ok(id)
}

/// Whether a string or a key in `value` holds a deceptive character other than a line
/// break or a tab.
fn change_deceives(value: &Value) -> bool {
    let deceives = |text: &str| {
        text.chars()
            .any(|character| is_deceptive(character) && character != '\n' && character != '\t')
    };
    match value {
        Value::String(text) => deceives(text),
        Value::Array(items) => items.iter().any(change_deceives),
        Value::Object(entries) => entries
            .iter()
            .any(|(key, item)| deceives(key) || change_deceives(item)),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

/// Checks every rule of the format.
fn check_record(record: &Record, settings: &Settings) -> Result<(), ProposalError> {
    const DECEIVES: &str = "a character that changes or hides how text is shown";
    if record.format != PROPOSAL_FORMAT {
        return Err(invalid(format!("format {} is not known", record.format)));
    }
    if record.created_at.trim().is_empty() || has_deceptive(&record.created_at) {
        return Err(invalid(format!("the time is empty or holds {DECEIVES}")));
    }
    check_identifier(&record.tool, usize::MAX)
        .map_err(|fault| invalid(format!("the tool is not an identifier: {fault}")))?;
    if has_deceptive(&record.tool) {
        return Err(invalid(format!("the tool holds {DECEIVES}")));
    }
    if record.summary.trim().is_empty() || has_deceptive(&record.summary) {
        return Err(invalid(format!("the summary is empty or holds {DECEIVES}")));
    }
    let limit = settings.limits.max_proposal_targets;
    if record.base.is_empty() || record.base.len() > limit {
        return Err(invalid(format!(
            "it refers to {} files, it has to refer to 1 to {limit}",
            record.base.len()
        )));
    }
    let mut seen = BTreeSet::new();
    for file in &record.base {
        check_relative_path(&file.path, settings.limits.max_path_bytes)?;
        if has_deceptive(&file.path) {
            return Err(invalid(format!("a path holds {DECEIVES}")));
        }
        if !seen.insert(file.path.as_str()) {
            return Err(invalid(format!(
                "\"{}\" is listed twice",
                shorten(&file.path)
            )));
        }
        if file.sha256.as_deref().is_some_and(|sha| !is_sha256(sha)) {
            return Err(invalid("a SHA-256 is not 64 lower-case hex digits"));
        }
    }
    if change_deceives(&record.change) {
        return Err(invalid(format!("the change holds {DECEIVES}")));
    }
    if !is_id(&record.id) || record.id != expected_id(record)? {
        return Err(invalid("the id does not match the content"));
    }
    Ok(())
}
