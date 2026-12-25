//! Which functions a script of each kind of block defines.

use crate::error::{Fault, Report, ScriptError};
use easylabs_api::BlockKind;

/// A function a kind of block calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The name of the function.
    pub name: &'static str,
    /// The number of inputs.
    pub inputs: usize,
    /// How it is written, for messages.
    pub written: &'static str,
    /// What it returns, for messages.
    pub returns: &'static str,
}

const fn entry(
    name: &'static str,
    inputs: usize,
    written: &'static str,
    returns: &'static str,
) -> Entry {
    Entry {
        name,
        inputs,
        written,
        returns,
    }
}

pub(crate) const INFER: Entry = entry(
    "infer",
    1,
    "fn infer(inputs)",
    "a map from output names to types",
);
pub(crate) const PARAMS: Entry = entry(
    "params",
    1,
    "fn params(inputs)",
    "a list of trainable tensors",
);
pub(crate) const FORWARD: Entry = entry(
    "forward",
    2,
    "fn forward(inputs, params)",
    "a map from output names to tensors",
);
pub(crate) const LOSS: Entry = entry(
    "loss",
    2,
    "fn loss(prediction, target)",
    "the loss as a tensor without axes",
);
pub(crate) const MEASURE: Entry = entry(
    "measure",
    2,
    "fn measure(prediction, target)",
    "the metric as a tensor without axes",
);
pub(crate) const ACCEPTS: Entry = entry(
    "accepts",
    2,
    "fn accepts(prediction, target)",
    "`true`, or a text that says why the types do not fit",
);
pub(crate) const STEP: Entry = entry(
    "step",
    3,
    "fn step(param, grad, lr)",
    "the new values of the tensor",
);
pub(crate) const STEP_ALL: Entry = entry(
    "step_all",
    2,
    "fn step_all(params, lr)",
    "a list with the new values of every tensor",
);
pub(crate) const LEARNING_RATE: Entry = entry(
    "learning_rate",
    2,
    "fn learning_rate(step, total_steps)",
    "the learning rate as a number",
);
pub(crate) const SAMPLE: Entry = entry(
    "sample",
    1,
    "fn sample(logits)",
    "one token id per position",
);

/// `reference` of a loss or a metric.
pub(crate) const REFERENCE: Entry = entry(
    "reference",
    2,
    "fn reference(prediction, target)",
    "the same result as a number, computed from lists of numbers",
);
/// `reference` of a schedule.
pub(crate) const REFERENCE_RATE: Entry = entry(
    "reference",
    2,
    "fn reference(step, total_steps)",
    "the same learning rate as a number",
);

/// The optional functions a script defines beyond the required ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Defined {
    /// `accepts` of a loss or metric.
    pub accepts: bool,
    /// `params` of a layer.
    pub params: bool,
    /// `step` of an optimizer.
    pub step: bool,
    /// `step_all` of an optimizer.
    pub step_all: bool,
    /// `reference` of a loss, metric or schedule.
    pub reference: bool,
}

/// Checks that `functions` holds what a block of `kind` needs.
pub(crate) fn check(
    kind: BlockKind,
    functions: &[(String, usize)],
) -> Result<Defined, ScriptError> {
    let has = |entry: &Entry| {
        functions
            .iter()
            .any(|(name, inputs)| name == entry.name && *inputs == entry.inputs)
    };
    let require = |entry: &Entry| {
        if has(entry) {
            Ok(())
        } else {
            Err(missing(kind, entry, functions))
        }
    };
    let defined = Defined {
        accepts: has(&ACCEPTS),
        params: has(&PARAMS),
        step: has(&STEP),
        step_all: has(&STEP_ALL),
        reference: own_reference(kind).is_some_and(|entry| has(&entry)),
    };
    match kind {
        BlockKind::Layer => {
            require(&INFER)?;
            require(&FORWARD)?;
        }
        BlockKind::Loss => require(&LOSS)?,
        BlockKind::Metric => require(&MEASURE)?,
        BlockKind::Optimizer if !defined.step && !defined.step_all => {
            return Err(missing(kind, &STEP, functions));
        }
        BlockKind::Optimizer => {}
        BlockKind::Schedule => require(&LEARNING_RATE)?,
        BlockKind::Sampler => require(&SAMPLE)?,
        BlockKind::DataStep => return Err(wrong_kind()),
    }
    // A `reference` that takes something else is meant to be used, but would not be.
    if let Some(entry) = own_reference(kind)
        && !defined.reference
        && functions.iter().any(|(name, _)| name == entry.name)
    {
        return Err(missing(kind, &entry, functions));
    }
    Ok(defined)
}

/// How `reference` of a script of `kind` is written; `None` for a kind that takes none.
pub(crate) fn own_reference(kind: BlockKind) -> Option<Entry> {
    match kind {
        BlockKind::Loss | BlockKind::Metric => Some(REFERENCE),
        BlockKind::Schedule => Some(REFERENCE_RATE),
        _ => None,
    }
}

/// The functions a script of `kind` has to define; for an optimizer, `step` or `step_all`
/// is enough, so neither is listed.
pub(crate) fn required(kind: BlockKind) -> &'static [Entry] {
    match kind {
        BlockKind::Layer => &[INFER, FORWARD],
        BlockKind::Loss => &[LOSS],
        BlockKind::Metric => &[MEASURE],
        BlockKind::Schedule => &[LEARNING_RATE],
        BlockKind::Sampler => &[SAMPLE],
        BlockKind::Optimizer | BlockKind::DataStep => &[],
    }
}

/// The error for a kind of block that has no script form.
pub(crate) fn wrong_kind() -> ScriptError {
    Fault::WrongKind.with(Report::new(
        "a data step cannot be written as a script yet",
        "write a loss, metric, optimizer, schedule, sampler or layer",
    ))
}

fn missing(kind: BlockKind, entry: &Entry, functions: &[(String, usize)]) -> ScriptError {
    let found = functions.iter().find(|(name, _)| name == entry.name);
    let what = match found {
        Some((_, inputs)) => format!(
            "the function `{}` has {inputs} inputs, but a {kind} needs `{}`",
            entry.name, entry.written
        ),
        None => format!("a {kind} script needs the function `{}`", entry.written),
    };
    let mut hint = format!(
        "define `{} {{ ... }}`; it returns {}",
        entry.written, entry.returns
    );
    if kind == BlockKind::Optimizer {
        hint.push_str(&format!(
            "; an optimizer that needs all tensors at once defines `{}` instead",
            STEP_ALL.written
        ));
    }
    Fault::Contract.with(Report::new(what, hint).naming("function", entry.written))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn functions(list: &[(&str, usize)]) -> Vec<(String, usize)> {
        list.iter()
            .map(|(name, inputs)| ((*name).to_owned(), *inputs))
            .collect()
    }

    #[test]
    fn each_kind_needs_its_functions() {
        assert!(check(BlockKind::Loss, &functions(&[("loss", 2)])).is_ok());
        let error = check(BlockKind::Loss, &functions(&[("loss", 1)])).unwrap_err();
        assert_eq!(error.code(), "EL-SCRIPT-003");
        assert!(error.report().what.contains("has 1 inputs"));
        assert_eq!(
            error.report().values["function"],
            "fn loss(prediction, target)"
        );
        let optimizer = check(BlockKind::Optimizer, &functions(&[("step_all", 2)])).unwrap();
        assert!(optimizer.step_all && !optimizer.step);
        assert_eq!(
            check(BlockKind::Optimizer, &[]).unwrap_err().code(),
            "EL-SCRIPT-003"
        );
        assert!(check(BlockKind::Layer, &functions(&[("infer", 1)])).is_err());
        let own = |inputs| functions(&[("loss", 2), ("reference", inputs)]);
        assert!(check(BlockKind::Loss, &own(2)).unwrap().reference);
        let error = check(BlockKind::Loss, &own(1)).unwrap_err();
        assert_eq!(error.code(), "EL-SCRIPT-003");
        assert!(
            error
                .report()
                .what
                .contains("fn reference(prediction, target)")
        );
        let sampler = functions(&[("sample", 1), ("reference", 2)]);
        assert!(!check(BlockKind::Sampler, &sampler).unwrap().reference);
        assert_eq!(
            check(BlockKind::DataStep, &[]).unwrap_err().code(),
            "EL-SCRIPT-020"
        );
    }
}
