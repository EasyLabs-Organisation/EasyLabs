//! A model that was trained through a low-rank adapter (LoRA): its adapter in the
//! checkpoint, the weights with the adapter merged in, and the adapter file next to them.
//!
//! A checkpoint of such a run holds the model as it was before (`W`, frozen) and the two
//! tensors of the adapter of every adapted matrix, `A` as `lora:<node>/<name>:a` and `B` as
//! `lora:<node>/<name>:b`. The model that was trained computes with
//! `W + (alpha / rank) * A * B`. The engine computes that sum, on the device of the run;
//! here it is only checked against the checkpoint: every tensor the adapter leaves alone
//! has to be the same bit for bit, and every adapted matrix the sum within the rounding of
//! 32-bit numbers.

use super::{ADAPTER_FILE, ExportError};
use crate::{Dtype, WeightsReader};
use easylabs_ir::{LoraSpec, LoraTarget, VerifiedFile, fingerprint_json};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File};

/// What the name of a tensor of an adapter starts with. A node id holds no colon, so no
/// trainable tensor of a model is named like this.
pub(crate) const ADAPTER_PREFIX: &str = "lora:";
/// The end of the name of `A`.
const DOWN_SUFFIX: &str = ":a";
/// The end of the name of `B`.
const UP_SUFFIX: &str = ":b";
/// The key of the entry EasyLabs writes into the header of an adapter file.
const HEADER_KEY: &str = "easylabs";
/// The value of `format` in that entry.
const FORMAT: &str = "easylabs-adapter";
/// The version of the adapter file an export takes.
const SCHEMA_VERSION: u32 = 2;
/// Roundings of a sum of `rank` products beyond one per product, with room to spare.
const EXTRA_ROUNDINGS: f64 = 8.0;

/// The names of tensors with their shapes.
pub(crate) type Shapes = BTreeMap<String, Vec<u64>>;

/// The weights of a model that was trained through an adapter, with the adapter merged in:
/// what [`export_merged_model`](super::export_merged_model) writes in place of the tensors
/// of the checkpoint.
#[derive(Debug)]
pub struct MergedModel {
    /// A safetensors file with exactly the trainable tensors of the model under their names
    /// in EasyLabs (`<node>/<name>`), F32, in the shapes the model holds them: what
    /// `Session::merged_weights` gives for the checkpoint of the request. Entries in its
    /// header are allowed and not carried into the export.
    pub weights: VerifiedFile,
    /// The adapter file `Session::save_adapter` wrote for the same checkpoint, to be put
    /// into the export unchanged; none to leave it out.
    pub adapter: Option<VerifiedFile>,
}

/// The adapter that is merged into the weights of an export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterFacts {
    /// The adapter file, `adapter.safetensors`, if the export holds it. `files` records its
    /// size and checksum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The rank `r`: the columns of `A` and the rows of `B`.
    pub rank: u32,
    /// The scale `alpha`: `A * B` was multiplied by `alpha / rank` before it was added.
    pub alpha: f64,
    /// Which trainable tensors the recipe chose, by name and block.
    pub targets: Vec<LoraTarget>,
    /// Every matrix the adapter was merged into, sorted by name.
    pub matrices: Vec<AdaptedMatrix>,
    /// The numbers of all `A` and `B` together: those that were trained.
    pub parameter_count: u64,
    /// The identity of the numbers of the model before the adapter: the SHA-256 checksum of
    /// the canonical JSON list of its trainable tensors, sorted by name, each as
    /// `{"name", "shape", "sha256"}` with its name and shape in EasyLabs and the checksum
    /// of its little-endian F32 bytes.
    pub base_sha256: String,
}

/// A matrix an adapter was merged into.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptedMatrix {
    /// The trainable tensor of the model, `<node>/<name>`.
    pub tensor: String,
    /// Its shape in EasyLabs, `[inputs, outputs]`.
    pub shape: Vec<u64>,
}

/// The entry `easylabs` in the header of an adapter file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileEntry {
    format: String,
    schema_version: u32,
    adapter: LoraSpec,
    adapted: Vec<AdaptedMatrix>,
    graph: String,
    base: String,
}

/// The name of `A` of the matrix `tensor`.
fn down_name(tensor: &str) -> String {
    format!("{ADAPTER_PREFIX}{tensor}{DOWN_SUFFIX}")
}

/// The name of `B` of the matrix `tensor`.
fn up_name(tensor: &str) -> String {
    format!("{ADAPTER_PREFIX}{tensor}{UP_SUFFIX}")
}

/// Whether `text` is a SHA-256 checksum as EasyLabs writes one.
fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

impl AdapterFacts {
    /// The facts of the adapter `spec` whose tensors a checkpoint holds as `adapter` next
    /// to the tensors `model`; the file and the identity of the model are filled in later.
    /// The answer to anything that is not such an adapter is a sentence.
    pub(crate) fn of(spec: &LoraSpec, model: &Shapes, adapter: &Shapes) -> Result<Self, String> {
        let matrices = adapter
            .keys()
            .filter_map(|name| name.strip_prefix(ADAPTER_PREFIX)?.strip_suffix(DOWN_SUFFIX))
            .map(|tensor| {
                let shape = model.get(tensor).ok_or_else(|| {
                    format!("it holds an adapter for \"{tensor}\", which it does not hold")
                })?;
                Ok(AdaptedMatrix {
                    tensor: tensor.to_owned(),
                    shape: shape.clone(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let facts = Self {
            file: None,
            rank: spec.rank,
            alpha: spec.alpha,
            targets: spec.targets.clone(),
            matrices,
            parameter_count: adapter
                .values()
                .map(|shape| shape.iter().product::<u64>())
                .sum(),
            base_sha256: String::new(),
        };
        if facts.tensors()? != *adapter {
            return Err(format!(
                "the tensors of its adapter are not those of an adapter of rank {}",
                spec.rank
            ));
        }
        Ok(facts)
    }

    /// The tensors of the adapter with their shapes, as the matrices and the rank give them.
    fn tensors(&self) -> Result<Shapes, String> {
        let rank = u64::from(self.rank);
        let mut tensors = Shapes::new();
        for matrix in &self.matrices {
            let &[rows, columns] = matrix.shape.as_slice() else {
                return Err(format!("\"{}\" is adapted but no matrix", matrix.tensor));
            };
            tensors.insert(down_name(&matrix.tensor), vec![rows, rank]);
            tensors.insert(up_name(&matrix.tensor), vec![rank, columns]);
        }
        Ok(tensors)
    }

    /// Checks the facts of a description that was read against the tensors `model` it
    /// lists, in the shapes of EasyLabs.
    pub(crate) fn check(&self, model: &Shapes) -> Result<(), String> {
        if self
            .file
            .as_deref()
            .is_some_and(|file| file != ADAPTER_FILE)
        {
            return Err("it names another adapter file than an export has".to_owned());
        }
        if self.rank == 0 || !(self.alpha.is_finite() && self.alpha > 0.0) {
            return Err("its adapter has no rank or no scale".to_owned());
        }
        if !is_sha256(&self.base_sha256) {
            return Err("its adapter names no checksum of the model before it".to_owned());
        }
        let sorted = self
            .matrices
            .windows(2)
            .all(|pair| pair[0].tensor < pair[1].tensor);
        let held = self
            .matrices
            .iter()
            .all(|matrix| model.get(&matrix.tensor) == Some(&matrix.shape));
        if self.matrices.is_empty() || !sorted || !held {
            return Err("its adapter names other matrices than the model has".to_owned());
        }
        let count = self.tensors()?.values().try_fold(0u64, |sum, shape| {
            shape
                .iter()
                .try_fold(1u64, |count, length| count.checked_mul(*length))
                .and_then(|count| sum.checked_add(count))
        });
        if count != Some(self.parameter_count) {
            return Err("the numbers of its adapter are not those of its matrices".to_owned());
        }
        Ok(())
    }

    /// Checks that `file` is an adapter file of exactly this adapter: the entry EasyLabs
    /// writes and nothing else in the header, the same rank, scale, targets and matrices,
    /// and the tensors they give, as F32. The answer to anything else is a sentence.
    pub(crate) fn check_file(&self, file: &WeightsReader<File>) -> Result<(), String> {
        let header = file.header();
        let entry = header
            .metadata()
            .get(HEADER_KEY)
            .ok_or("its header has no entry \"easylabs\"")?;
        if header.metadata().len() != 1 {
            return Err("its header holds more than the entry \"easylabs\"".to_owned());
        }
        // The kind of the file is looked at first, so that another file is named as such.
        let kind: Value = serde_json::from_str(entry)
            .map_err(|_| "the entry \"easylabs\" is not JSON".to_owned())?;
        if kind.get("format").and_then(Value::as_str) != Some(FORMAT)
            || kind.get("schema_version").and_then(Value::as_u64) != Some(SCHEMA_VERSION.into())
        {
            return Err(format!(
                "the entry \"easylabs\" does not name format {SCHEMA_VERSION} of an adapter file"
            ));
        }
        let entry: FileEntry = serde_json::from_str(entry)
            .map_err(|error| format!("the entry \"easylabs\" cannot be read: {error}"))?;
        debug_assert!(entry.format == FORMAT && entry.schema_version == SCHEMA_VERSION);
        if !is_sha256(&entry.graph) || !is_sha256(&entry.base) {
            return Err("it does not name the model it belongs to".to_owned());
        }
        let spec = &entry.adapter;
        let same_targets = spec.targets.len() == self.targets.len()
            && spec.targets.iter().all(|one| self.targets.contains(one))
            && self.targets.iter().all(|one| spec.targets.contains(one));
        if spec.rank != self.rank || spec.alpha != self.alpha || !same_targets {
            return Err("its rank, scale or targets are not those of the recipe".to_owned());
        }
        let mut adapted = entry.adapted;
        adapted.sort();
        if adapted != self.matrices {
            return Err("it adapts other matrices".to_owned());
        }
        if shapes(file)? != self.tensors()? {
            return Err("it holds other tensors than its adapter has".to_owned());
        }
        Ok(())
    }
}

/// The tensors of `file` with their shapes; every one has to be F32.
fn shapes(file: &WeightsReader<File>) -> Result<Shapes, String> {
    file.header()
        .tensors()
        .iter()
        .map(|tensor| {
            if tensor.dtype() == Dtype::F32 {
                Ok((tensor.name().to_owned(), tensor.shape().to_vec()))
            } else {
                Err(format!(
                    "the tensor \"{}\" is stored as {}, not as F32",
                    tensor.name(),
                    tensor.dtype()
                ))
            }
        })
        .collect()
}

/// The identity of the numbers of the tensors `model` of `checkpoint`; see
/// [`AdapterFacts::base_sha256`].
pub(crate) fn base_sha256(
    checkpoint: &mut WeightsReader<File>,
    model: &Shapes,
) -> Result<String, ExportError> {
    let mut tensors = Vec::with_capacity(model.len());
    for (name, shape) in model {
        let sha256 = checkpoint.tensor_sha256(name)?;
        tensors.push(json!({ "name": name, "shape": shape, "sha256": sha256 }));
    }
    Ok(fingerprint_json(&Value::Array(tensors)))
}

/// Whether two lists of numbers are the same bit for bit.
fn same_bits(left: &[f32], right: &[f32]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| left.to_bits() == right.to_bits())
}

/// Checks that the adapter file `file` holds, bit for bit, the numbers of the adapter of
/// `checkpoint`. Its form has been checked by [`AdapterFacts::check_file`].
pub(crate) fn check_adapter_numbers(
    checkpoint: &mut WeightsReader<File>,
    file: &mut WeightsReader<File>,
    adapter: &Shapes,
) -> Result<(), ExportError> {
    for name in adapter.keys() {
        if !same_bits(&checkpoint.read_f32(name)?, &file.read_f32(name)?) {
            return Err(ExportError::AdapterFile {
                detail: format!("the numbers of \"{name}\" are not those of the checkpoint"),
            });
        }
    }
    Ok(())
}

/// Checks that `merged` holds the model of `checkpoint` with the adapter `facts` merged in:
/// exactly the tensors `model`, as F32 and in their shapes, all finite, those the adapter
/// leaves alone bit for bit, and each adapted matrix as `W + (alpha / rank) * A * B` within
/// the rounding of 32-bit numbers. So weights merged from another checkpoint are refused.
pub(crate) fn check_merged(
    checkpoint: &mut WeightsReader<File>,
    merged: &mut WeightsReader<File>,
    model: &Shapes,
    facts: &AdapterFacts,
) -> Result<(), ExportError> {
    let refused = |detail: String| ExportError::Merged { detail };
    if shapes(merged).map_err(refused)? != *model {
        return Err(refused(
            "they hold other tensors or shapes than the model".to_owned(),
        ));
    }
    // The scale as the model computes with it, a 32-bit number.
    let scale = f64::from((facts.alpha / f64::from(facts.rank)) as f32);
    for (name, shape) in model {
        let found = merged.read_f32(name)?;
        if let Some(position) = found.iter().position(|value| !value.is_finite()) {
            return Err(ExportError::NotFinite {
                name: name.clone(),
                index: position as u64,
            });
        }
        let before = checkpoint.read_f32(name)?;
        let adapted = facts.matrices.iter().any(|matrix| matrix.tensor == *name);
        let fits = if adapted {
            let down = checkpoint.read_f32(&down_name(name))?;
            let up = checkpoint.read_f32(&up_name(name))?;
            let columns = shape.last().copied().unwrap_or_default() as usize;
            is_sum(&found, &before, &down, &up, columns, scale)
        } else {
            same_bits(&found, &before)
        };
        if !fits {
            return Err(refused(format!(
                "the numbers of \"{name}\" are not those the checkpoint gives"
            )));
        }
    }
    Ok(())
}

/// Whether `found` is `before + scale * down * up`, computed in 32-bit numbers in any order.
///
/// `before` and `found` have rows of `columns` numbers, `down` one row per row of them and
/// `up` one row per column of `down`. The sum is formed here in 64-bit numbers. A 32-bit
/// computation differs from it by at most one rounding per step, relative to the sum of the
/// absolute values, plus the smallest normal number per step where a result is so small
/// that a device may take it for zero.
fn is_sum(
    found: &[f32],
    before: &[f32],
    down: &[f32],
    up: &[f32],
    columns: usize,
    scale: f64,
) -> bool {
    if columns == 0 || found.is_empty() {
        return true;
    }
    let rank = up.len() / columns;
    if rank == 0 {
        return false;
    }
    let steps = rank as f64 + EXTRA_ROUNDINGS;
    let relative = steps * f64::from(f32::EPSILON);
    let absolute = steps * f64::from(f32::MIN_POSITIVE) * (1.0 + scale);
    let mut sums = vec![0.0f64; columns];
    let mut sizes = vec![0.0f64; columns];
    let rows = found.chunks(columns).zip(before.chunks(columns));
    for ((found, before), down) in rows.zip(down.chunks(rank)) {
        sums.fill(0.0);
        sizes.fill(0.0);
        for (factor, up) in down.iter().zip(up.chunks(columns)) {
            for ((sum, size), value) in sums.iter_mut().zip(&mut sizes).zip(up) {
                let product = f64::from(*factor) * f64::from(*value);
                *sum += product;
                *size += product.abs();
            }
        }
        for (((found, before), sum), size) in found.iter().zip(before).zip(&sums).zip(&sizes) {
            let before = f64::from(*before);
            let difference = (f64::from(*found) - (before + scale * sum)).abs();
            let size = before.abs() + scale * size;
            // A sum that is no number fits nothing.
            let within = difference.is_finite() && difference <= relative * size + absolute;
            if !within {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::is_sum;

    #[test]
    fn only_the_sum_within_rounding_is_taken_for_it() {
        // Two rows, two columns, rank 1: the addition is 0.5 * [1, 3]^T * [0.1, -0.2].
        let before = [1.0f32, -2.0, 0.25, 0.0];
        let (down, up) = ([1.0f32, 3.0], [0.1f32, -0.2]);
        let sum: Vec<f32> = [(0, 0), (0, 1), (1, 0), (1, 1)]
            .iter()
            .zip(before)
            .map(|((row, column), before)| before + 0.5 * (down[*row] * up[*column]))
            .collect();
        assert!(is_sum(&sum, &before, &down, &up, 2, 0.5));
        assert!(!is_sum(&before, &before, &down, &up, 2, 0.5));
        assert!(!is_sum(&sum, &before, &down, &up, 2, 0.25));
        for index in 0..sum.len() {
            let mut other = sum.clone();
            other[index] += 1e-4;
            assert!(!is_sum(&other, &before, &down, &up, 2, 0.5), "{index}");
        }
        let mut other = sum.clone();
        other[0] = f32::NAN;
        assert!(!is_sum(&other, &before, &down, &up, 2, 0.5));
        assert!(!is_sum(&sum, &before, &[f32::INFINITY, 3.0], &up, 2, 0.5));
        // An adapter that has not moved gives the matrix itself, a zero of either sign too.
        assert!(is_sum(&before, &before, &down, &[0.0, -0.0], 2, 0.5));
    }
}
