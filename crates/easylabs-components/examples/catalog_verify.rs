//! Checks one entry of the built-in library catalog against its source.
//!
//! It loads every file of the entry at the revision the catalog pins into a fresh
//! temporary folder, through the same transport and the same redirect checks as the
//! program, computes size and SHA-256 of each and prints them next to the values of the
//! catalog. Values the catalog does not have yet (`"unverified"`) are printed as missing,
//! with a JSON block of every file to copy into `catalog/library.json` after review. It
//! also asks the source which revision it offers now.
//!
//! This program talks to the internet. Nothing else in the workspace runs it; start it by
//! hand:
//!
//! ```text
//! cargo run --locked -p easylabs-components --features https --example catalog-verify -- <entry id> [--keep]
//! ```
//!
//! Exit code 0: every value the catalog has matches the source. 1: at least one differs.
//! 2: the call was wrong, or a file could not be loaded.

use easylabs_components::{
    CatalogLimits, LibraryCatalog, LibraryEntry,
    library::{HttpsSettings, HttpsTransport, HttpsUrl, get_following},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::ExitCode,
    time::Duration,
};

/// The largest file loaded when the catalog does not state a size yet.
const MAX_UNKNOWN_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The largest answer about the revision of the source.
const MAX_METADATA_BYTES: u64 = 4 * 1024 * 1024;
/// The most redirects one request may follow, as in the program.
const MAX_REDIRECTS: usize = 5;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let keep = arguments.iter().any(|argument| argument == "--keep");
    let ids: Vec<&String> = arguments
        .iter()
        .filter(|argument| !argument.starts_with("--"))
        .collect();
    let [id] = ids.as_slice() else {
        eprintln!("usage: catalog-verify <entry id> [--keep]");
        eprintln!("entries of the built-in catalog:");
        if let Ok(catalog) = built_in() {
            for entry in catalog.entries() {
                eprintln!("  {}", entry.id);
            }
        }
        return ExitCode::from(2);
    };
    let catalog = match built_in() {
        Ok(catalog) => catalog,
        Err(error) => {
            eprintln!("the built-in catalog cannot be read: {error}");
            return ExitCode::from(2);
        }
    };
    let Some(entry) = catalog.entry(id) else {
        eprintln!("the built-in catalog has no entry \"{id}\"");
        return ExitCode::from(2);
    };
    let folder = std::env::temp_dir().join(format!(
        "easylabs-catalog-verify-{}-{}",
        entry.id,
        std::process::id()
    ));
    if let Err(error) = fs::create_dir(&folder) {
        eprintln!("the folder {} cannot be created: {error}", folder.display());
        return ExitCode::from(2);
    }
    let outcome = check_entry(entry, &folder);
    if keep {
        println!("\nThe files stay in {}", folder.display());
    } else if let Err(error) = fs::remove_dir_all(&folder) {
        eprintln!(
            "the folder {} could not be removed: {error}",
            folder.display()
        );
    }
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}

fn built_in() -> Result<LibraryCatalog, easylabs_components::CatalogError> {
    LibraryCatalog::built_in(&CatalogLimits {
        max_catalog_bytes: 1024 * 1024,
        max_entries: 256,
        max_files_per_entry: 64,
        max_file_bytes: 64 * 1024 * 1024 * 1024,
        max_dependencies: 0,
        max_name_bytes: 128,
        max_path_bytes: 512,
        max_text_bytes: 4096,
    })
}

fn transport(max_body_bytes: u64) -> HttpsTransport {
    HttpsTransport::new(HttpsSettings {
        connect_timeout: Duration::from_secs(30),
        answer_timeout: Duration::from_secs(60),
        stall_timeout: Duration::from_secs(60),
        max_body_bytes,
    })
}

/// Loads and checks every file of `entry` into `folder`; `Ok(true)` if nothing differs.
fn check_entry(entry: &LibraryEntry, folder: &Path) -> Result<bool, String> {
    println!("Entry     {} ({})", entry.id, entry.name);
    println!("Source    {}", entry.source.page());
    let Some(revision) = entry.source.revision.verified() else {
        return Err(
            "the catalog has no verified revision for this entry; take it from the source page first"
                .to_owned(),
        );
    };
    println!("Revision  {revision} (catalog)");
    match source_revision(entry) {
        Ok(now) if now == *revision => println!("          the source offers the same revision"),
        Ok(now) => println!("          the source offers {now} now"),
        Err(error) => println!("          the source could not be asked: {error}"),
    }
    let mut all_same = true;
    let mut found = Vec::new();
    for file in &entry.files {
        let limit = file
            .bytes
            .verified()
            .map_or(MAX_UNKNOWN_FILE_BYTES, |bytes| bytes.saturating_add(1));
        let target = folder.join(file.path.replace('/', std::path::MAIN_SEPARATOR_STR));
        let (bytes, sha256) = load(entry, &file.path, &target, limit)?;
        println!("\n{}", file.path);
        all_same &= compare("size  ", file.bytes.verified(), &bytes);
        all_same &= compare("sha256", file.sha256.verified(), &sha256);
        found.push(serde_json::json!({"path": file.path, "bytes": bytes, "sha256": sha256}));
    }
    println!("\nThe files as the source has them (check them before they go into the catalog):");
    println!(
        "{}",
        serde_json::to_string_pretty(&found).unwrap_or_default()
    );
    Ok(all_same)
}

/// Prints one value of the catalog next to the one found; whether they are the same, a
/// missing value of the catalog counting as the same.
fn compare<T: ToString + PartialEq>(name: &str, listed: Option<&T>, found: &T) -> bool {
    let found_text = found.to_string();
    match listed {
        Some(listed) if listed == found => {
            println!("  {name}  {found_text}  same as the catalog");
            true
        }
        Some(listed) => {
            println!(
                "  {name}  {found_text}  DIFFERS: the catalog lists {}",
                listed.to_string()
            );
            false
        }
        None => {
            println!("  {name}  {found_text}  missing in the catalog (\"unverified\")");
            true
        }
    }
}

/// Loads `path` of `entry` into `target`, at most `limit` bytes; its size and checksum.
fn load(
    entry: &LibraryEntry,
    path: &str,
    target: &Path,
    limit: u64,
) -> Result<(u64, String), String> {
    let address = entry
        .source
        .file_address(path)
        .ok_or_else(|| format!("{path}: no address while the revision is unverified"))?;
    let url = HttpsUrl::parse(&address).map_err(|reason| format!("{address}: {reason}"))?;
    let transport = transport(limit);
    let response = get_following(
        &transport,
        &entry.source.allowed_hosts,
        url,
        None,
        MAX_REDIRECTS,
    )
    .map_err(|error| format!("{path}: {} {error}", error.code()))?;
    if response.status != 200 {
        return Err(format!("{path}: the source answered {}", response.status));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    let mut file =
        File::create_new(target).map_err(|error| format!("{}: {error}", target.display()))?;
    let mut body = response.body.take(limit);
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut block = vec![0_u8; 64 * 1024];
    loop {
        let count = body
            .read(&mut block)
            .map_err(|error| format!("{path}: the transfer broke: {error}"))?;
        if count == 0 {
            break;
        }
        hasher.update(&block[..count]);
        file.write_all(&block[..count])
            .map_err(|error| format!("{}: {error}", target.display()))?;
        total += count as u64;
    }
    if total >= limit {
        return Err(format!(
            "{path}: larger than {} bytes",
            limit.saturating_sub(1)
        ));
    }
    Ok((total, format!("{:x}", hasher.finalize())))
}

/// The revision the source offers now.
fn source_revision(entry: &LibraryEntry) -> Result<String, String> {
    let address = entry.source.metadata_address();
    let url = HttpsUrl::parse(&address).map_err(|reason| format!("{address}: {reason}"))?;
    let response = get_following(
        &transport(MAX_METADATA_BYTES),
        &entry.source.allowed_hosts,
        url,
        None,
        MAX_REDIRECTS,
    )
    .map_err(|error| format!("{} {error}", error.code()))?;
    if response.status != 200 {
        return Err(format!("the source answered {}", response.status));
    }
    let mut body = Vec::new();
    response
        .body
        .take(MAX_METADATA_BYTES)
        .read_to_end(&mut body)
        .map_err(|error| error.to_string())?;
    let value: serde_json::Value =
        serde_json::from_slice(&body).map_err(|_| "the answer is not JSON".to_owned())?;
    value
        .get("sha")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "the answer names no revision".to_owned())
}
