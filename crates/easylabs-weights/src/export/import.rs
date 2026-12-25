//! Reading an export back: only a folder whose files are still the ones its description
//! records.

use super::{
    ADAPTER_FILE, CONFIG_FILE, DESCRIPTION_FILE, ExportError, GRAPH_FILE, README_FILE,
    WEIGHTS_FILE,
    adapter::Shapes,
    description::{
        EXPORT_FORMAT, EXPORT_SCHEMA_VERSION, ExportDescription, ExportedFile, Layout, Naming,
    },
    folder::is_link,
    llama::recognise,
};
use crate::{Dtype, WeightLimits, WeightsReader};
use easylabs_api::{
    WeightBinding, WeightDType, WeightInfo, WeightLayout, WeightPlan, WeightSource,
};
use easylabs_ir::{Graph, Limits, VerifyError, parse, read_bounded, read_verified, verify_file};
use serde_json::Value;
use std::{collections::BTreeSet, fs, fs::File, path::Path};

/// An export folder that was read back and found whole: every file has the size and
/// checksum its description records, the graph is the one described, and the weight file
/// holds exactly the tensors listed.
///
/// It is a [`WeightSource`]: [`ExportedModel::plan`] puts its tensors into a session that
/// was compiled from [`ExportedModel::graph`], through `Session::load_weights`, the way
/// the weights of any published model are loaded. For a model built like Llama the plan is
/// the one the engine makes from `config.json`.
#[derive(Debug)]
pub struct ExportedModel {
    description: ExportDescription,
    graph: Graph,
    config: Option<Value>,
    reader: WeightsReader<File>,
}

impl ExportedModel {
    /// Reads the export in `folder` under the bounds `limits` of a safety profile.
    ///
    /// Refused are: a folder that is a link or junction, a missing or unreadable
    /// description, a file the description does not record or one it records that is
    /// missing, a file whose size or checksum differs from the description (it was changed
    /// after the export, [`ExportError::Changed`]), and weights, a graph or a configuration
    /// that do not match the description.
    pub fn open(folder: &Path, limits: &Limits) -> Result<Self, ExportError> {
        let invalid = |detail: String| ExportError::Description {
            file: DESCRIPTION_FILE.to_owned(),
            detail,
        };
        match fs::symlink_metadata(folder) {
            Ok(metadata) if is_link(&metadata) => {
                return Err(invalid(
                    "the export folder is a symbolic link or junction".to_owned(),
                ));
            }
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(invalid("the export is not a folder".to_owned())),
            Err(error) => return Err(invalid(format!("the export folder: {error}"))),
        }
        let bytes = read_bounded(&folder.join(DESCRIPTION_FILE), limits.files.max_file_bytes)
            .map_err(|error| invalid(error.to_string()))?;
        let value = parse(&bytes).map_err(|error| invalid(error.to_string()))?;
        let description: ExportDescription =
            serde_json::from_value(value).map_err(|error| invalid(error.to_string()))?;
        check_description(&description).map_err(invalid)?;

        let file = |name: &str| {
            description
                .files
                .iter()
                .find(|file| file.name == name)
                .ok_or_else(|| invalid(format!("it records no file \"{name}\"")))
        };
        let small = |name: &str| -> Result<Vec<u8>, ExportError> {
            let recorded = file(name)?;
            read_verified(
                &folder.join(name),
                &recorded.sha256,
                Some(recorded.bytes),
                limits.files.max_file_bytes,
            )
            .map_err(|error| changed(name, error))
        };
        let graph = Graph::from_json(&small(GRAPH_FILE)?)?;
        small(README_FILE)?;
        let model = &description.model;
        if graph.fingerprint()? != model.graph_fingerprint
            || graph.name != model.graph_name
            || graph.nodes.len() as u64 != model.nodes
        {
            return Err(invalid("the graph is not the one it describes".to_owned()));
        }
        if recognise(&graph) != model.llama {
            return Err(invalid(
                "whether the graph is built like Llama differs from what it says".to_owned(),
            ));
        }
        let config = match &model.llama {
            Some(facts) => {
                let value = parse(&small(CONFIG_FILE)?).map_err(|error| {
                    invalid(format!("\"{CONFIG_FILE}\" is not readable: {error}"))
                })?;
                if value != facts.config() {
                    return Err(invalid(format!(
                        "\"{CONFIG_FILE}\" does not describe the model it names"
                    )));
                }
                Some(value)
            }
            None => None,
        };
        check_tensors(&description).map_err(invalid)?;
        if let Some(adapter) = &description.adapter {
            adapter
                .check(&model_shapes(&description))
                .map_err(invalid)?;
        }

        let weights = file(WEIGHTS_FILE)?;
        let verified = verify_file(
            &folder.join(WEIGHTS_FILE),
            &weights.sha256,
            Some(weights.bytes),
            limits.files.max_streamed_bytes,
        )
        .map_err(|error| changed(WEIGHTS_FILE, error))?;
        let weight_limits = WeightLimits::for_profile(limits);
        let reader = WeightsReader::new(verified.into_file(), &weight_limits)?;
        check_weights(&description, &reader).map_err(|detail| ExportError::Content { detail })?;
        if let Some(adapter) = &description.adapter
            && adapter.file.is_some()
        {
            let recorded = file(ADAPTER_FILE)?;
            let verified = verify_file(
                &folder.join(ADAPTER_FILE),
                &recorded.sha256,
                Some(recorded.bytes),
                limits.files.max_streamed_bytes,
            )
            .map_err(|error| changed(ADAPTER_FILE, error))?;
            let held = WeightsReader::new(verified.into_file(), &weight_limits)?;
            adapter
                .check_file(&held)
                .map_err(|detail| ExportError::Content {
                    detail: format!("the file \"{ADAPTER_FILE}\": {detail}"),
                })?;
        }
        Ok(Self {
            description,
            graph,
            config,
            reader,
        })
    }

    /// The description of the export.
    pub fn description(&self) -> &ExportDescription {
        &self.description
    }

    /// The graph of the model, in the format of EasyLabs.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The configuration of the transformers library, for a model built like Llama.
    pub fn config(&self) -> Option<&Value> {
        self.config.as_ref()
    }

    /// Which tensor of the export goes into which trainable tensor of the graph.
    pub fn plan(&self) -> WeightPlan {
        WeightPlan {
            bindings: self
                .description
                .weights
                .tensors
                .iter()
                .map(|tensor| {
                    let layout = match tensor.layout {
                        Layout::Model => WeightLayout::Model,
                        Layout::Transposed => WeightLayout::Transposed,
                    };
                    WeightBinding::new(&tensor.name, &tensor.parameter, layout)
                })
                .collect(),
            keep_initial: Vec::new(),
        }
    }
}

impl WeightSource for ExportedModel {
    fn names(&self) -> Vec<String> {
        let tensors = &self.description.weights.tensors;
        tensors.iter().map(|tensor| tensor.name.clone()).collect()
    }

    fn info(&self, name: &str) -> Option<WeightInfo> {
        let tensor = self
            .description
            .weights
            .tensors
            .iter()
            .find(|tensor| tensor.name == name)?;
        let shape = tensor
            .shape
            .iter()
            .map(|length| usize::try_from(*length).ok())
            .collect::<Option<Vec<usize>>>()?;
        Some(WeightInfo {
            dtype: WeightDType::F32,
            shape,
        })
    }

    fn read(&mut self, name: &str, into: &mut [u8]) -> Result<(), String> {
        let wanted = into.len();
        let mut rest = &mut into[..];
        let written = self
            .reader
            .copy_to(name, &mut rest)
            .map_err(|error| format!("{error} ({})", error.code()))?;
        if written != wanted as u64 {
            return Err(format!(
                "the tensor \"{name}\" has {written} bytes, {wanted} were asked for"
            ));
        }
        Ok(())
    }
}

/// The error for the file `name` of an export that is not the file its description
/// records.
fn changed(name: &str, error: VerifyError) -> ExportError {
    match error {
        VerifyError::ChecksumMismatch { .. } | VerifyError::SizeMismatch { .. } => {
            ExportError::Changed {
                file: name.to_owned(),
            }
        }
        other => ExportError::Verify(other),
    }
}

/// Checks the fixed parts of a description and the list of its files.
fn check_description(description: &ExportDescription) -> Result<(), String> {
    if description.format != EXPORT_FORMAT || description.schema_version != EXPORT_SCHEMA_VERSION {
        return Err(format!(
            "it is not format {EXPORT_SCHEMA_VERSION} of \"{EXPORT_FORMAT}\""
        ));
    }
    let weights = &description.weights;
    if weights.file != WEIGHTS_FILE
        || weights.dtype != Dtype::F32.name()
        || description.model.graph_file != GRAPH_FILE
    {
        return Err("it names other files or another type than an export has".to_owned());
    }
    let llama = description.model.llama.is_some();
    if (weights.naming == Naming::Transformers) != llama {
        return Err("its naming does not fit the model it describes".to_owned());
    }
    let mut expected = BTreeSet::from([WEIGHTS_FILE, GRAPH_FILE, README_FILE]);
    if llama {
        expected.insert(CONFIG_FILE);
    }
    if description
        .adapter
        .as_ref()
        .is_some_and(|adapter| adapter.file.is_some())
    {
        expected.insert(ADAPTER_FILE);
    }
    let named: Vec<&str> = description
        .files
        .iter()
        .map(|file: &ExportedFile| file.name.as_str())
        .collect();
    let unique: BTreeSet<&str> = named.iter().copied().collect();
    if unique.len() != named.len() || unique != expected {
        return Err(format!(
            "it records the files {named:?}; an export of this model has {expected:?}"
        ));
    }
    Ok(())
}

/// The trainable tensors of the model an export describes, in the shapes of EasyLabs.
fn model_shapes(description: &ExportDescription) -> Shapes {
    let tensors = description.weights.tensors.iter();
    tensors
        .map(|tensor| {
            let mut shape = tensor.shape.clone();
            if tensor.layout == Layout::Transposed {
                shape.reverse();
            }
            (tensor.parameter.clone(), shape)
        })
        .collect()
}

/// Checks that the tensors of the description are named as its naming says: each by its
/// own name, or by the names the transformers library gives a model built like Llama.
fn check_tensors(description: &ExportDescription) -> Result<(), String> {
    let tensors = &description.weights.tensors;
    let listed: Vec<(&str, &str, Layout)> = tensors
        .iter()
        .map(|tensor| {
            (
                tensor.name.as_str(),
                tensor.parameter.as_str(),
                tensor.layout,
            )
        })
        .collect();
    let fits = match &description.model.llama {
        None => listed
            .iter()
            .all(|(name, parameter, layout)| name == parameter && *layout == Layout::Model),
        Some(facts) => {
            let mut expected: Vec<(String, String, Layout)> = facts
                .bindings()
                .into_iter()
                .map(|(name, parameter, layout)| {
                    let layout = match layout {
                        WeightLayout::Model => Layout::Model,
                        WeightLayout::Transposed => Layout::Transposed,
                    };
                    (name, parameter, layout)
                })
                .collect();
            expected.sort();
            expected.len() == listed.len()
                && expected
                    .iter()
                    .zip(&listed)
                    .all(|((name, parameter, layout), listed)| {
                        (name.as_str(), parameter.as_str(), *layout) == *listed
                    })
        }
    };
    let sorted = listed.windows(2).all(|pair| pair[0].0 < pair[1].0);
    if !fits || !sorted || listed.is_empty() {
        return Err("its tensors are not named as its naming says".to_owned());
    }
    let count = tensors.iter().try_fold(0u64, |sum, tensor| {
        tensor
            .shape
            .iter()
            .try_fold(1u64, |count, length| count.checked_mul(*length))
            .and_then(|count| sum.checked_add(count))
    });
    if count != Some(description.weights.parameter_count) {
        return Err("the number of trainable numbers is not that of its tensors".to_owned());
    }
    Ok(())
}

/// Checks that the weight file holds exactly the tensors of the description, as F32 and in
/// the shapes it lists.
fn check_weights(
    description: &ExportDescription,
    reader: &WeightsReader<File>,
) -> Result<(), String> {
    let header = reader.header();
    let tensors = &description.weights.tensors;
    if header.tensors().len() != tensors.len() {
        return Err(format!(
            "the file holds {} tensors, the description lists {}",
            header.tensors().len(),
            tensors.len()
        ));
    }
    for tensor in tensors {
        let Some(found) = header.tensor(&tensor.name) else {
            return Err(format!("the file has no tensor \"{}\"", tensor.name));
        };
        if found.dtype() != Dtype::F32 || found.shape() != tensor.shape.as_slice() {
            return Err(format!(
                "the tensor \"{}\" is {} {:?} in the file, F32 {:?} in the description",
                tensor.name,
                found.dtype(),
                found.shape(),
                tensor.shape
            ));
        }
    }
    Ok(())
}
