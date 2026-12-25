//! The server: one session over a reader and a writer.

mod calls;
mod watch;

pub use watch::{Deadlines, Overdue};

use crate::{
    answer::{build, initialize_result},
    audit::{AuditEntry, AuditKeeper, Clock, Delivery},
    call::{invalid_params, only_members},
    error::{ProtocolError, SessionStep, SetupError, TransportError, shorten},
    framing::{Line, read_line},
    project::Project,
    rpc::{Incoming, Refusal, decode},
    settings::Settings,
    tools::{ToolHandler, offered_specs, tool_entry},
};
use calls::PendingAudit;
use easylabs_api::{CommandRegistry, CommandSpec};
use serde_json::{Map, Value, json};
use std::{
    io::{BufRead, Write},
    path::Path,
};
use watch::Watch;

/// The MCP versions the server speaks, the preferred one first. A client that asks for
/// another version gets the first one and decides whether to go on.
pub const PROTOCOL_VERSIONS: [&str; 2] = ["2025-11-25", "2025-06-18"];

/// Why a session ended without a transport error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    /// The input was closed.
    InputClosed,
    /// The client sent more messages than [`crate::Limits::max_messages`] allows.
    MessageLimit,
}

/// An MCP server for one project folder and one session.
///
/// It offers the commands of the levels read and propose of its registry as tools, for an
/// agent that may not execute. One server serves one session: the counts of messages and
/// tool calls are never reset.
pub struct Server<H> {
    registry: CommandRegistry<H>,
    project: Project,
    settings: Settings,
    clock: Box<dyn Clock>,
    audit: Vec<AuditEntry>,
    version: Option<&'static str>,
    messages: u64,
    calls: u64,
    /// Tool calls refused without an entry because the audit log was full.
    unrecorded: u64,
    ended: bool,
    /// The audit entry of the message in hand, for [`Server::serve`] to note its delivery.
    recorded: Option<usize>,
    /// What the client calls itself, from `initialize`, shortened.
    client: Option<String>,
    /// Where the audit log goes while the session runs.
    keeper: Option<Box<dyn AuditKeeper>>,
}

impl<H> std::fmt::Debug for Server<H> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Server")
            .field("project", &self.project)
            .field("version", &self.version)
            .field("messages", &self.messages)
            .field("calls", &self.calls)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

impl<H: ToolHandler> Server<H> {
    /// A server for the commands in `registry` and the project folder `project_root`.
    ///
    /// The settings are checked ([`Settings::check`]) and the folder is opened
    /// ([`Project::open`]).
    pub fn new(
        registry: CommandRegistry<H>,
        project_root: &Path,
        settings: Settings,
        clock: Box<dyn Clock>,
    ) -> Result<Self, SetupError> {
        settings.check()?;
        let project = Project::open(project_root, &settings)?;
        Ok(Self {
            registry,
            project,
            settings,
            clock,
            audit: Vec::new(),
            version: None,
            messages: 0,
            calls: 0,
            unrecorded: 0,
            ended: false,
            recorded: None,
            client: None,
            keeper: None,
        })
    }

    /// Hands every entry of the audit log to `keeper` as soon as its call is handled, before
    /// the answer is written: what a client was told is then on record, also when the
    /// process ends in the next moment.
    pub fn keep_audit_with(&mut self, keeper: impl AuditKeeper + 'static) {
        self.keeper = Some(Box::new(keeper));
    }

    /// What the client calls itself, once it was initialized: a claim of the client,
    /// shortened, with every character that deceives a display written as an escape.
    pub fn client(&self) -> Option<&str> {
        self.client.as_deref()
    }

    /// Offers the audit log to the keeper, if there is one, and drops what it kept.
    fn hand_over(&mut self) {
        if let Some(keeper) = &mut self.keeper
            && !self.audit.is_empty()
            && keeper.keep(self.client.as_deref(), &self.audit)
        {
            self.audit.clear();
        }
    }

    /// The descriptions of the tools an agent is offered, ordered by name: the commands of
    /// the levels read and propose whose revealed kinds are all released.
    pub fn tools(&self) -> Vec<&CommandSpec> {
        offered_specs(&self.registry, &self.settings)
    }

    /// The project folder.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// The settings.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The audit log of this session, one entry per tool call, oldest first. It holds at
    /// most [`crate::Limits::max_audit_entries`] entries; while it is full, every tool call
    /// is refused with `EL-MCP-115` and only counted ([`Server::unrecorded_calls`]).
    pub fn audit(&self) -> &[AuditEntry] {
        &self.audit
    }

    /// Takes the entries of the audit log out of the server, oldest first, and leaves it
    /// empty, so that the program can keep them where it keeps its records.
    pub fn take_audit(&mut self) -> Vec<AuditEntry> {
        std::mem::take(&mut self.audit)
    }

    /// How many tool calls were refused without an entry because the audit log was full
    /// ([`crate::Limits::max_audit_entries`]).
    pub fn unrecorded_calls(&self) -> u64 {
        self.unrecorded
    }

    /// The version agreed in `initialize`, or `None` before.
    pub fn protocol_version(&self) -> Option<&'static str> {
        self.version
    }

    /// Whether the session has ended because of the message limit.
    pub fn has_ended(&self) -> bool {
        self.ended
    }

    /// Serves the session: reads one message per line from `input` and writes one answer
    /// per line to `output`, until the input is closed or the message limit is reached.
    ///
    /// Only a failing reader or writer is an error; every bad message gets an answer. There
    /// is no time limit: a client that sends half a line, a reader of the output that reads
    /// nothing and a command that does not return keep the session waiting. With an
    /// untrusted client, use [`Server::serve_within`].
    pub fn serve(
        &mut self,
        input: impl BufRead,
        output: impl Write,
    ) -> Result<SessionEnd, TransportError> {
        self.serve_steps(input, output, &|_| Ok(()))
    }

    /// Serves the session as [`Server::serve`] does, under `deadlines`: waiting for a
    /// message, handling it and writing its answer each have a deadline of their own.
    ///
    /// A watchdog in a thread of its own looks at the step the session is in. When a step
    /// takes longer than its deadline, it calls `on_overdue` once, from its own thread, while
    /// the session may still be blocked in that step. A step blocked in reading, in writing
    /// or in a command cannot be stopped from within the process, so `on_overdue` is where
    /// the program ends the session: as a rule it ends the process the server runs in (for
    /// example with [`std::process::exit`]), which closes the input and the output, or it
    /// closes what the session is blocked on. Once a step was overdue, the session handles
    /// no further message: when the blocked step returns, this function returns
    /// [`TransportError::Overdue`].
    ///
    /// This function returns only after the watchdog has finished, so `on_overdue` should
    /// return soon or end the process.
    pub fn serve_within(
        &mut self,
        input: impl BufRead,
        output: impl Write,
        deadlines: Deadlines,
        on_overdue: impl FnOnce(Overdue) + Send,
    ) -> Result<SessionEnd, TransportError> {
        let watch = Watch::new();
        std::thread::scope(|scope| {
            scope.spawn(|| watch.guard(deadlines, on_overdue));
            let enter = |step: SessionStep| {
                watch
                    .enter(step)
                    .map_err(|overdue| TransportError::Overdue {
                        step: overdue.step,
                        limit: overdue.limit,
                        after: None,
                    })
            };
            let served = self.serve_steps(input, output, &enter);
            watch.finish();
            // A step that failed after it was overdue failed because of the stop: the
            // stop is reported, with what the step reported.
            match (served, watch.overdue()) {
                (Err(error), Some(overdue)) if !matches!(error, TransportError::Overdue { .. }) => {
                    Err(TransportError::Overdue {
                        step: overdue.step,
                        limit: overdue.limit,
                        after: Some(error.to_string()),
                    })
                }
                (served, _) => served,
            }
        })
    }

    /// The loop of [`Server::serve`]: `enter` is told of every step before it begins, and
    /// an error of it ends the session.
    fn serve_steps(
        &mut self,
        mut input: impl BufRead,
        mut output: impl Write,
        enter: &dyn Fn(SessionStep) -> Result<(), TransportError>,
    ) -> Result<SessionEnd, TransportError> {
        loop {
            if self.ended {
                return Ok(SessionEnd::MessageLimit);
            }
            enter(SessionStep::Waiting)?;
            let line =
                read_line(&mut input, self.settings.limits.max_line_bytes).map_err(|error| {
                    TransportError::Read {
                        detail: error.to_string(),
                    }
                });
            // A read that failed after its deadline passed is reported with the stop.
            enter(SessionStep::Handling).map_err(|stop| match (stop, &line) {
                (TransportError::Overdue { step, limit, .. }, Err(failed)) => {
                    TransportError::Overdue {
                        step,
                        limit,
                        after: Some(failed.to_string()),
                    }
                }
                (stop, _) => stop,
            })?;
            let answer = match line? {
                Line::End => return Ok(SessionEnd::InputClosed),
                Line::TooLong => self.message(&[], true),
                Line::Complete(bytes) => self.handle_message(&bytes),
            };
            let entry = self.recorded.take();
            self.hand_over();
            if let Some(mut answer) = answer {
                enter(SessionStep::Writing)?;
                answer.push(b'\n');
                let written = output.write_all(&answer).and_then(|()| output.flush());
                if let Some(entry) = entry.and_then(|index| self.audit.get_mut(index)) {
                    entry.delivery = if written.is_ok() {
                        Delivery::Written
                    } else {
                        Delivery::NotWritten
                    };
                }
                written.map_err(|error| TransportError::Write {
                    detail: error.to_string(),
                })?;
            }
        }
    }

    /// Handles one message, a line without its line break, and returns the answer, if
    /// any, without a line break. Notifications, answers from the client and blank lines
    /// get none, and nothing gets one after the session has ended.
    ///
    /// The first message past [`crate::Limits::max_messages`] ends the session. It is
    /// answered only if it carries an id that can be read (a request, or a refused message
    /// with an id), with the error `EL-MCP-112` under that id; a notification, an answer
    /// of the client, a blank line or a line without a readable id gets no answer.
    pub fn handle_message(&mut self, line: &[u8]) -> Option<Vec<u8>> {
        let too_long = line.len() > self.settings.limits.max_line_bytes;
        self.message(line, too_long)
    }

    /// Counts and answers one message; `too_long` marks a line over the line limit, whose
    /// bytes were not kept.
    fn message(&mut self, line: &[u8], too_long: bool) -> Option<Vec<u8>> {
        self.recorded = None;
        if self.ended {
            return None;
        }
        self.messages = self.messages.saturating_add(1);
        let past_limit = self.messages > self.settings.limits.max_messages;
        if past_limit {
            self.ended = true;
        }
        if !too_long && line.iter().all(u8::is_ascii_whitespace) {
            return None;
        }
        let decoded = if too_long {
            Err(Refusal {
                id: Value::Null,
                error: ProtocolError::LineTooLong {
                    limit: self.settings.limits.max_line_bytes,
                },
            })
        } else {
            decode(line, &self.settings.limits)
        };
        if past_limit {
            return self.limit_answer(decoded);
        }
        match decoded {
            Err(refusal) => Some(self.encode(refusal.id, Err(refusal.error), None)),
            Ok(Incoming::Response | Incoming::Notification { .. }) => None,
            Ok(Incoming::Request { id, method, params }) => Some(self.request(id, &method, params)),
        }
    }

    /// The answer to the message past the limit: an error under its id, if it has a
    /// readable one, and nothing otherwise.
    fn limit_answer(&mut self, decoded: Result<Incoming, Refusal>) -> Option<Vec<u8>> {
        let id = match decoded {
            Ok(Incoming::Request { id, .. }) => id,
            Err(refusal) if !refusal.id.is_null() => refusal.id,
            Err(_) | Ok(Incoming::Response | Incoming::Notification { .. }) => return None,
        };
        let error = ProtocolError::MessageLimit {
            limit: self.settings.limits.max_messages,
        };
        Some(self.encode(id, Err(error), None))
    }

    fn request(&mut self, id: Value, method: &str, params: Option<Map<String, Value>>) -> Vec<u8> {
        let initialized = self.version.is_some();
        match method {
            "ping" => self.encode(id, Ok(json!({})), None),
            "initialize" => match self.initialize(params) {
                Ok((result, version, client)) => {
                    let answer = build(&id, Ok(result), self.settings.limits.max_response_bytes);
                    // The session begins only with an answer that says so.
                    if answer.as_built {
                        self.version = Some(version);
                        self.client = Some(client);
                    }
                    answer.bytes
                }
                Err(error) => self.encode(id, Err(error), None),
            },
            "tools/list" | "tools/call" if !initialized => {
                self.encode(id, Err(ProtocolError::NotInitialized), None)
            }
            "tools/list" => {
                let result = self.list(params);
                self.encode(id, result, None)
            }
            "tools/call" => self.call(id, params),
            other => self.encode(
                id,
                Err(ProtocolError::UnknownMethod {
                    method: shorten(other),
                }),
                None,
            ),
        }
    }

    /// The result of `initialize`, the version it agrees on and the name of the client;
    /// both are taken over by the caller once the answer goes out as it was built.
    fn initialize(
        &self,
        params: Option<Map<String, Value>>,
    ) -> Result<(Value, &'static str, String), ProtocolError> {
        if self.version.is_some() {
            return Err(ProtocolError::AlreadyInitialized);
        }
        let params = params.ok_or_else(|| invalid_params("initialize needs parameters"))?;
        let asked = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid_params("\"protocolVersion\" has to be a string"))?;
        // Both are required by the specification (2025-06-18 and 2025-11-25).
        if !params.get("capabilities").is_some_and(Value::is_object) {
            return Err(invalid_params("\"capabilities\" has to be an object"));
        }
        let client = params.get("clientInfo").and_then(Value::as_object);
        let text = |member: &str| client.and_then(|client| client.get(member)?.as_str());
        let (Some(name), Some(_)) = (text("name"), text("version")) else {
            return Err(invalid_params(
                "\"clientInfo\" has to be an object with the texts \"name\" and \"version\"",
            ));
        };
        let version = PROTOCOL_VERSIONS
            .iter()
            .copied()
            .find(|known| *known == asked)
            .unwrap_or(PROTOCOL_VERSIONS[0]);
        Ok((
            initialize_result(&self.settings, version),
            version,
            shorten(name),
        ))
    }

    fn list(&self, params: Option<Map<String, Value>>) -> Result<Value, ProtocolError> {
        if let Some(params) = &params {
            if params.contains_key("cursor") {
                return Err(invalid_params(
                    "there is only one page; a cursor is not known",
                ));
            }
            only_members(params, &["_meta"])?;
        }
        let tools: Vec<Value> = self.tools().into_iter().map(tool_entry).collect();
        Ok(json!({"tools": tools}))
    }

    /// The answer with `id`, within the answer limit, and records `audit`.
    fn encode(
        &mut self,
        id: Value,
        result: Result<Value, ProtocolError>,
        audit: Option<PendingAudit>,
    ) -> Vec<u8> {
        let answer = build(&id, result, self.settings.limits.max_response_bytes);
        match audit {
            Some(audit) => self.record(answer, audit),
            None => answer.bytes,
        }
    }
}
