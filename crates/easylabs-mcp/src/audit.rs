//! The audit log: one entry per tool call, without the content of the call.

use easylabs_api::ArgumentKind;
use easylabs_ir::LeftOver;
use std::collections::BTreeSet;

/// Where the server takes the time of an entry from. The program provides it, so that the
/// crate reads no clock of its own.
pub trait Clock {
    /// The current time, as text the window can show (for example RFC 3339).
    fn now(&self) -> String;
}

impl<F: Fn() -> String> Clock for F {
    fn now(&self) -> String {
        self()
    }
}

/// One argument of a call as the audit log records it: its name, kind and size, never its
/// value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditArgument {
    /// The name of the argument.
    pub name: String,
    /// Its kind.
    pub kind: ArgumentKind,
    /// The size of the value in the message, in bytes of JSON.
    pub bytes: usize,
}

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditOutcome {
    /// The tool ran and returned its result.
    Success,
    /// The tool ran or its arguments were checked, and it failed (`isError`).
    Failed {
        /// The code of the error.
        code: &'static str,
    },
    /// The call was refused before any tool ran (unknown tool, a limit, invalid
    /// parameters).
    Refused {
        /// The code of the error.
        code: &'static str,
    },
}

/// Whether the answer to a call reached the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// [`crate::Server::handle_message`] returned the answer to its caller; whether it
    /// reached the client is up to the caller.
    Returned,
    /// [`crate::Server::serve`] wrote the answer and flushed the output.
    Written,
    /// [`crate::Server::serve`] could not write the answer: the client did not get it,
    /// although the call may have stored a proposal ([`AuditEntry::stored`]).
    ///
    /// An entry handed to an [`AuditKeeper`] is handed over before its answer is written,
    /// so that whatever a client was told is on record; it says [`Delivery::Returned`].
    NotWritten,
}

/// One tool call.
///
/// Recorded are the calls that reach the tool handling of the server: from the first
/// `tools/call` after `initialize` on. A `tools/call` that is refused before (the session
/// is not initialized, the message is not a valid request, the message limit is reached)
/// is no entry, and so is one refused because the audit log is full (`EL-MCP-115`), which
/// [`crate::Server::unrecorded_calls`] counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    /// When the call came, from the [`Clock`] of the program.
    pub time: String,
    /// The tool, if it is one the server offers; a name the server does not offer is not
    /// recorded, since it is text from the client.
    pub tool: Option<String>,
    /// The arguments the tool has and the call gave; names of other arguments are text
    /// from the client and are not recorded.
    pub arguments: Vec<AuditArgument>,
    /// The size of the answer, in bytes.
    pub result_bytes: usize,
    /// How the call ended, as the client was told.
    pub outcome: AuditOutcome,
    /// The id of the proposal the call stored, or found stored already, if any. It is
    /// recorded on its own, apart from the outcome and the delivery: a proposal is stored
    /// exactly when the outcome is [`AuditOutcome::Success`], and the answer that says so
    /// may still fail to reach the client.
    pub stored: Option<String>,
    /// The temporary file of the proposal, if it could not be removed once the proposal was
    /// stored, named by its path inside the project. The proposal is whole all the same;
    /// [`easylabs_ir::remove_left_over`] removes the file later. Usually `None`.
    pub left_over: Option<LeftOver>,
    /// Whether the answer reached the output.
    pub delivery: Delivery,
}

/// Keeps the audit log of a session while it runs, outside of the project folder
/// ([`crate::Server::keep_audit_with`]): a session may end with its process, and what only
/// the server held is then gone.
pub trait AuditKeeper {
    /// Keeps `entries`, oldest first, the calls of the client that calls itself `client` in
    /// `initialize`. The name is text from the client: shortened, with every character that
    /// deceives a display written as an escape, and nothing but a claim.
    ///
    /// `true` says that all of them are kept; the server then drops them. With `false` it
    /// holds them and offers them again with the next call, until its log is full
    /// ([`crate::Limits::max_audit_entries`]) and it refuses further calls.
    fn keep(&mut self, client: Option<&str>, entries: &[AuditEntry]) -> bool;
}

impl<F: FnMut(Option<&str>, &[AuditEntry]) -> bool> AuditKeeper for F {
    fn keep(&mut self, client: Option<&str>, entries: &[AuditEntry]) -> bool {
        self(client, entries)
    }
}

/// The ids of the proposals the calls in `entries` stored ([`AuditEntry::stored`]): what
/// tells the proposals of the agents of this person from others in the proposal folder
/// ([`crate::ProposalOrigin`]).
///
/// A server knows only the entries of its own session. The program keeps the entries of
/// every session of the project ([`AuditKeeper`]), outside of the project folder, and passes
/// all of them.
pub fn recorded_proposals<'a>(
    entries: impl IntoIterator<Item = &'a AuditEntry>,
) -> BTreeSet<String> {
    entries
        .into_iter()
        .filter_map(|entry| entry.stored.clone())
        .collect()
}

impl AuditEntry {
    /// Whether the call succeeded.
    pub fn succeeded(&self) -> bool {
        self.outcome == AuditOutcome::Success
    }
}
