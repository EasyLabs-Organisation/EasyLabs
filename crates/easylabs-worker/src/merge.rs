//! The model of a run that trained an adapter, as one model: the adapter is computed into
//! the weights it lies on, for an export.
//!
//! The model is prepared as for a try-out ([`model`](crate::model)), so a checkpoint of an
//! earlier revision of the built-in blocks is merged too: the sum of the weights and the
//! adapter does not depend on it. The worker writes the merged weights, and beside them the
//! adapter as a file of its own, into the empty folder the core made; the core checks both
//! against the checkpoint before anything leaves the project.

use crate::{
    Outcome,
    channel::Output,
    checkpoint::Staging,
    codes,
    evaluate::report_progress,
    failure::{coded, engine_call, failure, guarded, within},
    lora::ADAPTER_FILE,
    model::{LoadedModel, ModelOfRun, load},
};
use easylabs_api::{WeightMap, WeightSource};
use easylabs_core::{
    Failure,
    protocol::{MergeJob, MergedFiles, WorkerMessage},
};
use easylabs_engine::STANDARD_BLOCKS_REVISION;
use easylabs_ir::WriteOptions;
use easylabs_weights::{Dtype, WeightLimits, WeightsBuilder};
use std::io::Write;

/// The name of the merged weights in the staging folder.
const MERGED_FILE: &str = "merged-weights.safetensors";

/// Answers the order to merge `job`.
pub(crate) fn run<W: Write>(job: &MergeJob, output: &mut Output<W>) -> Outcome {
    match guarded("merging the adapter", || merge(job, output)) {
        Ok(files) => {
            if output.send(&WorkerMessage::Merged { files }) {
                Outcome::Done
            } else {
                Outcome::Broken
            }
        }
        Err(failure) => output.fail(&within(failure, &job.project)),
    }
}

/// The parts of a merge the core is told about: the model is loaded, the adapter is computed
/// in, the weights are written, the adapter is written.
const PARTS: usize = 4;

fn merge<W: Write>(job: &MergeJob, output: &mut Output<W>) -> Result<MergedFiles, Failure> {
    let mut done = |parts: usize| report_progress(output, parts, PARTS);
    done(0)?;
    let LoadedModel {
        session,
        written_with,
        adapted,
        ..
    } = load(&ModelOfRun::from(job))?;
    if !adapted {
        return Err(failure(
            codes::ADAPTER,
            format!(
                "the run \"{}\" trained no adapter, so there is nothing to merge",
                job.run_id
            ),
        ));
    }
    done(1)?;
    let staging = Staging::from(job);
    // A temporary file a write leaves goes with the staging folder, which the core removes.
    let merged = engine_call("merging the adapter", || session.merged_weights())?;
    done(2)?;
    let weights = staging.write(MERGED_FILE, |path| {
        let limits = WeightLimits::for_profile(&job.limits);
        file_of(merged)?
            .write_file(path, WriteOptions { overwrite: false }, &limits)
            .map_err(|error| coded(error.code(), &error))
    })?;
    done(3)?;
    // An adapter file says which revision of the built-in blocks its model computes with. That
    // of another revision would say something untrue, so it is left out.
    let adapter = if written_with == Some(STANDARD_BLOCKS_REVISION) {
        let staged = staging.write(ADAPTER_FILE, |path| {
            engine_call("writing the adapter", || session.save_adapter(path))
        })?;
        Some(staged.file)
    } else {
        None
    };
    done(PARTS)?;
    Ok(MergedFiles {
        weights: weights.file,
        adapter,
    })
}

/// The tensors of `merged` as a weight file; each is moved, not copied.
fn file_of(mut merged: WeightMap) -> Result<WeightsBuilder, Failure> {
    let mut builder = WeightsBuilder::new();
    for name in merged.names() {
        let Some((info, bytes)) = merged.remove(&name) else {
            continue;
        };
        let shape = info
            .shape
            .iter()
            .map(|length| u64::try_from(*length).unwrap_or(u64::MAX))
            .collect();
        builder
            .add_raw(name, Dtype::F32, shape, bytes)
            .map_err(|error| coded(error.code(), &error))?;
    }
    Ok(builder)
}
