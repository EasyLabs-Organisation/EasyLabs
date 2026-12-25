//! Writing an export from a checkpoint, or from one with an adapter and its merged weights.

use super::{
    ADAPTER_FILE, CONFIG_FILE, DESCRIPTION_FILE, ExportError, GRAPH_FILE, README_FILE,
    WEIGHTS_FILE,
    adapter::{
        ADAPTER_PREFIX, AdapterFacts, MergedModel, Shapes, base_sha256, check_adapter_numbers,
        check_merged,
    },
    description::{
        EXPORT_FORMAT, EXPORT_SCHEMA_VERSION, ExportDescription, ExportedFile, ExportedTensor,
        Layout, ModelFacts, Naming, TrainingFacts, WeightsFacts, readme,
    },
    folder::{ExportPlaces, Target, Temporary},
    llama::recognise,
};
use crate::{
    Dtype, WeightLimits, WeightsReader,
    writer::{Entry, file_head},
};
use easylabs_api::WeightLayout;
use easylabs_ir::{
    EngineInfo, Graph, Limits, Recipe, StreamError, VerifiedFile, WriteLimits, WriteOptions,
    write_atomic, write_atomic_by,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
};

/// The prefix of the name of a tensor that a block keeps between steps in a checkpoint,
/// such as a moment of the optimizer. Such tensors are not part of the model.
const STATE_PREFIX: &str = "state:";
/// The key of the entry EasyLabs writes into the header of a checkpoint.
const CHECKPOINT_KEY: &str = "easylabs";
/// The value of `format` in that entry.
const CHECKPOINT_FORMAT: &str = "easylabs-checkpoint";
/// How many values are turned into bytes at a time.
const CHUNK_VALUES: usize = 16 * 1024;
/// How many bytes of the adapter file are copied at a time.
const COPY_BYTES: usize = 64 * 1024;

/// Everything an export is made from: a checkpoint whose checksum was checked against the
/// log of its run, and what the run records about it.
#[derive(Debug)]
pub struct ExportRequest<'a> {
    /// The checkpoint, opened once its size and checksum matched the log of the run.
    pub checkpoint: VerifiedFile,
    /// The step the log records for the checkpoint.
    pub step: u64,
    /// The steps the recipe plans.
    pub planned_steps: u64,
    /// Whether the run had reached its planned steps at this checkpoint.
    pub finished: bool,
    /// The graph the run computed, checked against its fingerprint in the run manifest.
    pub graph: &'a Graph,
    /// The recipe of the run, checked against its fingerprint in the run manifest.
    pub recipe: &'a Recipe,
    /// The fingerprint of the recipe, as the run manifest records it.
    pub recipe_fingerprint: &'a str,
    /// The fingerprint of the dataset manifest, as the run manifest records it.
    pub dataset_fingerprint: &'a str,
    /// The engine that computed the run.
    pub engine: &'a EngineInfo,
    /// The moment to record as the time of the export, in UTC; none to record no time.
    pub exported_utc: Option<String>,
    /// The bounds of the safety profile in effect.
    pub limits: &'a Limits,
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportReport {
    /// The description the export folder holds.
    pub description: ExportDescription,
}

/// The step an export has reached, at which a test can stop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// The export folder and the checkpoint are checked; nothing is written yet.
    Checked,
    /// The temporary folder is made.
    Temporary,
    /// The first tensor is in the temporary weight file.
    Tensor,
    /// The weight file is written.
    Weights,
    /// The adapter file is copied, for a model with an adapter whose file is wanted.
    Adapter,
    /// The graph file is written.
    Graph,
    /// The configuration file is written, for a model like Llama.
    Config,
    /// The README is written.
    Readme,
    /// The description is written; only publishing is left.
    Description,
}

/// Writes the model of a checkpoint to the new folder `target`, which messages name
/// `shown`, as an export: `model.safetensors`, `graph.json`, `README.md`,
/// `easylabs-export.json` and, for a model built like Llama, `config.json`.
///
/// Before anything is written, `target` is checked: it may not exist, or be an empty
/// folder, and may not lie in `places`; and the checkpoint has to be one EasyLabs wrote with
/// the step of the request, whose trainable tensors are 32-bit floating point numbers, all
/// finite, and no more than the safety profile allows. The files go into a temporary folder
/// next to `target`, which takes the name `target` only when everything is written; after
/// any failure `target` is as it was and the temporary folder is gone.
///
/// A checkpoint that holds a low-rank adapter is refused with
/// [`ExportError::AdapterNotMerged`]: see [`export_merged_model`].
pub fn export_model(
    target: &Path,
    shown: &str,
    places: &ExportPlaces,
    request: ExportRequest<'_>,
) -> Result<ExportReport, ExportError> {
    export_with(target, shown, places, request, None, &mut |_| Ok(()))
}

/// Writes the model of a run that trained a low-rank adapter, as [`export_model`] writes any
/// other: `model.safetensors` gets the weights of `merged`, `adapter.safetensors` is the
/// adapter file of `merged` if it has one, and `adapter` in the description says what was
/// merged in.
///
/// The checkpoint of the request stays the proof of what is exported. Before anything is
/// written, the merged weights and the adapter file are held against it: the checkpoint has
/// to hold the adapter the recipe asks for, the weights have to be the ones it gives with
/// the adapter merged in ([`ExportError::Merged`]), and the adapter file has to hold the
/// same adapter bit for bit and nothing else ([`ExportError::AdapterFile`]).
pub fn export_merged_model(
    target: &Path,
    shown: &str,
    places: &ExportPlaces,
    request: ExportRequest<'_>,
    merged: MergedModel,
) -> Result<ExportReport, ExportError> {
    export_with(
        target,
        shown,
        places,
        request,
        Some(merged),
        &mut |_| Ok(()),
    )
}

/// [`export_model`], or [`export_merged_model`] if `merged` is given, with `hook` called at every [`Stage`]: an error from it stops the
/// export there.
pub(crate) fn export_with(
    target: &Path,
    shown: &str,
    places: &ExportPlaces,
    request: ExportRequest<'_>,
    merged: Option<MergedModel>,
    hook: &mut dyn FnMut(Stage) -> Result<(), ExportError>,
) -> Result<ExportReport, ExportError> {
    let target = Target::check(target, shown, places)?;
    let limits = request.limits;
    let weight_limits = WeightLimits::for_profile(limits);
    let checkpoint_sha256 = request.checkpoint.sha256().to_owned();
    let mut reader = WeightsReader::new(request.checkpoint.into_file(), &weight_limits)?;
    let fingerprint = checkpoint_identity(&reader, request.step, request.planned_steps)?;
    let (parameters, adapter) = parameters(&reader, limits)?;
    let mut adapted = match merged {
        Some(merged) => Some(Adapted::check(
            merged,
            request.recipe,
            &mut reader,
            &parameters,
            &adapter,
            &weight_limits,
        )?),
        None if !adapter.is_empty() => return Err(ExportError::AdapterNotMerged),
        None => None,
    };
    let llama = recognise(request.graph);
    let tensors = match &llama {
        Some(facts) => named_like_llama(&parameters, &facts.bindings())?,
        None => parameters
            .iter()
            .map(|(name, shape)| Planned {
                name: name.clone(),
                parameter: name.clone(),
                shape: shape.clone(),
                layout: Layout::Model,
            })
            .collect(),
    };
    let entries: Vec<Entry<'_>> = tensors
        .iter()
        .map(|tensor| Entry {
            name: &tensor.name,
            dtype: Dtype::F32,
            shape: &tensor.shape,
            bytes: element_count(&tensor.shape).saturating_mul(4),
        })
        .collect();
    let metadata = BTreeMap::from([("format".to_owned(), "pt".to_owned())]);
    let (head, _) = file_head(&entries, &metadata, &weight_limits)?;
    hook(Stage::Checked)?;

    let temporary = target.temporary()?;
    hook(Stage::Temporary)?;
    let mut files = vec![write_weights(
        &temporary,
        &head,
        &tensors,
        adapted
            .as_mut()
            .map_or(&mut reader, |adapted| &mut adapted.weights),
        limits,
        hook,
    )?];
    hook(Stage::Weights)?;
    let (adapter, adapter_file) = match adapted {
        Some(adapted) => (Some(adapted.facts), adapted.file),
        None => (None, None),
    };
    if let Some((file, sha256)) = adapter_file {
        files.push(copy_adapter(&temporary, file, &sha256, limits)?);
        hook(Stage::Adapter)?;
    }
    files.push(write_file(
        &temporary,
        GRAPH_FILE,
        &request.graph.to_json()?,
    )?);
    hook(Stage::Graph)?;
    if let Some(facts) = &llama {
        files.push(write_file(
            &temporary,
            CONFIG_FILE,
            &json_bytes(&facts.config())?,
        )?);
        hook(Stage::Config)?;
    }

    let recipe = request.recipe;
    let mut description = ExportDescription {
        format: EXPORT_FORMAT.to_owned(),
        schema_version: EXPORT_SCHEMA_VERSION,
        easylabs_version: env!("CARGO_PKG_VERSION").to_owned(),
        exported_utc: request.exported_utc,
        files: Vec::new(),
        weights: WeightsFacts {
            file: WEIGHTS_FILE.to_owned(),
            dtype: Dtype::F32.name().to_owned(),
            naming: if llama.is_some() {
                Naming::Transformers
            } else {
                Naming::Easylabs
            },
            parameter_count: parameters.values().map(|shape| element_count(shape)).sum(),
            tensors: tensors
                .iter()
                .map(|tensor| ExportedTensor {
                    name: tensor.name.clone(),
                    parameter: tensor.parameter.clone(),
                    shape: tensor.shape.clone(),
                    layout: tensor.layout,
                })
                .collect(),
        },
        model: ModelFacts {
            graph_file: GRAPH_FILE.to_owned(),
            graph_name: request.graph.name.clone(),
            graph_fingerprint: request.graph.fingerprint()?,
            nodes: request.graph.nodes.len() as u64,
            llama,
        },
        adapter,
        training: TrainingFacts {
            step: request.step,
            planned_steps: request.planned_steps,
            finished: request.finished,
            checkpoint_sha256,
            checkpoint_fingerprint: fingerprint,
            recipe_fingerprint: request.recipe_fingerprint.to_owned(),
            dataset_fingerprint: request.dataset_fingerprint.to_owned(),
            loss: recipe.loss.clone(),
            preference: recipe.preference,
            optimizer: recipe.optimizer.clone(),
            schedule: recipe.schedule.clone(),
            batch: recipe.batch,
            seed: recipe.seed,
            device: recipe.device,
            engine: request.engine.name.clone(),
            engine_version: request.engine.version.clone(),
        },
    };
    files.push(write_file(
        &temporary,
        README_FILE,
        readme(&description).as_bytes(),
    )?);
    hook(Stage::Readme)?;
    description.files = files;
    write_file(&temporary, DESCRIPTION_FILE, &json_bytes(&description)?)?;
    hook(Stage::Description)?;
    target.publish(temporary)?;
    Ok(ExportReport { description })
}

/// Merged weights and an adapter file that were held against the checkpoint.
struct Adapted {
    /// The weights with the adapter merged in.
    weights: WeightsReader<File>,
    /// The adapter, for the description.
    facts: AdapterFacts,
    /// The adapter file and its checksum, if the export is to hold it.
    file: Option<(File, String)>,
}

impl Adapted {
    /// Checks `merged` against the checkpoint `reader`, which holds the tensors `model` and
    /// those of its adapter, `adapter`, and against the adapter `recipe` asks for.
    fn check(
        merged: MergedModel,
        recipe: &Recipe,
        reader: &mut WeightsReader<File>,
        model: &Shapes,
        adapter: &Shapes,
        limits: &WeightLimits,
    ) -> Result<Self, ExportError> {
        let spec = match (&recipe.adapter, adapter.is_empty()) {
            (Some(spec), false) => spec,
            (_, true) => return Err(ExportError::NoAdapter),
            (None, false) => {
                return Err(ExportError::Checkpoint {
                    detail: "it holds an adapter the recipe does not ask for".to_owned(),
                });
            }
        };
        let mut facts = AdapterFacts::of(spec, model, adapter)
            .map_err(|detail| ExportError::Checkpoint { detail })?;
        facts.base_sha256 = base_sha256(reader, model)?;
        let mut weights = WeightsReader::new(merged.weights.into_file(), limits)?;
        check_merged(reader, &mut weights, model, &facts)?;
        let file = match merged.adapter {
            None => None,
            Some(file) => {
                let sha256 = file.sha256().to_owned();
                let mut file = WeightsReader::new(file.into_file(), limits)?;
                facts
                    .check_file(&file)
                    .map_err(|detail| ExportError::AdapterFile { detail })?;
                check_adapter_numbers(reader, &mut file, adapter)?;
                facts.file = Some(ADAPTER_FILE.to_owned());
                Some((file.into_inner(), sha256))
            }
        };
        Ok(Self {
            weights,
            facts,
            file,
        })
    }
}

/// A tensor of the export.
struct Planned {
    /// The name in the file.
    name: String,
    /// The trainable tensor of the model.
    parameter: String,
    /// The shape in the file.
    shape: Vec<u64>,
    /// How the file holds it.
    layout: Layout,
}

/// The number of elements of a tensor of shape `shape`; the reader has checked that it fits.
fn element_count(shape: &[u64]) -> u64 {
    shape
        .iter()
        .try_fold(1u64, |count, length| count.checked_mul(*length))
        .unwrap_or(u64::MAX)
}

/// Checks the entry EasyLabs writes into the header of a checkpoint and returns the
/// fingerprint of the request it was made for. The checkpoint has to hold `step` steps of a
/// run planned for `planned` steps.
fn checkpoint_identity(
    reader: &WeightsReader<File>,
    step: u64,
    planned: u64,
) -> Result<String, ExportError> {
    let refused = |detail: &str| ExportError::Checkpoint {
        detail: detail.to_owned(),
    };
    let entry = reader
        .header()
        .metadata()
        .get(CHECKPOINT_KEY)
        .ok_or_else(|| refused("its header has no entry \"easylabs\""))?;
    let entry: Value =
        serde_json::from_str(entry).map_err(|_| refused("the entry \"easylabs\" is not JSON"))?;
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let count = |key: &str| entry.get(key).and_then(Value::as_u64);
    if text("format") != Some(CHECKPOINT_FORMAT) || count("schema_version") != Some(1) {
        return Err(refused(
            "the entry \"easylabs\" does not name format 1 of a checkpoint",
        ));
    }
    let found = count("steps_done").ok_or_else(|| refused("it states no steps done"))?;
    if found != step {
        return Err(ExportError::CheckpointStep {
            recorded: step,
            found,
        });
    }
    if count("total_steps") != Some(planned) {
        return Err(refused(
            "it was made for another number of planned steps than the recipe has",
        ));
    }
    text("fingerprint")
        .map(str::to_owned)
        .ok_or_else(|| refused("it states no fingerprint"))
}

/// The trainable tensors of the checkpoint, by name, with their shapes. Tensors a block
/// keeps between steps are left out, and the tensors of a low-rank adapter are given apart.
/// Every trainable tensor has to be F32, and those of the model may together hold at most as
/// many numbers as the profile allows.
fn parameters(
    reader: &WeightsReader<File>,
    limits: &Limits,
) -> Result<(Shapes, Shapes), ExportError> {
    let mut parameters = Shapes::new();
    let mut adapter = Shapes::new();
    let mut count: u64 = 0;
    for tensor in reader.header().tensors() {
        if tensor.name().starts_with(STATE_PREFIX) {
            continue;
        }
        if tensor.dtype() != Dtype::F32 {
            return Err(ExportError::ParameterType {
                name: tensor.name().to_owned(),
                dtype: tensor.dtype().name().to_owned(),
            });
        }
        if tensor.name().starts_with(ADAPTER_PREFIX) {
            adapter.insert(tensor.name().to_owned(), tensor.shape().to_vec());
            continue;
        }
        count = count.saturating_add(tensor.element_count());
        parameters.insert(tensor.name().to_owned(), tensor.shape().to_vec());
    }
    if parameters.is_empty() {
        return Err(ExportError::NoParameters);
    }
    if count > limits.training.max_parameters {
        return Err(ExportError::TooManyParameters {
            count,
            limit: limits.training.max_parameters,
        });
    }
    Ok((parameters, adapter))
}

/// The tensors of a model built like Llama under the names of the transformers library, as
/// `bindings` names them, sorted by name. The trainable tensors have to be exactly those
/// the bindings name, and every transposed one a matrix.
fn named_like_llama(
    parameters: &Shapes,
    bindings: &[(String, String, WeightLayout)],
) -> Result<Vec<Planned>, ExportError> {
    let bound: BTreeSet<&str> = bindings
        .iter()
        .map(|(_, parameter, _)| parameter.as_str())
        .collect();
    let held: BTreeSet<&str> = parameters.keys().map(String::as_str).collect();
    if let Some(missing) = bound.difference(&held).next() {
        return Err(ExportError::Architecture {
            detail: format!("the checkpoint has no tensor \"{missing}\""),
        });
    }
    if let Some(extra) = held.difference(&bound).next() {
        return Err(ExportError::Architecture {
            detail: format!("the tensor \"{extra}\" has no name in such a model"),
        });
    }
    let mut tensors = Vec::with_capacity(bindings.len());
    for (name, parameter, layout) in bindings {
        let shape = &parameters[parameter];
        let (shape, layout) = match (layout, shape.as_slice()) {
            (WeightLayout::Model, _) => (shape.clone(), Layout::Model),
            (WeightLayout::Transposed, &[rows, columns]) => {
                (vec![columns, rows], Layout::Transposed)
            }
            (WeightLayout::Transposed, _) => {
                return Err(ExportError::Architecture {
                    detail: format!("the tensor \"{parameter}\" is not a matrix"),
                });
            }
        };
        tensors.push(Planned {
            name: name.clone(),
            parameter: parameter.clone(),
            shape,
            layout,
        });
    }
    tensors.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(tensors)
}

/// What stopped writing the weights: the file, or the export.
enum Fault {
    /// Writing to the file failed.
    Out(io::Error),
    /// The export refused, for example a number that is not finite.
    Export(ExportError),
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Out(error)
    }
}

impl From<ExportError> for Fault {
    fn from(error: ExportError) -> Self {
        Self::Export(error)
    }
}

impl From<crate::WeightsError> for Fault {
    fn from(error: crate::WeightsError) -> Self {
        Self::Export(error.into())
    }
}

/// A writer that forms the SHA-256 checksum of everything written through it.
struct Hashing<'a> {
    out: &'a mut dyn Write,
    hasher: Sha256,
}

impl Hashing<'_> {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)?;
        self.hasher.update(bytes);
        Ok(())
    }
}

/// Writes `model.safetensors` into the temporary folder: `head`, then every tensor of
/// `tensors` from `reader`, transposed where the layout says so.
fn write_weights(
    temporary: &Temporary,
    head: &[u8],
    tensors: &[Planned],
    reader: &mut WeightsReader<File>,
    limits: &Limits,
    hook: &mut dyn FnMut(Stage) -> Result<(), ExportError>,
) -> Result<ExportedFile, ExportError> {
    let mut refusal = None;
    let mut digest = None;
    let written = write_atomic_by(
        &temporary.file(WEIGHTS_FILE),
        WriteOptions { overwrite: false },
        &WriteLimits::new(limits.files.max_streamed_bytes),
        |out| {
            let mut hashing = Hashing {
                out,
                hasher: Sha256::new(),
            };
            let result = fill_weights(&mut hashing, head, tensors, reader, hook);
            digest = Some(hashing.hasher.finalize());
            result.map_err(|fault| match fault {
                Fault::Out(error) => StreamError::Write(error),
                Fault::Export(error) => {
                    let message = error.to_string();
                    refusal = Some(error);
                    StreamError::Source(io::Error::other(message))
                }
            })
        },
    );
    let bytes = match written {
        Ok(written) => temporary.settled(WEIGHTS_FILE, written)?,
        Err(error) => return Err(refusal.unwrap_or(ExportError::Write(error))),
    };
    let sha256 = digest
        .map(|digest| format!("{digest:x}"))
        .unwrap_or_default();
    Ok(ExportedFile {
        name: WEIGHTS_FILE.to_owned(),
        bytes,
        sha256,
    })
}

/// The bytes of `model.safetensors`, written to `out`.
fn fill_weights(
    out: &mut Hashing<'_>,
    head: &[u8],
    tensors: &[Planned],
    reader: &mut WeightsReader<File>,
    hook: &mut dyn FnMut(Stage) -> Result<(), ExportError>,
) -> Result<(), Fault> {
    out.put(head)?;
    for (index, tensor) in tensors.iter().enumerate() {
        let values = reader.read_f32(&tensor.parameter)?;
        if let Some(position) = values.iter().position(|value| !value.is_finite()) {
            return Err(Fault::Export(ExportError::NotFinite {
                name: tensor.parameter.clone(),
                index: position as u64,
            }));
        }
        let values = match (tensor.layout, tensor.shape.as_slice()) {
            (Layout::Transposed, &[columns, rows]) => transposed(&values, rows, columns),
            _ => values,
        };
        for chunk in values.chunks(CHUNK_VALUES) {
            let bytes: Vec<u8> = chunk.iter().flat_map(|value| value.to_le_bytes()).collect();
            out.put(&bytes)?;
        }
        if index == 0 {
            hook(Stage::Tensor)?;
        }
    }
    Ok(())
}

/// The `[rows, columns]` matrix `values`, row-major, as `[columns, rows]`.
fn transposed(values: &[f32], rows: u64, columns: u64) -> Vec<f32> {
    let (rows, columns) = (rows as usize, columns as usize);
    let mut out = Vec::with_capacity(values.len());
    for column in 0..columns {
        out.extend((0..rows).map(|row| values[row * columns + column]));
    }
    out
}

/// `value` as indented JSON with a final line break.
fn json_bytes(value: &impl serde::Serialize) -> Result<Vec<u8>, ExportError> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|error| ExportError::Content {
        detail: error.to_string(),
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// Writes the new file `name` with `bytes` into the temporary folder.
fn write_file(
    temporary: &Temporary,
    name: &str,
    bytes: &[u8],
) -> Result<ExportedFile, ExportError> {
    let written = write_atomic(
        &temporary.file(name),
        bytes,
        WriteOptions { overwrite: false },
    )?;
    Ok(ExportedFile {
        name: name.to_owned(),
        bytes: temporary.settled(name, written)?,
        sha256: format!("{:x}", Sha256::digest(bytes)),
    })
}

/// Copies the checked adapter file `file` with the checksum `sha256` into the temporary
/// folder, byte for byte. A copy with another checksum stops the export.
fn copy_adapter(
    temporary: &Temporary,
    mut file: File,
    sha256: &str,
    limits: &Limits,
) -> Result<ExportedFile, ExportError> {
    let mut digest = None;
    let written = write_atomic_by(
        &temporary.file(ADAPTER_FILE),
        WriteOptions { overwrite: false },
        &WriteLimits::new(limits.files.max_streamed_bytes),
        |out| {
            let mut hashing = Hashing {
                out,
                hasher: Sha256::new(),
            };
            file.rewind().map_err(StreamError::Source)?;
            let mut chunk = vec![0; COPY_BYTES];
            loop {
                match file.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => hashing.put(&chunk[..count])?,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(StreamError::Source(error)),
                }
            }
            digest = Some(hashing.hasher.finalize());
            Ok(())
        },
    )?;
    let bytes = temporary.settled(ADAPTER_FILE, written)?;
    if digest.is_none_or(|digest| format!("{digest:x}") != sha256) {
        return Err(ExportError::AdapterFile {
            detail: "it changed while it was copied".to_owned(),
        });
    }
    Ok(ExportedFile {
        name: ADAPTER_FILE.to_owned(),
        bytes,
        sha256: sha256.to_owned(),
    })
}
