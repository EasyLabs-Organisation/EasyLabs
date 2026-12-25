//! Parsing the JSON header with every bound applied while it is read.
//!
//! The header is not first turned into a general JSON tree: a tree can take many times the
//! memory of its text. The visitors below take exactly the shape the format describes and
//! stop at the first entry that breaks a rule or a bound, before keeping it.

use crate::{
    Dtype, WeightLimits, WeightsError,
    error::preview,
    names::{METADATA_KEY, check_length, check_tensor_name},
};
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::{cell::RefCell, collections::BTreeMap, fmt};

/// How many characters of a message of the JSON reader an error keeps.
const DETAIL_CHARACTERS: usize = 200;

/// One tensor entry as the header states it, before its range is checked.
#[derive(Debug)]
pub(crate) struct RawTensor {
    pub(crate) name: String,
    pub(crate) dtype: Dtype,
    pub(crate) shape: Vec<u64>,
    pub(crate) offsets: (u64, u64),
}

/// The header as it is written: the tensor entries in the order of the text, and the
/// metadata.
#[derive(Debug, Default)]
pub(crate) struct Parsed {
    pub(crate) tensors: Vec<RawTensor>,
    pub(crate) metadata: BTreeMap<String, String>,
}

/// Parses the header text under `limits`.
///
/// Trailing whitespace after the object is accepted, as the upstream reader accepts it; the
/// format pads with spaces.
pub(crate) fn parse(text: &str, limits: &WeightLimits) -> Result<Parsed, WeightsError> {
    let failure = RefCell::new(None);
    let mut reader = serde_json::Deserializer::from_str(text);
    let context = Context {
        limits,
        failure: &failure,
    };
    let parsed = HeaderSeed(&context)
        .deserialize(&mut reader)
        .and_then(|parsed| reader.end().map(|()| parsed));
    parsed.map_err(|error| {
        failure
            .take()
            .unwrap_or_else(|| WeightsError::HeaderSyntax {
                detail: error.to_string().chars().take(DETAIL_CHARACTERS).collect(),
            })
    })
}

/// What every visitor needs: the bounds, and a place for the first refusal, which the JSON
/// reader can only carry as text.
struct Context<'a> {
    limits: &'a WeightLimits,
    failure: &'a RefCell<Option<WeightsError>>,
}

impl Context<'_> {
    /// Keeps `refusal` and returns an error that stops the JSON reader.
    fn refuse<E: de::Error>(&self, refusal: WeightsError) -> E {
        let message = refusal.to_string();
        let mut failure = self.failure.borrow_mut();
        if failure.is_none() {
            *failure = Some(refusal);
        }
        E::custom(message)
    }

    fn check<T, E: de::Error>(&self, checked: Result<T, WeightsError>) -> Result<T, E> {
        checked.map_err(|refusal| self.refuse(refusal))
    }
}

struct HeaderSeed<'c, 'a>(&'c Context<'a>);

impl<'de> DeserializeSeed<'de> for HeaderSeed<'_, '_> {
    type Value = Parsed;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Parsed, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for HeaderSeed<'_, '_> {
    type Value = Parsed;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a map of tensor names to tensor entries")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Parsed, A::Error> {
        let context = self.0;
        let limits = context.limits;
        let mut parsed = Parsed::default();
        let mut metadata_seen = false;
        while let Some(name) = map.next_key::<String>()? {
            if name == METADATA_KEY {
                if metadata_seen {
                    return Err(context.refuse(duplicate(&name)));
                }
                metadata_seen = true;
                parsed.metadata = map.next_value_seed(MetadataSeed(context))?;
                continue;
            }
            context.check(check_length(&name, limits.max_name_bytes))?;
            context.check(check_tensor_name(&name))?;
            if parsed.tensors.len() >= limits.max_tensors {
                return Err(context.refuse(WeightsError::TooManyTensors {
                    limit: limits.max_tensors,
                }));
            }
            let (dtype, shape, offsets) = map.next_value_seed(EntrySeed {
                context,
                name: &name,
            })?;
            parsed.tensors.push(RawTensor {
                name,
                dtype,
                shape,
                offsets,
            });
        }
        Ok(parsed)
    }
}

pub(crate) fn duplicate(key: &str) -> WeightsError {
    WeightsError::DuplicateKey { key: preview(key) }
}

struct MetadataSeed<'c, 'a>(&'c Context<'a>);

impl<'de> DeserializeSeed<'de> for MetadataSeed<'_, '_> {
    type Value = BTreeMap<String, String>;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for MetadataSeed<'_, '_> {
    type Value = BTreeMap<String, String>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a map of text to text")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let context = self.0;
        let limits = context.limits;
        let mut metadata = BTreeMap::new();
        while let Some(key) = map.next_key::<String>()? {
            context.check(check_length(&key, limits.max_name_bytes))?;
            if metadata.len() >= limits.max_metadata_entries {
                return Err(context.refuse(WeightsError::TooManyMetadataEntries {
                    limit: limits.max_metadata_entries,
                }));
            }
            if metadata.contains_key(&key) {
                return Err(context.refuse(duplicate(&key)));
            }
            let value = map.next_value::<String>()?;
            metadata.insert(key, value);
        }
        Ok(metadata)
    }
}

/// The three fields of a tensor entry.
type Fields = (Dtype, Vec<u64>, (u64, u64));

struct EntrySeed<'c, 'a, 'n> {
    context: &'c Context<'a>,
    name: &'n str,
}

impl EntrySeed<'_, '_, '_> {
    fn invalid<E: de::Error>(&self, reason: impl Into<String>) -> E {
        self.context.refuse(WeightsError::InvalidEntry {
            name: preview(self.name),
            reason: reason.into(),
        })
    }
}

impl<'de> DeserializeSeed<'de> for EntrySeed<'_, '_, '_> {
    type Value = Fields;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Fields, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for EntrySeed<'_, '_, '_> {
    type Value = Fields;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a tensor entry with dtype, shape and data_offsets")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
        let context = self.context;
        let (mut dtype, mut shape, mut offsets) = (None, None, None);
        while let Some(field) = map.next_key::<String>()? {
            let taken = match field.as_str() {
                "dtype" => dtype.is_some(),
                "shape" => shape.is_some(),
                "data_offsets" => offsets.is_some(),
                _ => {
                    return Err(self.invalid(format!("unknown field \"{}\"", preview(&field))));
                }
            };
            if taken {
                return Err(context.refuse(duplicate(&field)));
            }
            match field.as_str() {
                "dtype" => {
                    let written = map.next_value::<String>()?;
                    let known = Dtype::from_name(&written).ok_or_else(|| {
                        context.refuse(WeightsError::UnknownDtype {
                            name: preview(self.name),
                            dtype: preview(&written),
                        })
                    })?;
                    dtype = Some(known);
                }
                "shape" => shape = Some(map.next_value_seed(NumbersSeed::shape(&self))?),
                _ => offsets = Some(map.next_value_seed(NumbersSeed::offsets(&self))?),
            }
        }
        let missing =
            |field: &str| self.invalid::<A::Error>(format!("the field \"{field}\" is missing"));
        let dtype = dtype.ok_or_else(|| missing("dtype"))?;
        let shape = shape.ok_or_else(|| missing("shape"))?;
        let offsets = offsets.ok_or_else(|| missing("data_offsets"))?;
        match offsets[..] {
            [begin, end] => Ok((dtype, shape, (begin, end))),
            _ => Err(self.invalid(format!(
                "data_offsets holds {} numbers, not 2",
                offsets.len()
            ))),
        }
    }
}

/// A list of whole numbers: the axes of a shape, or the two data offsets.
struct NumbersSeed<'e, 'c, 'a, 'n> {
    entry: &'e EntrySeed<'c, 'a, 'n>,
    field: &'static str,
    /// The most numbers the list may hold, and the refusal when it holds more.
    most: usize,
    too_many: fn(&EntrySeed<'c, 'a, 'n>, usize) -> WeightsError,
}

impl<'e, 'c, 'a, 'n> NumbersSeed<'e, 'c, 'a, 'n> {
    fn shape(entry: &'e EntrySeed<'c, 'a, 'n>) -> Self {
        Self {
            entry,
            field: "shape",
            most: entry.context.limits.max_rank,
            too_many: |entry, limit| WeightsError::RankTooLarge {
                name: preview(entry.name),
                limit,
            },
        }
    }

    fn offsets(entry: &'e EntrySeed<'c, 'a, 'n>) -> Self {
        Self {
            entry,
            field: "data_offsets",
            // A third number is refused as soon as it is seen.
            most: 2,
            too_many: |entry, _| WeightsError::InvalidEntry {
                name: preview(entry.name),
                reason: "data_offsets holds more than 2 numbers".to_owned(),
            },
        }
    }
}

impl<'de> DeserializeSeed<'de> for NumbersSeed<'_, '_, '_, '_> {
    type Value = Vec<u64>;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Vec<u64>, D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for NumbersSeed<'_, '_, '_, '_> {
    type Value = Vec<u64>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "a list of whole numbers for {}", self.field)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<u64>, A::Error> {
        let mut numbers = Vec::new();
        while let Some(number) = seq.next_element_seed(Whole)? {
            let Ok(number) = number else {
                return Err(self.entry.invalid(format!(
                    "{} holds a number that is not a whole number from 0 to 2^64 - 1",
                    self.field
                )));
            };
            if numbers.len() >= self.most {
                let refusal = (self.too_many)(self.entry, self.most);
                return Err(self.entry.context.refuse(refusal));
            }
            numbers.push(number);
        }
        Ok(numbers)
    }
}

/// One number of a list: `Ok` for a whole number from 0 to 2^64 - 1, `Err` for any other
/// number (negative, fractional, or too large, which the JSON reader hands over as a float).
struct Whole;

impl<'de> DeserializeSeed<'de> for Whole {
    type Value = Result<u64, ()>;

    fn deserialize<D: de::Deserializer<'de>>(
        self,
        deserializer: D,
    ) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_u64(self)
    }
}

impl Visitor<'_> for Whole {
    type Value = Result<u64, ()>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a whole number")
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(Ok(value))
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(u64::try_from(value).map_err(|_| ()))
    }
    fn visit_f64<E: de::Error>(self, _value: f64) -> Result<Self::Value, E> {
        Ok(Err(()))
    }
}
