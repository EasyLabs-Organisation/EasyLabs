//! A look into a JSON file that reads it as a stream: the top fields, the `schema` text and
//! the `schema` of the objects one level down, without building the document in memory.

use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::{
    collections::HashSet,
    fmt,
    io::{self, Read},
};

/// What the top of a JSON document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Shape {
    /// An object with named fields.
    Object,
    /// A list.
    List,
    /// A single value, or nothing could be read.
    #[default]
    Other,
}

/// What a look into a JSON document found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct JsonProbe {
    /// What the top of the document is.
    pub shape: Shape,
    /// The names of the top fields, in the order of the file.
    pub fields: Vec<String>,
    /// The text of the top field `schema`.
    pub schema: Option<String>,
    /// For each top field that holds an object with a text field `schema`: the name of the
    /// top field and that text.
    pub inner: Vec<(String, String)>,
    /// A top field that appears twice.
    pub duplicate: Option<String>,
    /// The look stopped at its byte bound before the document ended.
    pub cut: bool,
    /// The document is not valid JSON; what the reader found.
    pub broken: Option<String>,
}

/// Reads at most `limit` bytes of `reader` as a JSON document and says what it found.
pub(crate) fn probe_json(reader: impl Read, limit: u64) -> JsonProbe {
    let mut probe = JsonProbe::default();
    let mut capped = Capped {
        inner: reader,
        left: limit,
        cut: false,
    };
    let outcome = {
        let mut deserializer = serde_json::Deserializer::from_reader(&mut capped);
        let top = Top {
            probe: &mut probe,
            seen: HashSet::new(),
        };
        let read = top.deserialize(&mut deserializer);
        read.and_then(|()| deserializer.end())
    };
    // A prefix of the file can be a whole document; the file is still cut if more follows.
    probe.cut = capped.cut;
    if let Err(error) = outcome
        && !capped.cut
        && probe.duplicate.is_none()
    {
        probe.broken = Some(error.to_string());
    }
    probe
}

/// A reader that ends after `left` bytes and notes whether more were there.
struct Capped<R> {
    inner: R,
    left: u64,
    cut: bool,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            let mut one = [0_u8; 1];
            if self.inner.read(&mut one)? > 0 {
                self.cut = true;
            }
            return Ok(0);
        }
        let room = usize::try_from(self.left)
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        let count = self.inner.read(&mut buffer[..room])?;
        self.left -= u64::try_from(count).unwrap_or(self.left);
        Ok(count)
    }
}

/// The marker of a duplicate top field; it stops the look.
const DUPLICATE: &str = "duplicate top field";

/// The reader of the top of a document; `seen` holds the top fields read so far.
struct Top<'a> {
    probe: &'a mut JsonProbe,
    seen: HashSet<String>,
}

impl<'de> DeserializeSeed<'de> for Top<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Top<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON document")
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut access: A) -> Result<(), A::Error> {
        self.probe.shape = Shape::Object;
        while let Some(key) = access.next_key::<String>()? {
            if !self.seen.insert(key.clone()) {
                self.probe.duplicate = Some(key);
                return Err(de::Error::custom(DUPLICATE));
            }
            if key == "schema" {
                self.probe.schema = access.next_value::<SchemaText>()?.0;
            } else if let Some(schema) = access.next_value::<InnerSchema>()?.0 {
                self.probe.inner.push((key.clone(), schema));
            }
            self.probe.fields.push(key);
        }
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<(), A::Error> {
        self.probe.shape = Shape::List;
        while access.next_element::<IgnoredAny>()?.is_some() {}
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
}

/// A value that is kept if it is text.
struct SchemaText(Option<String>);

impl<'de> de::Deserialize<'de> for SchemaText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(SchemaTextVisitor)
    }
}

struct SchemaTextVisitor;

impl<'de> Visitor<'de> for SchemaTextVisitor {
    type Value = SchemaText;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }
    fn visit_str<E: de::Error>(self, text: &str) -> Result<SchemaText, E> {
        Ok(SchemaText(Some(text.to_owned())))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<SchemaText, A::Error> {
        while access.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(SchemaText(None))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<SchemaText, A::Error> {
        while access.next_element::<IgnoredAny>()?.is_some() {}
        Ok(SchemaText(None))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<SchemaText, E> {
        Ok(SchemaText(None))
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<SchemaText, E> {
        Ok(SchemaText(None))
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<SchemaText, E> {
        Ok(SchemaText(None))
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<SchemaText, E> {
        Ok(SchemaText(None))
    }
    fn visit_unit<E: de::Error>(self) -> Result<SchemaText, E> {
        Ok(SchemaText(None))
    }
}

/// The `schema` text of a value, if the value is an object that has one.
struct InnerSchema(Option<String>);

impl<'de> de::Deserialize<'de> for InnerSchema {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(InnerVisitor)
    }
}

struct InnerVisitor;

impl<'de> Visitor<'de> for InnerVisitor {
    type Value = InnerSchema;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<InnerSchema, A::Error> {
        let mut schema = None;
        while let Some(key) = access.next_key::<String>()? {
            if key == "schema" && schema.is_none() {
                schema = access.next_value::<SchemaText>()?.0;
            } else {
                access.next_value::<IgnoredAny>()?;
            }
        }
        Ok(InnerSchema(schema))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<InnerSchema, A::Error> {
        while access.next_element::<IgnoredAny>()?.is_some() {}
        Ok(InnerSchema(None))
    }
    fn visit_str<E: de::Error>(self, _: &str) -> Result<InnerSchema, E> {
        Ok(InnerSchema(None))
    }
    fn visit_bool<E: de::Error>(self, _: bool) -> Result<InnerSchema, E> {
        Ok(InnerSchema(None))
    }
    fn visit_i64<E: de::Error>(self, _: i64) -> Result<InnerSchema, E> {
        Ok(InnerSchema(None))
    }
    fn visit_u64<E: de::Error>(self, _: u64) -> Result<InnerSchema, E> {
        Ok(InnerSchema(None))
    }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<InnerSchema, E> {
        Ok(InnerSchema(None))
    }
    fn visit_unit<E: de::Error>(self) -> Result<InnerSchema, E> {
        Ok(InnerSchema(None))
    }
}
