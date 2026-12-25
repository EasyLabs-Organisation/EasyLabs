//! What a person decided about agents, and what agents did: which projects are open to them,
//! which kinds of content they may see there, and every call they made.
//!
//! Both are kept in the settings folder of the user, never in a project folder: a project
//! that comes from elsewhere can neither open itself to agents nor claim that a proposal in
//! it was made by an agent of this person.
//!
//! - `agents.json` holds the projects that are open to agents.
//! - `agents/<name>.json` holds, for one project folder, the last calls and the proposals
//!   its agents stored. The name is made from the path of the folder.
//!
//! Every change is a read, change and write under the lock of the settings, so two servers
//! for the same project do not lose each other's entries. Reading takes no lock: a file is
//! always replaced as a whole.

use super::{AgentError, AgentRelease};
use crate::{CoreError, text::clean_text, trust_store::TrustStore};
use easylabs_ir::{
    MAX_JSON_BYTES, SCHEMA_VERSION, WriteOptions, fingerprint, is_missing, read_bounded,
    write_atomic,
};
use easylabs_mcp::{AuditEntry, AuditOutcome};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// The file of the projects that are open to agents.
const ACCESS_FILE: &str = "agents.json";
/// The folder of the records, one file per project.
const RECORDS_FOLDER: &str = "agents";
/// The most calls a record keeps, the last ones.
const MOST_CALLS: usize = 500;
/// The most proposals a record keeps, the last ones: more than the proposal folder of a
/// project may hold, so a proposal that waits is not forgotten.
const MOST_PROPOSALS: usize = 1_000;
/// The most bytes a record keeps of what a client calls itself.
const MAX_CLIENT_BYTES: usize = 80;
/// How many digits of the checksum of a folder name its record.
const NAME_DIGITS: usize = 32;

/// A project that is open to agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenProject {
    folder: PathBuf,
    /// What agents may see beyond descriptions and figures.
    released: BTreeSet<AgentRelease>,
}

/// The content of `agents.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AccessFile {
    schema_version: u32,
    projects: Vec<OpenProject>,
}

/// How a call of an agent ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AgentCallEnd {
    /// It was answered.
    Answered,
    /// It failed or was refused, with this code.
    Refused(String),
}

/// One call an agent made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentCall {
    /// When, in UTC, such as `2026-12-19T15:30:12Z`.
    pub time: String,
    /// What the program of the agent calls itself. It is a claim of that program.
    pub client: Option<String>,
    /// The tool, if it was one there is.
    pub tool: Option<String>,
    /// How it ended.
    pub end: AgentCallEnd,
}

/// A proposal an agent of this person stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredProposal {
    /// Its id.
    pub(super) id: String,
    /// When it was stored.
    pub(super) time: String,
    /// What the program of the agent calls itself.
    pub(super) client: Option<String>,
}

/// The content of the record of one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    schema_version: u32,
    /// The project folder, for whoever looks at the file.
    folder: PathBuf,
    /// The last calls, oldest first.
    pub(super) calls: Vec<AgentCall>,
    /// The proposals that were stored, oldest first.
    pub(super) proposals: Vec<StoredProposal>,
}

impl Record {
    /// Takes `entries` in, the calls of the client that calls itself `client`.
    fn take(&mut self, client: Option<&str>, entries: &[AuditEntry]) {
        let client = client.map(|name| clean_text(name, false, MAX_CLIENT_BYTES));
        for entry in entries {
            if let Some(id) = &entry.stored
                && !self.proposals.iter().any(|known| known.id == *id)
            {
                self.proposals.push(StoredProposal {
                    id: id.clone(),
                    time: entry.time.clone(),
                    client: client.clone(),
                });
            }
            self.calls.push(AgentCall {
                time: entry.time.clone(),
                client: client.clone(),
                tool: entry.tool.clone(),
                end: match entry.outcome {
                    AuditOutcome::Success => AgentCallEnd::Answered,
                    AuditOutcome::Failed { code } | AuditOutcome::Refused { code } => {
                        AgentCallEnd::Refused(code.to_owned())
                    }
                },
            });
        }
        keep_last(&mut self.calls, MOST_CALLS);
        keep_last(&mut self.proposals, MOST_PROPOSALS);
    }
}

/// Drops the first entries of `list` until it holds no more than `most`.
fn keep_last<T>(list: &mut Vec<T>, most: usize) {
    list.drain(..list.len().saturating_sub(most));
}

/// The decisions and records about agents in the settings folder.
#[derive(Debug, Clone)]
pub(super) struct AgentStore {
    folder: PathBuf,
    /// Holds the lock of the settings, which every change of a file in them takes.
    settings: TrustStore,
}

impl AgentStore {
    /// The decisions and records kept in the settings folder `folder`.
    pub(super) fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            settings: TrustStore::new(folder),
        }
    }

    /// What agents may see of `project` (a canonical path) beyond descriptions and figures;
    /// `None` if the project is not open to them.
    pub(super) fn released(
        &self,
        project: &Path,
    ) -> Result<Option<BTreeSet<AgentRelease>>, CoreError> {
        Ok(self
            .access()?
            .projects
            .into_iter()
            .find(|open| open.folder == project)
            .map(|open| open.released))
    }

    /// Opens `project` to agents, who may see `released`; closes it with `None`.
    pub(super) fn set_released(
        &self,
        project: &Path,
        released: Option<BTreeSet<AgentRelease>>,
    ) -> Result<(), CoreError> {
        let _lock = self.settings.lock_for_change()?;
        let mut file = self.access()?;
        file.projects.retain(|open| open.folder != project);
        if let Some(released) = released {
            file.projects.push(OpenProject {
                folder: project.to_owned(),
                released,
            });
        }
        write(&self.folder.join(ACCESS_FILE), &file)
    }

    /// Like [`set_released`](Self::set_released) with `released`, but only while what holds is
    /// still `shown`, what the person decided from. [`AgentError::AccessChanged`] otherwise,
    /// unless `released` is what holds already.
    pub(super) fn change_released(
        &self,
        project: &Path,
        shown: Option<&BTreeSet<AgentRelease>>,
        released: BTreeSet<AgentRelease>,
    ) -> Result<(), CoreError> {
        let _lock = self.settings.lock_for_change()?;
        let mut file = self.access()?;
        let known = file.projects.iter().find(|open| open.folder == project);
        let now = known.map(|open| &open.released);
        if now == Some(&released) {
            return Ok(());
        }
        if now != shown {
            return Err(AgentError::AccessChanged.into());
        }
        file.projects.retain(|open| open.folder != project);
        file.projects.push(OpenProject {
            folder: project.to_owned(),
            released,
        });
        write(&self.folder.join(ACCESS_FILE), &file)
    }

    /// Closes `project` to agents if it is open to them; writes nothing otherwise.
    pub(super) fn close(&self, project: &Path) -> Result<(), CoreError> {
        if self.released(project)?.is_none() {
            return Ok(());
        }
        self.set_released(project, None)
    }

    /// What the agents of this person did in `project`.
    pub(super) fn record(&self, project: &Path) -> Result<Record, CoreError> {
        let path = self.record_path(project);
        let found = read(&path, |record: &Record| record.schema_version)?;
        Ok(found.unwrap_or_else(|| Record {
            schema_version: SCHEMA_VERSION,
            folder: project.to_owned(),
            calls: Vec::new(),
            proposals: Vec::new(),
        }))
    }

    /// Adds `entries` to the record of `project`, the calls of the client that calls itself
    /// `client`.
    pub(super) fn keep(
        &self,
        project: &Path,
        client: Option<&str>,
        entries: &[AuditEntry],
    ) -> Result<(), CoreError> {
        let _lock = self.settings.lock_for_change()?;
        let mut record = self.record(project)?;
        record.take(client, entries);
        let path = self.record_path(project);
        let folder = self.folder.join(RECORDS_FOLDER);
        fs::create_dir_all(&folder)
            .map_err(|error| CoreError::io("creating the folder", &folder, &error))?;
        write(&path, &record)
    }

    fn access(&self) -> Result<AccessFile, CoreError> {
        let path = self.folder.join(ACCESS_FILE);
        let found = read(&path, |file: &AccessFile| file.schema_version)?;
        Ok(found.unwrap_or_else(|| AccessFile {
            schema_version: SCHEMA_VERSION,
            projects: Vec::new(),
        }))
    }

    fn record_path(&self, project: &Path) -> PathBuf {
        let mut name = fingerprint(project.as_os_str().as_encoded_bytes());
        name.truncate(NAME_DIGITS);
        self.folder
            .join(RECORDS_FOLDER)
            .join(format!("{name}.json"))
    }
}

/// The error for the file of the settings at `path`.
fn unusable(path: &Path, detail: String) -> CoreError {
    CoreError::Settings {
        path: path.display().to_string(),
        detail,
    }
}

/// Reads the file at `path`, whose schema version `version` tells; `None` if there is none.
fn read<T: DeserializeOwned>(
    path: &Path,
    version: impl Fn(&T) -> u32,
) -> Result<Option<T>, CoreError> {
    let limit = u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX);
    let bytes = match read_bounded(path, limit) {
        Ok(bytes) => bytes,
        Err(_) if is_missing(path) => return Ok(None),
        Err(error) => return Err(unusable(path, error.to_string())),
    };
    let file: T = crate::protocol::decode_line(&bytes).map_err(|detail| unusable(path, detail))?;
    let found = version(&file);
    if found != SCHEMA_VERSION {
        return Err(unusable(
            path,
            format!("it states schema version {found}, this build reads version {SCHEMA_VERSION}"),
        ));
    }
    Ok(Some(file))
}

/// Replaces the file at `path` with `file`, unless it could then not be read again. The lock
/// of the settings is held by the caller.
fn write<T: Serialize>(path: &Path, file: &T) -> Result<(), CoreError> {
    let mut bytes =
        serde_json::to_vec_pretty(file).map_err(|error| unusable(path, error.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_JSON_BYTES {
        return Err(unusable(
            path,
            format!(
                "it would hold {} bytes, more than the {MAX_JSON_BYTES} bytes it may hold; it \
                 was not changed",
                bytes.len()
            ),
        ));
    }
    write_atomic(path, &bytes, WriteOptions { overwrite: true })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_mcp::Delivery;

    fn entry(time: &str, stored: Option<&str>, outcome: AuditOutcome) -> AuditEntry {
        AuditEntry {
            time: time.to_owned(),
            tool: Some("list_runs".to_owned()),
            arguments: Vec::new(),
            result_bytes: 1,
            outcome,
            stored: stored.map(str::to_owned),
            left_over: None,
            delivery: Delivery::Returned,
        }
    }

    fn empty() -> Record {
        Record {
            schema_version: SCHEMA_VERSION,
            folder: PathBuf::from("lab"),
            calls: Vec::new(),
            proposals: Vec::new(),
        }
    }

    #[test]
    fn a_record_keeps_the_last_calls_and_the_first_sender_of_a_proposal() {
        let mut record = empty();
        let first = entry("1", Some("a"), AuditOutcome::Success);
        record.take(Some("one"), std::slice::from_ref(&first));
        record.take(Some("two"), std::slice::from_ref(&first));
        assert_eq!(record.proposals.len(), 1);
        assert_eq!(record.proposals[0].client.as_deref(), Some("one"));
        let refused = AuditOutcome::Refused { code: "EL-MCP-110" };
        for _ in 0..MOST_CALLS {
            record.take(None, &[entry("2", None, refused)]);
        }
        assert_eq!(record.calls.len(), MOST_CALLS);
        assert_eq!(
            record.calls[0].end,
            AgentCallEnd::Refused("EL-MCP-110".to_owned())
        );
        // A proposal that waits is known although its call is long gone.
        assert_eq!(record.proposals[0].id, "a");
    }

    #[test]
    fn a_full_record_can_still_be_read() {
        let mut record = empty();
        let name = "x".repeat(70);
        for number in 0..MOST_PROPOSALS + MOST_CALLS {
            let id = format!("{number:032}");
            let time = "2026-12-19T15:30:12Z";
            record.take(
                Some(&name),
                &[entry(time, Some(&id), AuditOutcome::Success)],
            );
        }
        assert_eq!(record.proposals.len(), MOST_PROPOSALS);
        let bytes = serde_json::to_vec_pretty(&record).unwrap();
        assert!(bytes.len() < MAX_JSON_BYTES, "{}", bytes.len());
    }
}
