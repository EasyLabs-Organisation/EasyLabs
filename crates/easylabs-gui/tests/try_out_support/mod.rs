//! Helpers for the tests of the window "Try it": finished runs in a stand-in core, models
//! that take one kind of input each, and a window with "Try it" open.

#![allow(dead_code)]

use crate::common::{
    WIDE, harness_with, open_project, project_folder, save_settings, scratch_folder, services,
    wait_until_idle,
};
use easylabs_core::command_specs;
use easylabs_gui::{App, Areas};
use easylabs_i18n::Language;
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, Event, Graph, Recipe, SCHEMA_VERSION, SafetyProfile,
    StartWeights,
};
use easylabs_workbench::{
    AppSettings, Arrangement, Clock, Core as _, Difficulty, FakeCore, FakeTryOut, JobEnd,
    JobMessage, LocalizedText, ManualClock, NewProject, ProjectInfo, RunId, TaskContext,
    TemplateInfo, TryOutCheckpoint, TryOutExample, TryOutInput, TryOutModel,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The milliseconds between two pieces of an answer.
pub const PACE: u64 = 10;

pub fn text(en: &str, de: &str) -> LocalizedText {
    LocalizedText {
        en: en.to_owned(),
        de: de.to_owned(),
    }
}

/// A model that knows the letters a to f, of `run`, with checkpoints after 2 and 4 steps
/// and two examples.
pub fn letters(run: &str) -> TryOutModel {
    TryOutModel {
        run: RunId::new(run),
        checkpoints: [2, 4]
            .map(|step| TryOutCheckpoint {
                name: format!("checkpoints/part1/step{step}.safetensors"),
                step,
            })
            .to_vec(),
        input: TryOutInput::Characters {
            known: "abcdef".chars().map(String::from).collect(),
        },
        context: 8,
        classes: Vec::new(),
        examples: vec![
            TryOutExample {
                input: "abc".to_owned(),
                answer: Some(text("d", "d")),
            },
            TryOutExample {
                input: "fed".to_owned(),
                answer: None,
            },
        ],
    }
}

/// A model of `run` that says "no" or "yes" to a row of letters.
pub fn classes(run: &str) -> TryOutModel {
    TryOutModel {
        classes: vec![text("no", "nein"), text("yes", "ja")],
        examples: vec![TryOutExample {
            input: "abba".to_owned(),
            answer: Some(text("yes", "ja")),
        }],
        ..letters(run)
    }
}

/// What the core offers with `models`: a piece of an answer every [`PACE`].
pub fn offering(models: Vec<TryOutModel>) -> FakeTryOut {
    FakeTryOut {
        models: Some(models),
        pace_ms: PACE,
        ..FakeTryOut::default()
    }
}

fn block(id: &str) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    }
}

fn recipe() -> Recipe {
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: "graphs/main.json".to_owned(),
        data: "data/tiny.json".to_owned(),
        loss: block("std.cross_entropy"),
        optimizer: block("std.sgd"),
        schedule: block("std.constant"),
        steps: 4,
        batch: 4,
        seed: 1,
        device: DeviceChoice::Cpu,
        checkpoint_every: 2,
        start: None,
        adapter: None,
        preference: None,
    }
}

fn graph() -> Graph {
    Graph::from_json(
        br#"{"schema_version": 1, "name": "main", "nodes": [
            {"id": "ids", "block": "std.input_ids"}
        ], "outputs": [{"node": "ids", "port": "out"}]}"#,
    )
    .unwrap()
}

/// The messages of a run of 4 steps, all at once; with `checkpoint` it writes one at its
/// end, and before that one after each of the steps `earlier`. Unless it is `finished`, it was
/// stopped there and can go on.
fn script(checkpoint: bool, earlier: &[u64], finished: bool) -> Vec<(u64, JobMessage)> {
    let mut events = vec![Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    }];
    let done = |step| Event::Step {
        step,
        loss: 1.5,
        learning_rate: 0.1,
    };
    let saved = |step| Event::Checkpoint {
        step,
        file: format!("checkpoints/part1/step{step}.safetensors"),
        sha256: "0".repeat(64),
    };
    for step in earlier {
        events.extend([done(*step), saved(*step)]);
    }
    events.push(done(4));
    if checkpoint {
        events.push(saved(4));
    }
    let end = if finished {
        events.push(Event::Finished { step: 4, loss: 1.5 });
        JobEnd::Finished
    } else {
        events.push(Event::Cancelled { step: 4 });
        JobEnd::Cancelled
    };
    events
        .into_iter()
        .map(JobMessage::Event)
        .chain([JobMessage::Ended(end)])
        .map(|message| (0, message))
        .collect()
}

/// A window on a project with runs, and "Try it" open in it.
pub struct TryOut {
    pub harness: Harness<'static, App>,
    pub core: Arc<FakeCore>,
    pub clock: Arc<ManualClock>,
    pub project: ProjectInfo,
}

/// How a test wants its window.
pub struct Setup {
    /// The number of finished runs, `run-1` the oldest.
    pub runs: usize,
    /// What the runs are called instead, the oldest first.
    pub names: Vec<&'static str>,
    /// Whether the runs have a checkpoint.
    pub checkpoints: bool,
    /// The steps before the last one after which they have one, too.
    pub earlier: Vec<u64>,
    /// Whether the runs reached their last step; otherwise they can go on.
    pub finished: bool,
    /// What the recipe of the project begins with. The runs began with random numbers.
    pub recipe_start: Option<StartWeights>,
    pub try_out: FakeTryOut,
    /// The profile of the project.
    pub profile: SafetyProfile,
    pub language: Language,
    pub settings: Box<dyn Fn(&mut AppSettings)>,
    pub size: Vec2,
}

impl Setup {
    /// One finished run per model of `try_out`, in English, in a wide window. The arrangement is
    /// the one for experts, in which nothing of "Try it" is folded away.
    pub fn new(try_out: FakeTryOut) -> Self {
        Self {
            runs: try_out.models.as_ref().map_or(0, Vec::len),
            names: Vec::new(),
            checkpoints: true,
            earlier: Vec::new(),
            finished: true,
            recipe_start: None,
            try_out,
            profile: SafetyProfile::Learning,
            language: Language::En,
            settings: Box::new(|settings| settings.workspace.arrangement = Arrangement::Expert),
            size: WIDE,
        }
    }

    /// The same in `language`.
    pub fn language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    /// The window with the project open, before "Try it" is opened.
    pub fn closed(self, test: &str) -> TryOut {
        let scratch = scratch_folder(test);
        save_settings(&scratch, |settings| {
            settings.language = Some(self.language);
            (self.settings)(settings);
        });
        let clock = Arc::new(ManualClock::new(0));
        let next = Recipe {
            start: self.recipe_start,
            ..recipe()
        };
        let mut builder = FakeCore::builder()
            .clock(Arc::clone(&clock) as Arc<dyn Clock>)
            .template(TemplateInfo {
                id: "tiny".to_owned(),
                title: text("Tiny network", "Kleines Netz"),
                summary: text("Learns a pattern.", "Lernt ein Muster."),
                explanation: text("A small example.", "Ein kleines Beispiel."),
                own_text: false,
                difficulty: Difficulty::Beginner,
            })
            .graph("graphs/main.json", graph())
            .recipe("recipes/default.json", next)
            .run_script(script(self.checkpoints, &self.earlier, self.finished))
            .run_names(&self.names)
            .fake_try_out(self.try_out);
        // The real descriptions, so that the lines shown are those the program takes.
        for command in command_specs() {
            builder = builder.command(command);
        }
        let core = Arc::new(builder.build());
        let project = core
            .create_project(
                &NewProject {
                    template: "tiny".to_owned(),
                    folder: project_folder(&scratch),
                    name: "Demo".to_owned(),
                    profile: self.profile,
                    language: self.language,
                },
                &TaskContext::detached(),
            )
            .unwrap();
        let confirm_free = self.profile == SafetyProfile::Free;
        for _ in 0..self.runs {
            core.start_run(&project, &recipe(), confirm_free).unwrap();
            core.pump();
        }
        assert!(core.active_jobs().is_empty(), "the runs are finished");
        let services = services(Arc::clone(&core), &scratch);
        let mut harness = harness_with(services, Areas::standard(), self.size);
        open_project(&mut harness);
        TryOut {
            harness,
            core,
            clock,
            project,
        }
    }

    /// The window with "Try it" open and everything read.
    pub fn open(self, test: &str) -> TryOut {
        let mut window = self.closed(test);
        window.open();
        window
    }
}

impl TryOut {
    /// Opens "Try it" with its key and waits until everything is read.
    #[track_caller]
    pub fn open(&mut self) {
        self.press(Modifiers::CTRL, Key::T);
        assert!(self.is_open());
    }

    /// Lets the window come to rest: what was asked for is started, and what ended may lead
    /// to the next piece of work, as the runs are read before their models.
    #[track_caller]
    pub fn rest(&mut self) {
        for _ in 0..3 {
            self.harness.run();
            wait_until_idle(&mut self.harness);
        }
    }

    /// Presses `key` with `modifiers` and waits for the background work.
    #[track_caller]
    pub fn press(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.rest();
    }

    pub fn is_open(&self) -> bool {
        self.harness.state().state().try_out_open
    }

    /// The text `key` in the language of the window.
    pub fn text(&self, key: &str) -> String {
        self.harness.state().texts().text(key)
    }

    /// The text `key` with `args`.
    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.harness.state().texts().format(key, args)
    }

    /// Whether a node whose name or value contains `part` is there.
    pub fn shows(&self, part: &str) -> bool {
        self.count(part) > 0
    }

    /// The number of nodes whose name or value contains `part`. The rows of a text that is in
    /// view are nodes of their own beside it; they do not count.
    pub fn count(&self, part: &str) -> usize {
        self.harness
            .root()
            .query_all_by(|node| {
                node.role() != Role::TextRun
                    && (node.label().is_some_and(|label| label.contains(part))
                        || node.value().is_some_and(|value| value.contains(part)))
            })
            .count()
    }

    /// Fails unless the text `key` is shown.
    #[track_caller]
    pub fn expect(&self, key: &str) {
        let text = self.text(key);
        assert!(self.shows(&text), "“{text}” is shown");
    }

    /// The names of the bars, from top to bottom.
    pub fn bars(&self) -> Vec<String> {
        self.harness
            .root()
            .query_all_by(|node| node.role() == Role::ProgressIndicator)
            .filter_map(|node| node.accesskit_node().label())
            .filter(|label| label.contains('%'))
            .collect()
    }

    /// Whether the button with the text `key` can be used.
    #[track_caller]
    pub fn enabled(&self, key: &str) -> bool {
        let label = self.text(key);
        !self
            .harness
            .get_by_role_and_label(Role::Button, &label)
            .accesskit_node()
            .is_disabled()
    }

    /// Presses the button with the text `key` and waits for the background work.
    #[track_caller]
    pub fn click(&mut self, key: &str) {
        let label = self.text(key);
        self.press_node(Role::Button, &label);
    }

    /// Presses the button with the text `key` in the header of the window and waits for the
    /// background work.
    #[track_caller]
    pub fn click_in_header(&mut self, key: &str) {
        let (header, label) = (self.text("shell.header"), self.text(key));
        let header = self.harness.get_by_role_and_label(Role::Region, &header);
        header
            .get_by_role_and_label(Role::Button, &label)
            .click_accesskit();
        self.rest();
    }

    /// Presses the control with `role` and `label` and waits for the background work.
    #[track_caller]
    pub fn press_node(&mut self, role: Role, label: &str) {
        self.harness
            .get_by_role_and_label(role, label)
            .click_accesskit();
        self.rest();
    }

    /// Chooses `entry` in the last list named by the text `key`.
    #[track_caller]
    pub fn choose(&mut self, key: &str, entry: &str) {
        let label = self.text(key);
        self.harness
            .get_all_by_role_and_label(Role::ComboBox, &label)
            .next_back()
            .expect("the list is there")
            .click_accesskit();
        self.harness.run();
        self.press_node(Role::Button, entry);
    }

    /// Starts one more run, which the window sees while it goes on.
    #[track_caller]
    pub fn begin_training(&mut self) {
        self.core
            .start_run(&self.project, &recipe(), false)
            .unwrap();
        self.rest();
        assert_eq!(self.core.active_jobs().len(), 1, "the run goes on");
    }

    /// Trains one more run to its end while the window is there.
    pub fn train(&self) {
        self.core
            .start_run(&self.project, &recipe(), false)
            .unwrap();
        self.core.pump();
    }

    /// Lets `pieces` more pieces of an answer arrive.
    pub fn arrive(&mut self, pieces: u64) {
        self.clock.advance(pieces * PACE);
        self.core.pump();
        self.harness.run();
    }

    /// The answers asked for so far.
    pub fn asked(&self) -> Vec<easylabs_workbench::TryOutRequest> {
        self.core.fake_try_out(|try_out| try_out.asked.clone())
    }
}
