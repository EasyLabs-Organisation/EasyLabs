//! Blocks, recipes and event logs shared by the tests of the forms and run views.

#![allow(dead_code)]

use easylabs_api::{BlockKind, BlockSpec, ParamKind, ParamSpec, Source};
use easylabs_i18n::{Language, Texts, Translator};
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, Event, EventLog, ParamValue, Recipe, SCHEMA_VERSION,
};
use easylabs_workbench::Msg;
use std::collections::BTreeMap;

/// A layer with a required whole number, a switch and two advanced parameters.
pub fn linear() -> BlockSpec {
    BlockSpec {
        params: vec![
            ParamSpec::required(
                "dim",
                ParamKind::Int,
                "How many numbers the layer gives out.",
            ),
            ParamSpec::optional(
                "bias",
                ParamKind::Bool,
                ParamValue::Bool(true),
                "Add a bias.",
            ),
            ParamSpec::optional(
                "init_scale",
                ParamKind::Float,
                ParamValue::Float(0.02),
                "Size of the first random values.",
            )
            .advanced(),
            ParamSpec::optional(
                "note",
                ParamKind::Text,
                ParamValue::Text("none".to_owned()),
                "A note.",
            )
            .advanced(),
        ],
        ..BlockSpec::native("std.linear", BlockKind::Layer, "Linear", "A linear layer.")
    }
}

/// A loss given as a formula.
pub fn formula_loss() -> BlockSpec {
    BlockSpec {
        source: Source::Formula("mean((prediction - target)^2)".to_owned()),
        ..BlockSpec::native("std.mse", BlockKind::Loss, "Mean squared error", "A loss.")
    }
}

pub fn params(pairs: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}

pub fn use_of(id: &str) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    }
}

pub fn recipe() -> Recipe {
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/main.json".to_owned(),
        data: "data/tiny.json".to_owned(),
        loss: use_of("std.cross_entropy"),
        optimizer: use_of("std.sgd"),
        schedule: use_of("std.constant"),
        steps: 200,
        batch: 8,
        seed: 7,
        device: DeviceChoice::Cpu,
        checkpoint_every: 50,
        start: None,
        adapter: None,
        preference: None,
    }
}

pub fn started(step: u64) -> Event {
    Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    }
}

pub fn step(step: u64, loss: f64) -> Event {
    Event::Step {
        step,
        loss,
        learning_rate: 0.1,
    }
}

pub fn checkpoint(step: u64) -> Event {
    Event::Checkpoint {
        step,
        file: format!("checkpoints/step-{step}.safetensors"),
        sha256: "0".repeat(64),
    }
}

/// The bytes of a log that holds `events`, one line each.
pub fn log_bytes(events: &[Event]) -> Vec<u8> {
    events
        .iter()
        .flat_map(|event| event.to_line().unwrap().into_bytes())
        .collect()
}

pub fn log_of(events: &[Event]) -> EventLog {
    EventLog::parse(&log_bytes(events)).unwrap()
}

/// The translation files of `easylabs-i18n` with the texts of this crate appended.
pub fn texts() -> Texts {
    let english = format!(
        "{}\n{}",
        include_str!("../../../easylabs-i18n/locales/en.toml"),
        include_str!("../../locales/forms.en.toml")
    );
    let german = format!(
        "{}\n{}",
        include_str!("../../../easylabs-i18n/locales/de.toml"),
        include_str!("../../locales/forms.de.toml")
    );
    Texts::from_sources(&english, &german).unwrap()
}

/// `msg` in `language`, through the texts of `texts()`.
pub fn render(texts: &Texts, language: Language, msg: &Msg) -> String {
    let translator: Translator<'_> = texts.translator(language);
    msg.render(&translator)
}
