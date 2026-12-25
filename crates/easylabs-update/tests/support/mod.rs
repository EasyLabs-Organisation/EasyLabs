//! Helpers of the tests: a transport that answers from memory and records every request,
//! a small HTTP server on 127.0.0.1 for the real transport, lists of releases, signatures
//! that need no key, packages, and a computer with an installed EasyLabs.
//!
//! Nothing here reaches the network: the transport from memory sends nothing, and the
//! server listens on 127.0.0.1 only.

#![allow(dead_code)]

use easylabs_components::{
    CancelSignal,
    library::{HttpRequest, HttpResponse, HttpsUrl, Transport, TransportError},
};
use easylabs_update::{
    AFTER_UPDATE, Installation, LIST_FILE, Machine, Opened, ReleaseSource, Signatures, Statement,
    System,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{Cursor, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::JoinHandle,
};

/// The address of the list of releases the tests ask; its host is a name of the examples,
/// which is never asked for real.
pub const ADDRESS: &str = "https://api.releases.example/repos/easylabs-team/easylabs/releases";

/// An address that is not set up: its host lies under `.invalid`, a name that never resolves.
pub const NOT_SET_UP: &str = "https://api.somewhere.invalid/repos/some/project/releases";

/// The source of [`ADDRESS`].
pub fn source() -> ReleaseSource {
    ReleaseSource::parse(ADDRESS).unwrap()
}

// ---------------------------------------------------------------------------------------
// The transport from memory.

/// What the transport from memory answers.
pub enum Reply {
    /// A status with a body.
    Status(u16, Vec<u8>),
    /// A redirect with `status` to `location`.
    Redirect(u16, String),
    /// A status with a body and an announced length that differs from it.
    Announced(u16, Vec<u8>, u64),
    /// A body that breaks off with an error of `kind` after the given bytes.
    Breaks(Vec<u8>, std::io::ErrorKind),
    /// The transport fails with this detail.
    Fails(String),
    /// `200` with `bytes`, one byte per read and each read after `pause`.
    Trickles(Vec<u8>, std::time::Duration),
}

impl Reply {
    /// `200` with `body`.
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self::Status(200, body.into())
    }
}

type Route = dyn Fn(&HttpRequest, usize) -> Reply + Send + Sync;

/// A transport that answers from memory and records every request.
pub struct MemoryTransport {
    route: Box<Route>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl MemoryTransport {
    /// Answers the `n`-th request (counted from 0) with `route(request, n)`.
    pub fn new(route: impl Fn(&HttpRequest, usize) -> Reply + Send + Sync + 'static) -> Self {
        Self {
            route: Box::new(route),
            requests: Mutex::new(Vec::new()),
        }
    }

    /// Answers every request with a copy of `body` and status 200.
    pub fn always(body: impl Into<Vec<u8>>) -> Self {
        let body = body.into();
        Self::new(move |_, _| Reply::ok(body.clone()))
    }

    /// Every request so far.
    pub fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }
}

/// A body that delivers its bytes and then fails.
struct Breaking {
    bytes: Cursor<Vec<u8>>,
    kind: std::io::ErrorKind,
}

impl Read for Breaking {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.bytes.read(buffer)?;
        if count == 0 {
            return Err(std::io::Error::new(self.kind, "the connection broke"));
        }
        Ok(count)
    }
}

/// A body that gives one byte per read, each after a pause: a server that sends just
/// enough never to fall silent.
struct Trickle {
    bytes: Cursor<Vec<u8>>,
    pause: std::time::Duration,
}

impl Read for Trickle {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(self.pause);
        let end = buffer.len().min(1);
        self.bytes.read(&mut buffer[..end])
    }
}

impl Transport for MemoryTransport {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let index = {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request.clone());
            requests.len() - 1
        };
        let response = |status: u16,
                        length: Option<u64>,
                        location: Option<String>,
                        body: Box<dyn Read + Send>| HttpResponse {
            status,
            content_length: length,
            content_range: None,
            location,
            body,
        };
        Ok(match (self.route)(request, index) {
            Reply::Status(status, body) => response(
                status,
                Some(body.len() as u64),
                None,
                Box::new(Cursor::new(body)),
            ),
            Reply::Redirect(status, location) => {
                response(status, Some(0), Some(location), Box::new(std::io::empty()))
            }
            Reply::Announced(status, body, announced) => {
                response(status, Some(announced), None, Box::new(Cursor::new(body)))
            }
            Reply::Breaks(bytes, kind) => response(
                200,
                None,
                None,
                Box::new(Breaking {
                    bytes: Cursor::new(bytes),
                    kind,
                }),
            ),
            Reply::Trickles(bytes, pause) => response(
                200,
                Some(bytes.len() as u64),
                None,
                Box::new(Trickle {
                    bytes: Cursor::new(bytes),
                    pause,
                }),
            ),
            Reply::Fails(detail) => return Err(TransportError { detail }),
        })
    }
}

/// The address of `request` as text.
pub fn address(request: &HttpRequest) -> String {
    request.url.to_string()
}

/// The address `text`, checked.
pub fn url(text: &str) -> HttpsUrl {
    HttpsUrl::parse(text).unwrap()
}

// ---------------------------------------------------------------------------------------
// Lists of releases.

/// One release as the public releases interface of GitHub writes it, with the fields
/// EasyLabs does not read as well.
pub fn release(tag: &str, title: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "url": format!("https://api.releases.example/repos/easylabs-team/easylabs/releases/{tag}"),
        "html_url": format!("https://www.releases.example/easylabs-team/easylabs/releases/tag/{tag}"),
        "assets_url": "https://api.releases.example/assets",
        "upload_url": "https://uploads.releases.example/assets{?name,label}",
        "tarball_url": "https://api.releases.example/tarball",
        "zipball_url": "https://api.releases.example/zipball",
        "id": 182_736_455,
        "node_id": "RE_kwDOAAAAAAAAAAAA",
        "tag_name": tag,
        "target_commitish": "main",
        "name": title,
        "draft": false,
        "prerelease": false,
        "immutable": false,
        "created_at": "2026-12-01T09:00:00Z",
        "published_at": "2026-12-01T10:30:00Z",
        "author": { "login": "someone", "id": 1, "type": "User", "site_admin": false },
        "assets": [
            { "name": "easylabs-setup.exe", "size": 52_428_800,
              "browser_download_url": "https://downloads.releases.example/easylabs-setup.exe" }
        ],
        "body": body,
        "reactions": { "+1": 3, "total_count": 3 },
        "mentions_count": 0
    })
}

/// The list of `releases` as bytes.
pub fn list(releases: &[serde_json::Value]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::Value::Array(releases.to_vec())).unwrap()
}

// ---------------------------------------------------------------------------------------
// The server on 127.0.0.1.

/// One request as the server saw it.
#[derive(Debug, Clone)]
pub struct Recorded {
    /// The request line, such as `GET /api.releases.example/repos/... HTTP/1.1`.
    pub line: String,
    /// The headers, with names in lower case, in the order sent.
    pub headers: Vec<(String, String)>,
}

impl Recorded {
    /// The value of the header `name`, if it was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// What the server answers.
#[derive(Debug, Clone)]
pub enum Answer {
    /// A complete answer with these extra headers.
    Full {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    /// Reads the request and never answers until the server ends.
    NeverReplies,
}

impl Answer {
    /// `200` with `body`.
    pub fn ok(body: &[u8]) -> Self {
        Self::Full {
            status: 200,
            headers: Vec::new(),
            body: body.to_vec(),
        }
    }
}

type ServerRoute = dyn Fn(&Recorded, usize) -> Answer + Send + Sync;

/// The server; it stops when dropped, and so does every connection it holds open.
pub struct LoopbackServer {
    port: u16,
    recorded: Arc<Mutex<Vec<Recorded>>>,
    stop: Arc<AtomicBool>,
    release: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl LoopbackServer {
    /// Starts a server that answers the `n`-th request with `route(request, n)`.
    pub fn start(route: impl Fn(&Recorded, usize) -> Answer + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let route: Arc<ServerRoute> = Arc::new(route);
        let thread = {
            let recorded = Arc::clone(&recorded);
            let stop = Arc::clone(&stop);
            let release = Arc::clone(&release);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let recorded = Arc::clone(&recorded);
                    let release = Arc::clone(&release);
                    let route = Arc::clone(&route);
                    std::thread::spawn(move || serve(stream, &recorded, &release, route.as_ref()));
                }
            })
        };
        Self {
            port,
            recorded,
            stop,
            release,
            thread: Some(thread),
        }
    }

    /// The port on 127.0.0.1.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Every request so far, in order.
    pub fn requests(&self) -> Vec<Recorded> {
        self.recorded.lock().unwrap().clone()
    }
}

impl Drop for LoopbackServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let (released, changed) = &*self.release;
        *released.lock().unwrap() = true;
        changed.notify_all();
        // Wakes the accepting thread, which then sees `stop`.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(
    mut stream: TcpStream,
    recorded: &Mutex<Vec<Recorded>>,
    release: &(Mutex<bool>, Condvar),
    route: &ServerRoute,
) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let index = {
        let mut all = recorded.lock().unwrap();
        all.push(request.clone());
        all.len() - 1
    };
    match route(&request, index) {
        Answer::Full {
            status,
            headers,
            body,
        } => {
            let mut head = format!("HTTP/1.1 {status} Test\r\nConnection: close\r\n");
            for (name, value) in &headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
        Answer::NeverReplies => {
            let (released, changed) = release;
            let mut done = released.lock().unwrap();
            while !*done {
                done = changed.wait(done).unwrap();
            }
        }
    }
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}

/// Reads the request line and headers; `None` for a connection that sends no request.
fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut bytes = Vec::new();
    let mut block = [0_u8; 1024];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        let count = stream.read(&mut block).ok()?;
        if count == 0 || bytes.len() > 64 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&block[..count]);
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.split("\r\n");
    let line = lines.next()?.to_owned();
    let headers = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Some(Recorded { line, headers })
}

// ---------------------------------------------------------------------------------------
// Signatures.

/// Signatures for the tests of everything behind the check of a signature. They need no key
/// and work on every system: a signature is the checksum of the text with the number of its
/// signer in front, twice. Nothing outside the tests accepts one.
pub struct TestSignatures(u8);

impl TestSignatures {
    /// The signatures the tests give as ours.
    pub const OURS: Self = Self(1);
    /// Those of somebody else.
    pub const THEIRS: Self = Self(2);

    fn of(&self, text: &[u8]) -> [u8; 64] {
        let mut hasher = Sha256::new();
        hasher.update([self.0]);
        hasher.update(text);
        let checksum = hasher.finalize();
        std::array::from_fn(|index| checksum[index % 32])
    }

    /// The file that says `text` with its signature.
    pub fn sign(&self, text: &str) -> Vec<u8> {
        self.sign_bytes(text.as_bytes())
    }

    /// The file that says `text`, which may be no text at all, with its signature.
    pub fn sign_bytes(&self, text: &[u8]) -> Vec<u8> {
        let digits: String = self
            .of(text)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut file = format!("signature {digits}\n").into_bytes();
        file.extend_from_slice(text);
        file
    }
}

impl Signatures for TestSignatures {
    fn are_ours(&self, text: &[u8], signature: &[u8; 64]) -> bool {
        self.of(text) == *signature
    }
}

// ---------------------------------------------------------------------------------------
// Folders and packages.

/// A fresh folder that is removed when the value is dropped, also after a failure.
pub struct Scratch(PathBuf);

impl Scratch {
    /// A folder for the test `name`.
    pub fn new(name: &str) -> Self {
        Self::below(&std::env::temp_dir(), name)
    }

    /// A folder for the test `name` in the folder `place`.
    pub fn below(place: &Path, name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = place.join(format!(
            "easylabs-update-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// The folder.
    pub fn folder(&self) -> &Path {
        &self.0
    }

    /// A folder for the test `name` that lies in the memory where the system has such a place:
    /// for a test that goes the same way hundreds of times and flushes every step to the disk.
    pub fn in_memory(name: &str) -> Self {
        let memory = Path::new("/dev/shm");
        if memory.is_dir() {
            Self::below(memory, name)
        } else {
            Self::new(name)
        }
    }

    /// The place `relative`, written with `/`, in the folder.
    pub fn path(&self, relative: &str) -> PathBuf {
        place(&self.0, relative)
    }

    /// Writes `content` to `relative` and makes the folders on the way.
    pub fn write(&self, relative: &str, content: &[u8]) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    /// Every file below `relative` with its content.
    pub fn files(&self, relative: &str) -> BTreeMap<String, Vec<u8>> {
        let base = if relative.is_empty() {
            self.0.clone()
        } else {
            self.path(relative)
        };
        files_below(&base)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The place `relative`, written with `/`, below `base`.
fn place(base: &Path, relative: &str) -> PathBuf {
    let parts = relative.split('/');
    parts.fold(base.to_path_buf(), |path, part| path.join(part))
}

/// Every file below `base` with its content, by its path written with `/`.
pub fn files_below(base: &Path) -> BTreeMap<String, Vec<u8>> {
    let with_content = |name: String| {
        let content = fs::read(place(base, &name)).unwrap();
        (name, content)
    };
    names_below(base).into_iter().map(with_content).collect()
}

/// The path of every file below `base`, written with `/`.
pub fn names_below(base: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![(base.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = pending.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().unwrap().is_dir() {
                pending.push((entry.path(), format!("{name}/")));
            } else {
                found.push(name);
            }
        }
    }
    found
}

/// A file of a package: its path and its content.
pub type Content<'a> = (&'a str, &'a [u8]);

/// The list of a package of `version` for `system` with `files`, as `package.ps1` writes it.
pub fn list_of(version: &str, system: &str, files: &[Content<'_>]) -> String {
    let lines: Vec<String> = files
        .iter()
        .map(|(path, content)| {
            format!(
                "    {{ \"path\": \"{path}\", \"bytes\": {}, \"sha256\": \"{}\" }}",
                content.len(),
                sha256(content)
            )
        })
        .collect();
    format!(
        "{{\n  \"schema_version\": 1,\n  \"version\": \"{version}\",\n  \"system\": \"{system}\",\n  \
         \"files\": [\n{}\n  ]\n}}\n",
        lines.join(",\n")
    )
}

/// The SHA-256 checksum of `content` as hex digits.
pub fn sha256(content: &[u8]) -> String {
    format!("{:x}", Sha256::digest(content))
}

/// The package of `version` with `files` and the list of them.
pub fn package(version: &str, files: &[Content<'_>]) -> Vec<u8> {
    let list = list_of(version, "windows-x86_64", files);
    let mut zip = Zip::default();
    for (path, content) in files {
        zip.add(&format!("EasyLabs/{path}"), content);
    }
    zip.add("EasyLabs/easylabs-files.json", list.as_bytes());
    zip.finish()
}

/// The package of `version` for Linux with `files` and the list of them, as `package.sh` writes
/// it: the folder and the list first, and every folder before what is in it.
pub fn linux_package(version: &str, files: &[Content<'_>]) -> Vec<u8> {
    let list = list_of(version, "linux-x86_64", files);
    let mut tar = Tar::default();
    tar.folder("EasyLabs/");
    tar.file("EasyLabs/easylabs-files.json", list.as_bytes());
    tar.files(files);
    tar.finish()
}

/// The signed text of the release `version` whose package is `package`.
pub fn statement_of(version: &str, package: &[u8]) -> Vec<u8> {
    statement_for("windows-x86_64", version, package)
}

/// The signed text of the release `version` whose package for `system` is `package`.
pub fn statement_for(system: &str, version: &str, package: &[u8]) -> Vec<u8> {
    TestSignatures::OURS.sign(&format!(
        "EasyLabs update 1\nversion {version}\nsystem {system}\nbytes {}\nsha256 {}\n\n\
         What changed.\n",
        package.len(),
        sha256(package)
    ))
}

/// Writes a ZIP file entry by entry, with every number of it open to a test.
#[derive(Default)]
pub struct Zip {
    /// The local entries, one after the other.
    pub bytes: Vec<u8>,
    /// The central directory.
    pub directory: Vec<u8>,
    /// How many entries there are.
    pub count: u16,
}

impl Zip {
    /// Adds the file `name`, packed.
    pub fn add(&mut self, name: &str, content: &[u8]) {
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
        encoder.write_all(content).unwrap();
        let packed = encoder.finish().unwrap();
        self.entry(name, 0, 8, &packed, content.len() as u32);
    }

    /// Adds the file `name` as it is.
    pub fn store(&mut self, name: &str, content: &[u8]) {
        self.entry(name, 0, 0, content, content.len() as u32);
    }

    /// Adds an entry with the given flags, method, bytes and size when unpacked.
    pub fn entry(&mut self, name: &str, flags: u16, method: u16, packed: &[u8], unpacked: u32) {
        let offset = self.bytes.len() as u32;
        let mut same = Vec::new();
        for number in [20, flags, method, 0, 0x21] {
            same.extend_from_slice(&u16::to_le_bytes(number));
        }
        // The reader goes by the list of the package, not by this checksum.
        for number in [0, packed.len() as u32, unpacked] {
            same.extend_from_slice(&u32::to_le_bytes(number));
        }
        same.extend_from_slice(&(name.len() as u16).to_le_bytes());
        same.extend_from_slice(&0_u16.to_le_bytes());
        self.bytes.extend_from_slice(b"PK\x03\x04");
        self.bytes.extend_from_slice(&same);
        self.bytes.extend_from_slice(name.as_bytes());
        self.bytes.extend_from_slice(packed);
        self.directory.extend_from_slice(b"PK\x01\x02\x14\x00");
        self.directory.extend_from_slice(&same);
        self.directory.extend_from_slice(&[0; 10]);
        self.directory.extend_from_slice(&offset.to_le_bytes());
        self.directory.extend_from_slice(name.as_bytes());
        self.count += 1;
    }

    /// The whole file.
    pub fn finish(self) -> Vec<u8> {
        let mut file = self.bytes;
        let start = file.len() as u32;
        file.extend_from_slice(&self.directory);
        file.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        file.extend_from_slice(&self.count.to_le_bytes());
        file.extend_from_slice(&self.count.to_le_bytes());
        file.extend_from_slice(&(self.directory.len() as u32).to_le_bytes());
        file.extend_from_slice(&start.to_le_bytes());
        file.extend_from_slice(&[0; 2]);
        file
    }
}

/// The size of the pieces a tar file is made of.
pub const TAR_BLOCK: usize = 512;

/// Writes a tar file entry by entry as GNU tar does, with every byte of it open to a test.
#[derive(Default)]
pub struct Tar {
    /// The entries, one after the other.
    pub bytes: Vec<u8>,
}

impl Tar {
    /// Adds the folder `name`, which ends with a slash.
    pub fn folder(&mut self, name: &str) {
        self.entry(tar_header(name, b'5', 0), &[]);
    }

    /// Adds the file `name`.
    pub fn file(&mut self, name: &str, content: &[u8]) {
        self.entry(tar_header(name, b'0', content.len()), content);
    }

    /// Adds `files` to the folder of the package, each folder on the way before what is in it.
    pub fn files(&mut self, files: &[Content<'_>]) {
        let mut folders = Vec::new();
        for (path, content) in files {
            for (end, _) in path.match_indices('/') {
                let folder = &path[..end];
                if !folders.contains(&folder) {
                    folders.push(folder);
                    self.folder(&format!("EasyLabs/{folder}/"));
                }
            }
            self.file(&format!("EasyLabs/{path}"), content);
        }
    }

    /// Adds an entry with the header `header`, whose checksum is set here.
    pub fn entry(&mut self, header: [u8; TAR_BLOCK], content: &[u8]) {
        self.bytes.extend_from_slice(&with_checksum(header));
        self.bytes.extend_from_slice(content);
        let whole = self.bytes.len().next_multiple_of(TAR_BLOCK);
        self.bytes.resize(whole, 0);
    }

    /// The whole file before it is packed: two empty headers, and the rest of a record.
    pub fn unpacked(self) -> Vec<u8> {
        let mut bytes = self.bytes;
        let whole = (bytes.len() + 2 * TAR_BLOCK).next_multiple_of(20 * TAR_BLOCK);
        bytes.resize(whole, 0);
        bytes
    }

    /// The whole file.
    pub fn finish(self) -> Vec<u8> {
        gzip(&self.unpacked())
    }

    /// The whole file with its content as it is, which goes faster.
    pub fn finish_as_it_is(self) -> Vec<u8> {
        gzip_at(&self.unpacked(), flate2::Compression::none())
    }
}

/// The header of an entry of the kind `kind` with `bytes` bytes, without its checksum.
pub fn tar_header(name: &str, kind: u8, bytes: usize) -> [u8; TAR_BLOCK] {
    let size = format!("{bytes:011o}\0");
    let parts: [(usize, &[u8]); 8] = [
        (0, name.as_bytes()),
        (100, b"0000644\0"),
        (108, b"0000000\0"),
        (116, b"0000000\0"),
        (124, size.as_bytes()),
        (136, b"14743255400\0"),
        (156, &[kind]),
        (257, b"ustar  \0"),
    ];
    let mut header = [0; TAR_BLOCK];
    for (at, part) in parts {
        header[at..at + part.len()].copy_from_slice(part);
    }
    header
}

/// `header` with the checksum GNU tar would write.
pub fn with_checksum(mut header: [u8; TAR_BLOCK]) -> [u8; TAR_BLOCK] {
    header[148..156].fill(b' ');
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    header
}

/// `bytes`, packed with gzip.
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    gzip_at(bytes, flate2::Compression::default())
}

fn gzip_at(bytes: &[u8], level: flate2::Compression) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), level);
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

// ---------------------------------------------------------------------------------------
// An installed EasyLabs, and the computer it is on.

/// A version of EasyLabs, as its package holds it. The file of each program says what that
/// program answers when it is asked for its version.
#[derive(Debug, Clone)]
pub struct Release {
    pub system: System,
    pub version: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Release {
    /// A version with a file that every version has and one that says which one it is.
    pub fn new(version: &str) -> Self {
        Self::of(System::WINDOWS, version)
    }

    /// The same for `system`.
    pub fn of(system: System, version: &str) -> Self {
        let mut release = Self {
            system,
            version: version.to_owned(),
            files: BTreeMap::new(),
        };
        for program in system.programs() {
            let name = program.trim_end_matches(".exe");
            release = release.with(program, &format!("{name} {version}\n"));
        }
        release
            .with("LICENSE", "MIT\n")
            .with("README.txt", &format!("Read me, {version}\n"))
    }

    /// The same with the file `path`.
    pub fn with(mut self, path: &str, content: &str) -> Self {
        self.files
            .insert(path.to_owned(), content.as_bytes().to_vec());
        self
    }

    /// The same without the file `path`.
    pub fn without(mut self, path: &str) -> Self {
        self.files.remove(path).unwrap();
        self
    }

    fn contents(&self) -> Vec<Content<'_>> {
        self.files
            .iter()
            .map(|(path, content)| (path.as_str(), content.as_slice()))
            .collect()
    }

    /// The package of this version.
    pub fn package(&self) -> Vec<u8> {
        if self.system == System::LINUX {
            linux_package(&self.version, &self.contents())
        } else {
            package(&self.version, &self.contents())
        }
    }

    /// What the release of this version says about its package, signed by us.
    pub fn statement(&self) -> Statement {
        let signed = statement_for(self.system.name(), &self.version, &self.package());
        Statement::read(&signed, &TestSignatures::OURS).unwrap()
    }

    /// Every file of a folder this version was unpacked to, the list included.
    pub fn folder(&self) -> BTreeMap<String, Vec<u8>> {
        let list = list_of(&self.version, self.system.name(), &self.contents());
        let mut files = self.files.clone();
        files.insert(LIST_FILE.to_owned(), list.into_bytes());
        files
    }
}

/// How a window the computer of a test opens behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    /// It opens and says so, or closes again if it cannot.
    Opens,
    /// It ends before it is open.
    Ends,
    /// It neither opens nor ends by itself.
    Hangs,
    /// It cannot be started at all.
    IsNotStarted,
}

/// A computer of a test: a program says what its file holds, and a window behaves as told.
pub struct FakeMachine {
    /// The space it says is free.
    pub free: u64,
    /// How the windows it opens behave.
    pub window: Window,
    /// The windows an exchange opened: the version in the file of each.
    pub opened: Mutex<Vec<String>>,
    /// The windows that were started otherwise: the version in the file of each, and its
    /// arguments.
    pub started: Mutex<Vec<(String, Vec<OsString>)>>,
    /// How many of them were ended by force.
    pub ended: Arc<AtomicU32>,
}

impl FakeMachine {
    /// A computer with enough space, whose windows behave like `window`.
    pub fn new(window: Window) -> Self {
        Self {
            free: 1 << 40,
            window,
            opened: Mutex::new(Vec::new()),
            started: Mutex::new(Vec::new()),
            ended: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl Machine for FakeMachine {
    fn free_bytes(&self, _folder: &Path) -> std::io::Result<u64> {
        Ok(self.free)
    }

    fn version(&self, program: &Path, _stop: &CancelSignal) -> Result<String, String> {
        let said = fs::read_to_string(program).map_err(|error| error.to_string())?;
        Ok(said.trim_end().to_owned())
    }

    fn start(&self, program: &Path, arguments: &[OsString]) -> std::io::Result<Box<dyn Opened>> {
        let said = fs::read_to_string(program)?.trim_end().to_owned();
        if arguments != [AFTER_UPDATE] {
            // Opened by hand or in the place of another one: nobody waits for it.
            let arguments = arguments.to_vec();
            self.started.lock().unwrap().push((said, arguments));
            return Ok(Box::new(FakeWindow {
                gone: false,
                ended: Arc::clone(&self.ended),
            }));
        }
        if self.window == Window::IsNotStarted {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        self.opened.lock().unwrap().push(said);
        let installation = installation_of(program);
        let gone = match self.window {
            // One that cannot say that it is open closes again.
            Window::Opens => installation.window_is_open().is_err(),
            window => window == Window::Ends,
        };
        Ok(Box::new(FakeWindow {
            gone,
            ended: Arc::clone(&self.ended),
        }))
    }
}

/// The place EasyLabs runs from whose window is `program`. Only that of a Mac lies in a folder of its
/// own there.
fn installation_of(program: &Path) -> Installation {
    let folder = program.parent().unwrap();
    if folder.ends_with("Contents/MacOS") {
        Installation::new(folder.ancestors().nth(2).unwrap(), System::MACOS)
    } else {
        Installation::new(folder, System::WINDOWS)
    }
}

struct FakeWindow {
    gone: bool,
    ended: Arc<AtomicU32>,
}

impl Opened for FakeWindow {
    fn has_ended(&mut self) -> bool {
        self.gone
    }

    fn end(&mut self) {
        self.gone = true;
        self.ended.fetch_add(1, Ordering::SeqCst);
    }
}
