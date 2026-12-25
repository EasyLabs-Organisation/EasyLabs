//! Helpers shared by the tests that run the real worker through the core.
#![allow(dead_code)]

use easylabs_core::{
    Core, CoreConfig, JobEnd, JobHandle, JobMessage, PROJECT_FILE, Project, RunOptions,
    TryOutOutput, WorkerProgram, WorkerTimes,
};
use easylabs_ir::{
    BlockId, BlockUse, DatasetFormat, DatasetManifest, DatasetSplit, Event, EventLog, Hardware,
    JsonFile, ParamValue, ProjectFile, Recipe, RequestedProfile, SCHEMA_VERSION, SafetyProfile,
    StartWeights, TomlFile, fingerprint,
};
use easylabs_weights::{WeightLimits, WeightsReader};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

/// The longest time one test with the real worker may take; past it the whole test program
/// stops with a failure, and the workers under the cap of its cores end with it.
pub const TEST_LIMIT: Duration = Duration::from_secs(1_200);
/// The longest time a test waits for one job to end.
pub const JOB_LIMIT: Duration = Duration::from_secs(600);

/// The code of a job that needs more memory than its cap. A Mac refuses no program memory: there
/// the core looks how much the worker holds, and ends it.
pub const OVER_THE_CAP: &str = if cfg!(target_os = "macos") {
    "EL-CORE-032"
} else {
    "EL-WORKER-005"
};

/// Stops the whole test program if it is still armed after its limit: no test may run
/// without end. Dropping it disarms it.
pub struct Watchdog {
    _armed: mpsc::Sender<()>,
}

impl Watchdog {
    /// A watchdog for the test `name` with the time `limit`.
    pub fn arm(name: &str, limit: Duration) -> Self {
        let (armed, disarmed) = mpsc::channel::<()>();
        let name = name.to_owned();
        thread::spawn(move || {
            if disarmed.recv_timeout(limit) == Err(RecvTimeoutError::Timeout) {
                eprintln!(
                    "the test {name} did not end within {} s; the test program stops",
                    limit.as_secs()
                );
                std::process::exit(101);
            }
        });
        Self { _armed: armed }
    }
}

/// A folder of its own for one test, removed again when the test ends in any way.
pub struct Scratch {
    pub root: PathBuf,
}

impl Scratch {
    /// A new, empty folder for the test `name`.
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-worker-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    /// The path `relative` inside the folder.
    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The settings of a core with the real worker on a machine with `memory_mib` MiB.
pub fn config(settings: &Path, memory_mib: u64) -> CoreConfig {
    CoreConfig {
        settings: settings.to_owned(),
        hardware: Hardware { memory_mib },
        worker: WorkerProgram::new(env!("CARGO_BIN_EXE_easylabs-worker")),
        times: WorkerTimes {
            greeting: Duration::from_secs(120),
            answer: Duration::from_secs(120),
            silence: Duration::from_secs(120),
            cancel: Duration::from_secs(30),
            exit: Duration::from_secs(30),
        },
    }
}

/// A project from a template and a core with the real worker.
pub struct Lab {
    pub scratch: Scratch,
    pub core: Core,
    pub project: Project,
    /// Dropped last, after the core has ended its workers.
    _watchdog: Watchdog,
}

impl Lab {
    /// A new lab with the template `tiny-bytes`, on a machine with 16 GiB.
    pub fn new(name: &str) -> Self {
        Self::from_template(name, "tiny-bytes")
    }

    /// A new lab with the template `template`, on a machine with 16 GiB.
    pub fn from_template(name: &str, template: &str) -> Self {
        let watchdog = Watchdog::arm(name, TEST_LIMIT);
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), 16_384));
        let project = core
            .create_project(&scratch.path("lab"), "lab", template)
            .unwrap();
        Self {
            scratch,
            core,
            project,
            _watchdog: watchdog,
        }
    }

    /// Switches the project from the learning profile to the standard one.
    pub fn use_standard_profile(&mut self) {
        let path = self.project.folder.join(PROJECT_FILE);
        let mut file = ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
        file.safety_profile = RequestedProfile::new(SafetyProfile::Standard);
        fs::write(&path, file.to_toml().unwrap()).unwrap();
        self.project = self
            .core
            .trust_project(&self.project.folder, SafetyProfile::Standard)
            .unwrap();
    }

    /// A core for the same settings on a machine with `memory_mib` MiB.
    pub fn core_on(&self, memory_mib: u64) -> Core {
        Core::new(config(&self.scratch.path("settings"), memory_mib))
    }

    /// Writes `bytes` to `relative` inside the project.
    pub fn write(&self, relative: &str, bytes: &[u8]) {
        let path = self.project.folder.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// The recipe file `relative`.
    pub fn recipe(&self, relative: &str) -> Recipe {
        self.core.load_recipe(&self.project, relative).unwrap()
    }

    /// Starts a run of `recipe`.
    pub fn start(&self, recipe: &Recipe, stop_after: Option<u64>) -> JobHandle {
        let options = RunOptions {
            confirm_free: false,
            stop_after,
            allow_other_device: false,
        };
        self.core.start_run(&self.project, recipe, options).unwrap()
    }

    /// Continues the run `run_id`.
    pub fn resume(&self, run_id: &str) -> JobHandle {
        self.core
            .resume_run(&self.project, run_id, RunOptions::default())
            .unwrap()
    }

    /// The folder of the run `run_id`.
    pub fn run_path(&self, run_id: &str) -> PathBuf {
        self.project.folder.join("runs").join(run_id)
    }

    /// The event log of the run `run_id`.
    pub fn log(&self, run_id: &str) -> EventLog {
        EventLog::load(&self.run_path(run_id).join("events.jsonl"), 1 << 24).unwrap()
    }
}

/// Every event of `job` and how it ended; fails if the job does not end within
/// [`JOB_LIMIT`].
pub fn finish(job: &JobHandle) -> (Vec<Event>, JobEnd) {
    let deadline = Instant::now() + JOB_LIMIT;
    let mut events = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match job.next(left) {
            Some(JobMessage::Event(event)) => events.push(event),
            Some(JobMessage::Ended(end)) => return (events, end),
            Some(
                other @ (JobMessage::LeftOver(_) | JobMessage::Output(_) | JobMessage::Machine(_)),
            ) => {
                panic!("unexpected: {other:?}")
            }
            None => panic!("the job did not end within {JOB_LIMIT:?}; events so far: {events:?}"),
        }
    }
}

/// The step events of `events`: step, loss and learning rate.
pub fn steps(events: &[Event]) -> Vec<(u64, f64, f64)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Step {
                step,
                loss,
                learning_rate,
            } => Some((*step, *loss, *learning_rate)),
            _ => None,
        })
        .collect()
}

/// The last checkpoint of `events`: its step, file and checksum.
pub fn last_checkpoint(events: &[Event]) -> (u64, String, String) {
    events
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::Checkpoint { step, file, sha256 } => Some((*step, file.clone(), sha256.clone())),
            _ => None,
        })
        .unwrap()
}

/// `recipe` with a plain gradient step of the constant size `rate`.
pub fn plain_steps(recipe: &Recipe, rate: f64) -> Recipe {
    Recipe {
        optimizer: BlockUse {
            id: BlockId::new("std.sgd"),
            params: BTreeMap::new(),
        },
        schedule: BlockUse {
            id: BlockId::new("std.constant"),
            params: BTreeMap::from([("lr".to_owned(), ParamValue::Float(rate))]),
        },
        ..recipe.clone()
    }
}

/// `recipe` started from the run `run`, at `step` or at its last checkpoint.
pub fn from_run(recipe: &Recipe, run: &str, step: Option<u64>) -> Recipe {
    Recipe {
        start: Some(StartWeights::Run {
            run: run.to_owned(),
            step,
        }),
        ..recipe.clone()
    }
}

/// The bits of every number of the model in the weight file `path`, by the names of the
/// tensors; what an optimizer keeps is left out.
pub fn weights(path: &Path) -> BTreeMap<String, Vec<u32>> {
    let mut reader = WeightsReader::open(path, &WeightLimits::unbounded()).unwrap();
    let names: Vec<String> = reader
        .header()
        .tensors()
        .iter()
        .map(|tensor| tensor.name().to_owned())
        .filter(|name| !name.starts_with("state:"))
        .collect();
    names
        .into_iter()
        .map(|name| {
            let values = reader.read_f32(&name).unwrap();
            (name, values.iter().map(|value| value.to_bits()).collect())
        })
        .collect()
}

/// What the file `name` of an export says in words, in lower case: all of it, or the header of a
/// file of numbers. The numbers themselves can spell anything by chance.
pub fn words_of(name: &str, bytes: &[u8]) -> String {
    let words = if name.ends_with(".safetensors") {
        let (length, rest) = bytes.split_first_chunk().unwrap();
        &rest[..usize::try_from(u64::from_le_bytes(*length)).unwrap()]
    } else {
        bytes
    };
    let words = std::str::from_utf8(words).unwrap().to_lowercase();
    // A text inside a text has its quotes written as `\"`, which is no part of a path.
    words.replace("\\\"", "\"")
}

/// Computes `recipe` to its end; returns the run and its events.
pub fn finished(lab: &Lab, recipe: &Recipe) -> (String, Vec<Event>) {
    let job = lab.start(recipe, None);
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    (job.run_id().to_owned(), events)
}

/// A finished run that several tests of a program begin with.
pub struct KeptRun {
    recipe: Recipe,
    run_id: String,
    /// Every file of its folder, by the path inside it, with its bytes.
    files: Vec<(PathBuf, Vec<u8>)>,
}

/// The finished run of `recipe` in `lab`. The first test that asks for the run computes it;
/// every other one gets a copy of its folder in its own lab, so that the same numbers are not
/// computed once per test. All these labs hold the same project and the same data.
pub fn kept_run(kept: &OnceLock<KeptRun>, lab: &Lab, recipe: &Recipe) -> String {
    let mut computed = false;
    let run = kept.get_or_init(|| {
        computed = true;
        let (run_id, _) = finished(lab, recipe);
        KeptRun {
            recipe: recipe.clone(),
            files: files_below(&lab.run_path(&run_id)),
            run_id,
        }
    });
    assert_eq!(run.recipe, *recipe, "the run that is kept is another one");
    if !computed {
        for (file, bytes) in &run.files {
            let path = lab.run_path(&run.run_id).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
    }
    run.run_id.clone()
}

/// Every file below `folder`, by its path inside it, with its bytes.
fn files_below(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let inside = path.strip_prefix(folder).unwrap().to_owned();
                found.push((inside, fs::read(&path).unwrap()));
            }
        }
    }
    found
}

/// The last checkpoint of `run`, as a path on disk.
pub fn checkpoint_of(lab: &Lab, run: &str) -> std::path::PathBuf {
    let (_, file, _) = last_checkpoint(&lab.log(run).events);
    lab.run_path(run).join(file)
}

/// What `job`, a model that is tried out, answered.
pub fn pieces(job: &JobHandle) -> Vec<TryOutOutput> {
    let deadline = Instant::now() + JOB_LIMIT;
    let mut pieces = Vec::new();
    loop {
        match job.next(deadline.saturating_duration_since(Instant::now())) {
            Some(JobMessage::Output(piece)) => pieces.push(piece),
            Some(JobMessage::Ended(end)) => {
                assert_eq!(end, JobEnd::Finished, "{pieces:?}");
                return pieces;
            }
            other => panic!("unexpected: {other:?}"),
        }
    }
}

/// Writes the dataset `name` with the parts `parts`, each one file.
pub fn write_dataset(lab: &Lab, name: &str, format: DatasetFormat, parts: &[(&str, String)]) {
    let splits = parts
        .iter()
        .map(|(part, text)| {
            let file = format!("data/{name}/{part}.txt");
            lab.write(&file, text.as_bytes());
            DatasetSplit {
                name: (*part).to_owned(),
                file,
                sha256: fingerprint(text.as_bytes()),
                bytes: text.len() as u64,
            }
        })
        .collect();
    let dataset = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: name.to_owned(),
        title: None,
        format,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits,
    };
    lab.write(&format!("data/{name}.json"), &dataset.to_json().unwrap());
}

/// `pairs` of a prompt, the preferred and the rejected answer as the lines of a dataset.
pub fn lines(pairs: &[[&str; 3]]) -> String {
    pairs
        .iter()
        .map(|[prompt, chosen, rejected]| {
            format!(
                "{{\"prompt\":\"{prompt}\",\"chosen\":\"{chosen}\",\"rejected\":\"{rejected}\"}}\n"
            )
        })
        .collect()
}

/// Writes a text of `bytes` bytes with its dataset and the recipe `recipes/big.json`, which
/// trains two steps on it, and returns that recipe.
pub fn big_data(lab: &Lab, bytes: usize) -> Recipe {
    let line = b"The cat sat on the mat. The dog sat on the log. ";
    let mut text = line.repeat(bytes.div_ceil(line.len()));
    text.truncate(bytes);
    lab.write("data/big/train.txt", &text);
    let dataset = format!(
        r#"{{"schema_version":1,"name":"big","format":"text","splits":[{{"name":"train","file":"data/big/train.txt","sha256":"{}","bytes":{bytes}}}]}}"#,
        fingerprint(&text)
    );
    lab.write("data/big.json", dataset.as_bytes());
    let mut recipe = lab.recipe("recipes/default.json");
    recipe.data = "data/big.json".to_owned();
    recipe.steps = 2;
    lab.write("recipes/big.json", &recipe.to_json().unwrap());
    recipe
}
