//! What the tests of `FakeCore` prepare: a template, a graph, a recipe, a block and the
//! script of a run.

use easylabs_api::{BlockKind, BlockSpec, Source};
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, Event, Graph, Language, Recipe, SCHEMA_VERSION, SafetyProfile,
};
use easylabs_workbench::{
    Acceptance, BlockInfo, Clock, Difficulty, FakeCore, JobEnd, JobMessage, LocalizedText,
    ManualClock, NewProject, TemplateInfo, TryOutChance, TryOutOutput,
};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

pub fn text(en: &str, de: &str) -> LocalizedText {
    LocalizedText {
        en: en.to_owned(),
        de: de.to_owned(),
    }
}

pub fn template() -> TemplateInfo {
    TemplateInfo {
        id: "tiny-mlp".to_owned(),
        title: text("Tiny network", "Kleines Netz"),
        summary: text("Learns a pattern.", "Lernt ein Muster."),
        explanation: text("A small example.", "Ein kleines Beispiel."),
        own_text: false,
        difficulty: Difficulty::Beginner,
    }
}

pub fn graph() -> Graph {
    Graph::from_json(
        br#"{"schema_version": 1, "name": "main", "nodes": [
            {"id": "ids", "block": "std.input_ids"},
            {"id": "linear_1", "block": "std.linear", "inputs": {"x": {"node": "ids", "port": "out"}}, "params": {"dim": 32}}
        ], "outputs": [{"node": "linear_1", "port": "out"}]}"#,
    )
    .unwrap()
}

pub fn recipe() -> Recipe {
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/main.json".to_owned(),
        data: "data/tiny.json".to_owned(),
        loss: BlockUse {
            id: BlockId::new("std.cross_entropy"),
            params: BTreeMap::new(),
        },
        optimizer: BlockUse {
            id: BlockId::new("std.sgd"),
            params: BTreeMap::new(),
        },
        schedule: BlockUse {
            id: BlockId::new("std.constant"),
            params: BTreeMap::new(),
        },
        steps: 3,
        batch: 4,
        seed: 1,
        device: DeviceChoice::Cpu,
        checkpoint_every: 1,
        start: None,
        adapter: None,
        preference: None,
    }
}

pub fn block(id: &str) -> BlockInfo {
    let mut spec = BlockSpec::native(id, BlockKind::Loss, "Loss", "A loss.");
    spec.source = Source::Formula("mean((prediction - target)^2)".to_owned());
    BlockInfo {
        spec,
        texts: None,
        acceptance: Acceptance::NotChecked,
        file: None,
        refuses_tokens: false,
    }
}

pub fn started(step: u64) -> JobMessage {
    JobMessage::Event(Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    })
}

pub fn step(step: u64, loss: f64) -> JobMessage {
    JobMessage::Event(Event::Step {
        step,
        loss,
        learning_rate: 0.1,
    })
}

/// A piece of an answer of "Try it": the token `text`.
pub fn token(text: &str) -> JobMessage {
    let chosen = TryOutChance {
        id: 0,
        name: self::text(text, text),
        probability: 0.5,
    };
    JobMessage::Output(TryOutOutput::Token {
        index: 0,
        text: text.to_owned(),
        best: vec![chosen.clone()],
        chosen,
    })
}

pub fn script() -> Vec<(u64, JobMessage)> {
    vec![
        (0, started(0)),
        (100, step(1, 2.0)),
        (200, step(2, 1.5)),
        (300, step(3, 1.0)),
        (
            300,
            JobMessage::Event(Event::Finished { step: 3, loss: 1.0 }),
        ),
        (300, JobMessage::Ended(JobEnd::Finished)),
    ]
}

pub fn new_project(folder: &str) -> NewProject {
    NewProject {
        template: "tiny-mlp".to_owned(),
        folder: PathBuf::from(folder),
        name: "Tiny".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::De,
    }
}

pub fn fake(clock: &Arc<ManualClock>) -> FakeCore {
    FakeCore::builder()
        .clock(Arc::clone(clock) as Arc<dyn Clock>)
        .template(template())
        .graph("graphs/main.json", graph())
        .recipe("recipes/train.json", recipe())
        .block(block("std.mse"))
        .run_script(script())
        .build()
}
