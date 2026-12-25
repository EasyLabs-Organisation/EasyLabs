//! Helpers for the tests of the area Design: blocks that passed their check, a graph kept
//! in a store in memory, and a window on Design with that graph open.

#![allow(dead_code)]

use crate::common::{
    FixedFolder, PATIENCE, PROJECTS_NOWHERE, WIDE, harness_with_options, open_project,
    project_folder, save_settings, scratch_folder, services, settle, wait_until_idle,
};
use easylabs_api::{
    BlockKind, BlockSpec, GradientCheck, InputSpec, OutputSpec, ParamKind, ParamSpec,
};
use easylabs_graph_model::GraphLayout;
use easylabs_gui::{
    App, AppOptions, AreaView, Areas, CoreGraphStore, DesignArea, DesignEvent, DesignSignals,
    ExternalOpener, GraphStore, MemoryGraphStore,
};
use easylabs_i18n::{Language, language_tag};
use easylabs_ir::SafetyProfile;
use easylabs_ir::{BlockId, Graph, Node, NodeId, ParamValue, PortRef, SCHEMA_VERSION};
use easylabs_learn::AppState as _;
use easylabs_workbench::{
    Acceptance, AppSettings, BlockInfo, BlockTexts, Clock, Core, DEFAULT_QUIET_MS, Difficulty,
    FakeCore, FakeCoreBuilder, LocalizedText, ManualClock, Navigation, NewProject, TaskContext,
    TemplateInfo,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, Vec2, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where the graph of the test project lies.
pub const MAIN: &str = "graphs/main.json";

/// A block that reads a batch and passes it on.
pub fn input_block() -> BlockInfo {
    let spec = BlockSpec {
        inputs: vec![InputSpec::fed("x", "The numbers of the batch.")],
        outputs: vec![OutputSpec::new("y", "The same numbers.")],
        ..BlockSpec::native("std.input", BlockKind::Layer, "Input", "Reads the data.")
    };
    passed(spec)
}

/// A layer with a required width.
pub fn linear_block() -> BlockInfo {
    let spec = BlockSpec {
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
            )
            .advanced(),
        ],
        inputs: vec![InputSpec::wired("x", "What the layer works on.")],
        outputs: vec![OutputSpec::new("y", "The result.")],
        ..BlockSpec::native("std.linear", BlockKind::Layer, "Linear", "A linear layer.")
    };
    passed(spec)
}

/// `block` with its texts in German too, as the blocks have that come with the program: its title,
/// what it does, and what each of `params` is for.
fn with_german(
    mut block: BlockInfo,
    title: &str,
    summary: &str,
    params: &[(&str, &str)],
) -> BlockInfo {
    let spec = &block.spec;
    let params = params.iter().map(|(name, german)| {
        let english = spec.param(name).map_or("", |param| param.summary.as_str());
        ((*name).to_owned(), text(english, german))
    });
    block.texts = Some(BlockTexts {
        title: text(&spec.title, title),
        summary: text(&spec.summary, summary),
        params: params.collect(),
        inputs: BTreeMap::new(),
    });
    block
}

/// `spec` as a block that passed its acceptance check.
pub fn passed(spec: BlockSpec) -> BlockInfo {
    BlockInfo {
        spec,
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    }
}

/// The graph of the template `name` that comes with the program, here called "model", and all
/// layers that come with it, by their names in `language`.
pub fn template(name: &str, language: Language) -> (Graph, Vec<BlockInfo>) {
    let read = |file: String| {
        let path = format!("{}/../easylabs-std/{file}", env!("CARGO_MANIFEST_DIR"));
        std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    let graph = Graph::from_json(&read(format!("templates/{name}/graph.json")));
    let mut graph = graph.expect("the template is a graph");
    graph.name = "model".to_owned();
    let known = read(format!("texts/blocks.{}.json", language_tag(language)));
    let known: serde_json::Value = serde_json::from_slice(&known).expect("the texts are read");
    let known = known["blocks"].as_array().expect("there are blocks").iter();
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let names = |ports: &serde_json::Value| -> Vec<String> {
        let ports = ports.as_array().into_iter().flatten();
        ports.map(|port| text(&port["name"])).collect()
    };
    let blocks = known.filter(|block| block["kind"] == "layer").map(|block| {
        let (id, title) = (text(&block["id"]), text(&block["title"]));
        let input = if id == "std.input_ids" {
            InputSpec::fed
        } else {
            InputSpec::wired
        };
        let inputs = names(&block["inputs"]);
        let outputs = names(&block["outputs"]);
        passed(BlockSpec {
            inputs: inputs
                .iter()
                .map(|name| input(name, "It is read."))
                .collect(),
            outputs: outputs
                .iter()
                .map(|name| OutputSpec::new(name, "It is given out."))
                .collect(),
            ..BlockSpec::native(&id, BlockKind::Layer, &title, "A layer.")
        })
    });
    (graph, blocks.collect())
}

/// A graph called `name` with `nodes` and no outputs.
pub fn graph(name: &str, nodes: Vec<Node>) -> Graph {
    Graph {
        schema_version: SCHEMA_VERSION,
        name: name.to_owned(),
        nodes,
        outputs: Vec::new(),
    }
}

/// A node `id` of `block` reading `inputs` (input name, node, port) with `params`.
pub fn node(
    id: &str,
    block: &str,
    inputs: &[(&str, &str, &str)],
    params: &[(&str, ParamValue)],
) -> Node {
    Node {
        id: NodeId::new(id),
        block: BlockId::new(block),
        inputs: inputs
            .iter()
            .map(|(input, from, port)| {
                (
                    (*input).to_owned(),
                    PortRef {
                        node: NodeId::new(*from),
                        port: (*port).to_owned(),
                    },
                )
            })
            .collect(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// A window on Design with a project whose graph is `graph`, read through a store in memory
/// or, with [`Setup::on_core`], through the fake core (`store` is then empty).
pub struct Design {
    pub harness: Harness<'static, App>,
    pub store: MemoryGraphStore,
    pub signals: DesignSignals,
    pub core: Arc<FakeCore>,
    pub folder: PathBuf,
    /// The clock of the window: it stands still until the test moves it, so that a check
    /// that waits for a quiet moment after an edit starts only when the test says so.
    pub clock: Arc<ManualClock>,
}

/// How a test wants its window.
pub struct Setup {
    pub graph: Graph,
    /// Whether the project has a graph at all.
    pub has_graph: bool,
    /// The blocks every project knows.
    pub blocks: Vec<BlockInfo>,
    pub core: Box<dyn FnOnce(FakeCoreBuilder) -> FakeCoreBuilder>,
    pub settings: Box<dyn FnOnce(&mut AppSettings)>,
    pub size: Vec2,
    pub hold_load: bool,
    /// How long something is read before the window says so.
    pub shown_after: Duration,
    pub layout: Option<GraphLayout>,
    pub folder: Option<PathBuf>,
    /// The clock that stands still unless the test moves it; `None` for a fresh one at 0.
    pub clock: Option<Arc<ManualClock>>,
    /// Whether the graphs are read and written by the core, as in the program.
    pub on_core: bool,
    /// A view in place of the one of its area.
    pub other_view: Option<Box<dyn AreaView>>,
    /// What opens files in an editor in place of the program of the system.
    pub opener: Option<Arc<dyn ExternalOpener>>,
}

impl Setup {
    /// `graph`, the blocks Input and Linear, English, a wide window.
    pub fn new(graph: Graph) -> Self {
        let params = [
            ("dim", "Wie viele Zahlen die Schicht ausgibt."),
            ("bias", "Addiert einen Bias."),
        ];
        let input = with_german(input_block(), "Eingang", "Liest die Daten.", &[]);
        let linear = with_german(linear_block(), "Linear", "Eine lineare Schicht.", &params);
        Self {
            graph,
            has_graph: true,
            blocks: vec![input, linear],
            core: Box::new(|builder| builder),
            settings: Box::new(|_| {}),
            size: WIDE,
            hold_load: false,
            shown_after: Duration::ZERO,
            layout: None,
            folder: None,
            clock: None,
            on_core: false,
            other_view: None,
            opener: None,
        }
    }

    /// The same with a project that has no graph.
    pub fn without_graph(mut self) -> Self {
        self.has_graph = false;
        self
    }

    /// The same with `opener` in place of the editor of the system.
    pub fn opener(mut self, opener: Arc<dyn ExternalOpener>) -> Self {
        self.opener = Some(opener);
        self
    }

    /// The same with the graphs read and written by the core, as in the program.
    pub fn on_core(mut self) -> Self {
        self.on_core = true;
        self
    }

    /// The same with `view` in place of the view of its area.
    pub fn other_view(mut self, view: impl AreaView + 'static) -> Self {
        self.other_view = Some(Box::new(view));
        self
    }

    /// The same with `blocks` in place of the two usual ones.
    pub fn blocks(mut self, blocks: Vec<BlockInfo>) -> Self {
        self.blocks = blocks;
        self
    }

    /// The same with the fake core changed by `change`.
    pub fn core(
        mut self,
        change: impl FnOnce(FakeCoreBuilder) -> FakeCoreBuilder + 'static,
    ) -> Self {
        self.core = Box::new(change);
        self
    }

    /// The same with the settings changed by `change`.
    pub fn settings(mut self, change: impl FnOnce(&mut AppSettings) + 'static) -> Self {
        self.settings = Box::new(change);
        self
    }

    /// The same with `layout` stored next to the graph.
    pub fn layout(mut self, layout: GraphLayout) -> Self {
        self.layout = Some(layout);
        self
    }

    /// The same with the project in `folder`, a folder that needs not exist: the fake core
    /// keeps everything in memory.
    pub fn folder(mut self, folder: &str) -> Self {
        self.folder = Some(PathBuf::from(folder));
        self
    }

    /// The same with a clock that stands still unless the test moves it: no time passes on
    /// its own, so nothing that waits for a quiet moment (the automatic check) happens by
    /// itself, however slow the machine.
    pub fn still_clock(mut self) -> Self {
        self.clock = Some(Arc::new(ManualClock::new(0)));
        self
    }

    /// The same in a window of `size`.
    pub fn size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }
}

fn text(en: &str, de: &str) -> LocalizedText {
    LocalizedText {
        en: en.to_owned(),
        de: de.to_owned(),
    }
}

/// The fake core of a test: one template, the graph listed in the project, and `blocks`.
fn core_for(
    setup_graph: Option<&Graph>,
    blocks: Vec<BlockInfo>,
    change: Box<dyn FnOnce(FakeCoreBuilder) -> FakeCoreBuilder>,
) -> Arc<FakeCore> {
    let builder = FakeCore::builder().template(TemplateInfo {
        id: "tiny".to_owned(),
        title: text("Tiny network", "Kleines Netz"),
        summary: text("Learns a pattern.", "Lernt ein Muster."),
        explanation: text("A small example.", "Ein kleines Beispiel."),
        own_text: false,
        difficulty: Difficulty::Beginner,
    });
    let builder = match setup_graph {
        Some(graph) => builder.graph(MAIN, graph.clone()),
        None => builder,
    };
    let builder = blocks.into_iter().fold(builder, FakeCoreBuilder::block);
    Arc::new(change(builder).build())
}

/// Opens a window for `test` as `setup` says, opens the project and goes to Design; with
/// `hold_load` the read of the graph is held until the test lets it go.
pub fn design(test: &str, setup: Setup) -> Design {
    let scratch = scratch_folder(test);
    let Setup {
        graph,
        has_graph,
        blocks,
        core,
        settings,
        size,
        hold_load,
        shown_after,
        layout,
        folder,
        clock,
        on_core,
        other_view,
        opener,
    } = setup;
    save_settings(&scratch, |all| {
        all.language = Some(Language::En);
        all.workspace.navigation = Navigation::TopBar;
        settings(all);
    });
    let core = core_for(has_graph.then_some(&graph), blocks, core);
    let folder = folder.unwrap_or_else(|| project_folder(&scratch));
    let request = NewProject {
        template: "tiny".to_owned(),
        folder: folder.clone(),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    core.create_project(&request, &TaskContext::detached())
        .unwrap();
    let store = if on_core {
        if let Some(layout) = layout {
            assert!(core.set_layout(&folder, MAIN, Ok(layout)));
        }
        MemoryGraphStore::new()
    } else if has_graph {
        MemoryGraphStore::new().with_graph(&folder, MAIN, graph, layout)
    } else {
        MemoryGraphStore::new()
    };
    if hold_load {
        store.hold(easylabs_gui::StoreCall::Load);
    }
    let signals = DesignSignals::default();
    let graphs: Arc<dyn GraphStore> = if on_core {
        Arc::new(CoreGraphStore::new(Arc::clone(&core) as Arc<dyn Core>))
    } else {
        Arc::new(store.clone())
    };
    let area = DesignArea::with_store(graphs).with_signals(signals.clone());
    let mut areas = Areas::standard().with(Box::new(area));
    if let Some(view) = other_view {
        areas = areas.with(view);
    }
    // The window always runs on a clock that stands still until the test moves it.
    let clock = clock.unwrap_or_else(|| Arc::new(ManualClock::new(0)));
    let mut services = services(Arc::clone(&core), &scratch)
        .with_files(Arc::new(FixedFolder(folder.clone())))
        .with_projects_folder(PROJECTS_NOWHERE)
        .with_clock(Arc::clone(&clock) as Arc<dyn Clock>);
    if let Some(opener) = opener {
        services = services.with_opener(opener);
    }
    let options = AppOptions {
        reduce_motion: true,
        messages_stay: true,
        task_rows_after: shown_after,
        ..AppOptions::default()
    };
    let mut harness = harness_with_options(services, areas, size, options);
    wait_until_idle(&mut harness);
    if hold_load {
        return Design {
            harness,
            store,
            signals,
            core,
            folder,
            clock,
        };
    }
    open_project(&mut harness);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num2);
    let opened = signals.clone();
    settle(&mut harness, "the graph opens", move |app| {
        opened.facts().current_graph().is_some() == has_graph && !app.is_busy()
    });
    let mut design = Design {
        harness,
        store,
        signals,
        core,
        folder,
        clock,
    };
    design.idle();
    design
}

impl Design {
    /// Waits until no background task runs and the window rests.
    #[track_caller]
    pub fn idle(&mut self) {
        settle(&mut self.harness, "the background tasks end", |app| {
            !app.is_busy()
        });
    }

    /// Steps frames until `done` holds, without waiting for the window to rest (a task the
    /// test holds keeps it busy); fails after [`PATIENCE`].
    #[track_caller]
    pub fn wait_for(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        loop {
            self.harness.step();
            if done(self) {
                return;
            }
            assert!(started.elapsed() < PATIENCE, "gave up waiting: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Steps `count` frames.
    pub fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.harness.step();
        }
    }

    /// Moves the still clock on by the quiet time after an edit, and lets the automatic check
    /// that is then due run to its end.
    #[track_caller]
    pub fn quiet_moment_passes(&mut self) {
        let clock = &self.clock;
        clock.advance(DEFAULT_QUIET_MS);
        self.harness.step();
        self.idle();
    }

    /// The graph as the area has it now.
    pub fn graph(&self) -> Graph {
        self.signals
            .facts()
            .current_graph()
            .cloned()
            .expect("a graph is open")
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<DesignEvent> {
        self.signals.drain()
    }

    /// Whether the window counts unsaved changes in the open project.
    pub fn unsaved(&self) -> bool {
        self.harness
            .state()
            .state()
            .project
            .as_ref()
            .is_some_and(|project| project.unsaved)
    }

    /// Clicks the control with `role` and `label` and waits until the window rests.
    #[track_caller]
    pub fn click(&mut self, role: Role, label: &str) {
        self.harness
            .get_by_role_and_label(role, label)
            .scroll_to_me();
        self.harness.run();
        self.harness.get_by_role_and_label(role, label).click();
        self.harness.run();
        self.idle();
    }

    /// Presses `key` with `modifiers` and waits until the window rests.
    #[track_caller]
    pub fn press(&mut self, modifiers: Modifiers, key: Key) {
        self.harness.key_press_modifiers(modifiers, key);
        self.harness.run();
        self.idle();
    }

    /// Whether a node with exactly `label` is shown.
    pub fn shown(&self, label: &str) -> bool {
        self.harness
            .root()
            .query_all_by(|node| {
                node.label().as_deref() == Some(label) || node.value().as_deref() == Some(label)
            })
            .next()
            .is_some()
    }

    /// Whether a node whose label or value contains `part` is shown.
    pub fn shown_containing(&self, part: &str) -> bool {
        self.harness
            .root()
            .query_all_by(|node| {
                node.label().is_some_and(|label| label.contains(part))
                    || node.value().is_some_and(|value| value.contains(part))
            })
            .next()
            .is_some()
    }

    /// Every label and value shown, for a failing assertion.
    pub fn labels(&self) -> Vec<String> {
        self.harness
            .root()
            .query_all_by(|node| node.label().is_some() || node.value().is_some())
            .map(|node| {
                format!(
                    "{:?} {:?} {:?}",
                    node.accesskit_node().role(),
                    node.accesskit_node().label().unwrap_or_default(),
                    node.accesskit_node().value().unwrap_or_default()
                )
            })
            .collect()
    }

    /// Puts the keyboard focus on the canvas of the graph called `name`.
    pub fn focus_canvas(&mut self, name: &str) {
        let id = easylabs_graph_view::canvas_id(name).accesskit_id();
        self.harness
            .root()
            .query_by(|node| node.locate().0 == id)
            .expect("the canvas is shown")
            .focus();
        self.harness.run();
    }

    /// Clicks the node `id` on the canvas and waits until the window rests.
    #[track_caller]
    pub fn click_node(&mut self, id: &str) {
        self.click_node_now(id);
        self.harness.run();
        self.idle();
    }

    /// Clicks the node `id` on the canvas without waiting, also while the test holds a task.
    #[track_caller]
    pub fn click_node_now(&mut self, id: &str) {
        self.canvas_node(id).click();
    }

    /// Clicks the node `id` on the canvas with the right button and waits until the window
    /// rests.
    #[track_caller]
    pub fn right_click_node(&mut self, id: &str) {
        self.canvas_node(id).click_secondary();
        self.harness.run();
        self.idle();
    }

    /// Where the node `id` is drawn in the window, if it has a place there.
    pub fn place(&self, id: &str) -> Option<Rect> {
        let prefix = format!("{id} ");
        let at = self
            .harness
            .root()
            .query_all_by(|node| {
                node.role() == Role::Group
                    && node.label().is_some_and(|label| label.starts_with(&prefix))
            })
            .next()
            .and_then(|node| node.accesskit_node().bounding_box())?;
        Some(Rect::from_min_max(
            pos2(at.x0 as f32, at.y0 as f32),
            pos2(at.x1 as f32, at.y1 as f32),
        ))
    }

    /// The node `id` on the canvas.
    #[track_caller]
    fn canvas_node(&self, id: &str) -> egui_kittest::Node<'_> {
        let prefix = format!("{id} ");
        self.harness
            .root()
            .query_all_by(move |node| {
                node.role() == Role::Group
                    && node.label().is_some_and(|label| label.starts_with(&prefix))
            })
            .next()
            .unwrap_or_else(|| panic!("the node {id} is on the canvas: {:#?}", self.labels()))
    }
}
