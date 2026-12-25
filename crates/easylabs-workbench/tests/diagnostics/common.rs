//! One example of every kind of error the presentation handles.

#![allow(dead_code)]

use easylabs_api::{BlockError, BlockKind, EngineError, PlanError, UseError};
use easylabs_i18n::Language;
use easylabs_ir::{
    DeviceChoice, EventError, FileKind, FormatError, GraphError, IdentifierFault, LimitKind,
    MigrateError, NameKind, NodeId, ReadError,
};
use easylabs_workbench::{CoreFailure, Msg, diagnostic_texts};

pub fn node(id: &str) -> NodeId {
    NodeId::new(id)
}

/// The text of `msg` in `language`, from the texts of the interface and of `easylabs-i18n`.
pub fn render(msg: &Msg, language: Language) -> String {
    let texts = diagnostic_texts().expect("the texts load");
    msg.render(&texts.translator(language))
}

pub const BOTH: [Language; 2] = [Language::En, Language::De];

/// Asserts that a text is whole: not empty, no marker for a missing text or value.
pub fn assert_whole(text: &str, what: &str) {
    assert!(!text.trim().is_empty(), "{what} is empty");
    assert!(!text.contains("[missing"), "{what}: {text}");
    assert!(!text.contains('⟦'), "{what}: {text}");
}

pub fn use_errors() -> Vec<UseError> {
    let block = || "std.linear".into();
    let all = vec![
        UseError::UnknownBlock { block: block() },
        UseError::WrongKind {
            block: block(),
            expected: BlockKind::Loss,
            found: BlockKind::Layer,
        },
        UseError::UnknownParam {
            block: block(),
            param: "width".to_owned(),
        },
        UseError::MissingParam {
            block: block(),
            param: "dim".to_owned(),
        },
        UseError::ParamType {
            block: block(),
            param: "dim".to_owned(),
            expected: easylabs_api::ParamKind::Int,
            found: "text",
        },
        UseError::Rejected {
            block: block(),
            source: BlockError::Param {
                param: "dim".to_owned(),
                reason: "is 0, at least 1 is needed".to_owned(),
            },
        },
    ];
    for error in &all {
        match error {
            UseError::UnknownBlock { .. }
            | UseError::WrongKind { .. }
            | UseError::UnknownParam { .. }
            | UseError::MissingParam { .. }
            | UseError::ParamType { .. }
            | UseError::Rejected { .. } => {}
        }
    }
    all
}

pub fn read_errors() -> Vec<ReadError> {
    let all = vec![
        ReadError::TooLarge { limit: 1000 },
        ReadError::DuplicateKey {
            key: "nodes".to_owned(),
        },
        ReadError::Syntax {
            detail: "expected value at line 1".to_owned(),
        },
        ReadError::File {
            detail: "access denied".to_owned(),
        },
    ];
    for error in &all {
        match error {
            ReadError::TooLarge { .. }
            | ReadError::DuplicateKey { .. }
            | ReadError::Syntax { .. }
            | ReadError::File { .. } => {}
        }
    }
    all
}

pub fn graph_errors() -> Vec<GraphError> {
    let all = vec![
        GraphError::Read(ReadError::TooLarge { limit: 1000 }),
        GraphError::Format {
            detail: "missing field `nodes`".to_owned(),
        },
        GraphError::UnsupportedSchemaVersion {
            found: 9,
            supported: 1,
        },
        GraphError::TooLarge {
            what: LimitKind::Nodes,
            found: 300,
            maximum: 256,
        },
        GraphError::NodeTooLarge {
            node: node("big"),
            what: LimitKind::InputsPerNode,
            found: 40,
            maximum: 32,
        },
        GraphError::InvalidNodeId {
            position: 2,
            id: "bad id".to_owned(),
            reason: IdentifierFault::InvalidCharacter { character: ' ' },
        },
        GraphError::InvalidName {
            node: node("linear_1"),
            kind: NameKind::Input,
            name: "x y".to_owned(),
            reason: IdentifierFault::InvalidCharacter { character: ' ' },
        },
        GraphError::NonFiniteParam {
            node: node("linear_1"),
            param: "scale".to_owned(),
        },
        GraphError::DuplicateNode {
            node: node("linear_1"),
        },
        GraphError::DanglingInput {
            node: node("linear_1"),
            input: "x".to_owned(),
            target: "ghost".to_owned(),
        },
        GraphError::SelfReference {
            node: node("linear_1"),
            input: "x".to_owned(),
        },
        GraphError::DanglingOutput {
            position: 1,
            target: "ghost".to_owned(),
        },
        GraphError::Cycle {
            nodes: vec![node("a"), node("b"), node("c")],
        },
        GraphError::InvalidText { what: "graph name" },
    ];
    for error in &all {
        match error {
            GraphError::Read(_)
            | GraphError::Format { .. }
            | GraphError::UnsupportedSchemaVersion { .. }
            | GraphError::TooLarge { .. }
            | GraphError::NodeTooLarge { .. }
            | GraphError::InvalidNodeId { .. }
            | GraphError::InvalidName { .. }
            | GraphError::NonFiniteParam { .. }
            | GraphError::DuplicateNode { .. }
            | GraphError::DanglingInput { .. }
            | GraphError::SelfReference { .. }
            | GraphError::DanglingOutput { .. }
            | GraphError::Cycle { .. }
            | GraphError::InvalidText { .. } => {}
        }
    }
    all
}

pub fn plan_errors() -> Vec<PlanError> {
    let n = || node("linear_1");
    let mut all = vec![PlanError::Graph(GraphError::DuplicateNode { node: n() })];
    all.extend(
        use_errors()
            .into_iter()
            .map(|source| PlanError::Block { node: n(), source }),
    );
    all.extend([
        PlanError::UnknownInput {
            node: n(),
            block: "std.linear".to_owned(),
            input: "y".to_owned(),
        },
        PlanError::MissingInput {
            node: n(),
            block: "std.linear".to_owned(),
            input: "x".to_owned(),
        },
        PlanError::BatchInputWired {
            node: n(),
            input: "ids".to_owned(),
        },
        PlanError::UnknownPort {
            node: n(),
            input: "x".to_owned(),
            from: node("embedding_1"),
            port: "result".to_owned(),
        },
        PlanError::UnknownOutput {
            position: 0,
            node: n(),
            port: "result".to_owned(),
        },
        PlanError::MissingBatchField {
            node: n(),
            input: "target".to_owned(),
        },
        PlanError::Shape {
            node: node("add_2"),
            source: BlockError::Input {
                input: "b".to_owned(),
                reason: "has the shape [8, 64, 256], but [8, 64, 128] is needed".to_owned(),
            },
        },
        PlanError::Contract {
            node: n(),
            block: "std.linear".to_owned(),
            reason: "the output has another shape than described".to_owned(),
        },
        PlanError::TooManyParameters {
            found: 90_000_000,
            maximum: 50_000_000,
        },
        PlanError::ParameterCountOverflow { node: n() },
    ]);
    for error in &all {
        match error {
            PlanError::Graph(_)
            | PlanError::Block { .. }
            | PlanError::UnknownInput { .. }
            | PlanError::MissingInput { .. }
            | PlanError::BatchInputWired { .. }
            | PlanError::UnknownPort { .. }
            | PlanError::UnknownOutput { .. }
            | PlanError::MissingBatchField { .. }
            | PlanError::Shape { .. }
            | PlanError::Contract { .. }
            | PlanError::TooManyParameters { .. }
            | PlanError::ParameterCountOverflow { .. } => {}
        }
    }
    all
}

pub fn engine_errors() -> Vec<EngineError> {
    let all = vec![
        EngineError::Plan(PlanError::MissingInput {
            node: node("linear_1"),
            block: "std.linear".to_owned(),
            input: "x".to_owned(),
        }),
        EngineError::Recipe {
            role: "optimizer",
            source: UseError::UnknownBlock {
                block: "std.sgdd".into(),
            },
        },
        EngineError::DeviceUnavailable {
            requested: DeviceChoice::Gpu,
            reason: "no Vulkan device was found".to_owned(),
        },
        EngineError::Batch {
            field: "target".to_owned(),
            reason: "is missing".to_owned(),
        },
        EngineError::Block {
            place: "node \"attention_2\"".to_owned(),
            source: BlockError::Invalid {
                reason: "the mask is empty".to_owned(),
            },
        },
        EngineError::NonFiniteLoss {
            step: 120,
            loss: f32::NAN,
        },
        EngineError::Checkpoint {
            path: "runs/r1/ckpt-100.safetensors".to_owned(),
            reason: "belongs to another model".to_owned(),
            cause: None,
        },
        EngineError::Unsupported {
            what: "second derivatives".to_owned(),
        },
        EngineError::Parameters {
            reason: "the model has no trainable tensor \"head/bias\" (EL-ENGINE-302)".to_owned(),
            cause: None,
        },
        EngineError::Backend {
            reason: "the device was lost".to_owned(),
        },
    ];
    // `EngineError` may gain kinds (it is `#[non_exhaustive]`), so a `match` here can no
    // longer fail to compile when a kind is missing. The list is checked against the kinds
    // the source of `easylabs-api` declares instead.
    let mut listed: Vec<String> = all.iter().map(variant_name).collect();
    listed.sort();
    listed.dedup();
    assert_eq!(
        listed,
        declared_engine_error_kinds(),
        "the examples must hold every kind of EngineError exactly once by name"
    );
    // `EngineError` may gain kinds, so a match outside its crate cannot hold this list
    // complete. Its codes do: every kind has a code of its own, and every code has an
    // explanation, so a new kind fails here until it has an example.
    let codes: std::collections::BTreeSet<&str> = all.iter().map(EngineError::code).collect();
    let translator = easylabs_i18n::Translator::builtin(Language::En).unwrap();
    for code in translator
        .explained_codes()
        .filter(|code| code.starts_with("EL-API-4"))
    {
        assert!(
            codes.contains(code),
            "no example of an engine error has the code {code}"
        );
    }
    all
}

/// The name of the kind of `error`, as its `Debug` output begins.
fn variant_name(error: &EngineError) -> String {
    format!("{error:?}")
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The kinds `pub enum EngineError` declares in the source of `easylabs-api`, sorted.
fn declared_engine_error_kinds() -> Vec<String> {
    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../easylabs-api/src/engine.rs"
    ))
    .expect("the source of easylabs-api can be read");
    let body = source
        .split_once("pub enum EngineError {")
        .expect("easylabs-api declares EngineError")
        .1;
    let body = body
        .split_once("\n}")
        .expect("the declaration of EngineError ends")
        .0;
    let mut kinds: Vec<String> = body
        .lines()
        .filter_map(|line| line.strip_prefix("    "))
        .filter(|line| line.starts_with(|c: char| c.is_ascii_uppercase()))
        .filter_map(|line| {
            line.split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .map(str::to_owned)
        })
        .collect();
    kinds.sort();
    kinds.dedup();
    assert!(kinds.len() >= 10, "too few kinds were found: {kinds:?}");
    kinds
}

pub fn format_errors() -> Vec<FormatError> {
    let all = vec![
        FormatError::Read(ReadError::Syntax {
            detail: "expected value".to_owned(),
        }),
        FormatError::Migrate(MigrateError::NoPath { from: 0 }),
        FormatError::Migrate(MigrateError::NewerThanProgram {
            found: 7,
            supported: 1,
        }),
        FormatError::Migrate(MigrateError::VersionNotStated),
        FormatError::Migrate(MigrateError::StepFailed {
            from: 1,
            detail: "no field".to_owned(),
        }),
        FormatError::Toml {
            file: FileKind::Project,
            detail: "unexpected end".to_owned(),
        },
        FormatError::NotThisFormat {
            file: FileKind::Dataset,
            detail: "unknown field".to_owned(),
        },
        FormatError::Invalid {
            file: FileKind::Recipe,
            field: "steps".to_owned(),
            reason: "is 0".to_owned(),
        },
        FormatError::NotWritable {
            file: FileKind::RunManifest,
            detail: "not finite".to_owned(),
        },
    ];
    for error in &all {
        match error {
            FormatError::Read(_)
            | FormatError::Migrate(_)
            | FormatError::Toml { .. }
            | FormatError::NotThisFormat { .. }
            | FormatError::Invalid { .. }
            | FormatError::NotWritable { .. } => {}
        }
    }
    all
}

pub fn event_errors() -> Vec<EventError> {
    let all = vec![
        EventError::Line {
            line: 3,
            detail: "unknown event".to_owned(),
        },
        EventError::OutOfOrder {
            line: 2,
            detail: "a step stands before the start",
        },
        EventError::NotFinite { field: "loss" },
        EventError::UnsupportedSchemaVersion {
            line: 1,
            found: 5,
            supported: 1,
        },
        EventError::Invalid {
            line: 4,
            field: "path",
            reason: "it leads out of the run folder".to_owned(),
        },
        EventError::Read(ReadError::TooLarge { limit: 1000 }),
    ];
    for error in &all {
        match error {
            EventError::Line { .. }
            | EventError::OutOfOrder { .. }
            | EventError::NotFinite { .. }
            | EventError::UnsupportedSchemaVersion { .. }
            | EventError::Invalid { .. }
            | EventError::Read(_) => {}
        }
    }
    all
}

/// A failure of every typed kind, in the form the core hands it over.
pub fn typed_failures() -> Vec<CoreFailure> {
    let mut all: Vec<CoreFailure> = Vec::new();
    all.extend(plan_errors().into_iter().map(CoreFailure::from));
    all.extend(graph_errors().into_iter().map(CoreFailure::from));
    all.extend(use_errors().into_iter().map(CoreFailure::from));
    all.extend(engine_errors().into_iter().map(CoreFailure::from));
    all.extend(format_errors().into_iter().map(CoreFailure::from));
    all.extend(event_errors().into_iter().map(CoreFailure::from));
    for error in read_errors() {
        all.push(GraphError::Read(error.clone()).into());
        all.push(FormatError::Read(error).into());
    }
    all
}
