//! Writing a checkpoint so that it is whole before it is reported, and the one way back to
//! it ([`Recorded`]): a run that continues, an evaluation and a try-out all open the file the
//! log recorded and hold it to the same checks.
//!
//! The engine writes the checkpoint into the empty folder the core made for this segment to
//! stage checkpoints in ([`Session::save`]): in one step through a temporary file, never
//! replacing a file that has the name, also on a file system without hard links. The worker
//! then computes its checksum and reports it by its file in that folder. Only the core gives
//! a checkpoint its name among the checkpoints of the run, once it has checked it: a worker
//! that ends in the middle of a write leaves at most a file in the staging folder, which
//! nothing takes for a checkpoint. A temporary file the engine could not remove is handed on
//! to the core.

use crate::{
    codes,
    failure::{coded, engine_call, failure},
    lora, preference,
};
use easylabs_api::{Session, WeightBinding, WeightLayout, WeightPlan};
use easylabs_core::{
    Failure,
    protocol::{MergeJob, StagedFile, TrainJob},
};
use easylabs_ir::{
    Event, LeftOver, Limits, Recipe, RunFileKind, VerifiedFile, Written, resolve_in_project,
    verify_file,
};
use easylabs_weights::{WeightFile, WeightLimits, WeightsReader};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// What the name of a tensor starts with that a block keeps between steps, such as a moment
/// of the optimizer. It belongs to the run that wrote the checkpoint, not to the model.
pub(crate) const STATE_PREFIX: &str = "state:";
/// What the name of a tensor of an adapter starts with.
pub(crate) const ADAPTER_PREFIX: &str = "lora:";

/// The tensors of `file` whose name `keep` accepts.
pub(crate) fn tensors(
    file: VerifiedFile,
    limits: &Limits,
    keep: impl Fn(&str) -> bool,
) -> Result<WeightFile<File>, Failure> {
    WeightsReader::new(file.into_file(), &WeightLimits::for_profile(limits))
        .and_then(|reader| WeightFile::new(reader, keep))
        .map_err(|error| coded(error.code(), &error))
}

/// The plan that puts each of the tensors `names` of a checkpoint where its name says, as it
/// is.
pub(crate) fn same_names(names: &[String]) -> WeightPlan {
    WeightPlan {
        bindings: names
            .iter()
            .map(|name| WeightBinding::new(name, name, WeightLayout::Model))
            .collect(),
        keep_initial: Vec::new(),
    }
}

/// A checkpoint of a run as its log recorded it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Recorded<'a> {
    /// The project folder.
    pub(crate) project: &'a Path,
    /// The folder of the run inside the project, written with `/`.
    pub(crate) run_folder: &'a str,
    /// The file inside the run folder, written with `/`.
    pub(crate) file: &'a str,
    /// The checksum of the file.
    pub(crate) sha256: &'a str,
    /// The steps done when it was written.
    pub(crate) step: u64,
    /// The limits it is read with.
    pub(crate) limits: &'a Limits,
    /// The code of the refusal of a file that holds another number of steps.
    pub(crate) refusal: &'static str,
}

impl Recorded<'_> {
    /// Opens the file once its checksum is the recorded one.
    pub(crate) fn open(&self) -> Result<VerifiedFile, Failure> {
        let limits = self.limits;
        let relative = format!("{}/{}", self.run_folder, self.file);
        let path = resolve_in_project(self.project, &relative, limits.graph.max_text_bytes)
            .map_err(|error| coded(error.code(), &error))?;
        verify_file(&path, self.sha256, None, limits.files.max_streamed_bytes).map_err(|error| {
            let error = error.with_shown(&relative);
            coded(error.code(), &error)
        })
    }

    /// Checks that the file holds the recorded number of steps, where `found` is what it
    /// states: that is a value of a file, whatever the engine accepted.
    pub(crate) fn check_steps(&self, found: u64) -> Result<(), Failure> {
        if found == self.step {
            return Ok(());
        }
        Err(failure(
            self.refusal,
            format!(
                "the checkpoint holds {found} steps, the log recorded {}",
                self.step
            ),
        ))
    }

    /// Loads the checkpoint into `session`, which was compiled as the run of `recipe` was. The
    /// adapter of the recipe is attached here, and the training on preference pairs begins
    /// here. A recipe with such a training and without an adapter needs the weights the run
    /// started from in the session already; else it has not been changed since. The session
    /// refuses a checkpoint of another model or of another revision of the built-in blocks.
    pub(crate) fn load_into(
        &self,
        session: &mut dyn Session,
        recipe: &Recipe,
    ) -> Result<(), Failure> {
        lora::before_loading(session, recipe, self)?;
        preference::run::prefer(session, recipe)?;
        let checkpoint = self.open()?;
        engine_call("loading the checkpoint", || session.load(checkpoint))?;
        self.check_steps(session.steps_done())
    }
}

/// The empty folder inside the folder of a run that the core made for the files of one order.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Staging<'a> {
    project: &'a Path,
    run_folder: &'a str,
    folder: &'a str,
    limits: &'a Limits,
}

impl<'a> From<&'a TrainJob> for Staging<'a> {
    fn from(job: &'a TrainJob) -> Self {
        Self {
            project: &job.project,
            run_folder: &job.run_folder,
            folder: &job.staging_folder,
            limits: &job.limits,
        }
    }
}

impl<'a> From<&'a MergeJob> for Staging<'a> {
    fn from(job: &'a MergeJob) -> Self {
        Self {
            project: &job.project,
            run_folder: &job.run_folder,
            folder: &job.staging_folder,
            limits: &job.limits,
        }
    }
}

/// A file that was written into a staging folder.
#[derive(Debug)]
pub(crate) struct Staged {
    /// The file with its checksum and size.
    pub(crate) file: StagedFile,
    /// The temporary file of the write, if it could not be removed.
    pub(crate) left_over: Option<LeftOver>,
}

impl Staging<'_> {
    /// Where the file `name` of the folder lies: inside the run folder, written with `/`, and
    /// on this machine.
    pub(crate) fn place(&self, name: &str) -> Result<(String, PathBuf), Failure> {
        let file = format!("{}/{name}", self.folder);
        let path = resolve_in_project(
            self.project,
            &format!("{}/{file}", self.run_folder),
            self.limits.graph.max_text_bytes,
        )
        .map_err(|error| coded(error.code(), &error))?;
        Ok((file, path))
    }

    /// Lets `write` write the file `name` of the folder and reads its checksum back.
    pub(crate) fn write(
        &self,
        name: &str,
        write: impl FnOnce(&Path) -> Result<Written, Failure>,
    ) -> Result<Staged, Failure> {
        let limits = self.limits;
        let (file, path) = self.place(name)?;
        let written = write(&path)?;
        let sha256 = checksum(&path, limits.files.max_streamed_bytes)?;
        let bytes = path
            .metadata()
            .map_err(|error| failure(codes::IO, format!("\"{name}\" has no size: {error}")))?
            .len();
        Ok(Staged {
            file: StagedFile {
                file,
                sha256,
                bytes,
            },
            left_over: written.left_over,
        })
    }
}

/// A checkpoint or another file of the run that was written: the event that reports it, and
/// the temporary file of the write that could not be removed.
#[derive(Debug)]
pub(crate) struct Saved {
    /// The event that reports the file.
    pub(crate) event: Event,
    /// The file, inside the run folder, written with `/`.
    pub(crate) file: String,
    /// The temporary file of the write, if it could not be removed.
    pub(crate) left_over: Option<LeftOver>,
}

/// Writes the checkpoint of `session` after `step` steps into the staging folder of `job`,
/// and returns the event that reports it.
pub(crate) fn save(session: &dyn Session, job: &TrainJob, step: u64) -> Result<Saved, Failure> {
    let staged = Staging::from(job).write(&format!("step{step}.safetensors"), |path| {
        engine_call("writing a checkpoint", || session.save(path))
    })?;
    Ok(Saved {
        event: Event::Checkpoint {
            step,
            file: staged.file.file.clone(),
            sha256: staged.file.sha256,
        },
        file: staged.file.file,
        left_over: staged.left_over,
    })
}

/// Writes the adapter `session` trained for `step` steps into the staging folder of `job`,
/// and returns the event that reports it.
pub(crate) fn save_adapter(
    session: &dyn Session,
    job: &TrainJob,
    step: u64,
) -> Result<Saved, Failure> {
    let staged = Staging::from(job).write(lora::ADAPTER_FILE, |path| {
        engine_call("writing the adapter", || session.save_adapter(path))
    })?;
    Ok(Saved {
        event: Event::File {
            step,
            kind: RunFileKind::Adapter,
            file: staged.file.file.clone(),
            sha256: staged.file.sha256,
            bytes: staged.file.bytes,
        },
        file: staged.file.file,
        left_over: staged.left_over,
    })
}

/// The SHA-256 checksum of the file at `path`, read piece by piece, at most `max_bytes`.
pub(crate) fn checksum(path: &std::path::Path, max_bytes: u64) -> Result<String, Failure> {
    let unreadable = |error: std::io::Error| {
        failure(
            codes::IO,
            format!("\"{}\" could not be read back: {error}", path.display()),
        )
    };
    let file = File::open(path).map_err(unreadable)?;
    let mut reader = file.take(max_bytes.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let count = reader.read(&mut buffer).map_err(unreadable)?;
        if count == 0 {
            break;
        }
        total = total.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        if total > max_bytes {
            return Err(failure(
                codes::CHECKPOINT,
                format!("\"{}\" is larger than {max_bytes} bytes", path.display()),
            ));
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::save;
    use easylabs_api::{Batch, EngineError, EvalReport, Session, StepReport};
    use easylabs_core::protocol::TrainJob;
    use easylabs_ir::{
        Hardware, SafetyProfile, VerifiedFile, WriteOptions, Written,
        faults::{FileSystem, on_this_thread},
        write_atomic,
    };
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    /// A session that writes its checkpoint the way the engine does, through
    /// `easylabs-ir`, without replacing anything.
    struct Writing;

    impl Session for Writing {
        fn steps_done(&self) -> u64 {
            0
        }

        fn train_step(&mut self, _batch: &Batch) -> Result<StepReport, EngineError> {
            Err(EngineError::Unsupported {
                what: "training".into(),
            })
        }

        fn eval(&mut self, _batch: &Batch) -> Result<EvalReport, EngineError> {
            Err(EngineError::Unsupported {
                what: "evaluation".into(),
            })
        }

        fn save(&self, path: &Path) -> Result<Written, EngineError> {
            write_atomic(path, b"weights", WriteOptions { overwrite: false }).map_err(|error| {
                EngineError::Checkpoint {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                    cause: None,
                }
            })
        }

        fn load(&mut self, _checkpoint: VerifiedFile) -> Result<(), EngineError> {
            Ok(())
        }
    }

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn job(project: &Path) -> TrainJob {
        TrainJob {
            project: project.to_owned(),
            run_folder: "runs/r1".to_owned(),
            run_id: "r1".to_owned(),
            recipe_sha256: String::new(),
            graph_sha256: String::new(),
            dataset_sha256: String::new(),
            blocks: Vec::new(),
            limits: SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 }),
            staging_folder: "staging".to_owned(),
            resume: None,
            start: None,
            stop_after: None,
        }
    }

    #[test]
    fn a_checkpoint_name_that_cannot_be_removed_is_never_passed_over() {
        let scratch = Scratch(
            std::env::temp_dir().join(format!("easylabs-worker-held-{}", std::process::id())),
        );
        let _ = fs::remove_dir_all(&scratch.0);
        let checkpoints = scratch.0.join("runs/r1/staging");
        fs::create_dir_all(&checkpoints).unwrap();
        let job = job(&scratch.0);
        let held = FileSystem::keeping_temporary_files("held open");
        let saved = on_this_thread(held, || save(&Writing, &job, 3)).unwrap();
        let names: Vec<String> = fs::read_dir(&checkpoints)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != "step3.safetensors")
            .collect();
        let reported = format!("{saved:?}");
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(
            names.iter().all(|name| reported.contains(name.as_str())),
            "{names:?} stays and the result {reported} does not name it"
        );
        assert_eq!(saved.file, "staging/step3.safetensors");
        let left = saved.left_over.expect("handed on");
        assert!(left.reason.contains("held open"), "{}", left.reason);
        // Without a fault nothing stays and nothing is handed on.
        let saved = save(&Writing, &job, 4).unwrap();
        assert_eq!(saved.left_over, None);
    }
}
