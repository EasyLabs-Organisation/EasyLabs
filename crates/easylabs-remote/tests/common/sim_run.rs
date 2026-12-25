//! A training run of the simulated worker: the event lines it writes and its checkpoints.

use super::fake::{RunScript, State};
use easylabs_ir::Event;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

/// A training run of the simulated worker.
#[derive(Debug, Clone)]
pub struct SimRun {
    pub started: Instant,
    pub interval: Duration,
    pub events_path: String,
    pub run_dir: String,
    pub lines: Vec<String>,
    /// For each line that is a checkpoint: its file (below the run folder) and bytes.
    pub checkpoints: Vec<(usize, String, Vec<u8>)>,
    pub written: usize,
    pub cancelled: bool,
    pub done: bool,
}

fn key(path: &str) -> String {
    path.trim_start_matches('/').to_owned()
}

impl SimRun {
    pub fn new(state: &State, run_id: &str, events_path: &str, run_dir: &str) -> Self {
        let script = &state.script;
        let mut lines = Vec::new();
        let mut checkpoints = Vec::new();
        fn push(lines: &mut Vec<String>, event: Event) {
            lines.push(event.to_line().unwrap_or_default());
        }
        let bytes_of = |step: u64| -> Vec<u8> {
            (0..script.checkpoint_bytes)
                .map(|index| (index as u64 * 31 + step) as u8)
                .collect()
        };
        if let Some(events) = &script.events {
            for event in events {
                let event = match event {
                    Event::Checkpoint { step, file, .. } => {
                        let bytes = bytes_of(*step);
                        let sha256 = hex(&Sha256::digest(&bytes));
                        checkpoints.push((lines.len(), file.clone(), bytes));
                        Event::Checkpoint {
                            step: *step,
                            file: file.clone(),
                            sha256,
                        }
                    }
                    other => other.clone(),
                };
                push(&mut lines, event);
            }
            return Self::with_lines(script, events_path, run_dir, lines, checkpoints);
        }
        push(
            &mut lines,
            Event::Started {
                schema_version: easylabs_ir::SCHEMA_VERSION,
                run_id: run_id.to_owned(),
                step: 0,
                device: "cuda:0".to_owned(),
                inputs_sha256: None,
            },
        );
        for step in 1..=script.steps {
            push(
                &mut lines,
                Event::Step {
                    step,
                    loss: 2.0 / step as f64,
                    learning_rate: 0.001,
                },
            );
            if step % script.checkpoint_every == 0 {
                let file = format!("checkpoints/step-{step}.bin");
                let bytes = bytes_of(step);
                let sha256 = hex(&Sha256::digest(&bytes));
                checkpoints.push((lines.len(), file.clone(), bytes));
                push(&mut lines, Event::Checkpoint { step, file, sha256 });
            }
        }
        push(
            &mut lines,
            Event::Finished {
                step: script.steps,
                loss: 2.0 / script.steps as f64,
            },
        );
        Self::with_lines(script, events_path, run_dir, lines, checkpoints)
    }

    fn with_lines(
        script: &RunScript,
        events_path: &str,
        run_dir: &str,
        lines: Vec<String>,
        checkpoints: Vec<(usize, String, Vec<u8>)>,
    ) -> Self {
        Self {
            started: Instant::now(),
            interval: script.step_interval,
            events_path: key(events_path),
            run_dir: key(run_dir),
            lines,
            checkpoints,
            written: 0,
            cancelled: false,
            done: false,
        }
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
