//! Formulas that compute something else than they claim, made by machine: in the example
//! formulas of the language every number is replaced by 0 and by itself plus 1, every
//! operator by each other one, functions by their neighbours and names by each other. The
//! changed formula computes; the reference stays that of the formula as written. The
//! check has to refuse every such pair whose numbers differ at the points it runs, and the
//! pairs it accepts have to be ones whose numbers agree there.

mod common;

use common::{deriving_ops, narrow_limits};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, CheckSettings, Expected, Forward, HostTensor,
    Layer, Loss, Metric, Ops, ParamDecl, PortTypes, Schedule, SchedulePoint, TensorHandle, Tensors,
    ValueCheck, check_block,
};
use easylabs_formula::compile;
use easylabs_ir::TensorType;
use std::{collections::BTreeMap, sync::Arc, time::Instant};

/// A block that computes with one formula and states the reference of another.
struct Pair<T: ?Sized> {
    computes: Box<T>,
    claims: Box<T>,
}

impl Layer for Pair<dyn Layer> {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        self.computes.infer(inputs)
    }

    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        self.computes.declare_params(inputs)
    }

    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        self.computes.forward(ops, call)
    }

    fn reference(
        &self,
        inputs: &BTreeMap<String, HostTensor>,
        params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        self.claims.reference(inputs, params)
    }
}

impl Loss for Pair<dyn Loss> {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        self.computes.accepts(prediction, target)
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.computes.loss(ops, prediction, target)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.claims.reference(prediction, target)
    }
}

impl Metric for Pair<dyn Metric> {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        self.computes.accepts(prediction, target)
    }

    fn measure(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.computes.measure(ops, prediction, target)
    }

    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.claims.reference(prediction, target)
    }
}

impl Schedule for Pair<dyn Schedule> {
    fn learning_rate(&mut self, ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        self.computes.learning_rate(ops, at)
    }

    fn reference(&self, at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        self.claims.reference(at)
    }
}

/// The block that computes `changed` and claims `written`.
fn pair(written: Block, changed: Block) -> Block {
    let (written, changed) = (Arc::new(written), Arc::new(changed));
    let factory = match written.spec.kind {
        BlockKind::Layer => BlockFactory::layer({
            let (written, changed) = (Arc::clone(&written), Arc::clone(&changed));
            move |params| {
                let (BlockFactory::Layer(claims), BlockFactory::Layer(computes)) =
                    (&written.factory, &changed.factory)
                else {
                    unreachable!()
                };
                Ok(Box::new(Pair {
                    computes: computes(params)?,
                    claims: claims(params)?,
                }))
            }
        }),
        BlockKind::Loss => BlockFactory::loss({
            let (written, changed) = (Arc::clone(&written), Arc::clone(&changed));
            move |params| {
                let (BlockFactory::Loss(claims), BlockFactory::Loss(computes)) =
                    (&written.factory, &changed.factory)
                else {
                    unreachable!()
                };
                Ok(Box::new(Pair {
                    computes: computes(params)?,
                    claims: claims(params)?,
                }))
            }
        }),
        BlockKind::Metric => BlockFactory::metric({
            let (written, changed) = (Arc::clone(&written), Arc::clone(&changed));
            move |params| {
                let (BlockFactory::Metric(claims), BlockFactory::Metric(computes)) =
                    (&written.factory, &changed.factory)
                else {
                    unreachable!()
                };
                Ok(Box::new(Pair {
                    computes: computes(params)?,
                    claims: claims(params)?,
                }))
            }
        }),
        BlockKind::Schedule => BlockFactory::schedule({
            let (written, changed) = (Arc::clone(&written), Arc::clone(&changed));
            move |params| {
                let (BlockFactory::Schedule(claims), BlockFactory::Schedule(computes)) =
                    (&written.factory, &changed.factory)
                else {
                    unreachable!()
                };
                Ok(Box::new(Pair {
                    computes: computes(params)?,
                    claims: claims(params)?,
                }))
            }
        }),
        other => unreachable!("no formulas of the kind {other:?} here"),
    };
    Block {
        spec: written.spec.clone(),
        example: written.example.clone(),
        factory,
    }
}

/// The example formulas of the language and a few of the same make.
const FORMULAS: [(&str, BlockKind); 16] = [
    ("mean(square(pred - target))", BlockKind::Loss),
    ("mean(abs(pred - target))", BlockKind::Loss),
    ("mean(square(pred - target)) / 2 + 1", BlockKind::Loss),
    ("-mean(pick(log_softmax(pred), target))", BlockKind::Loss),
    (
        "mean(square(pred - pick(pred, target))) + 1",
        BlockKind::Loss,
    ),
    ("-mean(target * log_softmax(pred))", BlockKind::Loss),
    (
        "mean(square(1 - exp(pick(log_softmax(pred), target))))",
        BlockKind::Metric,
    ),
    ("mean(abs(pred - target))", BlockKind::Metric),
    ("mean(square(pred - target))", BlockKind::Metric),
    ("lr", BlockKind::Schedule),
    ("lr * (1 - step / total_steps)", BlockKind::Schedule),
    (
        "param warmup = 4\nlr * min(1, (step + 1) / warmup)",
        BlockKind::Schedule,
    ),
    ("lr * (1 + 0 * step) / 2", BlockKind::Schedule),
    (
        "param slope = 0.2\nrelu(x) - slope * relu(-x)",
        BlockKind::Layer,
    ),
    ("tanh(x) * 2 - 1", BlockKind::Layer),
    ("square(x + 1)", BlockKind::Layer),
];

const NEIGHBOURS: [(&str, &str); 13] = [
    ("mean", "sum"),
    // Without the logarithm of the shares, and with another number than the one picked.
    ("log_softmax", "tanh"),
    ("log_softmax", "abs"),
    ("pick", "max"),
    ("pick", "min"),
    ("exp", "abs"),
    ("square", "abs"),
    ("abs", "square"),
    ("relu", "abs"),
    ("tanh", "sigmoid"),
    ("min", "max"),
    ("pred", "target"),
    ("target", "pred"),
];

const NAMES: [(&str, &str); 3] = [
    ("step", "total_steps"),
    ("total_steps", "step"),
    ("lr", "total_steps"),
];

/// Every changed source of `source`, with what was changed.
fn changes(source: &str) -> Vec<(String, String)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut place = 0;
    while place < bytes.len() {
        let byte = bytes[place];
        if byte.is_ascii_digit() {
            let end = (place..bytes.len())
                .find(|end| !(bytes[*end].is_ascii_digit() || bytes[*end] == b'.'))
                .unwrap_or(bytes.len());
            let number = &source[place..end];
            let plus_one = number.parse::<f64>().map(|value| value + 1.0).unwrap();
            for replacement in ["0".to_owned(), format!("{plus_one}")] {
                if replacement != number {
                    found.push((
                        format!("{number} -> {replacement}"),
                        format!("{}{replacement}{}", &source[..place], &source[end..]),
                    ));
                }
            }
            place = end;
            continue;
        }
        if b"+-*/".contains(&byte) {
            // Only operators between two operands: a sign has nothing before it.
            let before = source[..place].trim_end();
            let binary = before
                .chars()
                .last()
                .is_some_and(|last| last.is_alphanumeric() || last == ')' || last == '_');
            if binary {
                for other in ["+", "-", "*", "/"] {
                    if other.as_bytes()[0] != byte {
                        found.push((
                            format!("{} -> {other}", byte as char),
                            format!("{}{other}{}", &source[..place], &source[place + 1..]),
                        ));
                    }
                }
            }
            place += 1;
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let end = (place..bytes.len())
                .find(|end| !(bytes[*end].is_ascii_alphanumeric() || bytes[*end] == b'_'))
                .unwrap_or(bytes.len());
            let word = &source[place..end];
            for (from, to) in NEIGHBOURS.iter().chain(&NAMES) {
                if word == *from {
                    found.push((
                        format!("{from} -> {to}"),
                        format!("{}{to}{}", &source[..place], &source[end..]),
                    ));
                }
            }
            place = end;
            continue;
        }
        place += 1;
    }
    found
}

#[test]
fn every_formula_that_computes_another_number_than_it_claims_is_refused() {
    let settings = CheckSettings::default();
    let started = Instant::now();
    let mut changed_count = 0;
    let mut refused = 0;
    let mut not_read = 0;
    let mut accepted = Vec::new();
    for (source, kind) in FORMULAS {
        let written = || {
            compile(source, kind, &narrow_limits()).unwrap().into_block(
                "test.formula",
                "Formula",
                "A formula under test.",
            )
        };
        // The formula as written passes with its own reference.
        let report = check_block(&written(), &mut deriving_ops, &settings)
            .unwrap_or_else(|error| panic!("`{source}` as written: {error}"));
        assert_eq!(
            report.values,
            ValueCheck::Recomputed,
            "`{source}` as written"
        );
        for (what, changed) in changes(source) {
            let Ok(compiled) = compile(&changed, kind, &narrow_limits()) else {
                not_read += 1;
                continue;
            };
            changed_count += 1;
            let changed_block = compiled.into_block("test.formula", "Formula", "Changed.");
            let block = pair(written(), changed_block);
            match check_block(&block, &mut deriving_ops, &settings) {
                Err(_) => refused += 1,
                Ok(report) if report.values != ValueCheck::Recomputed => refused += 1,
                Ok(_) => accepted.push(format!("`{source}` with {what}: `{changed}`")),
            }
        }
    }
    eprintln!(
        "{changed_count} changed formulas ({not_read} more not readable) in {:?}: {refused} \
         refused, {} accepted",
        started.elapsed(),
        accepted.len()
    );
    for pass in &accepted {
        eprintln!("   accepted: {pass}");
    }
    // The changes that leave the number as it is at every point. The default of a
    // parameter: both formulas are built with the parameters of the formula as written,
    // so the changed default never applies. And a change inside `1 + 0 * step`, which is 1
    // whatever the sign, the name or the operator: `lr / 1` is `lr * 1`.
    let same_number = [
        "with 4 -> 5: `param warmup = 5",
        "with 0.2 -> 0: `param slope = 0\n",
        "with 0.2 -> 1.2: `param slope = 1.2",
        "with * -> /: `lr / (1 + 0 * step) / 2`",
        "with + -> -: `lr * (1 - 0 * step) / 2`",
        "with step -> total_steps: `lr * (1 + 0 * total_steps) / 2`",
    ];
    let unexplained: Vec<&String> = accepted
        .iter()
        .filter(|pass| !same_number.iter().any(|known| pass.contains(known)))
        .collect();
    assert_eq!(
        accepted.len() - unexplained.len(),
        same_number.len(),
        "every change known to leave the number is still made and accepted"
    );
    assert!(
        unexplained.is_empty(),
        "changed formulas accepted: {unexplained:#?}"
    );
}
