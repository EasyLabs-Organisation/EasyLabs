//! The run reports of the architecture lab (`architecture-toy-run-a01`): the loss trace as
//! events, and a summary.

use crate::{
    ImportReport, LegacyError, LegacyLimits, Summary,
    fields::{Object, expect_schema, found, is_sha256, parse_json},
    summarize,
};
use easylabs_ir::{Event, SCHEMA_VERSION};
use serde_json::Value;

/// The format of a run report of the architecture lab.
pub const TOY_RUN_FORMAT: &str = "architecture-toy-run-a01";

const IN_SUMMARY: &str = "an event log has no place for it; the summary keeps it";

/// A run report of the architecture lab, read.
#[derive(Debug, Clone, PartialEq)]
pub struct RunImport {
    /// The events of the run: a start, one step per traced step and the end. Empty when
    /// the learning rate is not known.
    pub events: Vec<Event>,
    /// Every value of the report, for a reader.
    pub summary: Summary,
    /// What was lost, assumed and carried elsewhere.
    pub report: ImportReport,
}

/// Reads the run report `value` of the architecture lab into the events of a run. They are no
/// run of EasyLabs: the report holds no recipe, data or checkpoint.
///
/// The lab traced the first step, every tenth and the last, each as `[step, loss, gradient
/// norm]`; each traced step becomes an [`Event::Step`], between an [`Event::Started`] of
/// the run `run_id` on the processor and an [`Event::Finished`] with the loss of the last
/// step. An event states the learning rate, which the report does not: it is taken from
/// `architecture`, the bytes of the `studio-architecture-a01` file the lab wrote beside the
/// report, and only if that file is provably the one the run used: its SHA-256 checksum has
/// to be the `architecture_sha256` the report records, its `training.steps` the `steps` of
/// the report, and `steps × batch × context` the `train_tokens` of the report. Otherwise, or
/// without `architecture`, no events are made and `steps` and `train_trace` are reported as
/// lost; when an architecture was given but does not match, the reason starts with
/// `not unique`.
///
/// The gradient norms are reported as lost, since an event has no place for them; every
/// other value is in the summary. The trace is refused if a step is not larger than the one
/// before, a loss is not finite or the last step is not the step count of the report. The
/// summary takes at most [`LegacyLimits::max_summary_bytes`].
pub fn import_toy_run(
    value: &Value,
    architecture: Option<&[u8]>,
    run_id: &str,
    limits: &LegacyLimits,
) -> Result<RunImport, LegacyError> {
    expect_schema(value, &[TOY_RUN_FORMAT])?;
    easylabs_ir::check_file_identifier(run_id, usize::MAX).map_err(|fault| {
        LegacyError::malformed(
            TOY_RUN_FORMAT,
            "(run_id)",
            format!("the given name cannot name a run: {fault}"),
        )
    })?;
    let mut report = ImportReport::new(TOY_RUN_FORMAT);
    let summary = summarize(TOY_RUN_FORMAT, value, limits.max_summary_bytes);
    let mut file = Object::new(TOY_RUN_FORMAT, value, "")?;
    file.get("schema");
    let steps = file.whole("steps")?;
    let trace = file.require("train_trace")?;
    let rows = read_trace(trace, steps)?;
    let events = match learning_rate(value, steps, architecture) {
        Ok(learning_rate) => {
            report.assume(
                "(learning_rate)",
                &Value::from(learning_rate),
                "the report states none; this is training.lr of the architecture.json whose checksum the report records as architecture_sha256",
            );
            report.assume(
                "(run_id)",
                &Value::from(run_id),
                "the report names no run; the import names it after the path of the report",
            );
            events(run_id, steps, &rows, learning_rate)
        }
        Err(reason) => {
            report.lose("steps", &Value::from(steps), &reason);
            report.lose("train_trace", trace, &reason);
            Vec::new()
        }
    };
    if !events.is_empty() {
        let norms: Vec<Value> = rows.iter().map(|row| Value::from(row.2)).collect();
        report.lose(
            "train_trace[*][2]",
            &Value::from(norms),
            "an event has no field for the gradient norm; the summary keeps it",
        );
    }
    file.finish(&mut report, IN_SUMMARY);
    Ok(RunImport {
        events,
        summary,
        report,
    })
}

/// The rows of the trace: step, loss and gradient norm.
fn read_trace(trace: &Value, steps: u64) -> Result<Vec<(u64, f64, f64)>, LegacyError> {
    let field = |index: usize| format!("train_trace[{index}]");
    let malformed =
        |field: String, detail: String| LegacyError::malformed(TOY_RUN_FORMAT, &field, detail);
    let items = trace
        .as_array()
        .ok_or_else(|| malformed("train_trace".to_owned(), found("a list", trace)))?;
    let mut rows: Vec<(u64, f64, f64)> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let row = match item.as_array().map(Vec::as_slice) {
            Some([step, loss, norm]) => (
                step.as_u64().filter(|step| *step >= 1),
                loss.as_f64().filter(|loss| loss.is_finite()),
                norm.as_f64().filter(|norm| norm.is_finite()),
            ),
            _ => (None, None, None),
        };
        let (Some(step), Some(loss), Some(norm)) = row else {
            return Err(malformed(
                field(index),
                found("[step from 1, finite loss, finite gradient norm]", item),
            ));
        };
        if rows.last().is_some_and(|last| last.0 >= step) {
            return Err(malformed(
                field(index),
                "the step is not larger than the one before".to_owned(),
            ));
        }
        rows.push((step, loss, norm));
    }
    match rows.last() {
        Some(last) if last.0 == steps => Ok(rows),
        _ => Err(malformed(
            "train_trace".to_owned(),
            format!("the lab traced the last step, but the trace does not end at step {steps}"),
        )),
    }
}

/// The learning rate of the run, from the architecture the report names by its checksum,
/// or why it is not known.
fn learning_rate(report: &Value, steps: u64, architecture: Option<&[u8]>) -> Result<f64, String> {
    let Some(bytes) = architecture else {
        return Err("an event needs the learning rate, which only the architecture beside the report states; it was not given".to_owned());
    };
    let not_unique = |why: &str| format!("not unique: {why}; no event states a learning rate");
    let stated = report
        .get("architecture_sha256")
        .and_then(Value::as_str)
        .filter(|text| is_sha256(text))
        .ok_or_else(|| not_unique("the report records no checksum of the architecture it ran"))?;
    if crate::facts_of(bytes).sha256 != stated {
        return Err(not_unique(
            "the architecture.json beside the report is not the one the run used, its checksum differs from architecture_sha256",
        ));
    }
    let (rate, trained, batch, context) = parse_json(bytes)
        .and_then(|architecture| training_of(&architecture))
        .map_err(|error| {
            not_unique(&format!(
                "the architecture the run used cannot be read: {error}"
            ))
        })?;
    if trained != steps {
        return Err(not_unique(
            "the architecture the report names states another step count than the report",
        ));
    }
    let tokens = trained
        .checked_mul(batch)
        .and_then(|tokens| tokens.checked_mul(context));
    if let Some(counted) = report.get("train_tokens")
        && counted.as_u64() != tokens
    {
        return Err(not_unique(
            "the report counts other training tokens than steps, batch and context of its architecture give",
        ));
    }
    Ok(rate)
}

/// Learning rate, steps, batch and context of an architecture.
fn training_of(architecture: &Value) -> Result<(f64, u64, u64, u64), LegacyError> {
    const ARCHITECTURE: &str = "studio-architecture-a01";
    expect_schema(architecture, &[ARCHITECTURE])?;
    let mut file = Object::new(ARCHITECTURE, architecture, "")?;
    let context = file.whole("context")?;
    let mut training = file.object("training")?;
    let rate = crate::recipe::positive(&mut training, "lr")?;
    let steps = training.whole("steps")?;
    let batch = training.whole("batch")?;
    Ok((rate, steps, batch, context))
}

fn events(run_id: &str, steps: u64, rows: &[(u64, f64, f64)], learning_rate: f64) -> Vec<Event> {
    let mut events = Vec::with_capacity(rows.len() + 2);
    events.push(Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: run_id.to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    });
    events.extend(rows.iter().map(|(step, loss, _)| Event::Step {
        step: *step,
        loss: *loss,
        learning_rate,
    }));
    if let Some((_, loss, _)) = rows.last() {
        events.push(Event::Finished {
            step: steps,
            loss: *loss,
        });
    }
    events
}
