//! The tool calls of a session: running a tool, storing its proposal and recording the
//! call in the audit log.

use super::Server;
use crate::{
    answer::{Answer, build},
    audit::{AuditArgument, AuditEntry, AuditOutcome, Delivery},
    call::{Ran, call_params, run_tool, tool_failure, tool_success},
    error::{ProtocolError, shorten},
    failure::ToolError,
    store::{Prepared, commit, receipt},
    tools::{ToolHandler, offered_tool},
};
use easylabs_ir::LeftOver;
use serde_json::{Map, Value};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// What the audit log will record of a tool call once its answer is written.
pub(super) struct PendingAudit {
    time: String,
    tool: Option<String>,
    arguments: Vec<AuditArgument>,
    outcome: AuditOutcome,
    stored: Option<String>,
    left_over: Option<LeftOver>,
}

impl<H: ToolHandler> Server<H> {
    pub(super) fn call(&mut self, id: Value, params: Option<Map<String, Value>>) -> Vec<u8> {
        // A call that cannot be recorded is not handled at all.
        let room = self.settings.limits.max_audit_entries;
        if self.audit.len() >= room {
            self.unrecorded = self.unrecorded.saturating_add(1);
            return self.encode(id, Err(ProtocolError::AuditFull { limit: room }), None);
        }
        let mut audit = PendingAudit {
            time: self.clock.now(),
            tool: None,
            arguments: Vec::new(),
            outcome: AuditOutcome::Success,
            stored: None,
            left_over: None,
        };
        let refused = |audit: &mut PendingAudit, error: &ProtocolError| {
            audit.outcome = AuditOutcome::Refused { code: error.code() };
        };
        self.calls = self.calls.saturating_add(1);
        if self.calls > self.settings.limits.max_tool_calls {
            let error = ProtocolError::CallLimit {
                limit: self.settings.limits.max_tool_calls,
            };
            refused(&mut audit, &error);
            return self.encode(id, Err(error), Some(audit));
        }
        let (name, arguments) = match call_params(params) {
            Ok(found) => found,
            Err(error) => {
                refused(&mut audit, &error);
                return self.encode(id, Err(error), Some(audit));
            }
        };
        let Some((spec, handler)) = offered_tool(&self.registry, &self.settings, &name) else {
            let error = ProtocolError::UnknownTool {
                name: shorten(&name),
            };
            refused(&mut audit, &error);
            return self.encode(id, Err(error), Some(audit));
        };
        audit.tool = Some(spec.id.clone());
        if let Some(Value::Object(given)) = &arguments {
            audit.arguments = spec
                .arguments
                .iter()
                .filter_map(|argument| {
                    given.get(&argument.name).map(|value| AuditArgument {
                        name: argument.name.clone(),
                        kind: argument.kind,
                        bytes: value.to_string().len(),
                    })
                })
                .collect();
        }
        // A command that panics fails this call alone: nothing is stored while it runs, and
        // nothing of the server is changed, so the session goes on.
        let ran = catch_unwind(AssertUnwindSafe(|| {
            run_tool(
                spec,
                handler,
                arguments.as_ref(),
                &self.project,
                &self.settings,
                &audit.time,
            )
        }))
        .unwrap_or_else(|_| {
            Err(ToolError::Panicked {
                tool: spec.id.clone(),
            })
        });
        match ran {
            Ok(Ran::Report(report)) => {
                let result = tool_success(Map::new(), report);
                self.encode(id, Ok(result), Some(audit))
            }
            Ok(Ran::Proposal(prepared)) => self.store(id, &prepared, audit),
            Err(error) => self.fail(id, &error, audit),
        }
    }

    /// Stores a prepared proposal and answers with its receipt.
    ///
    /// The answer is built first. Only if it fits is the proposal written, so that a client
    /// told of a failure never leaves a proposal behind; if writing fails, the answer is
    /// that failure and nothing was stored.
    fn store(&mut self, id: Value, prepared: &Prepared, mut audit: PendingAudit) -> Vec<u8> {
        let (said, data) = receipt(&prepared.proposal);
        let result = tool_success(said, data);
        let answer = build(&id, Ok(result), self.settings.limits.max_response_bytes);
        if !answer.as_built {
            return self.record(answer, audit);
        }
        match commit(&self.project, &self.settings, prepared) {
            Ok(left_over) => {
                audit.stored = Some(prepared.proposal.id().to_owned());
                audit.left_over = left_over;
                self.record(answer, audit)
            }
            // A temporary file of the write that stays is named in the audit, also when the
            // proposal was not stored.
            Err(unstored) => {
                audit.left_over = unstored.left_over.map(|left| *left);
                self.fail(id, &ToolError::Proposal(*unstored.error), audit)
            }
        }
    }

    /// Answers with a failed tool call.
    fn fail(&mut self, id: Value, error: &ToolError, mut audit: PendingAudit) -> Vec<u8> {
        audit.outcome = AuditOutcome::Failed { code: error.code() };
        self.encode(id, Ok(tool_failure(error)), Some(audit))
    }

    /// Records `audit` for `answer` and returns the bytes of the answer. An answer that was
    /// replaced because it was too large is recorded as failed with its code.
    pub(super) fn record(&mut self, answer: Answer, audit: PendingAudit) -> Vec<u8> {
        let outcome = if answer.as_built {
            audit.outcome
        } else {
            AuditOutcome::Failed {
                code: ProtocolError::ResponseTooLarge { limit: 0 }.code(),
            }
        };
        self.recorded = Some(self.audit.len());
        self.audit.push(AuditEntry {
            time: audit.time,
            tool: audit.tool,
            arguments: audit.arguments,
            result_bytes: answer.produced,
            outcome,
            stored: audit.stored,
            left_over: audit.left_over,
            delivery: Delivery::Returned,
        });
        answer.bytes
    }
}
