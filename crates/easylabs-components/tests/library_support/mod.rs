//! A server in memory that stands in for the network, and helpers for the tests of the
//! library. No test of the library opens a connection.

#![allow(dead_code)]

use easylabs_components::{
    CatalogLimits, FreeSpace, Library, LibraryCatalog, LibraryLimits,
    library::{HttpRequest, HttpResponse, Transport, TransportError},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

/// The revision every test entry is pinned to.
pub const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

/// The folder of one test. It is removed when the value is dropped, also when the test
/// fails half way. A link in it is removed itself, never followed.
pub struct ScratchFolder(PathBuf);

impl std::ops::Deref for ScratchFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for ScratchFolder {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A fresh, empty folder for one test.
pub fn scratch_folder(test: &str) -> ScratchFolder {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "easylabs-library-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    ScratchFolder(folder)
}

pub fn catalog_limits() -> CatalogLimits {
    CatalogLimits {
        max_catalog_bytes: 256 * 1024,
        max_entries: 64,
        max_files_per_entry: 16,
        max_file_bytes: 4 * 1024 * 1024,
        max_dependencies: 8,
        max_name_bytes: 64,
        max_path_bytes: 200,
        max_text_bytes: 1_000,
    }
}

/// Limits for the shipped catalog, whose files are large.
pub fn shipped_limits() -> CatalogLimits {
    CatalogLimits {
        max_file_bytes: 4 * 1024 * 1024 * 1024,
        ..catalog_limits()
    }
}

pub fn library_limits() -> LibraryLimits {
    LibraryLimits {
        catalog: catalog_limits(),
        max_entry_bytes: 8 * 1024 * 1024,
        max_redirects: 3,
        max_answer_bytes: 4096,
        space_reserve_bytes: 0,
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Bytes that differ from block to block, so that a wrong offset changes the checksum.
pub fn content(length: usize, seed: u8) -> Vec<u8> {
    (0..length)
        .map(|index| (index as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

/// A released dataset entry with the given files.
pub fn entry(id: &str, files: &[(&str, &[u8])]) -> Value {
    let total: usize = files.iter().map(|(_, bytes)| bytes.len()).sum();
    let files: Vec<Value> = files
        .iter()
        .map(|(path, bytes)| json!({"path": path, "bytes": bytes.len(), "sha256": sha256_hex(bytes)}))
        .collect();
    json!({
        "id": id,
        "name": format!("Name of {id}"),
        "kind": "dataset",
        "publisher": "Example Lab",
        "source": {
            "kind": "hugging_face_dataset",
            "repository": "example/data",
            "revision": REVISION,
            "allowed_hosts": ["huggingface.co", "*.hf.co"]
        },
        "files": files,
        "license": {
            "spdx": "Apache-2.0",
            "url": "https://www.apache.org/licenses/LICENSE-2.0",
            "obligations": ["attribution"]
        },
        "total_bytes": total,
        "summary": {"en": "For tests.", "de": "Für Tests."},
        "notes": []
    })
}

pub fn catalog(revision: u64, entries: Vec<Value>) -> Value {
    json!({"schema_version": 1, "revision": revision, "entries": entries})
}

pub fn bytes_of(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).unwrap()
}

pub fn read_catalog(value: &Value) -> LibraryCatalog {
    LibraryCatalog::from_json(&bytes_of(value), &catalog_limits()).unwrap()
}

/// The address a test file is loaded from.
pub fn file_url(path: &str) -> String {
    format!("https://huggingface.co/datasets/example/data/resolve/{REVISION}/{path}")
}

/// The address of the revision of the test source.
pub const METADATA_URL: &str = "https://huggingface.co/api/datasets/example/data";

/// Opens a library in `root` with `catalog`.
pub fn open(root: &Path, catalog: &Value) -> Arc<Library> {
    Arc::new(Library::open(root, read_catalog(catalog), library_limits()).unwrap())
}

/// A disk with a fixed free space.
pub struct Space(pub u64);

impl FreeSpace for Space {
    fn available_bytes(&self, _folder: &Path) -> io::Result<u64> {
        Ok(self.0)
    }
}

pub fn plenty() -> Space {
    Space(u64::MAX)
}

/// A door a body waits at until the test opens it.
#[derive(Default)]
pub struct Gate {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Gate {
    /// Waits until a body stands at the door.
    pub fn wait_entered(&self) {
        let mut state = self.state.lock().unwrap();
        while !state.0 {
            state = self.changed.wait(state).unwrap();
        }
    }

    pub fn open(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }

    fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = true;
        self.changed.notify_all();
        while !state.1 {
            state = self.changed.wait(state).unwrap();
        }
    }
}

/// What the server answers to one request.
#[derive(Clone)]
pub enum Reply {
    /// The file; a range request gets the part asked for.
    File(Vec<u8>),
    /// The whole file, also when a part is asked for.
    WholeFileAlways(Vec<u8>),
    /// Announces the length of the file (or of the part asked for) and sends `bytes` bytes
    /// of it, then the connection breaks.
    BreaksAfter(Vec<u8>, usize),
    /// Announces `length` and sends `body`.
    Lying { body: Vec<u8>, length: Option<u64> },
    /// Sends a part with these headers.
    Part {
        body: Vec<u8>,
        range: String,
        length: u64,
    },
    /// A redirect to `location`.
    Redirect(String),
    /// A status without body.
    Status(u16),
    /// A JSON body.
    Json(String),
    /// No answer at all.
    Unreachable(String),
    /// The file, but its body waits at the gate first.
    Gated(Vec<u8>, Arc<Gate>),
    /// A body that never ends, announced with `length` if it is set.
    Endless { length: Option<u64> },
}

/// The server: replies per address, each address answering its replies in turn and the
/// last one again and again. Unknown addresses get 404. Every request is recorded.
#[derive(Default)]
pub struct FakeServer {
    replies: Mutex<BTreeMap<String, Vec<Reply>>>,
    log: Mutex<Vec<HttpRequest>>,
}

impl FakeServer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn on(&self, url: &str, replies: Vec<Reply>) {
        self.replies.lock().unwrap().insert(url.to_owned(), replies);
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.log.lock().unwrap().clone()
    }

    pub fn requested_urls(&self) -> Vec<String> {
        self.requests()
            .iter()
            .map(|request| request.url.to_string())
            .collect()
    }
}

/// A body that breaks after its bytes.
struct Breaking(Cursor<Vec<u8>>);

impl Read for Breaking {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buffer)? {
            0 => Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "connection reset by peer",
            )),
            count => Ok(count),
        }
    }
}

/// A body that waits at a gate before its first byte.
struct Waiting(Cursor<Vec<u8>>, Option<Arc<Gate>>);

impl Read for Waiting {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(gate) = self.1.take() {
            gate.pass();
        }
        self.0.read(buffer)
    }
}

fn answer(status: u16, length: Option<u64>, body: Box<dyn Read + Send>) -> HttpResponse {
    HttpResponse {
        status,
        content_length: length,
        content_range: None,
        location: None,
        body,
    }
}

fn file_answer(bytes: &[u8], from: Option<u64>) -> (u16, Vec<u8>, Option<String>) {
    match from {
        Some(start) if (start as usize) < bytes.len() => {
            let part = bytes[start as usize..].to_vec();
            let range = format!("bytes {start}-{}/{}", bytes.len() - 1, bytes.len());
            (206, part, Some(range))
        }
        Some(_) => (416, Vec::new(), None),
        None => (200, bytes.to_vec(), None),
    }
}

impl Transport for FakeServer {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.log.lock().unwrap().push(request.clone());
        let url = request.url.to_string();
        let reply = {
            let mut replies = self.replies.lock().unwrap();
            match replies.get_mut(&url) {
                Some(list) if list.len() > 1 => list.remove(0),
                Some(list) => list[0].clone(),
                None => Reply::Status(404),
            }
        };
        Ok(match reply {
            Reply::File(bytes) => {
                let (status, body, range) = file_answer(&bytes, request.range_from);
                let mut response =
                    answer(status, Some(body.len() as u64), Box::new(Cursor::new(body)));
                response.content_range = range;
                response
            }
            Reply::WholeFileAlways(bytes) => {
                answer(200, Some(bytes.len() as u64), Box::new(Cursor::new(bytes)))
            }
            Reply::BreaksAfter(bytes, count) => {
                let (status, body, range) = file_answer(&bytes, request.range_from);
                let length = body.len() as u64;
                let sent = body[..count.min(body.len())].to_vec();
                let mut response =
                    answer(status, Some(length), Box::new(Breaking(Cursor::new(sent))));
                response.content_range = range;
                response
            }
            Reply::Lying { body, length } => answer(200, length, Box::new(Cursor::new(body))),
            Reply::Part {
                body,
                range,
                length,
            } => {
                let mut response = answer(206, Some(length), Box::new(Cursor::new(body)));
                response.content_range = Some(range);
                response
            }
            Reply::Redirect(location) => {
                let mut response = answer(302, Some(0), Box::new(io::empty()));
                response.location = Some(location);
                response
            }
            Reply::Status(status) => answer(status, Some(0), Box::new(io::empty())),
            Reply::Json(text) => {
                let bytes = text.into_bytes();
                answer(200, Some(bytes.len() as u64), Box::new(Cursor::new(bytes)))
            }
            Reply::Unreachable(detail) => return Err(TransportError { detail }),
            Reply::Endless { length } => answer(200, length, Box::new(io::repeat(b'x'))),
            Reply::Gated(bytes, gate) => answer(
                200,
                Some(bytes.len() as u64),
                Box::new(Waiting(Cursor::new(bytes), Some(gate))),
            ),
        })
    }
}

/// A transport that must not be used.
pub struct NoNetwork;

impl Transport for NoNetwork {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        panic!("no request may be sent, but one went to {}", request.url);
    }
}

/// Every file below `folder`, as paths relative to it with `/`, sorted.
pub fn files_below(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    collect(folder, folder, &mut found);
    found.sort();
    found
}

fn collect(base: &Path, folder: &Path, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(base, &path, found);
        } else {
            let relative = path.strip_prefix(base).unwrap();
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.push(parts.join("/"));
        }
    }
}
