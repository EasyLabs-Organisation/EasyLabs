//! Preparing a [`FakeCore`].

use super::{CheckRule, FakeCore, Script, Setup, planned::Planned, state::FakeState};
use crate::{
    BlockInfo, Clock, CoreFailure, CoreMethod, DatasetInfo, GraphCheck, JobMessage, SplitIntegrity,
    SystemClock, TemplateInfo,
};
use easylabs_api::{CommandSpec, DeviceInfo};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, Graph, Hardware, Recipe, SCHEMA_VERSION,
};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// Prepares what a [`FakeCore`] knows and how it behaves.
pub struct FakeCoreBuilder {
    setup: Setup,
    failures: BTreeMap<CoreMethod, CoreFailure>,
    pub(super) planned: Planned,
}

impl FakeCoreBuilder {
    pub(super) fn new() -> Self {
        Self {
            setup: Setup {
                clock: Arc::new(SystemClock::new()),
                hardware: FakeCore::HARDWARE,
                templates: Vec::new(),
                graphs: BTreeMap::new(),
                recipes: BTreeMap::new(),
                blocks: Vec::new(),
                check: CheckRule::Fixed(GraphCheck::default()),
                datasets: Vec::new(),
                previews: BTreeMap::new(),
                devices: Vec::new(),
                commands: Vec::new(),
                run_scripts: Vec::new(),
                run_names: Vec::new(),
            },
            failures: BTreeMap::new(),
            planned: Planned::default(),
        }
    }

    /// The clock that times the scripts of jobs; the real clock if not set.
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.setup.clock = clock;
        self
    }

    /// The hardware the limits of new projects are worked out for; [`FakeCore::HARDWARE`]
    /// if not set.
    #[must_use]
    pub fn hardware(mut self, hardware: Hardware) -> Self {
        self.setup.hardware = hardware;
        self
    }

    /// A template a project can be made from.
    #[must_use]
    pub fn template(mut self, template: TemplateInfo) -> Self {
        self.setup.templates.push(template);
        self
    }

    /// A graph file every new project gets, at `path`.
    #[must_use]
    pub fn graph(mut self, path: &str, graph: Graph) -> Self {
        self.setup.graphs.insert(path.to_owned(), graph);
        self
    }

    /// A recipe file every new project gets, at `path`.
    #[must_use]
    pub fn recipe(mut self, path: &str, recipe: Recipe) -> Self {
        self.setup.recipes.insert(path.to_owned(), recipe);
        self
    }

    /// A block every project can use.
    #[must_use]
    pub fn block(mut self, block: BlockInfo) -> Self {
        self.setup.blocks.push(block);
        self
    }

    /// The answer to every check of a graph; no problems if not set.
    #[must_use]
    pub fn check_result(mut self, check: GraphCheck) -> Self {
        self.setup.check = CheckRule::Fixed(check);
        self
    }

    /// Works out the answer to a check from the graph, for tests where it depends on it.
    #[must_use]
    pub fn check_rule(
        mut self,
        rule: impl Fn(&Graph) -> GraphCheck + Send + Sync + 'static,
    ) -> Self {
        self.setup.check = CheckRule::Computed(Box::new(rule));
        self
    }

    /// A dataset every new project gets.
    #[must_use]
    pub fn dataset(mut self, dataset: DatasetInfo) -> Self {
        self.setup
            .datasets
            .retain(|known| known.manifest.name != dataset.manifest.name);
        self.setup.datasets.push(dataset);
        self
    }

    /// The entries of `split` of `dataset`. A dataset or split not known yet is added with
    /// a made-up description.
    #[must_use]
    pub fn dataset_preview(mut self, dataset: &str, split: &str, items: Vec<String>) -> Self {
        let index = match self
            .setup
            .datasets
            .iter()
            .position(|known| known.manifest.name == dataset)
        {
            Some(index) => index,
            None => {
                self.setup.datasets.push(made_up_dataset(dataset));
                self.setup.datasets.len() - 1
            }
        };
        let known = &mut self.setup.datasets[index];
        if !known
            .manifest
            .splits
            .iter()
            .any(|known| known.name == split)
        {
            known.manifest.splits.push(made_up_split(dataset, split));
            known
                .splits
                .push((split.to_owned(), SplitIntegrity::NotChecked));
        }
        self.setup
            .previews
            .insert((dataset.to_owned(), split.to_owned()), items);
        self
    }

    /// A device; without any, the core offers the processor alone.
    #[must_use]
    pub fn device(mut self, device: DeviceInfo) -> Self {
        self.setup.devices.push(device);
        self
    }

    /// A command of the command line.
    #[must_use]
    pub fn command(mut self, command: CommandSpec) -> Self {
        self.setup.commands.push(command);
        self
    }

    /// The messages of a run, each with its time in milliseconds after the start. Runs use
    /// the scripts in the order they were given; once all are used, the last one again.
    /// Without a script, a run starts and finishes at once.
    #[must_use]
    pub fn run_script(mut self, script: Vec<(u64, JobMessage)>) -> Self {
        self.setup.run_scripts.push(Script(script));
        self
    }

    /// What the runs are called, in the order they are started; those after them, and all of
    /// them if not set, are called `run-` and their number.
    #[must_use]
    pub fn run_names(mut self, names: &[&str]) -> Self {
        self.setup.run_names = names.iter().map(|name| (*name).to_owned()).collect();
        self
    }

    /// How long every call waits before it answers, in real time, until
    /// [`FakeCore::set_delay`] says otherwise. Calls with a
    /// [`TaskContext`](crate::TaskContext) stop waiting when it is cancelled.
    #[must_use]
    pub fn delay(mut self, delay: Duration) -> Self {
        self.planned.delay = delay;
        self
    }

    /// Makes every call of `method` fail with `failure`, until
    /// [`FakeCore::set_failure`] says otherwise.
    #[must_use]
    pub fn fail(mut self, method: CoreMethod, failure: CoreFailure) -> Self {
        self.failures.insert(method, failure);
        self
    }

    /// The prepared core.
    pub fn build(self) -> FakeCore {
        FakeCore {
            setup: self.setup,
            state: std::sync::Mutex::new(FakeState::new(self.failures)),
            planned: std::sync::Mutex::new(self.planned),
        }
    }
}

fn made_up_dataset(name: &str) -> DatasetInfo {
    DatasetInfo {
        file: format!("data/{name}.json"),
        manifest: DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            title: None,
            format: DatasetFormat::Text,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: Vec::new(),
        },
        splits: Vec::new(),
    }
}

pub(super) fn made_up_split(dataset: &str, split: &str) -> DatasetSplit {
    DatasetSplit {
        name: split.to_owned(),
        file: format!("data/{dataset}/{split}.txt"),
        sha256: "0".repeat(64),
        bytes: 0,
    }
}
