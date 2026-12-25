//! What holds for an order as a whole, from the line that asks to the line that ends the answer.

use crate::run;
use easylabs_caps::is_kept_awake;
use easylabs_core::{
    TryOutSettings,
    protocol::{
        EvaluateCheckpoint, EvaluateJob, Request, TrainJob, TryOutJob, WorkerMessage, decode_line,
    },
};
use easylabs_ir::{
    DatasetManifest, Event, Graph, Hardware, JsonFile, Language, Recipe, SCHEMA_VERSION,
    SafetyProfile,
};
use easylabs_std::Library;
use std::{
    fs,
    io::{self, Cursor, Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
};

/// Whether a run, an evaluation or an answer keeps the computer awake on this system.
const AWAKE: bool = cfg!(windows);

/// A project of its own for one test, removed when the test ends in any way.
struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-worker-order-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// The order to train two steps of a template as the run `r1`, whose folder is made here.
    fn two_steps(&self) -> TrainJob {
        let template = Library::builtin().unwrap().template("tiny-bytes").unwrap();
        for file in template.files(Language::En) {
            let path = self.0.join(file.path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file.bytes).unwrap();
        }
        let recipe = Recipe {
            steps: 2,
            ..template.recipe().clone()
        };
        let graph = fs::read(self.0.join(&recipe.graph)).unwrap();
        let data = fs::read(self.0.join(&recipe.data)).unwrap();
        let run = self.0.join("runs/r1");
        fs::create_dir_all(run.join("staging")).unwrap();
        fs::write(run.join("recipe.json"), recipe.to_json().unwrap()).unwrap();
        fs::write(run.join("graph.json"), &graph).unwrap();
        fs::write(run.join("dataset.json"), &data).unwrap();
        TrainJob {
            project: self.0.clone(),
            run_folder: "runs/r1".to_owned(),
            run_id: "r1".to_owned(),
            recipe_sha256: recipe.fingerprint().unwrap(),
            graph_sha256: Graph::from_json(&graph).unwrap().fingerprint().unwrap(),
            dataset_sha256: DatasetManifest::from_json(&data)
                .unwrap()
                .fingerprint()
                .unwrap(),
            blocks: Vec::new(),
            limits: SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 }),
            staging_folder: "staging".to_owned(),
            resume: None,
            start: None,
            stop_after: None,
        }
    }
}

/// The input of a worker: its order, and no end before the other side of `open` is gone. An
/// input that ends asks a run to stop.
struct Input {
    order: Cursor<Vec<u8>>,
    open: mpsc::Receiver<()>,
}

impl Read for Input {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.order.read(buffer)?;
        if read == 0 {
            let _ = self.open.recv();
        }
        Ok(read)
    }
}

/// What a worker writes, each line with whether the thread that wrote it kept the computer
/// awake just then. A worker writes on the thread it computes on.
#[derive(Default)]
struct Watched {
    line: Vec<u8>,
    lines: Vec<(WorkerMessage, bool)>,
}

impl Write for Watched {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.line.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    /// A worker flushes after every line.
    fn flush(&mut self) -> io::Result<()> {
        let line = std::mem::take(&mut self.line);
        let message = decode_line(line.strip_suffix(b"\n").unwrap()).unwrap();
        self.lines.push((message, is_kept_awake()));
        Ok(())
    }
}

/// The answer to `request` without the greeting. Requires that the computer was kept awake for
/// every line of it if `awake` says so, and neither before nor afterwards.
fn answer(request: &Request, awake: bool) -> Vec<WorkerMessage> {
    let mut order = serde_json::to_vec(request).unwrap();
    order.push(b'\n');
    let (held, open) = mpsc::channel();
    let input = Input {
        order: Cursor::new(order),
        open,
    };
    let mut output = Watched::default();
    run(input, &mut output);
    assert!(!is_kept_awake(), "after the answer");
    drop(held);
    let mut lines = output.lines.into_iter();
    let (greeting, before) = lines.next().unwrap();
    assert!(
        matches!(greeting, WorkerMessage::Hello { .. }),
        "{greeting:?}"
    );
    assert!(!before, "before the order");
    lines
        .map(|(message, kept)| {
            assert_eq!(kept, awake, "while it said {message:?}");
            message
        })
        .collect()
}

fn train(job: TrainJob) -> Vec<WorkerMessage> {
    let request = Request::Train {
        schema_version: SCHEMA_VERSION,
        job,
    };
    answer(&request, AWAKE)
}

/// The last event of a run.
fn last_event(answer: &[WorkerMessage]) -> &Event {
    match answer.last() {
        Some(WorkerMessage::Event { event }) => event,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_run_keeps_the_computer_awake_until_it_ends_in_any_way() {
    let project = Project::new();
    let job = project.two_steps();
    let finished = train(job.clone());
    let steps = finished.iter().filter(|line| {
        matches!(
            line,
            WorkerMessage::Event {
                event: Event::Step { .. }
            }
        )
    });
    assert_eq!(steps.count(), 2, "{finished:?}");
    assert!(
        matches!(last_event(&finished), Event::Finished { step: 2, .. }),
        "{finished:?}"
    );
    let stopped = train(TrainJob {
        stop_after: Some(1),
        ..job.clone()
    });
    assert_eq!(last_event(&stopped), &Event::Cancelled { step: 1 });
    let failed = train(TrainJob {
        recipe_sha256: "0".repeat(64),
        ..job
    });
    assert!(
        matches!(failed.as_slice(), [WorkerMessage::Failure { .. }]),
        "{failed:?}"
    );
}

/// Computes `job` and returns the checkpoint of its last step.
fn trained(job: &TrainJob) -> EvaluateCheckpoint {
    train(job.clone())
        .into_iter()
        .find_map(|line| match line {
            WorkerMessage::Event {
                event: Event::Checkpoint { step, file, sha256 },
            } => Some(EvaluateCheckpoint {
                step,
                file,
                sha256,
                reference: None,
            }),
            _ => None,
        })
        .unwrap()
}

#[test]
fn an_evaluation_keeps_the_computer_awake_until_it_ends() {
    let project = Project::new();
    let job = project.two_steps();
    let dataset = fs::read(project.0.join("runs/r1/dataset.json")).unwrap();
    let checkpoint = trained(&job);
    let request = Request::Evaluate {
        schema_version: SCHEMA_VERSION,
        job: EvaluateJob {
            project: job.project,
            run_folder: job.run_folder,
            run_id: job.run_id,
            recipe_sha256: job.recipe_sha256,
            graph_sha256: job.graph_sha256,
            blocks: job.blocks,
            limits: job.limits,
            checkpoint,
            dataset: DatasetManifest::from_json(&dataset).unwrap(),
            split: "validation".to_owned(),
        },
    };
    let evaluated = answer(&request, AWAKE);
    assert!(
        matches!(evaluated.last(), Some(WorkerMessage::Evaluated { .. })),
        "{evaluated:?}"
    );
}

#[test]
fn trying_a_model_out_keeps_the_computer_awake_until_it_ends_in_any_way() {
    let project = Project::new();
    let job = project.two_steps();
    let checkpoint = trained(&job);
    let order = TryOutJob {
        project: job.project,
        run_folder: job.run_folder,
        run_id: job.run_id,
        recipe_sha256: job.recipe_sha256,
        graph_sha256: job.graph_sha256,
        blocks: job.blocks,
        limits: job.limits,
        checkpoint,
        ids: vec![72, 105],
        classes: false,
        settings: TryOutSettings {
            length: 3,
            ..TryOutSettings::default()
        },
    };
    let ask = |job| {
        let request = Request::TryOut {
            schema_version: SCHEMA_VERSION,
            job,
        };
        answer(&request, AWAKE)
    };
    let answered = ask(order.clone());
    assert!(
        matches!(answered.last(), Some(WorkerMessage::TriedOut { .. })),
        "{answered:?}"
    );
    let failed = ask(TryOutJob {
        recipe_sha256: "0".repeat(64),
        ..order
    });
    assert!(
        matches!(failed.as_slice(), [WorkerMessage::Failure { .. }]),
        "{failed:?}"
    );
}

#[test]
fn a_short_order_does_not_keep_the_computer_awake() {
    let request = Request::Blocks {
        schema_version: SCHEMA_VERSION,
        project: None,
        limits: SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 }),
        blocks: Vec::new(),
        allowed: false,
    };
    let blocks = answer(&request, false);
    assert!(
        matches!(blocks.as_slice(), [WorkerMessage::Blocks { .. }]),
        "{blocks:?}"
    );
}
