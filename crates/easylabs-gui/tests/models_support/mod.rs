//! Helpers for the tests of "Models & data": a transport in memory that counts every
//! request and can hold a body halfway, a disk with a fixed free space, and catalogs of
//! small invented entries written by hand with their checksums.
//!
//! Nothing here reaches the network: every request ends in this file.

#![allow(dead_code)]

use easylabs_components::{
    FreeSpace, LibraryCatalog,
    library::{HttpRequest, HttpResponse, Transport, TransportError},
};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read},
    path::Path,
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

/// The revision every test entry is pinned to.
pub const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

/// The longest a held body waits for the test; only a test that failed before it opened
/// the gate ever reaches it, so that its threads still end.
const GATE_SAFETY: Duration = Duration::from_secs(120);

/// Bytes that differ from block to block, so that a wrong offset changes the checksum.
pub fn content(length: usize, seed: u8) -> Vec<u8> {
    (0..length)
        .map(|index| (index as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

/// The address a file of the test dataset `repository` is loaded from.
pub fn file_url(repository: &str, path: &str) -> String {
    format!("https://huggingface.co/datasets/{repository}/resolve/{REVISION}/{path}")
}

/// The address a file of the test model `repository` is loaded from.
pub fn model_file_url(repository: &str, path: &str) -> String {
    format!("https://huggingface.co/{repository}/resolve/{REVISION}/{path}")
}

/// The address that tells the revision of the test dataset `repository`.
pub fn metadata_url(repository: &str) -> String {
    format!("https://huggingface.co/api/datasets/{repository}")
}

/// One entry of a test catalog.
pub struct TestEntry {
    pub id: String,
    pub name: String,
    pub repository: String,
    pub files: Vec<(String, Vec<u8>)>,
    /// Whether the checksums are listed; without them the entry is not released.
    pub released: bool,
    /// `dataset` or `model`, as the catalog calls it.
    pub kind: &'static str,
}

impl TestEntry {
    /// A released dataset with `files`.
    pub fn dataset(id: &str, name: &str, files: &[(&str, &[u8])]) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            repository: format!("example/{}", id.replace('.', "-")),
            files: files
                .iter()
                .map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec()))
                .collect(),
            released: true,
            kind: "dataset",
        }
    }

    /// A released model with `files`.
    pub fn model(id: &str, name: &str, files: &[(&str, &[u8])]) -> Self {
        Self {
            kind: "model",
            ..Self::dataset(id, name, files)
        }
    }

    /// The same, with its checksums not verified yet.
    pub fn held(mut self) -> Self {
        self.released = false;
        self
    }
}

/// `text` as a JSON string.
fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{:04x}", u32::from(control)));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Bounds that fit the program, for the catalogs of the tests.
fn limits() -> easylabs_components::CatalogLimits {
    easylabs_components::CatalogLimits {
        max_catalog_bytes: 256 * 1024,
        max_entries: 64,
        max_files_per_entry: 16,
        max_file_bytes: 2 * 1024 * 1024 * 1024,
        max_dependencies: 8,
        max_name_bytes: 128,
        max_path_bytes: 512,
        max_text_bytes: 4096,
    }
}

/// The catalog of `entries` at `revision`, read under bounds that fit the program.
pub fn catalog(revision: u64, entries: &[TestEntry]) -> LibraryCatalog {
    let entries: Vec<String> = entries.iter().map(entry_json).collect();
    let text = format!(
        "{{\"schema_version\":1,\"revision\":{revision},\"entries\":[{}]}}",
        entries.join(",")
    );
    LibraryCatalog::from_json(text.as_bytes(), &limits()).unwrap()
}

/// The text of the catalog that ships with EasyLabs.
const SHIPPED: &str = include_str!("../../../easylabs-components/catalog/library.json");

/// The catalog that ships with EasyLabs.
pub fn shipped() -> LibraryCatalog {
    LibraryCatalog::from_json(SHIPPED.as_bytes(), &limits()).unwrap()
}

/// A list like the one that ships that has four models as well. The checksums of their small
/// files have not been taken from the source, so none of them is available.
const WITH_MODELS: &str =
    include_str!("../../../easylabs-components/tests/data/library-with-models.json");

/// The catalog of [`WITH_MODELS`].
pub fn with_models() -> LibraryCatalog {
    let catalog = LibraryCatalog::from_json(WITH_MODELS.as_bytes(), &limits()).unwrap();
    let held = catalog
        .entries()
        .iter()
        .filter(|entry| !entry.is_released());
    assert_eq!(held.count(), 4);
    catalog
}

fn entry_json(entry: &TestEntry) -> String {
    let kind = entry.kind;
    let total: usize = entry.files.iter().map(|(_, bytes)| bytes.len()).sum();
    let files: Vec<String> = entry
        .files
        .iter()
        .map(|(path, bytes)| {
            let checksum = if entry.released {
                json(&easylabs_ir::fingerprint(bytes))
            } else {
                "\"unverified\"".to_owned()
            };
            format!(
                "{{\"path\":{},\"bytes\":{},\"sha256\":{checksum}}}",
                json(path),
                bytes.len()
            )
        })
        .collect();
    format!(
        "{{\"id\":{},\"name\":{},\"kind\":\"{kind}\",\"publisher\":\"Example Lab\",\
         \"source\":{{\"kind\":\"hugging_face_{kind}\",\"repository\":{},\"revision\":{},\
         \"allowed_hosts\":[\"huggingface.co\",\"*.hf.co\"]}},\"files\":[{}],\
         \"license\":{{\"spdx\":\"Apache-2.0\",\"url\":\"https://www.apache.org/licenses/LICENSE-2.0\",\
         \"obligations\":[\"attribution\"]}},\"total_bytes\":{total},\
         \"summary\":{{\"en\":\"Stories for tests.\",\"de\":\"Geschichten für Tests.\"}},\"notes\":[]}}",
        json(&entry.id),
        json(&entry.name),
        json(&entry.repository),
        json(REVISION),
        files.join(",")
    )
}

/// A gate that holds a body halfway until the test opens it.
#[derive(Default)]
pub struct Gate {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Lets every held body go on.
    pub fn open(&self) {
        let mut state = self.state.lock().unwrap();
        state.1 = true;
        self.changed.notify_all();
    }

    /// Whether a body waits at the gate.
    pub fn reached(&self) -> bool {
        self.state.lock().unwrap().0
    }

    fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.changed.notify_all();
        while !state.1 {
            let (next, timeout) = self.changed.wait_timeout(state, GATE_SAFETY).unwrap();
            state = next;
            if timeout.timed_out() {
                return;
            }
        }
    }
}

/// What the transport answers to one request.
#[derive(Clone)]
pub enum Reply {
    /// The file; a range request gets the part asked for.
    File(Vec<u8>),
    /// The file, whose body stops after `head` bytes until the gate opens.
    Held(Vec<u8>, usize, Arc<Gate>),
    /// A JSON body.
    Json(String),
}

/// A body that waits at a gate after its first bytes.
struct Halting {
    head: Cursor<Vec<u8>>,
    tail: Cursor<Vec<u8>>,
    gate: Option<Arc<Gate>>,
}

impl Read for Halting {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.head.read(buffer)?;
        if count > 0 {
            return Ok(count);
        }
        if let Some(gate) = self.gate.take() {
            gate.pass();
        }
        self.tail.read(buffer)
    }
}

/// The transport: replies per address, each address answering its replies in turn and the
/// last one again and again. Unknown addresses get 404. Every request is recorded.
#[derive(Default)]
pub struct ModelServer {
    replies: Mutex<BTreeMap<String, Vec<Reply>>>,
    log: Mutex<Vec<HttpRequest>>,
}

impl ModelServer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn on(&self, url: &str, replies: Vec<Reply>) {
        self.replies.lock().unwrap().insert(url.to_owned(), replies);
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.log.lock().unwrap().clone()
    }
}

fn answer(status: u16, body: Vec<u8>, range: Option<String>) -> HttpResponse {
    HttpResponse {
        status,
        content_length: Some(body.len() as u64),
        content_range: range,
        location: None,
        body: Box::new(Cursor::new(body)),
    }
}

/// The part of `bytes` a request from `from` asks for, with its status and range.
fn part(bytes: &[u8], from: Option<u64>) -> (u16, Vec<u8>, Option<String>) {
    match from {
        Some(start) if (start as usize) < bytes.len() => (
            206,
            bytes[start as usize..].to_vec(),
            Some(format!("bytes {start}-{}/{}", bytes.len() - 1, bytes.len())),
        ),
        Some(_) => (416, Vec::new(), None),
        None => (200, bytes.to_vec(), None),
    }
}

impl Transport for ModelServer {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.log.lock().unwrap().push(request.clone());
        let url = request.url.to_string();
        let reply = {
            let mut replies = self.replies.lock().unwrap();
            match replies.get_mut(&url) {
                Some(list) if list.len() > 1 => Some(list.remove(0)),
                Some(list) => list.first().cloned(),
                None => None,
            }
        };
        Ok(match reply {
            None => answer(404, Vec::new(), None),
            Some(Reply::File(bytes)) => {
                let (status, body, range) = part(&bytes, request.range_from);
                answer(status, body, range)
            }
            Some(Reply::Held(bytes, head, gate)) => {
                let (status, body, range) = part(&bytes, request.range_from);
                let split = head.min(body.len());
                HttpResponse {
                    status,
                    content_length: Some(body.len() as u64),
                    content_range: range,
                    location: None,
                    body: Box::new(Halting {
                        head: Cursor::new(body[..split].to_vec()),
                        tail: Cursor::new(body[split..].to_vec()),
                        gate: Some(gate),
                    }),
                }
            }
            Some(Reply::Json(text)) => answer(200, text.into_bytes(), None),
        })
    }
}

/// A disk with a fixed free space.
pub struct Space(pub u64);

impl FreeSpace for Space {
    fn available_bytes(&self, _folder: &Path) -> io::Result<u64> {
        Ok(self.0)
    }
}

/// Plenty of room: a terabyte.
pub fn plenty() -> Arc<Space> {
    Arc::new(Space(1024 * 1024 * 1024 * 1024))
}
