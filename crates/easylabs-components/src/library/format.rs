//! The library catalog: the open models, tokenizers and datasets EasyLabs can load from
//! where their publishers keep them, read strictly from a file that people maintain.

use super::net::{HttpsUrl, check_host_pattern};
use crate::{
    CatalogError, CatalogLimits, LocalizedText,
    catalog::{check_text, is_sha256},
    check_entry_id, check_relative_path, json,
    names::path_key,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::collections::BTreeSet;

/// The version of the library catalog format this program reads.
pub const LIBRARY_SCHEMA_VERSION: u32 = 1;

/// The library catalog that ships with the program.
const BUILT_IN: &[u8] = include_bytes!("../../catalog/library.json");

/// The word that stands in the catalog in place of a value nobody has verified yet.
const UNVERIFIED: &str = "unverified";

/// The host every Hugging Face address starts at.
const HUGGING_FACE: &str = "huggingface.co";

/// The most hosts one entry may allow.
const MAX_HOSTS: usize = 16;

/// The longest name of a repository, `owner/name`.
const MAX_REPOSITORY_BYTES: usize = 200;

/// A value of the catalog, or the statement that nobody has verified it at the source yet.
///
/// In the file a value stands as itself, an unverified one as the word `"unverified"`. An
/// entry with an unverified revision, size or checksum is listed, but never loaded: a
/// checksum is only worth something if someone took it from the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claimed<T> {
    /// The value, taken from the source.
    Verified(T),
    /// Nobody has taken the value from the source yet.
    Unverified,
}

impl<T> Claimed<T> {
    /// The value, if it is verified.
    pub fn verified(&self) -> Option<&T> {
        match self {
            Self::Verified(value) => Some(value),
            Self::Unverified => None,
        }
    }

    /// Whether the value is verified.
    pub fn is_verified(&self) -> bool {
        matches!(self, Self::Verified(_))
    }
}

impl<T: Serialize> Serialize for Claimed<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Verified(value) => value.serialize(serializer),
            Self::Unverified => serializer.serialize_str(UNVERIFIED),
        }
    }
}

/// The word `"unverified"` and nothing else.
struct Marker;

impl<'de> Deserialize<'de> for Marker {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let word = String::deserialize(deserializer)?;
        if word == UNVERIFIED {
            Ok(Self)
        } else {
            Err(D::Error::custom("not the word \"unverified\""))
        }
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Claimed<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw<T> {
            Marker(Marker),
            Value(T),
        }
        match Raw::<T>::deserialize(deserializer).map_err(|_| {
            D::Error::custom("expected a value of the right kind or the word \"unverified\"")
        })? {
            Raw::Marker(Marker) => Ok(Self::Unverified),
            Raw::Value(value) => Ok(Self::Verified(value)),
        }
    }
}

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryKind {
    /// A language model: its weights and the files that describe it.
    Model,
    /// A tokenizer on its own.
    Tokenizer,
    /// A dataset.
    Dataset,
}

/// Where the files of an entry are published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A model repository on Hugging Face (`https://huggingface.co/<owner>/<name>`).
    HuggingFaceModel,
    /// A dataset repository on Hugging Face (`https://huggingface.co/datasets/<owner>/<name>`).
    HuggingFaceDataset,
}

/// The original source of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    /// The kind of place.
    pub kind: SourceKind,
    /// The repository as `<owner>/<name>`.
    pub repository: String,
    /// The fixed revision: the 40 lower-case hex digits of a commit. Only this revision is
    /// ever loaded.
    pub revision: Claimed<String>,
    /// The hosts a download may be sent to, also after a redirect: names such as
    /// `huggingface.co`, or `*.hf.co` for every name below `hf.co`.
    pub allowed_hosts: Vec<String>,
}

impl Origin {
    /// The address of the repository, without a revision.
    fn repository_address(&self) -> String {
        match self.kind {
            SourceKind::HuggingFaceModel => format!("https://{HUGGING_FACE}/{}", self.repository),
            SourceKind::HuggingFaceDataset => {
                format!("https://{HUGGING_FACE}/datasets/{}", self.repository)
            }
        }
    }

    /// The page of the source for people: the fixed revision if it is verified, else the
    /// repository.
    pub fn page(&self) -> String {
        match &self.revision {
            Claimed::Verified(revision) => {
                format!("{}/tree/{revision}", self.repository_address())
            }
            Claimed::Unverified => self.repository_address(),
        }
    }

    /// The download address of the file `path` at the fixed revision; `None` while the
    /// revision is unverified.
    pub fn file_address(&self, path: &str) -> Option<String> {
        let revision = self.revision.verified()?;
        Some(format!(
            "{}/resolve/{revision}/{path}",
            self.repository_address()
        ))
    }

    /// The address that tells the revision the source offers now.
    pub fn metadata_address(&self) -> String {
        match self.kind {
            SourceKind::HuggingFaceModel => {
                format!("https://{HUGGING_FACE}/api/models/{}", self.repository)
            }
            SourceKind::HuggingFaceDataset => {
                format!("https://{HUGGING_FACE}/api/datasets/{}", self.repository)
            }
        }
    }

    /// The host the addresses of this kind of source start at.
    fn home_host(&self) -> &'static str {
        match self.kind {
            SourceKind::HuggingFaceModel | SourceKind::HuggingFaceDataset => HUGGING_FACE,
        }
    }
}

/// One file of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryFile {
    /// The path in the repository and below the folder of the entry, written with `/`;
    /// see [`check_relative_path`](crate::check_relative_path).
    pub path: String,
    /// The size in bytes.
    pub bytes: Claimed<u64>,
    /// The SHA-256 checksum as 64 lower-case hex digits.
    pub sha256: Claimed<String>,
}

/// What a licence asks of whoever passes the files, or things made from them, on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obligation {
    /// Name the authors.
    Attribution,
    /// Pass the licence text on with the files.
    IncludeLicense,
    /// Mark what was changed.
    StateChanges,
    /// Pass a changed version of the files on only under the same licence.
    ShareAlike,
}

/// The licence of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct License {
    /// The SPDX identifier or expression, for example `Apache-2.0`.
    pub spdx: String,
    /// The address of the licence text.
    pub url: String,
    /// What it asks for.
    pub obligations: Vec<Obligation>,
}

/// Something a person should know before loading an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Note {
    /// Meant for learning and trying out, not for real use.
    LearningOnly,
    /// The publisher wants an account before it hands out the files. EasyLabs keeps no
    /// accounts, so the entry is not loaded automatically.
    RequiresAccount,
    /// The publisher wants the person to agree to terms on its own pages first. The entry
    /// is not loaded automatically.
    RequiresConsent,
    /// Written by many people and not checked by EasyLabs; it may hold offensive text.
    UserGeneratedContent,
    /// Written by language models, not by people.
    SyntheticContent,
    /// The part of a collection its publisher keeps for checking models, not the one for
    /// training. A project divides it anew.
    ValidationPart,
    /// Packed with gzip; it has to be unpacked before it is read.
    GzipCompressed,
    /// EasyLabs cannot run it yet; its form of model is still being added.
    NeedsLoaderSupport,
}

impl Note {
    /// Whether the note stops automatic loading.
    pub fn blocks_loading(self) -> bool {
        matches!(self, Self::RequiresAccount | Self::RequiresConsent)
    }
}

/// Why an entry cannot be loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Hold {
    /// Nobody has verified the revision at the source yet.
    RevisionUnverified,
    /// Nobody has verified the size of a file at the source yet.
    SizeUnverified {
        /// The path of the file.
        path: String,
    },
    /// Nobody has verified the checksum of a file at the source yet.
    ChecksumUnverified {
        /// The path of the file.
        path: String,
    },
    /// The publisher wants an account.
    AccountAtPublisher,
    /// The publisher wants the person to agree to its terms first.
    ConsentAtPublisher,
}

/// One entry of the library: a model, a tokenizer or a dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryEntry {
    /// The id, unique in the catalog and the name of the entry's folder; see
    /// [`check_entry_id`](crate::check_entry_id).
    pub id: String,
    /// The name as the publisher writes it, for example `SmolLM2-135M`.
    pub name: String,
    /// What it is.
    pub kind: LibraryKind,
    /// Who publishes it.
    pub publisher: String,
    /// Where it comes from.
    pub source: Origin,
    /// Its files, each loaded on its own.
    pub files: Vec<LibraryFile>,
    /// Its licence.
    pub license: License,
    /// The size of all files together, in bytes.
    pub total_bytes: Claimed<u64>,
    /// What it is good for, in a sentence or two.
    pub summary: LocalizedText,
    /// What a person should know before loading it.
    pub notes: Vec<Note>,
}

impl LibraryEntry {
    /// Every reason why the entry cannot be loaded; empty if it can be.
    pub fn holds(&self) -> Vec<Hold> {
        let mut holds = Vec::new();
        if !self.source.revision.is_verified() {
            holds.push(Hold::RevisionUnverified);
        }
        for file in &self.files {
            if !file.bytes.is_verified() {
                holds.push(Hold::SizeUnverified {
                    path: file.path.clone(),
                });
            }
            if !file.sha256.is_verified() {
                holds.push(Hold::ChecksumUnverified {
                    path: file.path.clone(),
                });
            }
        }
        if self.notes.contains(&Note::RequiresAccount) {
            holds.push(Hold::AccountAtPublisher);
        }
        if self.notes.contains(&Note::RequiresConsent) {
            holds.push(Hold::ConsentAtPublisher);
        }
        holds
    }

    /// Whether the entry is released for loading: every value verified, and the publisher
    /// asks for no account and no consent.
    pub fn is_released(&self) -> bool {
        self.holds().is_empty()
    }

    /// The size of all files together, if it is verified.
    pub fn known_total_bytes(&self) -> Option<u64> {
        self.total_bytes.verified().copied()
    }
}

/// The form of a library catalog file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    revision: u64,
    entries: Vec<LibraryEntry>,
}

/// A library catalog whose every value has been checked.
///
/// The file is JSON:
///
/// ```json
/// {
///   "schema_version": 1,
///   "revision": 1,
///   "entries": [{
///     "id": "models.tiny",
///     "name": "Tiny-1M",
///     "kind": "model",
///     "publisher": "Example Lab",
///     "source": {
///       "kind": "hugging_face_model",
///       "repository": "example/Tiny-1M",
///       "revision": "<40 hex digits of a commit, or \"unverified\">",
///       "allowed_hosts": ["huggingface.co"]
///     },
///     "files": [{"path": "model.safetensors", "bytes": 3, "sha256": "<64 hex digits, or \"unverified\">"}],
///     "license": {"spdx": "Apache-2.0", "url": "https://www.apache.org/licenses/LICENSE-2.0", "obligations": ["attribution"]},
///     "total_bytes": 3,
///     "summary": {"en": "For first steps.", "de": "Für erste Schritte."},
///     "notes": []
///   }]
/// }
/// ```
///
/// [`LibraryCatalog::from_json`] refuses unknown fields, fields written twice, ids and
/// file paths that are not safe names on every system, paths that collide, sizes over the
/// limits, checksums and revisions of the wrong form, addresses that are not `https`, and
/// a total that is not the sum of the files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryCatalog {
    revision: u64,
    entries: Vec<LibraryEntry>,
}

impl LibraryCatalog {
    /// Reads and checks a library catalog from the bytes of its file.
    pub fn from_json(bytes: &[u8], limits: &CatalogLimits) -> Result<Self, CatalogError> {
        if u64::try_from(bytes.len()).map_or(true, |length| length > limits.max_catalog_bytes) {
            return Err(CatalogError::TooLarge {
                limit: limits.max_catalog_bytes,
            });
        }
        let document: Document =
            json::decode(bytes, LIBRARY_SCHEMA_VERSION).map_err(|fault| match fault {
                json::Fault::Syntax(detail) => CatalogError::Syntax { detail },
                json::Fault::Version(found) => CatalogError::UnsupportedSchemaVersion {
                    found,
                    supported: LIBRARY_SCHEMA_VERSION,
                },
                json::Fault::Format(detail) => CatalogError::Format { detail },
            })?;
        check_entries(&document.entries, limits)?;
        Ok(Self {
            revision: document.revision,
            entries: document.entries,
        })
    }

    /// The library catalog that ships with the program, checked against `limits`.
    pub fn built_in(limits: &CatalogLimits) -> Result<Self, CatalogError> {
        Self::from_json(BUILT_IN, limits)
    }

    /// The revision; a later catalog has a higher one.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The entries in the order of the file.
    pub fn entries(&self) -> &[LibraryEntry] {
        &self.entries
    }

    /// The entry with `id`.
    pub fn entry(&self, id: &str) -> Option<&LibraryEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> CatalogError {
    CatalogError::Invalid {
        field: field.into(),
        reason: reason.into(),
    }
}

fn check_entries(entries: &[LibraryEntry], limits: &CatalogLimits) -> Result<(), CatalogError> {
    if entries.len() > limits.max_entries {
        return Err(invalid(
            "entries",
            format!(
                "{} entries are over the limit of {}",
                entries.len(),
                limits.max_entries
            ),
        ));
    }
    let mut ids = BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        check_entry(&format!("entries[{index}]"), entry, limits)?;
        if !ids.insert(entry.id.as_str()) {
            return Err(CatalogError::DuplicateEntry {
                id: entry.id.clone(),
            });
        }
    }
    Ok(())
}

fn check_entry(
    place: &str,
    entry: &LibraryEntry,
    limits: &CatalogLimits,
) -> Result<(), CatalogError> {
    let field = |name: &str| format!("{place}.{name}");
    check_entry_id(&entry.id, limits.max_name_bytes).map_err(|fault| CatalogError::Name {
        field: field("id"),
        fault,
    })?;
    let texts = [
        ("name", &entry.name),
        ("publisher", &entry.publisher),
        ("summary.en", &entry.summary.en),
        ("summary.de", &entry.summary.de),
        ("license.spdx", &entry.license.spdx),
    ];
    for (name, value) in texts {
        check_text(&field(name), value, limits.max_text_bytes)?;
    }
    check_spdx(&field("license.spdx"), &entry.license.spdx)?;
    HttpsUrl::parse(&entry.license.url).map_err(|reason| invalid(field("license.url"), reason))?;
    unique(&field("license.obligations"), &entry.license.obligations)?;
    unique(&field("notes"), &entry.notes)?;
    check_origin(&field("source"), &entry.source)?;
    check_files(&field("files"), entry, limits)?;
    check_total(&field("total_bytes"), entry)
}

/// Refuses a list that names something twice.
fn unique<T: Ord + std::fmt::Debug>(field: &str, items: &[T]) -> Result<(), CatalogError> {
    let mut seen = BTreeSet::new();
    match items.iter().find(|item| !seen.insert(*item)) {
        Some(twice) => Err(invalid(
            field,
            format!("{twice:?} is listed more than once"),
        )),
        None => Ok(()),
    }
}

/// An SPDX identifier or expression: letters, digits, `.`, `-`, `+`, spaces and brackets.
fn check_spdx(field: &str, spdx: &str) -> Result<(), CatalogError> {
    let allowed = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '+' | ' ' | '(' | ')')
    };
    if spdx.chars().all(allowed) && spdx.trim() == spdx {
        Ok(())
    } else {
        Err(invalid(field, "it is not an SPDX identifier or expression"))
    }
}

/// Checks `owner/name`: two parts of ASCII letters, digits, `-`, `_` and `.`, neither
/// starting or ending with `.` or `-`, and no `..`.
pub(crate) fn check_repository(repository: &str) -> Result<(), String> {
    if repository.len() > MAX_REPOSITORY_BYTES {
        return Err(format!(
            "it is {} bytes long, the limit is {MAX_REPOSITORY_BYTES}",
            repository.len()
        ));
    }
    let parts: Vec<&str> = repository.split('/').collect();
    if parts.len() != 2 {
        return Err("it is not of the form owner/name".to_owned());
    }
    for part in parts {
        let allowed = |character: char| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        };
        if part.is_empty() || !part.chars().all(allowed) {
            return Err(format!(
                "\"{part}\" is not a name of letters, digits, -, _ and ."
            ));
        }
        let edge = |character: char| matches!(character, '.' | '-');
        if part.starts_with(edge) || part.ends_with(edge) || part.contains("..") {
            return Err(format!(
                "\"{part}\" starts or ends with . or -, or holds .."
            ));
        }
    }
    Ok(())
}

/// Whether `revision` is the 40 lower-case hex digits of a commit.
pub(crate) fn is_commit(revision: &str) -> bool {
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    revision.len() == 40 && revision.bytes().all(hex)
}

fn check_origin(place: &str, origin: &Origin) -> Result<(), CatalogError> {
    let field = |name: &str| format!("{place}.{name}");
    check_repository(&origin.repository).map_err(|reason| invalid(field("repository"), reason))?;
    if let Claimed::Verified(revision) = &origin.revision
        && !is_commit(revision)
    {
        return Err(invalid(
            field("revision"),
            "it is not the 40 lower-case hex digits of a commit (a branch name is not a fixed revision)",
        ));
    }
    if origin.allowed_hosts.is_empty() || origin.allowed_hosts.len() > MAX_HOSTS {
        return Err(invalid(
            field("allowed_hosts"),
            format!("it has to list between 1 and {MAX_HOSTS} hosts"),
        ));
    }
    for (index, host) in origin.allowed_hosts.iter().enumerate() {
        check_host_pattern(host)
            .map_err(|reason| invalid(format!("{}[{index}]", field("allowed_hosts")), reason))?;
    }
    unique(&field("allowed_hosts"), &origin.allowed_hosts)?;
    if !origin
        .allowed_hosts
        .iter()
        .any(|host| host == origin.home_host())
    {
        return Err(invalid(
            field("allowed_hosts"),
            format!(
                "it has to list {}, where every address starts",
                origin.home_host()
            ),
        ));
    }
    Ok(())
}

fn check_files(
    place: &str,
    entry: &LibraryEntry,
    limits: &CatalogLimits,
) -> Result<(), CatalogError> {
    if entry.files.is_empty() {
        return Err(invalid(place, "it lists no files"));
    }
    if entry.files.len() > limits.max_files_per_entry {
        return Err(invalid(
            place,
            format!(
                "{} files are over the limit of {}",
                entry.files.len(),
                limits.max_files_per_entry
            ),
        ));
    }
    let mut keys: Vec<(String, &str)> = Vec::with_capacity(entry.files.len());
    for (index, file) in entry.files.iter().enumerate() {
        let field = |name: &str| format!("{place}[{index}].{name}");
        check_relative_path(&file.path, limits.max_path_bytes).map_err(|fault| {
            CatalogError::Path {
                field: field("path"),
                fault,
            }
        })?;
        if let Claimed::Verified(bytes) = file.bytes
            && bytes > limits.max_file_bytes
        {
            return Err(invalid(
                field("bytes"),
                format!(
                    "{bytes} bytes are over the limit of {}",
                    limits.max_file_bytes
                ),
            ));
        }
        if let Claimed::Verified(sum) = &file.sha256
            && !is_sha256(sum)
        {
            return Err(invalid(
                field("sha256"),
                "it is not a SHA-256 checksum of 64 lower-case hex digits",
            ));
        }
        let key = path_key(&file.path);
        let collides = |earlier: &String| {
            *earlier == key
                || key.starts_with(&format!("{earlier}/"))
                || earlier.starts_with(&format!("{key}/"))
        };
        if let Some((_, other)) = keys.iter().find(|(earlier, _)| collides(earlier)) {
            return Err(CatalogError::DuplicatePath {
                entry: entry.id.clone(),
                path: file.path.clone(),
                other: (*other).to_owned(),
            });
        }
        keys.push((key, &file.path));
    }
    Ok(())
}

/// The total has to be the sum of the sizes if all are verified, and unverified otherwise.
fn check_total(field: &str, entry: &LibraryEntry) -> Result<(), CatalogError> {
    let sum = entry.files.iter().try_fold(0_u64, |total, file| {
        file.bytes
            .verified()
            .and_then(|bytes| total.checked_add(*bytes))
    });
    match (sum, &entry.total_bytes) {
        (Some(sum), Claimed::Verified(total)) if sum == *total => Ok(()),
        (Some(sum), Claimed::Verified(total)) => Err(invalid(
            field,
            format!("it is {total}, the files add up to {sum}"),
        )),
        (Some(sum), Claimed::Unverified) => Err(invalid(
            field,
            format!("every size is verified, so it has to be their sum, {sum}"),
        )),
        (None, Claimed::Verified(_)) => Err(invalid(
            field,
            "a size is unverified or the sum is too large, so the total cannot be verified",
        )),
        (None, Claimed::Unverified) => Ok(()),
    }
}
