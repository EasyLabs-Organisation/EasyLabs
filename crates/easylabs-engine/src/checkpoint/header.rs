//! The header of a checkpoint file, read once and strictly.
//!
//! A safetensors header is a JSON object. The reader of the library collects it into hash
//! maps, where a name that appears twice silently keeps its last value; so could a free
//! entry or the generator of a block. Here every object of the header is read with a
//! visitor that refuses a name it has already seen, at every level.

use easylabs_ir::{preview, short_message};
use safetensors::tensor::{Metadata, TensorInfo};
use serde::{
    Deserialize, Deserializer,
    de::{DeserializeSeed, Error, MapAccess, Visitor},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    marker::PhantomData,
};

/// The bytes before the header that give its length.
const LENGTH_BYTES: usize = 8;
/// The key of the free entries of a safetensors header.
const ENTRIES_KEY: &str = "__metadata__";

/// How large the header of a file may be. The reader keeps every name several times and a
/// description of every tensor, so that a file of many small entries takes a multiple of its
/// size in memory; and a header may claim any number of tensors without data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeaderLimits {
    /// The most bytes of the header.
    pub max_bytes: u64,
    /// The most tensors it lists.
    pub max_tensors: usize,
}

/// The tensors a checkpoint may hold for each node of a graph or each trainable tensor,
/// whichever are more: the tensor and what an optimizer keeps for it, with room to spare.
/// The files of weights of a project are held to the same number for each node.
const TENSORS_EACH: usize = 16;
/// The bytes of the header each of these tensors may take: two names and a description.
const BYTES_PER_TENSOR: u64 = 1024;
/// The bytes of the header besides the tensors.
const BYTES_BESIDES: u64 = 1024 * 1024;

impl HeaderLimits {
    /// No bound but the size of the file.
    #[cfg(test)]
    pub(crate) const NONE: Self = Self {
        max_bytes: u64::MAX,
        max_tensors: usize::MAX,
    };

    /// The limits for a model with `trainable` trainable tensors in a project whose graphs may
    /// have `max_nodes` nodes.
    pub(crate) fn for_model(max_nodes: usize, trainable: usize) -> Self {
        let max_tensors = max_nodes.max(trainable).saturating_mul(TENSORS_EACH);
        let max_bytes = u64::try_from(max_tensors)
            .unwrap_or(u64::MAX)
            .saturating_mul(BYTES_PER_TENSOR)
            .saturating_add(BYTES_BESIDES);
        Self {
            max_bytes,
            max_tensors,
        }
    }

    /// Requires a header of `bytes` bytes that lists `tensors` tensors to be within the
    /// limits. The answer is a sentence that says what is wrong.
    pub(super) fn check(&self, bytes: usize, tensors: usize) -> Result<(), String> {
        if u64::try_from(bytes).unwrap_or(u64::MAX) > self.max_bytes {
            return Err(format!(
                "the header has {bytes} bytes, more than the {} bytes a session reads",
                self.max_bytes
            ));
        }
        if tensors > self.max_tensors {
            return Err(too_many(self.max_tensors));
        }
        Ok(())
    }
}

/// The sentence for a header that lists more than `limit` tensors.
fn too_many(limit: usize) -> String {
    format!("the header lists more than {limit} tensors, the most a session reads")
}

/// What the header of a safetensors file says.
pub(super) struct FileHeader {
    /// Where the data of the tensors starts in the file.
    pub data_start: usize,
    /// The free entries, by key.
    pub entries: BTreeMap<String, String>,
    /// Every tensor, in the order of its data.
    pub tensors: Vec<(String, TensorInfo)>,
}

/// A JSON object in which every name appears once.
pub(super) struct Unique<V>(pub BTreeMap<String, V>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for Unique<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<V>(PhantomData<V>);

        impl<'de, V: Deserialize<'de>> Visitor<'de> for Entries<V> {
            type Value = Unique<V>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object in which every name appears once")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = BTreeMap::new();
                while let Some(name) = map.next_key::<String>()? {
                    if entries.contains_key(&name) {
                        return Err(twice(&name));
                    }
                    let value = map.next_value()?;
                    entries.insert(name, value);
                }
                Ok(Unique(entries))
            }
        }

        deserializer.deserialize_map(Entries(PhantomData))
    }
}

/// Reads a JSON object in which every name appears once, for `#[serde(deserialize_with)]`.
pub(super) fn unique<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: Deserializer<'de>,
    V: Deserialize<'de>,
{
    Unique::deserialize(deserializer).map(|unique| unique.0)
}

/// The error for a name that appears a second time.
fn twice<E: Error>(name: &str) -> E {
    E::custom(format!("the name \"{}\" appears twice", preview(name)))
}

/// The top level of a header: the free entries and the tensors.
struct TopLevel {
    entries: Option<BTreeMap<String, String>>,
    tensors: Vec<(String, TensorInfo)>,
}

/// Reads the top level of a header that lists at most this many tensors.
struct AtMost(usize);

impl<'de> DeserializeSeed<'de> for AtMost {
    type Value = TopLevel;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<TopLevel, D::Error> {
        struct Names(usize);

        impl<'de> Visitor<'de> for Names {
            type Value = TopLevel;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("the header of a safetensors file")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut seen = BTreeSet::new();
                let mut top = TopLevel {
                    entries: None,
                    tensors: Vec::new(),
                };
                while let Some(name) = map.next_key::<String>()? {
                    if !seen.insert(name.clone()) {
                        return Err(twice(&name));
                    }
                    if name == ENTRIES_KEY {
                        top.entries = Some(map.next_value::<Unique<String>>()?.0);
                    } else if top.tensors.len() >= self.0 {
                        return Err(A::Error::custom(too_many(self.0)));
                    } else {
                        let info = map.next_value::<TensorInfo>()?;
                        top.tensors.push((name, info));
                    }
                }
                Ok(top)
            }
        }

        deserializer.deserialize_map(Names(self.0))
    }
}

/// Reads the header of the safetensors file `bytes` and checks that the data of its
/// tensors lies end to end, each the size of its type and shape, up to the end of the
/// file. A header beyond `limits` is refused before what it lists takes any memory. The
/// answer is a sentence that says what is wrong.
pub(super) fn read(bytes: &[u8], limits: &HeaderLimits) -> Result<FileHeader, String> {
    let Some((length, rest)) = bytes.split_first_chunk::<LENGTH_BYTES>() else {
        return Err("the file is shorter than the length of its header".to_owned());
    };
    let length = usize::try_from(u64::from_le_bytes(*length))
        .ok()
        .filter(|length| *length <= rest.len())
        .ok_or_else(|| "the header is longer than the file".to_owned())?;
    limits.check(length, 0)?;
    let text = std::str::from_utf8(&rest[..length])
        .map_err(|error| format!("the header is not text: {error}"))?;
    let mut reader = serde_json::Deserializer::from_str(text);
    let top = AtMost(limits.max_tensors)
        .deserialize(&mut reader)
        .and_then(|top| reader.end().map(|()| top))
        .map_err(|error| short_message(&error.to_string()))?;
    let mut tensors = top.tensors;
    tensors.sort_by_key(|(_, info)| info.data_offsets);
    // The library checks the layout of the data: each tensor right after the one before,
    // with the bytes its type and shape need, every product checked for overflow.
    let entries: Option<HashMap<String, String>> = top
        .entries
        .as_ref()
        .map(|entries| entries.clone().into_iter().collect());
    let layout = Metadata::new(entries, tensors.clone()).map_err(|error| error.to_string())?;
    let data_start = LENGTH_BYTES + length;
    if layout.data_len() != bytes.len() - data_start {
        return Err(format!(
            "the tensors take {} bytes, the file holds {} after its header",
            layout.data_len(),
            bytes.len() - data_start
        ));
    }
    Ok(FileHeader {
        data_start,
        entries: top.entries.unwrap_or_default(),
        tensors,
    })
}
