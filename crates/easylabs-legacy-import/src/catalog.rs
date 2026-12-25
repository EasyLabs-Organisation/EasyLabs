//! Every file format of the earlier application, and what EasyLabs can do with each.

use serde::Serialize;

/// What EasyLabs can do with a file of a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    /// Every field is carried into the current formats. Values the file does not state are
    /// assumed, and the report of the import lists them.
    Full,
    /// The file is carried over, but some of what it holds has no place in the current
    /// formats; [`FormatSpec::note`] says what, and the report of the import lists it field
    /// by field.
    Partial,
    /// The file can be read and shown as a summary, but nothing in EasyLabs uses it;
    /// [`FormatSpec::note`] says why.
    ViewOnly,
    /// The file is recognized but cannot even be read; [`FormatSpec::note`] says why.
    Unsupported,
}

/// How a format is recognized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Key {
    /// The text field `schema` of the top object is [`FormatSpec::id`].
    Schema,
    /// The text field `schema` of the object under the named top field is
    /// [`FormatSpec::id`], for example under `payload` in a checkpoint.
    Inner(&'static str),
    /// The top object has exactly these fields and no `schema`.
    Fields(&'static [&'static str]),
    /// The top object has at least these fields and no `schema`.
    FieldsInclude(&'static [&'static str]),
    /// The file has one of these names.
    FileName(&'static [&'static str]),
    /// The file name ends in this extension, compared without regard to case.
    Extension(&'static str),
}

/// One file format of the earlier application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FormatSpec {
    /// The name of the format: the text of its `schema` field, or a name given here for a
    /// format that has none.
    pub id: &'static str,
    /// How a file of the format is recognized.
    pub key: Key,
    /// What the earlier application used the file for.
    pub purpose: &'static str,
    /// What EasyLabs can do with it.
    pub support: Support,
    /// What it becomes in EasyLabs.
    pub target: &'static str,
    /// For [`Support::Partial`] what is lost, for [`Support::ViewOnly`] and
    /// [`Support::Unsupported`] why, for [`Support::Full`] what is assumed.
    pub note: &'static str,
}

impl FormatSpec {
    /// Whether only the earlier application wrote files of this format, so that one file of
    /// it shows whose folder it lies in: the file names its format itself, or it has exactly
    /// the fields of one. A format known by its file name, its extension or a few of its
    /// fields, such as `config.json` or a safetensors file, is one that other programs write
    /// too.
    pub fn is_own(&self) -> bool {
        matches!(self.key, Key::Schema | Key::Inner(_) | Key::Fields(_))
    }
}

/// Every format of the catalog, grouped by what the old program used it for.
pub fn formats() -> &'static [FormatSpec] {
    crate::catalog_table::FORMATS
}

/// The format called `id`.
pub fn format(id: &str) -> Option<&'static FormatSpec> {
    formats().iter().find(|spec| spec.id == id)
}

/// The format a top-level `schema` text names.
pub(crate) fn by_schema(schema: &str) -> Option<&'static FormatSpec> {
    formats()
        .iter()
        .find(|spec| spec.key == Key::Schema && spec.id == schema)
}

/// The format the `schema` text of the object under the top field `field` names.
pub(crate) fn by_inner(field: &str, schema: &str) -> Option<&'static FormatSpec> {
    formats()
        .iter()
        .find(|spec| matches!(spec.key, Key::Inner(inner) if inner == field) && spec.id == schema)
}

/// The format of a top object without `schema` that has the fields `fields`.
pub(crate) fn by_fields(fields: &[&str]) -> Option<&'static FormatSpec> {
    let exact = formats().iter().find(|spec| match spec.key {
        Key::Fields(wanted) => {
            wanted.len() == fields.len() && wanted.iter().all(|field| fields.contains(field))
        }
        _ => false,
    });
    exact.or_else(|| {
        formats().iter().find(|spec| match spec.key {
            Key::FieldsInclude(wanted) => wanted.iter().all(|field| fields.contains(field)),
            _ => false,
        })
    })
}

/// The format a file called `name` has by its name alone.
pub(crate) fn by_file_name(name: &str) -> Option<&'static FormatSpec> {
    formats().iter().find(|spec| match spec.key {
        Key::FileName(names) => names.iter().any(|known| known.eq_ignore_ascii_case(name)),
        _ => false,
    })
}

/// The format a file called `name` has by its extension.
pub(crate) fn by_extension(name: &str) -> Option<&'static FormatSpec> {
    let extension = name.rsplit_once('.')?.1;
    formats().iter().find(|spec| match spec.key {
        Key::Extension(known) => known.eq_ignore_ascii_case(extension),
        _ => false,
    })
}
