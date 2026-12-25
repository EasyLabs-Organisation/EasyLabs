//! The codes and messages of the errors of the engine.

use super::*;
use std::collections::BTreeSet;

fn checkpoint_errors() -> Vec<CheckpointError> {
    let text = || "x".to_owned();
    vec![
        CheckpointError::Read { reason: text() },
        CheckpointError::Write { reason: text() },
        CheckpointError::Encode { reason: text() },
        CheckpointError::BlockName { block: text() },
        CheckpointError::TooLarge { bytes: 2, limit: 1 },
        CheckpointError::NotFinite { tensor: text() },
        CheckpointError::Malformed { detail: text() },
        CheckpointError::NoHeader { key: "easylabs" },
        CheckpointError::WrongFormat { format: text() },
        CheckpointError::UnsupportedVersion {
            found: 2,
            supported: 1,
        },
        CheckpointError::ElementType {
            tensor: text(),
            dtype: text(),
        },
        CheckpointError::StateName { tensor: text() },
        CheckpointError::OtherRequest,
        CheckpointError::OtherRevision {
            found: 3,
            expected: 4,
        },
        CheckpointError::OtherLength {
            found: 10,
            expected: 30,
        },
        CheckpointError::TensorCount {
            found: 1,
            expected: 2,
        },
        CheckpointError::MissingTensor { tensor: text() },
        CheckpointError::TensorType { tensor: text() },
        CheckpointError::TensorShape {
            tensor: text(),
            found: vec![1],
            expected: vec![2],
        },
        CheckpointError::TensorUnusable {
            tensor: text(),
            reason: text(),
        },
        CheckpointError::StateUnusable {
            block: text(),
            key: text(),
            reason: text(),
        },
        CheckpointError::PastTheEnd {
            done: 51,
            total: 50,
        },
        CheckpointError::ForeignState {
            block: text(),
            key: text(),
            steps_done: 1,
        },
        CheckpointError::MissingState {
            block: text(),
            key: text(),
            steps_done: 1,
        },
        CheckpointError::WrongState {
            block: text(),
            key: text(),
            reason: text(),
        },
        CheckpointError::ForeignGenerator { block: text() },
        CheckpointError::Changed,
        CheckpointError::NoExclusiveName { reason: text() },
        CheckpointError::ModelUnderAdapter { tensor: text() },
    ]
}

fn run_errors() -> Vec<RunError> {
    vec![
        RunError::NoSteps,
        RunError::TooManySteps {
            planned: 3,
            limit: 2,
        },
        RunError::Complete { total: 50 },
    ]
}

fn device_errors() -> Vec<DeviceError> {
    vec![
        DeviceError::NotFound {
            reason: "x".to_owned(),
        },
        DeviceError::SoftwareOnly {
            name: "x".to_owned(),
        },
        DeviceError::DriverFailed,
        DeviceError::Unavailable,
    ]
}

#[test]
fn every_kind_has_its_own_code() {
    let codes: Vec<&str> = checkpoint_errors()
        .iter()
        .map(CheckpointError::code)
        .chain(device_errors().iter().map(DeviceError::code))
        .chain(run_errors().iter().map(RunError::code))
        .collect();
    let distinct: BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(distinct.len(), codes.len());
    for code in codes {
        let number = code.strip_prefix("EL-ENGINE-").unwrap();
        assert_eq!(number.len(), 3, "{code}");
        assert!(number.bytes().all(|byte| byte.is_ascii_digit()), "{code}");
    }
}

#[test]
fn the_interface_error_keeps_the_code_in_its_message() {
    let path = Path::new("runs").join("model.safetensors");
    for error in checkpoint_errors() {
        let outer = error.at(&path);
        assert_eq!(outer.code(), "EL-API-405");
        assert_eq!(outer.cause_code(), error.code());
        let message = outer.to_string();
        assert!(message.starts_with("the checkpoint \""), "{message}");
        assert!(
            message.ends_with(&format!("{error} ({})", error.code())),
            "{message}"
        );
    }
    let too_large = CheckpointError::TooLarge {
        bytes: 2_000,
        limit: 1_000,
    }
    .before_saving();
    assert_eq!(too_large.code(), "EL-API-406");
    assert_eq!(
        too_large.to_string(),
        "this engine does not offer the checkpoints of this session: one would hold at least \
         2000 bytes, more than the 1000 bytes a session reads; a larger limit for checkpoints \
         or a smaller model is needed (EL-ENGINE-005)"
    );
    for error in run_errors() {
        let outer = error.refused();
        assert_eq!(outer.code(), "EL-API-406");
        let message = outer.to_string();
        assert!(
            message.ends_with(&format!("{error} ({})", error.code())),
            "{message}"
        );
    }
    for error in device_errors() {
        let outer = error.unavailable();
        assert_eq!(outer.code(), "EL-API-401");
        assert!(outer.can_fall_back_to_cpu());
        let message = outer.to_string();
        assert!(
            message.contains(&format!("{error} ({})", error.code())),
            "{message}"
        );
    }
}

fn adapter_errors() -> Vec<AdapterError> {
    let text = || "x".to_owned();
    vec![
        AdapterError::NoRank,
        AdapterError::RankTooLarge {
            rank: 9,
            tensor: text(),
            shape: vec![8, 4],
            largest: 4,
        },
        AdapterError::Alpha {
            alpha: f64::NAN,
            rank: 2,
        },
        AdapterError::NoTargets,
        AdapterError::NoMatch {
            index: 0,
            tensor: text(),
            block: Some(text()),
        },
        AdapterError::NotAMatrix {
            tensor: text(),
            shape: vec![4],
        },
        AdapterError::TooManyParameters {
            found: 11,
            limit: 10,
        },
        AdapterError::TensorUnusable {
            tensor: text(),
            reason: text(),
        },
        AdapterError::AlreadyAdapted,
        AdapterError::NoAdapter { action: "saving" },
        AdapterError::WeightsAfterAdapter,
        AdapterError::OtherBase { reason: text() },
        AdapterError::OtherSpec { reason: text() },
        AdapterError::SameMatrix {
            tensor: text(),
            first: 0,
            second: 1,
        },
        AdapterError::Unbound { version: 1 },
    ]
}

#[test]
fn every_adapter_error_has_its_own_code_in_its_own_range() {
    let errors = adapter_errors();
    let codes: BTreeSet<&str> = errors.iter().map(AdapterError::code).collect();
    assert_eq!(codes.len(), errors.len());
    for (error, number) in errors.iter().zip(401..) {
        assert_eq!(error.code(), format!("EL-ENGINE-{number}"), "{error}");
        let refused = error.refused();
        assert_eq!(refused.code(), "EL-API-408");
        assert!(
            refused
                .to_string()
                .ends_with(&format!("{error} ({})", error.code())),
            "{refused}"
        );
        let at = error.at(Path::new("adapter.safetensors"));
        assert_eq!(at.code(), "EL-API-405");
        assert_eq!(at.cause_code(), error.code());
        assert!(
            at.to_string().ends_with(&format!("({})", error.code())),
            "{at}"
        );
    }
    let no_match = AdapterError::NoMatch {
        index: 1,
        tensor: "*/query".to_owned(),
        block: Some("std.linear".to_owned()),
    };
    assert_eq!(
        no_match.to_string(),
        "the target 1 of the adapter (\"*/query\" of the block std.linear) chooses no trainable \
         tensor of the model"
    );
}

fn preference_errors() -> Vec<PreferenceError> {
    let text = || "x".to_owned();
    vec![
        PreferenceError::Beta { beta: f64::NAN },
        PreferenceError::NotALanguageModel { reason: text() },
        PreferenceError::AlreadyPreferring,
        PreferenceError::NotPreferring {
            action: "a step on preference pairs",
        },
        PreferenceError::PlainStep,
        PreferenceError::ModelFixed {
            action: "attaching an adapter",
        },
        PreferenceError::ReferenceAfterStart { steps_done: 3 },
        PreferenceError::NoPairs,
        PreferenceError::EmptyPart {
            pair: 2,
            part: "chosen answer",
        },
        PreferenceError::SameAnswers { pair: 0 },
        PreferenceError::TokenOutside {
            pair: 1,
            part: "prompt",
            token: -1,
            vocabulary: 32,
        },
        PreferenceError::TooLong {
            pair: 4,
            answer: "rejected answer",
            tokens: 20,
            context: 16,
        },
        PreferenceError::PairCount { pairs: 3, rows: 8 },
        PreferenceError::OtherReference { reason: text() },
        PreferenceError::NotFinite {
            pair: 0,
            answer: "chosen answer",
            value: f32::NEG_INFINITY,
        },
        PreferenceError::TooManyPairs { pairs: 4, limit: 7 },
        PreferenceError::ChangedModel,
    ]
}

#[test]
fn every_preference_error_has_its_own_code_in_its_own_range() {
    let errors = preference_errors();
    let codes: BTreeSet<&str> = errors.iter().map(PreferenceError::code).collect();
    assert_eq!(codes.len(), errors.len());
    for (error, number) in errors.iter().zip(501..) {
        assert_eq!(error.code(), format!("EL-ENGINE-{number}"), "{error}");
        let refused = error.refused();
        let expected = match number {
            501..=503 | 506 => "EL-API-408",
            504 | 505 | 507 | 517 => "EL-API-406",
            515 => "EL-API-403",
            _ => "EL-API-402",
        };
        assert_eq!(refused.code(), expected, "{refused}");
        assert!(
            refused
                .to_string()
                .ends_with(&format!("{error} ({})", error.code())),
            "{refused}"
        );
    }
    let too_long = PreferenceError::TooLong {
        pair: 4,
        answer: "rejected answer",
        tokens: 20,
        context: 16,
    };
    assert_eq!(
        too_long.to_string(),
        "the prompt and the rejected answer of pair 4 hold 20 tokens together; the model reads \
         at most 16 at once and scores the one after them, so at most 17 fit"
    );
    let outside = PreferenceError::TokenOutside {
        pair: 1,
        part: "prompt",
        token: 32,
        vocabulary: 32,
    };
    assert_eq!(
        outside.to_string(),
        "the prompt of pair 1 holds the token 32; the model knows the tokens 0 to 31"
    );
}
