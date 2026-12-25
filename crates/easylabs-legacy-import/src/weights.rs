//! The weights the earlier application kept in JSON: checkpoints of the byte text model,
//! its adapters and the calibration of SmolLM2.

use crate::{
    ImportReport, LegacyError, LegacyLimits, NamedTensor, Summary, TensorValues,
    fields::{Object, found},
    summarize,
    weights_file::{Convertibility, WeightsImport},
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const TEXT_V1: &str = "kb-neural-text-v1";
const TEXT_V2: &str = "kb-neural-text-v2";
const TEXT_MID: &str = "kb-neural-text-mid-v1";
const LORA: &str = "kb-native-lora-v1";
const BIAS: &str = "kb-native-output-bias-v1";
const OPENWEIGHT: &str = "kb-openweight-logit-adapter-v1";

/// The formats of weights in JSON that [`import_weights`] reads.
pub const WEIGHT_FORMATS: [&str; 6] = [TEXT_V1, TEXT_V2, TEXT_MID, LORA, BIAS, OPENWEIGHT];

/// The number of byte tokens of the old text model.
const VOCABULARY: usize = 259;
/// The widths and windows the old text model allowed.
const MAX_WIDTH: u64 = 64;

const IN_SUMMARY: &str = "a file of tensors has no place for it; the summary keeps it";

/// Reads weights the earlier application kept in JSON ([`WEIGHT_FORMATS`]) as named
/// tensors with their shapes.
///
/// * The checkpoints of the byte text model (`kb-neural-text-v1`, `-v2`, `-mid-v1`) are
///   checked against the checksum they carry (`payload_sha256`), then split into the five
///   tensors of the model: `model/embedding.weight` `[259, width]`, `model/mixer.weight`
///   `[width, window, width]`, `model/mixer.bias` `[width]`, `model/head.weight`
///   `[259, width]` and `model/head.bias` `[259]`. After instruction tuning the checkpoint
///   also holds the weights before it, which become the same five tensors under
///   `baseline/`.
/// * A LoRA adapter (`kb-native-lora-v1`) becomes `lora/a` `[rank, width]` and `lora/b`
///   `[259, rank]`; an output bias (`kb-native-output-bias-v1`) becomes
///   `output_bias/bias` `[259]`. Both are checked against their checksum.
/// * The calibration of SmolLM2 (`kb-openweight-logit-adapter-v1`) becomes
///   `logit_adapter/bias` (64-bit floats) and `logit_adapter/token_ids` (64-bit whole
///   numbers), one for each answer token.
///
/// Every value is carried exactly: the old files stored the bits of each float. Learning
/// rates, counters and data fingerprints are reported as lost from the tensors and kept in
/// the summary. [`WeightsImport::convertibility`] says why none of them can become a
/// checkpoint of the engine. The summary takes at most
/// [`LegacyLimits::max_summary_bytes`].
pub fn import_weights(value: &Value, limits: &LegacyLimits) -> Result<WeightsImport, LegacyError> {
    if value.get("schema").and_then(Value::as_str) == Some(OPENWEIGHT) {
        return openweight(value, limits);
    }
    let format = value
        .get("payload")
        .and_then(|payload| payload.get("schema"))
        .and_then(Value::as_str)
        .filter(|schema| WEIGHT_FORMATS[..5].contains(schema))
        .ok_or_else(|| LegacyError::UnknownFormat {
            found: format!(
                "it is no checkpoint or adapter of the byte text model and no {OPENWEIGHT}"
            )
            .into(),
        })?;
    let mut file = Object::new(format, value, "")?;
    let payload = file.require("payload")?;
    let stated = file.sha256("payload_sha256")?;
    file.finish_strict()?;
    let bytes = serde_json::to_vec(payload).map_err(|error| LegacyError::Json {
        detail: error.to_string().into(),
    })?;
    if hex(&Sha256::digest(&bytes)) != stated {
        return Err(LegacyError::Checksum {
            format: format.into(),
            field: "payload_sha256".into(),
        });
    }
    let summary = summarize(format, value, limits.max_summary_bytes);
    let mut report = ImportReport::new(format);
    let mut payload = Object::new(format, payload, "payload")?;
    payload.get("schema");
    let (tensors, convertibility) = if matches!(format, LORA | BIAS) {
        (adapter(format, &mut payload, &mut report)?, no_adapter())
    } else {
        (
            checkpoint(format, &mut payload, &mut report)?,
            no_byte_model(),
        )
    };
    payload.finish(&mut report, IN_SUMMARY);
    Ok(WeightsImport {
        tensors,
        summary,
        convertibility,
        report,
    })
}

fn checkpoint(
    format: &str,
    payload: &mut Object<'_>,
    report: &mut ImportReport,
) -> Result<Vec<NamedTensor>, LegacyError> {
    let width = payload.whole("width")?;
    if !(1..=MAX_WIDTH).contains(&width) {
        return Err(payload.malformed("width", "the old model was 1 to 64 wide"));
    }
    let window = match format {
        TEXT_V1 => 4,
        _ => {
            let window = payload.whole("context_window")?;
            let allowed: &[u64] = if format == TEXT_MID {
                &[4, 16, 32, 64]
            } else {
                &[16, 32, 64]
            };
            if !allowed.contains(&window) {
                return Err(
                    payload.malformed("context_window", "the old model knew no such window")
                );
            }
            window
        }
    };
    let (width, window) = (to_usize(width), to_usize(window));
    let packed = format != TEXT_V1;
    let weights = floats(payload, "weights", packed)?;
    let mut tensors = byte_model("model", width, window, weights, payload)?;
    let baseline = payload.require("baseline")?;
    let sft = payload.whole("sft_updates")?;
    if baseline.is_null() != (sft == 0) {
        return Err(payload.malformed(
            "baseline",
            "it has to be there exactly when there were instruction updates",
        ));
    }
    report.lose(payload.field("sft_updates"), &Value::from(sft), IN_SUMMARY);
    if !baseline.is_null() {
        let values = floats(payload, "baseline", packed)?;
        tensors.extend(byte_model("baseline", width, window, values, payload)?);
    }
    for key in ["pre_lr_bits", "sft_lr_bits"] {
        let bits = payload.whole(key)?;
        let rate = u32::try_from(bits)
            .ok()
            .map(f32::from_bits)
            .filter(|rate| rate.is_finite());
        let rate = rate
            .ok_or_else(|| payload.malformed(key, "expected the bits of a finite 32-bit float"))?;
        report.lose_shown(payload.field(key), format!("{rate} ({bits})"), IN_SUMMARY);
    }
    report.assume(
        "(tensor names)",
        &Value::from("model/embedding.weight, model/mixer.weight, model/mixer.bias, model/head.weight, model/head.bias"),
        "the file holds one flat list; these are its parts in the order of the old model",
    );
    Ok(tensors)
}

fn byte_model(
    prefix: &str,
    width: usize,
    window: usize,
    values: Vec<f32>,
    payload: &Object<'_>,
) -> Result<Vec<NamedTensor>, LegacyError> {
    let parts = [
        ("embedding.weight", vec![VOCABULARY, width]),
        ("mixer.weight", vec![width, window, width]),
        ("mixer.bias", vec![width]),
        ("head.weight", vec![VOCABULARY, width]),
        ("head.bias", vec![VOCABULARY]),
    ];
    let expected: usize = parts
        .iter()
        .map(|(_, shape)| shape.iter().product::<usize>())
        .sum();
    let key = if prefix == "model" { "weights" } else { prefix };
    if values.len() != expected {
        return Err(payload.malformed(
            key,
            format!(
                "{} values, a model of this width and window has {expected}",
                values.len()
            ),
        ));
    }
    let mut rest = values.as_slice();
    let mut tensors = Vec::with_capacity(parts.len());
    for (name, shape) in parts {
        let (part, tail) = rest.split_at(shape.iter().product());
        rest = tail;
        let tensor = NamedTensor {
            name: format!("{prefix}/{name}"),
            shape,
            values: TensorValues::F32(part.to_vec()),
        };
        tensor.check()?;
        tensors.push(tensor);
    }
    Ok(tensors)
}

fn adapter(
    format: &str,
    payload: &mut Object<'_>,
    report: &mut ImportReport,
) -> Result<Vec<NamedTensor>, LegacyError> {
    let width = payload.whole("width")?;
    if !(1..=MAX_WIDTH).contains(&width) {
        return Err(payload.malformed("width", "the old model was 1 to 64 wide"));
    }
    let width = to_usize(width);
    let rank = payload.whole("rank")?;
    if (rank == 0) != (format == BIAS) || rank > MAX_WIDTH {
        return Err(payload.malformed("rank", "it does not fit the kind of the adapter"));
    }
    let rank = to_usize(rank);
    let a = floats(payload, "a", false)?;
    let b = floats(payload, "b", false)?;
    let shaped = |name: &str, shape: Vec<usize>, values: Vec<f32>| {
        let tensor = NamedTensor {
            name: name.to_owned(),
            shape,
            values: TensorValues::F32(values),
        };
        tensor.check().map(|()| tensor)
    };
    let tensors = if rank == 0 {
        if !b.is_empty() {
            return Err(payload.malformed("b", "an output bias has no second factor"));
        }
        report.lose(
            payload.field("width"),
            &Value::from(width),
            "an output bias has one value per token whatever the width of its base; the summary keeps it",
        );
        vec![shaped("output_bias/bias", vec![VOCABULARY], a)?]
    } else {
        vec![
            shaped("lora/a", vec![rank, width], a)?,
            shaped("lora/b", vec![VOCABULARY, rank], b)?,
        ]
    };
    for key in ["alpha_bits", "lr_bits"] {
        let bits = payload.whole(key)?;
        let value = u32::try_from(bits)
            .ok()
            .map(f32::from_bits)
            .filter(|value| value.is_finite());
        let value = value
            .ok_or_else(|| payload.malformed(key, "expected the bits of a finite 32-bit float"))?;
        report.lose_shown(payload.field(key), format!("{value} ({bits})"), IN_SUMMARY);
    }
    Ok(tensors)
}

fn openweight(value: &Value, limits: &LegacyLimits) -> Result<WeightsImport, LegacyError> {
    let mut report = ImportReport::new(OPENWEIGHT);
    let summary: Summary = summarize(OPENWEIGHT, value, limits.max_summary_bytes);
    let mut file = Object::new(OPENWEIGHT, value, "")?;
    file.get("schema");
    let bias = file
        .list("bias")?
        .iter()
        .map(|item| item.as_f64().filter(|value| value.is_finite()))
        .collect::<Option<Vec<f64>>>()
        .ok_or_else(|| file.malformed("bias", "expected finite numbers"))?;
    let ids_value = file.require("token_ids")?;
    let ids = ids_value
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .map(|item| item.as_u64().and_then(|id| i64::try_from(id).ok()))
                .collect::<Option<Vec<i64>>>()
        })
        .ok_or_else(|| file.malformed("token_ids", found("a list of token ids", ids_value)))?;
    if bias.is_empty() || bias.len() != ids.len() {
        return Err(file.malformed("bias", "expected one number for each token id"));
    }
    let count = bias.len();
    let tensors = vec![
        NamedTensor {
            name: "logit_adapter/bias".to_owned(),
            shape: vec![count],
            values: TensorValues::F64(bias),
        },
        NamedTensor {
            name: "logit_adapter/token_ids".to_owned(),
            shape: vec![count],
            values: TensorValues::I64(ids),
        },
    ];
    file.finish(&mut report, IN_SUMMARY);
    Ok(WeightsImport {
        tensors,
        summary,
        convertibility: Convertibility {
            as_engine_checkpoint: false,
            reason: "the calibration adds to the output of SmolLM2, and no block of EasyLabs does that; an engine checkpoint also needs a prepared run".into(),
        },
        report,
    })
}

/// The floats of `key`: a list of the bits of each, or a text of eight hex digits each.
fn floats(payload: &mut Object<'_>, key: &str, packed: bool) -> Result<Vec<f32>, LegacyError> {
    let value = payload.require(key)?;
    let values = if packed {
        value.as_str().and_then(unpack)
    } else {
        value.as_array().and_then(|items| {
            items
                .iter()
                .map(|item| {
                    item.as_u64()
                        .and_then(|bits| u32::try_from(bits).ok())
                        .map(f32::from_bits)
                })
                .collect()
        })
    };
    let expected = if packed {
        "a text of eight hex digits per value"
    } else {
        "a list of the bits of 32-bit floats"
    };
    values.ok_or_else(|| payload.malformed(key, found(expected, value)))
}

fn unpack(text: &str) -> Option<Vec<f32>> {
    if !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let (chunks, rest) = text.as_bytes().as_chunks::<8>();
    if !rest.is_empty() {
        return None;
    }
    chunks
        .iter()
        .map(|chunk| {
            std::str::from_utf8(chunk)
                .ok()
                .and_then(|digits| u32::from_str_radix(digits, 16).ok())
                .map(f32::from_bits)
        })
        .collect()
}

fn to_usize(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn no_byte_model() -> Convertibility {
    Convertibility {
        as_engine_checkpoint: false,
        reason: "the engine has no block for the old byte model, so no graph names these tensors; an engine checkpoint also needs a prepared run, whose checksum, step count and random streams it records".into(),
    }
}

fn no_adapter() -> Convertibility {
    Convertibility {
        as_engine_checkpoint: false,
        reason: "they are adapters of the old byte model, which no block of EasyLabs runs; a new adapter (LoRA) for a model of EasyLabs can be trained in the area Train".into(),
    }
}
