//! Errors and records hold no free text: every field of the error type and of the records
//! a run hands to the interface has a closed, checked type. The sources of the crate are
//! read and every field is compared with the short list of closed types below, so that a
//! new field of free text (a `String`, a path, an address, text of a remote) fails here
//! before it can carry a name, a folder or a secret into a message or a log. The values
//! that carry what a machine printed are read the same way: their text of a machine is
//! typed as `RemoteText`, apart from a short list of fields with their reasons. A line of
//! a type in a form the reading does not know fails the test instead of being skipped.

use std::path::{Path, PathBuf};

/// The types a field of an error or a record may have. Each is closed: a number, a flag,
/// a fixed text of the program, a checked code (`PlainCode`: at most 64 ASCII letters,
/// digits, `.`, `_`, `-`), the closed list of login methods, the kind of a system error,
/// or another error.
const CLOSED: &[&str] = &[
    "bool",
    "u16",
    "u32",
    "u64",
    "usize",
    "i32",
    "&'static str",
    "Option<u64>",
    "Option<u32>",
    "Option<i32>",
    "Option<PlainCode>",
    "Option<std::io::ErrorKind>",
    "std::io::ErrorKind",
    // The same, imported by its short name.
    "Option<ErrorKind>",
    "ErrorKind",
    "PlainCode",
    "AuthMethods",
    "RemoteError",
    "Box<RemoteError>",
    // Closed enums of this crate, themselves checked below.
    "Accelerator",
    "Shape",
    "Tier",
    "Option<Tier>",
];

/// The error type and the records, by file and name.
const CHECKED: &[(&str, &str)] = &[
    ("error.rs", "RemoteError"),
    ("run.rs", "RunPhase"),
    ("runtime.rs", "Transfer"),
    ("runtime.rs", "AccountStatus"),
    ("runtime.rs", "Tier"),
    ("runtime.rs", "CommandEnd"),
    ("runtime.rs", "Accelerator"),
    ("runtime.rs", "Shape"),
    ("runtime.rs", "MachineOffer"),
];

/// The values that carry what a machine printed or reported, apart from the errors: they
/// may hold, beyond the closed types, text of a machine only as `RemoteText` (cut, and
/// written out when shown), the checked types of the crate, and the few fields listed in
/// `ALLOWED`.
const CHANNEL: &[(&str, &str)] = &[
    ("runtime.rs", "OutputLine"),
    ("runtime.rs", "Machine"),
    ("worker.rs", "Frame"),
    ("ssh/machine.rs", "ConnectionReport"),
    ("metrics.rs", "ResourceSample"),
    ("metrics.rs", "GpuSample"),
    ("run.rs", "RunOutcome"),
];

/// Types a value of the output channel may hold besides `CLOSED`.
const CHANNEL_TYPES: &[&str] = &[
    // Text of a machine, typed as such.
    "RemoteText",
    "Option<RemoteText>",
    // A checked path on the machine.
    "RemotePath",
    // The handle of a machine. On SSH it holds `ssh:user@host:port`: it is shown to the
    // person who chose it, never written into an error, and its debug output hides it.
    "MachineId",
    // Closed types of this crate and of `easylabs-ir`.
    "EndReason",
    "RunStatus",
    "ResourceSample",
    "Vec<GpuSample>",
    "Option<u8>",
];

/// Fields of the output channel that hold other text, each with the reason.
const ALLOWED: &[(&str, &str, &str)] = &[
    // A line of the event file of the run: read by `easylabs-ir` and kept in the local
    // event file, never in an error; the debug output of `Frame` leaves it out.
    ("Frame", "line: String", "event line"),
    // The engine the machine computes with: name and version are checked as one short line
    // each without control or direction characters when they are read; the debug output of
    // `Frame` shows only their lengths.
    ("Frame", "Engine: EngineInfo", "engine"),
    // The name the driver gives a card, such as `Tesla T4`: checked as one line of at most
    // 256 bytes without control or direction characters when it is read; the debug output
    // shows only its length.
    ("GpuSample", "name: String", "card name"),
    // The local files of the checkpoints the caller asked for, below its own folder; the
    // debug output shows only their number.
    ("RunOutcome", "checkpoints: Vec<PathBuf>", "local files"),
];

fn source(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{file}: {error}"))
}

/// The lines between `pub enum <name> {` (or `pub struct`) and its closing `}`.
fn body(text: &str, name: &str) -> Vec<String> {
    let mut lines = text.lines();
    let start = [
        format!("pub enum {name} {{"),
        format!("pub struct {name} {{"),
    ];
    lines
        .by_ref()
        .find(|line| {
            start
                .iter()
                .any(|start| line.trim_start() == start.as_str())
        })
        .unwrap_or_else(|| panic!("{name} is not defined as expected"));
    lines
        .take_while(|line| *line != "}")
        .map(str::to_owned)
        .collect()
}

fn is_variant(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_uppercase())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// `name: Type` (also `pub name: Type`), as a field.
fn field(text: &str) -> Option<(String, String)> {
    let text = text
        .strip_prefix("pub(crate) ")
        .or_else(|| text.strip_prefix("pub "))
        .unwrap_or(text);
    let (name, kind) = text.split_once(": ")?;
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_');
    plain.then(|| (name.to_owned(), kind.trim().to_owned()))
}

/// The fields of a type: `name: Type,` (also `pub`), the fields of a variant written on
/// one line `Name { a: A, b: B },`, and the types of tuple variants `Name(Type),`.
/// Attributes, comments and the texts of messages are skipped. A line of any other form
/// fails the test, so that a field cannot hide in a form this reading does not know.
fn fields(body: &[String]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut unread = Vec::new();
    let mut in_attribute = false;
    for line in body {
        let line = line.trim();
        if in_attribute {
            in_attribute = line != ")]";
            continue;
        }
        if line.starts_with("#[") {
            in_attribute = !line.ends_with(']');
            continue;
        }
        if line.is_empty() || line.starts_with("//") || line.starts_with('"') {
            continue;
        }
        if line == "}" || line == "}," {
            continue;
        }
        if let Some(variant) = line.strip_suffix(" {")
            && is_variant(variant)
        {
            continue;
        }
        let Some(line) = line.strip_suffix(',') else {
            unread.push(line.to_owned());
            continue;
        };
        if is_variant(line) {
            continue;
        }
        if let Some((variant, rest)) = line.split_once(" { ")
            && is_variant(variant)
            && let Some(inner) = rest.strip_suffix(" }")
        {
            for part in inner.split(", ") {
                match field(part.trim_end_matches(',')) {
                    Some(found_field) => found.push(found_field),
                    None => unread.push(line.to_owned()),
                }
            }
        } else if let Some(found_field) = field(line) {
            found.push(found_field);
        } else if let Some((variant, rest)) = line.split_once('(')
            && is_variant(variant)
            && let Some(kinds) = rest.strip_suffix(')')
        {
            // A comma inside a type splits it too: its parts are then no closed type.
            for kind in kinds.split(',') {
                found.push((variant.to_owned(), kind.trim().to_owned()));
            }
        } else {
            unread.push(line.to_owned());
        }
    }
    assert!(
        unread.is_empty(),
        "lines of an error or a record this test cannot read: {unread:#?}"
    );
    found
}

#[test]
fn every_field_of_an_error_or_a_record_has_a_closed_type() {
    let mut free = Vec::new();
    for (file, name) in CHECKED {
        let fields = fields(&body(&source(file), name));
        if *name == "RemoteError" {
            assert!(fields.len() >= 20, "the fields of {name} were not found");
        }
        for (field, kind) in fields {
            if !CLOSED.contains(&kind.as_str()) {
                free.push(format!("{name}.{field}: {kind}"));
            }
        }
    }
    assert!(free.is_empty(), "fields of free text: {free:#?}");
}

#[test]
fn every_field_of_the_output_channel_is_closed_or_marked_as_text_of_a_machine() {
    let mut free = Vec::new();
    let mut used = Vec::new();
    for (file, name) in CHANNEL {
        let fields = fields(&body(&source(file), name));
        assert!(!fields.is_empty(), "the fields of {name} were not found");
        for (field, kind) in fields {
            let written = format!("{field}: {kind}");
            if CLOSED.contains(&kind.as_str()) || CHANNEL_TYPES.contains(&kind.as_str()) {
                continue;
            }
            match ALLOWED
                .iter()
                .find(|(owner, allowed, _)| owner == name && *allowed == written)
            {
                Some(allowed) => used.push(allowed.1),
                None => free.push(format!("{name}.{written}")),
            }
        }
    }
    assert!(free.is_empty(), "fields of free text: {free:#?}");
    // An entry of the list that no longer matches a field is taken out, not kept.
    assert_eq!(used.len(), ALLOWED.len(), "{used:?}");
}

/// The reading of the sources misses no form a field can be written in.
#[test]
fn the_reading_of_the_sources_finds_a_field_in_every_form() {
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    let read = fields(&lines(
        "    /// A comment.\n    #[error(\n        \"a text {x}\",\n        OrNone(.x)\n    )]\n    Plain,\n    One { text: String },\n    Two {\n        pub(crate) path: PathBuf,\n    },\n    Tuple(String),\n    pub name: String,\n",
    ));
    assert_eq!(
        read,
        [
            ("text", "String"),
            ("path", "PathBuf"),
            ("Tuple", "String"),
            ("name", "String")
        ]
        .map(|(field, kind)| (field.to_owned(), kind.to_owned()))
    );
    let unknown = std::panic::catch_unwind(|| fields(&lines("    Strange<T> where T: Send,\n")));
    assert!(
        unknown.is_err(),
        "a line of an unknown form was let through"
    );
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

/// The places where a text may become a fixed text of the program (`&'static str`) or a
/// code: none may make one from a text that was put together at run time.
#[test]
fn no_text_made_at_run_time_becomes_a_fixed_text_or_a_code() {
    let mut files = Vec::new();
    rust_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(files.len() > 30, "{files:?}");
    let mut found = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).expect("source");
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        for (number, line) in text.lines().enumerate() {
            // A text made at run time that lives as long as the program can pass for a
            // fixed text.
            for word in [".leak()", "Box::leak", "String::leak", "mem::forget"] {
                if line.contains(word) {
                    found.push(format!("{name}:{}: {word}", number + 1));
                }
            }
            // A code is made only by its check.
            if line.contains("PlainCode(") && name != "closed.rs" && !line.contains("Debug") {
                found.push(format!("{name}:{}: PlainCode(", number + 1));
            }
            // No log of its own: what this crate says goes out as a value. The end of a longer
            // name, as of the module `client_log`, is not the word.
            for word in ["println!", "eprintln!", "dbg!", "log::", "tracing::"] {
                let whole = line.match_indices(word).any(|(at, _)| {
                    !line[..at].ends_with(|before: char| before.is_alphanumeric() || before == '_')
                });
                if whole {
                    found.push(format!("{name}:{}: {word}", number + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
