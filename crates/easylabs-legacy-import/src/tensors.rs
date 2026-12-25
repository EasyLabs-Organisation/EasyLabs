//! Weights as named tensors, and the safetensors files that hold them.
//!
//! A safetensors file is eight bytes with the length of a JSON header, the header, and the
//! bytes of every tensor one after the other. The header names each tensor with its
//! element type, its shape and the span of its bytes; `__metadata__` holds texts.

use crate::{LegacyError, LegacyLimits, fields::parse_json};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The elements of a tensor, outermost axis first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TensorValues {
    /// 32-bit floating point numbers.
    F32(Vec<f32>),
    /// 64-bit floating point numbers.
    F64(Vec<f64>),
    /// 64-bit whole numbers.
    I64(Vec<i64>),
}

impl TensorValues {
    /// The number of elements.
    pub fn len(&self) -> usize {
        match self {
            Self::F32(values) => values.len(),
            Self::F64(values) => values.len(),
            Self::I64(values) => values.len(),
        }
    }

    /// Whether there are no elements.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The name of the element type as safetensors writes it.
    pub fn dtype(&self) -> &'static str {
        match self {
            Self::F32(_) => "F32",
            Self::F64(_) => "F64",
            Self::I64(_) => "I64",
        }
    }

    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::F32(values) => values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
            Self::F64(values) => values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
            Self::I64(values) => values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
        }
    }
}

/// One tensor with its name and shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NamedTensor {
    /// The name, for example `model/head.weight`.
    pub name: String,
    /// The length of every axis.
    pub shape: Vec<usize>,
    /// The elements.
    pub values: TensorValues,
}

impl NamedTensor {
    /// Refuses a tensor whose shape does not hold its number of elements, or whose float
    /// values are not all finite.
    pub fn check(&self) -> Result<(), LegacyError> {
        let refused = |detail: &str| LegacyError::Tensor {
            tensor: crate::error::Shown::short(&self.name),
            detail: detail.into(),
        };
        let count = self
            .shape
            .iter()
            .try_fold(1_usize, |count, axis| count.checked_mul(*axis));
        if count != Some(self.values.len()) {
            return Err(refused("the shape does not match the number of elements"));
        }
        let finite = match &self.values {
            TensorValues::F32(values) => values.iter().all(|value| value.is_finite()),
            TensorValues::F64(values) => values.iter().all(|value| value.is_finite()),
            TensorValues::I64(_) => true,
        };
        if finite {
            Ok(())
        } else {
            Err(refused("a value is not a finite number"))
        }
    }
}

/// One entry of the header of a safetensors file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TensorInfo {
    /// The name of the tensor.
    pub name: String,
    /// The element type as the file names it, for example `F32` or `BF16`.
    pub dtype: String,
    /// The length of every axis.
    pub shape: Vec<u64>,
    /// Where the bytes of the tensor start, counted from the end of the header.
    pub start: u64,
    /// Where they end.
    pub end: u64,
}

/// The header of a safetensors file, checked against the size of the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SafetensorsHeader {
    /// The tensors, ordered by where their bytes start.
    pub tensors: Vec<TensorInfo>,
    /// The texts under `__metadata__`.
    pub metadata: BTreeMap<String, String>,
    /// The length of the header in bytes.
    pub header_bytes: u64,
}

/// The size in bytes of one element of `dtype`, for the element types safetensors knows.
fn element_size(dtype: &str) -> Option<u64> {
    match dtype {
        "BOOL" | "U8" | "I8" | "F8_E5M2" | "F8_E4M3" => Some(1),
        "I16" | "U16" | "F16" | "BF16" => Some(2),
        "I32" | "U32" | "F32" => Some(4),
        "I64" | "U64" | "F64" => Some(8),
        _ => None,
    }
}

fn header_error(detail: impl Into<String>) -> LegacyError {
    LegacyError::Tensor {
        tensor: "header".into(),
        detail: crate::error::Shown::new(detail.into()),
    }
}

/// The length of the header that the first eight bytes state, checked against `limits`.
pub(crate) fn header_length(first: &[u8], limits: &LegacyLimits) -> Result<u64, LegacyError> {
    let bytes: [u8; 8] = first
        .get(..8)
        .and_then(|part| part.try_into().ok())
        .ok_or_else(|| header_error("the file is shorter than eight bytes"))?;
    let length = u64::from_le_bytes(bytes);
    if length < 2 {
        return Err(header_error("the header is shorter than an empty object"));
    }
    if length > limits.max_header_bytes {
        return Err(header_error(format!(
            "the header states {length} bytes, the bound is {}",
            limits.max_header_bytes
        )));
    }
    Ok(length)
}

/// Reads the header `text` of a safetensors file whose data part holds `data_bytes` bytes.
///
/// Refused are: a header that is not one JSON object, a key twice, an unknown element
/// type, a shape whose size overflows, a span that does not match its shape or leaves the
/// data part, and spans that overlap or leave a gap.
pub fn parse_header(text: &[u8], data_bytes: u64) -> Result<SafetensorsHeader, LegacyError> {
    let header_bytes = u64::try_from(text.len()).unwrap_or(u64::MAX);
    if text.first() != Some(&b'{') {
        return Err(header_error("the header does not start with '{'"));
    }
    let value = parse_json(text).map_err(|error| header_error(error.to_string()))?;
    let entries = value
        .as_object()
        .ok_or_else(|| header_error("the header is not an object"))?;
    let mut metadata = BTreeMap::new();
    let mut tensors = Vec::new();
    for (name, entry) in entries {
        if name == "__metadata__" {
            metadata = texts(entry)?;
            continue;
        }
        tensors.push(tensor_info(name, entry)?);
    }
    // By start and then end, so that an empty tensor at the start of another one comes
    // first; the safetensors library orders spans the same way.
    tensors.sort_by_key(|tensor| (tensor.start, tensor.end));
    let mut cursor = 0;
    for tensor in &tensors {
        if tensor.start != cursor {
            return Err(LegacyError::Tensor {
                tensor: crate::error::Shown::short(&tensor.name),
                detail: "its bytes overlap another tensor or leave a gap".into(),
            });
        }
        cursor = tensor.end;
    }
    if cursor != data_bytes {
        return Err(header_error(format!(
            "the tensors cover {cursor} bytes, the file holds {data_bytes} after the header"
        )));
    }
    Ok(SafetensorsHeader {
        tensors,
        metadata,
        header_bytes,
    })
}

fn texts(entry: &Value) -> Result<BTreeMap<String, String>, LegacyError> {
    let map = entry
        .as_object()
        .ok_or_else(|| header_error("__metadata__ is not an object"))?;
    map.iter()
        .map(|(key, value)| {
            value
                .as_str()
                .map(|text| (key.clone(), text.to_owned()))
                .ok_or_else(|| header_error("a value of __metadata__ is not text"))
        })
        .collect()
}

fn tensor_info(name: &str, entry: &Value) -> Result<TensorInfo, LegacyError> {
    let refused = |detail: &str| LegacyError::Tensor {
        tensor: crate::error::Shown::short(name),
        detail: detail.into(),
    };
    let fields = entry
        .as_object()
        .filter(|fields| fields.len() == 3)
        .ok_or_else(|| refused("expected exactly dtype, shape and data_offsets"))?;
    let dtype = fields
        .get("dtype")
        .and_then(Value::as_str)
        .ok_or_else(|| refused("dtype is missing or not text"))?;
    let size = element_size(dtype).ok_or_else(|| refused("the element type is unknown"))?;
    let shape = whole_numbers(fields, "shape")
        .ok_or_else(|| refused("shape is not a list of whole numbers"))?;
    let offsets = whole_numbers(fields, "data_offsets")
        .filter(|offsets| offsets.len() == 2)
        .ok_or_else(|| refused("data_offsets is not two whole numbers"))?;
    // The axes other than 0 are multiplied on their own too: an axis of 0 would hide an
    // overflow of the others.
    let nonzero = shape
        .iter()
        .filter(|axis| **axis != 0)
        .try_fold(size, |bytes, axis| bytes.checked_mul(*axis));
    let bytes = shape
        .iter()
        .try_fold(size, |bytes, axis| bytes.checked_mul(*axis))
        .filter(|_| nonzero.is_some())
        .ok_or_else(|| refused("the size of the shape overflows"))?;
    if offsets[1].checked_sub(offsets[0]) != Some(bytes) {
        return Err(refused("the span of its bytes does not match its shape"));
    }
    Ok(TensorInfo {
        name: name.to_owned(),
        dtype: dtype.to_owned(),
        shape,
        start: offsets[0],
        end: offsets[1],
    })
}

fn whole_numbers(fields: &Map<String, Value>, key: &str) -> Option<Vec<u64>> {
    fields
        .get(key)?
        .as_array()?
        .iter()
        .map(Value::as_u64)
        .collect()
}

/// Reads a whole safetensors file: its header and every tensor.
///
/// Tensors of the element types `F32`, `F64` and `I64` are read; any other type is refused
/// with its name, because carrying it over would change its values. Floats that are not
/// finite are refused too.
pub fn read_safetensors(
    bytes: &[u8],
    limits: &LegacyLimits,
) -> Result<(SafetensorsHeader, Vec<NamedTensor>), LegacyError> {
    let length = header_length(bytes, limits)?;
    let end = usize::try_from(length)
        .ok()
        .and_then(|length| length.checked_add(8))
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| header_error("the file ends inside the header"))?;
    let data = &bytes[end..];
    let header = parse_header(
        &bytes[8..end],
        u64::try_from(data.len()).unwrap_or(u64::MAX),
    )?;
    let mut tensors = Vec::with_capacity(header.tensors.len());
    for info in &header.tensors {
        let span = usize::try_from(info.start)
            .ok()
            .zip(usize::try_from(info.end).ok())
            .and_then(|(start, end)| data.get(start..end))
            .ok_or_else(|| header_error("a span leaves the file"))?;
        let values = decode(&info.dtype, span).ok_or_else(|| LegacyError::Tensor {
            tensor: crate::error::Shown::short(&info.name),
            detail: format!(
                "the element type {} is not carried over; only F32, F64 and I64 are",
                info.dtype
            )
            .into(),
        })?;
        let shape = info
            .shape
            .iter()
            .map(|axis| usize::try_from(*axis))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| header_error("an axis is too long for this machine"))?;
        let tensor = NamedTensor {
            name: info.name.clone(),
            shape,
            values,
        };
        tensor.check()?;
        tensors.push(tensor);
    }
    Ok((header, tensors))
}

fn decode(dtype: &str, span: &[u8]) -> Option<TensorValues> {
    match dtype {
        "F32" => Some(TensorValues::F32(chunks(span, f32::from_le_bytes))),
        "F64" => Some(TensorValues::F64(chunks(span, f64::from_le_bytes))),
        "I64" => Some(TensorValues::I64(chunks(span, i64::from_le_bytes))),
        _ => None,
    }
}

fn chunks<const N: usize, T>(span: &[u8], read: fn([u8; N]) -> T) -> Vec<T> {
    span.as_chunks::<N>().0.iter().copied().map(read).collect()
}

/// The bytes of a safetensors file that holds `tensors` and the texts `metadata`.
///
/// The tensors are written widest element type first and then in the order of their names,
/// so that each tensor starts at a multiple of its element size; the header is padded with
/// spaces to a multiple of eight bytes, as the safetensors library does. Every tensor is checked
/// first, and two tensors may not have the same name.
pub fn write_safetensors(
    tensors: &[NamedTensor],
    metadata: &BTreeMap<String, String>,
) -> Result<Vec<u8>, LegacyError> {
    let mut sorted: BTreeMap<&str, &NamedTensor> = BTreeMap::new();
    for tensor in tensors {
        tensor.check()?;
        if tensor.name == "__metadata__" || sorted.insert(&tensor.name, tensor).is_some() {
            return Err(LegacyError::Tensor {
                tensor: crate::error::Shown::short(&tensor.name),
                detail: "the name is used twice or is reserved".into(),
            });
        }
    }
    let mut header = Map::new();
    if !metadata.is_empty() {
        let texts = metadata
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(value.as_str())))
            .collect();
        header.insert("__metadata__".to_owned(), Value::Object(texts));
    }
    let mut order: Vec<(&str, &NamedTensor)> = sorted.into_iter().collect();
    order.sort_by_key(|(_, tensor)| std::cmp::Reverse(element_size(tensor.values.dtype())));
    let mut data = Vec::new();
    for (name, tensor) in &order {
        let bytes = tensor.values.bytes();
        let start = data.len();
        data.extend_from_slice(&bytes);
        header.insert(
            (*name).to_owned(),
            serde_json::json!({
                "dtype": tensor.values.dtype(),
                "shape": tensor.shape,
                "data_offsets": [start, data.len()],
            }),
        );
    }
    let mut text = Value::Object(header).to_string().into_bytes();
    while !text.len().is_multiple_of(8) {
        text.push(b' ');
    }
    let length = u64::try_from(text.len()).map_err(|_| header_error("the header is too long"))?;
    let mut file = Vec::with_capacity(8 + text.len() + data.len());
    file.extend_from_slice(&length.to_le_bytes());
    file.extend_from_slice(&text);
    file.extend_from_slice(&data);
    Ok(file)
}
