//! The values and actions for errors of a run and of the files of a project.

use super::{FixAction, core_errors, fields::Typed};
use crate::place::node_in_place;
use easylabs_api::EngineError;
use easylabs_ir::{EventError, FormatError, MigrateError};

/// What the learning rate is multiplied by when the loss ran off.
const LEARNING_RATE_FACTOR: f32 = 0.1;

/// Values and actions for an error of the engine.
pub(super) fn engine(error: &EngineError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        EngineError::Plan(error) => core_errors::plan(error),
        EngineError::Recipe { role, source } => core_errors::use_error(source).text("role", role),
        EngineError::DeviceUnavailable { reason, .. } => {
            let typed = typed.text("reason", reason);
            if error.can_fall_back_to_cpu() {
                typed.then(FixAction::UseCpu).then(FixAction::Retry)
            } else {
                typed.then(FixAction::Retry)
            }
        }
        EngineError::Batch { field, reason } => typed.text("field", field).text("reason", reason),
        EngineError::Block { place, source } => {
            let typed = typed.text("place", place).text("source", source);
            match node_in_place(place) {
                Some(node) => typed.then(FixAction::FocusNode(node)),
                None => typed,
            }
        }
        EngineError::NonFiniteLoss { step, loss } => typed
            .text("step", step)
            .text("loss", loss)
            .then(FixAction::LowerLearningRate {
                factor: LEARNING_RATE_FACTOR,
            }),
        EngineError::Checkpoint { path, reason, .. } => {
            typed.text("path", path).text("reason", reason)
        }
        EngineError::Unsupported { what } => typed.text("what", what),
        EngineError::Parameters { reason, .. } => typed.text("reason", reason),
        EngineError::Backend { reason } => typed.text("reason", reason).then(FixAction::Retry),
        // The engine may add kinds of errors later. Until they are given values of their
        // own, they are explained by their code alone: nothing of their message, which may
        // name a place on this machine, is shown.
        _ => typed,
    }
}

/// Values for an error of a file of the project.
pub(super) fn format(error: &FormatError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        FormatError::Read(error) => core_errors::read(error),
        FormatError::Migrate(error) => migrate(error),
        FormatError::Toml { file, detail }
        | FormatError::NotThisFormat { file, detail }
        | FormatError::NotWritable { file, detail } => {
            typed.text("file", file).text("detail", detail)
        }
        FormatError::Invalid {
            file,
            field,
            reason,
        } => typed
            .text("file", file)
            .text("field", field)
            .text("reason", reason),
    }
}

/// Values for a file that cannot be brought to the current version.
fn migrate(error: &MigrateError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        MigrateError::NewerThanProgram { found, supported } => {
            typed.text("found", found).text("supported", supported)
        }
        MigrateError::NoPath { from } => typed.text("from", from),
        MigrateError::VersionNotStated => typed,
        MigrateError::StepFailed { from, detail } => {
            typed.text("from", from).text("detail", detail)
        }
    }
}

/// Values for a damaged event log.
pub(super) fn event(error: &EventError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        EventError::Line { line, detail } => typed.text("line", line).text("detail", detail),
        EventError::OutOfOrder { line, detail } => typed.text("line", line).text("detail", detail),
        EventError::NotFinite { field } => typed.text("field", field),
        EventError::UnsupportedSchemaVersion {
            line,
            found,
            supported,
        } => typed
            .text("line", line)
            .text("found", found)
            .text("supported", supported),
        EventError::Invalid {
            line,
            field,
            reason,
        } => typed
            .text("line", line)
            .text("field", field)
            .text("reason", reason),
        EventError::Read(error) => core_errors::read(error),
    }
}
