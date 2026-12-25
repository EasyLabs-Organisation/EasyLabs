//! Every file of the workspace gets its final name through the one way of this crate.
//!
//! The test reads the sources of every crate (`crates/*/src` and `crates/*/examples`) and of
//! every tool of the workspace (`tools/*/src` and `tools/*/examples`, named with `tools/` in
//! front), and fails if a call that names, replaces, creates or writes a file appears
//! outside that way: a rename, a hard link, a copy, a plain write, a new file, a file opened
//! with any switch that lets it write (also a switch whose value comes from a variable), a
//! file cut short, a call of the system that names a file, a writing function handed on
//! without being called (`.map(File::create)`), and a writing function of `std::fs` imported
//! by name or under another name. Only the places in [`ALLOWED`] may make such a call, each
//! as often as it says and for the reason it gives; a place that makes one more call, or one
//! fewer, fails the test too, so the list stays exact.
//!
//! Test code is not read: the folders `tests`, items under `#[cfg(test)]` or
//! `#[cfg(all(test, …))]`, and the modules such an item declares. Every other condition,
//! also `not(test)` and `any(test, …)`, is code that runs. An item ends where its braces
//! close; braces in texts, characters and comments do not count.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// Calls that name, replace, create or write a file, each with the kind it is listed as.
const CALLS: &[(&str, &str)] = &[
    ("fs::rename", "fs::rename"),
    ("hard_link(", "hard_link"),
    (".persist(", "persist"),
    ("fs::copy(", "fs::copy"),
    ("fs::write(", "fs::write"),
    ("File::create(", "File::create"),
    ("File::create_new(", "File::create_new"),
    (".set_len(", "set_len"),
    ("SetFileInformationByHandle(", "system call"),
    ("NtSetInformationFile(", "system call"),
    ("MoveFileEx", "system call"),
    ("CreateHardLink", "system call"),
    ("ReplaceFile", "system call"),
    ("renamex_np(", "system call"),
    ("renameat2(", "system call"),
    ("exchange_names", "exchange of two names"),
];

/// Functions that name, replace, create or write a file, which code can also hand on as a
/// value, without the parenthesis of a call, each with the kind it is listed as.
const FUNCTIONS: &[(&str, &str)] = &[
    ("fs::hard_link", "hard_link"),
    ("fs::copy", "fs::copy"),
    ("fs::write", "fs::write"),
    ("File::create", "File::create"),
    ("File::create_new", "File::create_new"),
];

/// The calls that begin a chain of switches for opening a file.
const OPENERS: &[&str] = &[
    "OpenOptions::new()",
    "File::options()",
    "OpenOptions::default()",
];

/// The switches that let an opened file be written, created, cut short or renamed.
const WRITE_SWITCHES: &[&str] = &[
    ".write(",
    ".append(",
    ".create(",
    ".create_new(",
    ".truncate(",
    ".access_mode(",
];

/// The functions of `std::fs` that write or name a file, which a `use` can bring in under
/// their own name or another one.
const WRITING_FUNCTIONS: &[&str] = &["rename", "hard_link", "copy", "write"];

/// The kind of an opener with a switch that lets it write.
const OPENS_FOR_WRITING: &str = "opens a file for writing";

/// The kind of a `use` that brings in a writing function of `std::fs` or names a part of
/// `std::fs` otherwise.
const IMPORTED: &str = "imports a writing call of std::fs";

/// The places that may make such a call: the file below `crates` (or below the workspace,
/// for a tool), the kind, how often, and why.
const ALLOWED: &[(&str, &str, usize, &str)] = &[
    // The one way.
    (
        "easylabs-ir/src/disk.rs",
        "hard_link",
        1,
        "the hard link of every write, on systems other than Windows",
    ),
    (
        "easylabs-ir/src/disk.rs",
        "fs::rename",
        1,
        "the rename of every write that may replace, on systems other than Windows",
    ),
    (
        "easylabs-ir/src/disk.rs",
        OPENS_FOR_WRITING,
        4,
        "temporary files, the empty file that claims a name, flushing a file through a \
         handle that may write it, and a handle that only reads the attributes of a name",
    ),
    (
        "easylabs-ir/src/left_over.rs",
        OPENS_FOR_WRITING,
        1,
        "a left-over temporary file, opened only to lock it before it is removed, on Unix",
    ),
    (
        "easylabs-ir/src/folder_name.rs",
        "fs::rename",
        1,
        "a finished folder onto the empty folder it claimed its name with, on systems \
         other than Windows",
    ),
    (
        "easylabs-ir/src/folder_name.rs",
        "exchange of two names",
        3,
        "two folders that take each other's name: the one place that asks the system for it, \
         and the call that a test may stand in for",
    ),
    (
        "easylabs-ir/src/faults.rs",
        "hard_link",
        1,
        "the real call a test puts back, only with the feature `faults`",
    ),
    (
        "easylabs-ir/src/faults.rs",
        "fs::rename",
        1,
        "the real call a test puts back, only with the feature `faults`",
    ),
    (
        "easylabs-ir/src/faults.rs",
        "exchange of two names",
        2,
        "the real call a test puts back, only with the feature `faults`",
    ),
    // The calls of the system in which two names are exchanged.
    (
        "easylabs-caps/src/folders.rs",
        "system call",
        4,
        "exchanging two names in one step on macOS and Linux, each declared and called, for \
         the one way",
    ),
    (
        "easylabs-caps/src/folders.rs",
        "exchange of two names",
        6,
        "the function with those calls, and what stands in its place on each other system",
    ),
    (
        "easylabs-caps/src/lib.rs",
        "exchange of two names",
        1,
        "hands the function on to the one way",
    ),
    // The calls of the system that the one way makes through a handle on Windows.
    (
        "easylabs-caps/src/names.rs",
        "system call",
        4,
        "renaming, removing and linking through an open handle, for the one way",
    ),
    (
        "easylabs-caps/src/names.rs",
        OPENS_FOR_WRITING,
        2,
        "the handles the one way renames, removes and links through",
    ),
    (
        "easylabs-egui-kit/src/testing.rs",
        "fs::copy",
        1,
        "copies a stored picture into the scratch folder of one comparison of a test, never \
         into the source tree; only with the feature `testing`",
    ),
    // Something of the person moves aside, and nothing is written.
    (
        "easylabs-components/src/install.rs",
        "fs::rename",
        1,
        "before an agreed install, moves a file, folder or link of the person aside as it is, \
         never followed, into a new folder `changed-<n>` (the one way moves files or folders \
         only and follows a link to flush it); a file another program puts into that new \
         folder at the same moment, under the same name, is replaced",
    ),
    // Files inside a folder only one operation uses, that get their final name through the
    // one way or as part of a folder that does.
    (
        "easylabs-components/src/load.rs",
        OPENS_FOR_WRITING,
        1,
        "a new file in the staging folder of one install",
    ),
    (
        "easylabs-legacy-import/src/target.rs",
        OPENS_FOR_WRITING,
        3,
        "the lock file of a migration (not truncated when opened), its journal (new, written \
         to once per line) and the new part files that `publish_temporary_file` names",
    ),
    (
        "easylabs-legacy-import/src/target.rs",
        "set_len",
        1,
        "empties the lock file of a migration before the name of the attempt that holds it is \
         written into it",
    ),
    // Part files of downloads: EasyLabs's own name next to the target, tied to one version
    // of one file by a record; `rename_file` names them and never replaces.
    (
        "easylabs-remote/src/partial.rs",
        OPENS_FOR_WRITING,
        2,
        "the part file of a download that continues (appended to, never truncated) and the \
         new part file of a download that starts",
    ),
    (
        "easylabs-components/src/library/fetch.rs",
        OPENS_FOR_WRITING,
        2,
        "the part file of a download of the library, written on after a stop; `rename_file` \
         names it once its checksum is checked",
    ),
    (
        "easylabs-components/src/library/fetch.rs",
        "set_len",
        2,
        "cuts the part file of a download of the library to the bytes that count; it is never \
         a second name of a finished file, because `rename_file` gives it its name with a \
         rename that may replace, never with a hard link",
    ),
    (
        "easylabs-remote/src/ssh/download.rs",
        OPENS_FOR_WRITING,
        1,
        "the part file of a download, appended to",
    ),
    (
        "easylabs-remote/src/colab/download.rs",
        OPENS_FOR_WRITING,
        1,
        "the part file of a download, appended to; it must exist already",
    ),
    // Logs that grow one whole line at a time and are never replaced.
    (
        "easylabs-data/src/journal.rs",
        OPENS_FOR_WRITING,
        2,
        "the journal of an import or a split under its fixed name `data/.<name>.journal`, \
         where a later step finds it; created new, never over a file, written to once per \
         line and flushed before each step, and removed at the end (one call on Windows, \
         where no other program may open it, one elsewhere)",
    ),
    (
        "easylabs-core/src/publish.rs",
        OPENS_FOR_WRITING,
        2,
        "the event log of a new run (new, appended to) and of a run that continues (not \
         truncated when opened)",
    ),
    (
        "easylabs-core/src/publish.rs",
        "set_len",
        1,
        "cuts the unfinished last line of the event log of the run, after it was kept in a \
         file of its own",
    ),
    (
        "easylabs-remote/src/local_events.rs",
        OPENS_FOR_WRITING,
        1,
        "the local copy of the event log of a remote run (not truncated when opened)",
    ),
    (
        "easylabs-remote/src/local_events.rs",
        "set_len",
        1,
        "cuts the unfinished last line of the local copy, which is read again from the machine",
    ),
    (
        "easylabs-remote/src/machines/report.rs",
        "fs::rename",
        1,
        "moves a local copy that a power cut damaged aside, as it is, before the events are \
         read again from the machine; a damaged copy of the same part from before is replaced",
    ),
    (
        "easylabs-worker/src/remote/start.rs",
        OPENS_FOR_WRITING,
        2,
        "the event file of a run on a machine: made new and empty by the command that starts \
         the run, never over a file, and appended to by the process of the run",
    ),
    // Lock files: they hold nothing and are never truncated.
    (
        "easylabs-worker/src/remote/state.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock files of a run on a machine",
    ),
    (
        "easylabs-components/src/lock.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock file of an entry",
    ),
    (
        "easylabs-update/src/lock.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock file of the folder of the program",
    ),
    (
        "easylabs-core/src/run_folder.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock file of a run, and the one of the models of a project",
    ),
    (
        "easylabs-remote/src/machines/list.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock file of the list of machines",
    ),
    (
        "easylabs-workbench/src/settings/store.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock file of the settings",
    ),
    (
        "easylabs-core/src/seed_group.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock file of a group of runs",
    ),
    (
        "easylabs-core/src/trust_store.rs",
        OPENS_FOR_WRITING,
        1,
        "the lock file of the trust store",
    ),
    (
        "easylabs-blocks/src/paths.rs",
        OPENS_FOR_WRITING,
        3,
        "the lock file of a change of the folder `blocks` (one call on Windows; elsewhere made \
         or opened without following a link, two calls)",
    ),
    (
        "easylabs-mcp/src/accept.rs",
        OPENS_FOR_WRITING,
        3,
        "the lock file of the proposal folder (one call on Windows; elsewhere made or opened \
         without following a link, two calls)",
    ),
    // The time of a file, not its content.
    (
        "easylabs-gui/src/services.rs",
        OPENS_FOR_WRITING,
        1,
        "gives a file that was just written again through the one way its old time back; \
         nothing is created, and nothing is written into it",
    ),
    // Tools for developers, never part of the product.
    (
        "easylabs-components/examples/catalog_verify.rs",
        "File::create_new",
        1,
        "a downloaded file of the catalog in a folder the caller names, never over a file",
    ),
    (
        "easylabs-gui/examples/readme_pictures.rs",
        "fs::write",
        1,
        "puts the pictures into the folder the caller names",
    ),
    (
        "easylabs-std/examples/write_sample_data.rs",
        "fs::write",
        3,
        "writes the sample data of the templates into the source tree of the crate, run by \
         hand; a test checks the files against what it writes",
    ),
];

#[test]
fn no_file_gets_its_name_outside_the_one_way() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the folder of the crates")
        .to_path_buf();
    let mut found = calls_in(&crates, "");
    found.extend(calls_in(
        &crates.parent().expect("the workspace").join("tools"),
        "tools/",
    ));
    let allowed: BTreeMap<(String, String), usize> = ALLOWED
        .iter()
        .map(|(file, kind, count, _)| (((*file).to_owned(), (*kind).to_owned()), *count))
        .collect();
    let mut wrong = Vec::new();
    for (place, lines) in &found {
        let expected = allowed.get(place).copied().unwrap_or(0);
        if lines.len() != expected {
            wrong.push(format!(
                "{} makes \"{}\" {} times (lines {:?}), the list allows {expected}",
                place.0,
                place.1,
                lines.len(),
                lines
            ));
        }
    }
    for (place, count) in &allowed {
        if !found.contains_key(place) {
            wrong.push(format!(
                "{} makes \"{}\" no more, the list allows {count}: take it off the list",
                place.0, place.1
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn test_code_is_told_apart_from_the_code_that_runs() {
    let source = "\
use std::fs;
fn run() {
    fs::write(a, b);
}
#[cfg(test)]
mod tests {
    fn helper() {
        fs::write(a, b);
    }
}
#[cfg(all(test, windows))]
fn held() {
    fs::rename(a, b);
}
#[cfg(not(test))]
fn live() {
    fs::copy(a, b);
}
#[cfg(any(test, feature = \"faults\"))]
fn seam() {
    fs::copy(a, b);
}
fn hooked() {
    #[cfg(test)]
    HOOK.with(|hook| {
        hook();
    });
    fs::rename(a, b);
}
// fs::write(in a comment);
#[cfg(test)]
#[path = \"other_tests.rs\"]
mod other;
";
    let (lines, modules) = running_lines(source);
    let calls: Vec<String> = lines
        .iter()
        .filter(|(_, line)| CALLS.iter().any(|(call, _)| line.contains(call)))
        .map(|(_, line)| line.trim().to_owned())
        .collect();
    assert_eq!(
        calls,
        [
            "fs::write(a, b);",
            "fs::copy(a, b);",
            "fs::copy(a, b);",
            "fs::rename(a, b);"
        ]
    );
    assert_eq!(
        modules,
        [TestModule {
            name: "other".to_owned(),
            path: Some("other_tests.rs".to_owned()),
        }]
    );
    for (attribute, test) in [
        ("#[cfg(test)]", true),
        ("#[cfg(all(test, windows))]", true),
        ("#[cfg(all(windows, test))]", true),
        ("#[cfg(not(test))]", false),
        ("#[cfg(any(test, feature = \"faults\"))]", false),
        ("#[cfg(not(any(test, feature = \"faults\")))]", false),
        ("#[cfg(all(not(test), windows))]", false),
        ("#[cfg(feature = \"test\")]", false),
        ("#[cfg(windows)]", false),
    ] {
        assert_eq!(is_test_attribute(attribute), test, "{attribute}");
    }
}

/// Every call of the kinds of [`CALLS`], [`OPENERS`] and imports in the code that runs, by
/// file below `folder` (a folder of crates, shown with `prefix` in front) and kind, with the
/// numbers of its lines.
fn calls_in(folder: &Path, prefix: &str) -> BTreeMap<(String, String), Vec<usize>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).expect("a folder of crates") {
        let package = entry.expect("a crate").path();
        for part in ["src", "examples"] {
            let source = package.join(part);
            if source.is_dir() {
                rust_files(&source, &mut files);
            }
        }
    }
    files.sort();
    // The modules that only tests declare, and every file below them.
    let mut test_files = BTreeSet::new();
    let mut found = BTreeMap::new();
    for file in &files {
        let text = fs::read_to_string(file).expect("a source file");
        let (_, modules) = running_lines(&text);
        for module in modules {
            test_files.insert(module_file(file, &module));
        }
    }
    for file in &files {
        if test_files
            .iter()
            .any(|test| file == test || file.starts_with(test.with_extension("")))
        {
            continue;
        }
        let text = fs::read_to_string(file).expect("a source file");
        let below = file
            .strip_prefix(folder)
            .expect("below the folder")
            .to_string_lossy()
            .replace('\\', "/");
        let shown = format!("{prefix}{below}");
        let (lines, _) = running_lines(&text);
        for (number, kind) in calls_in_lines(&lines) {
            found
                .entry((shown.clone(), kind))
                .or_insert_with(Vec::new)
                .push(number);
        }
    }
    found
}

/// The calls in `lines`, the code that runs of one file, each with the number of its line
/// and its kind.
fn calls_in_lines(lines: &[(usize, String)]) -> Vec<(usize, String)> {
    let mut calls = Vec::new();
    for (number, line) in lines {
        for (call, kind) in CALLS {
            calls.extend(
                line.match_indices(call)
                    .map(|_| (*number, (*kind).to_owned())),
            );
        }
        for (function, kind) in FUNCTIONS {
            calls.extend(
                line.match_indices(function)
                    .filter(|(at, _)| is_value(&line[at + function.len()..]))
                    .map(|_| (*number, (*kind).to_owned())),
            );
        }
    }
    // The text that runs in one piece, to follow a chain of switches over its lines.
    let mut text = String::new();
    let mut starts = Vec::new();
    for (number, line) in lines {
        starts.push((text.len(), *number));
        text.push_str(line);
        text.push('\n');
    }
    let line_at = |offset: usize| {
        starts
            .iter()
            .rev()
            .find(|(start, _)| *start <= offset)
            .map_or(0, |(_, number)| *number)
    };
    let mut openers: Vec<usize> = OPENERS
        .iter()
        .flat_map(|opener| text.match_indices(opener).map(|(at, _)| at))
        .collect();
    openers.sort_unstable();
    for (index, &at) in openers.iter().enumerate() {
        // The chain reaches to its `.open(` call, never into the next chain.
        let next = openers.get(index + 1).copied().unwrap_or(text.len());
        let end = text[at..next].find(".open(").map_or(next, |open| at + open);
        let chain = &text[at..end];
        if writes(chain) {
            calls.push((line_at(at), OPENS_FOR_WRITING.to_owned()));
        }
    }
    // A `use` that brings in a writing function of `std::fs`, or a part of it under
    // another name.
    for (number, text) in use_statements(lines) {
        let Some((_, tree)) = text.split_once("use ") else {
            continue;
        };
        let tree = tree.split_once(';').map_or(tree, |(tree, _)| tree);
        let mut imports = Vec::new();
        imported(tree, &[], &mut imports);
        if imports.iter().any(brings_in_writing) {
            calls.push((number, IMPORTED.to_owned()));
        }
    }
    calls.sort();
    calls
}

/// Whether `rest`, what follows the name of a function, makes it a value: neither a call,
/// which is counted as one, nor a longer name.
fn is_value(rest: &str) -> bool {
    rest.chars()
        .next()
        .is_none_or(|next| next != '(' && next != '_' && !next.is_alphanumeric())
}

/// Whether the chain of switches `chain` lets the file it opens be written: a switch of
/// [`WRITE_SWITCHES`] with any value but a plain `false`.
fn writes(chain: &str) -> bool {
    WRITE_SWITCHES.iter().any(|switch| {
        chain.match_indices(switch).any(|(at, _)| {
            let value = chain[at + switch.len()..].trim_start();
            !value.starts_with("false)")
        })
    })
}

/// One name a `use` brings in: its whole path, and whether `as` gives it another name.
type Import<'a> = (Vec<&'a str>, bool);

/// Adds to `found` every name the `use` tree `tree` brings in below the path `prefix`.
fn imported<'a>(tree: &'a str, prefix: &[&'a str], found: &mut Vec<Import<'a>>) {
    let (path, list) = tree.split_once('{').map_or((tree, None), |(path, list)| {
        (
            path,
            Some(list.rsplit_once('}').map_or(list, |(list, _)| list)),
        )
    });
    let (path, renamed) = path
        .split_once(" as ")
        .map_or((path, false), |(path, _)| (path, true));
    let mut whole = prefix.to_vec();
    whole.extend(
        path.split("::")
            .map(str::trim)
            .filter(|part| !part.is_empty() && *part != "self"),
    );
    let Some(list) = list else {
        if !tree.trim().is_empty() {
            found.push((whole, renamed));
        }
        return;
    };
    // The entries of the list, apart at the commas outside the lists within it.
    let (mut depth, mut start) = (0_u32, 0);
    for (at, character) in list.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                imported(&list[start..at], &whole, found);
                start = at + 1;
            }
            _ => {}
        }
    }
    imported(&list[start..], &whole, found);
}

/// Whether an import brings a way to write into reach that the search for calls would not
/// see: a writing function of `std::fs` or all of its names, or anything of it under
/// another name.
fn brings_in_writing((path, renamed): &Import<'_>) -> bool {
    matches!(path.as_slice(), ["std", "fs", ..] | ["fs", ..])
        && (*renamed
            || path
                .last()
                .is_some_and(|name| *name == "*" || WRITING_FUNCTIONS.contains(name)))
}

/// The `use` statements among `lines`, each whole, with the number of its first line.
fn use_statements(lines: &[(usize, String)]) -> Vec<(usize, String)> {
    let mut statements = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (number, line) in lines {
        let trimmed = line.trim();
        if current.is_none()
            && (trimmed.starts_with("use ")
                || trimmed.starts_with("pub use ")
                || trimmed.starts_with("pub(crate) use "))
        {
            current = Some((*number, String::new()));
        }
        if let Some((_, text)) = &mut current {
            text.push_str(trimmed);
            text.push(' ');
            // Also with a comment behind it.
            if trimmed.contains(';') {
                statements.extend(current.take());
            }
        }
    }
    statements
}

/// Every `.rs` file below `folder`.
fn rust_files(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).expect("a source folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

/// A module that an item under `#[cfg(test)]` declares without its body.
#[derive(Debug, PartialEq, Eq)]
struct TestModule {
    name: String,
    /// The path its `#[path]` attribute gives, if it has one.
    path: Option<String>,
}

/// The file of `module`, declared in `file`.
fn module_file(file: &Path, module: &TestModule) -> PathBuf {
    let folder = file.parent().expect("the folder of a source file");
    if let Some(path) = &module.path {
        return folder.join(path);
    }
    let stem = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("");
    let own = if matches!(stem, "lib" | "main" | "mod") {
        folder.to_path_buf()
    } else {
        folder.join(stem)
    };
    let flat = own.join(format!("{}.rs", module.name));
    if flat.exists() {
        flat
    } else {
        own.join(&module.name).join("mod.rs")
    }
}

/// `source` with everything inside texts, characters and comments replaced by spaces, line
/// by line, so that only what the compiler reads as code is left to count.
fn code_only(source: &str) -> Vec<String> {
    let characters: Vec<char> = source.chars().collect();
    let at = |index: usize| characters.get(index).copied();
    let mut code = String::with_capacity(source.len());
    let mut index = 0;
    while let Some(character) = at(index) {
        // Where the text, character or comment that begins here ends, if one does.
        let end = match character {
            '/' if at(index + 1) == Some('/') => {
                let mut end = index;
                while at(end).is_some_and(|character| character != '\n') {
                    end += 1;
                }
                Some(end)
            }
            '/' if at(index + 1) == Some('*') => {
                let (mut end, mut depth) = (index + 2, 1);
                while depth > 0 && end < characters.len() {
                    match (at(end), at(end + 1)) {
                        (Some('/'), Some('*')) => {
                            depth += 1;
                            end += 2;
                        }
                        (Some('*'), Some('/')) => {
                            depth -= 1;
                            end += 2;
                        }
                        _ => end += 1,
                    }
                }
                Some(end)
            }
            '"' => Some(end_of_quoted(&characters, index + 1, '"')),
            // A lifetime such as `'a` has no second quote behind its first letter.
            '\'' if at(index + 1) == Some('\\') || at(index + 2) == Some('\'') => {
                Some(end_of_quoted(&characters, index + 1, '\''))
            }
            'r' if !continues_a_name(&characters, index) => {
                let mut quote = index + 1;
                while at(quote) == Some('#') {
                    quote += 1;
                }
                (at(quote) == Some('"')).then(|| {
                    let hashes = quote - index - 1;
                    let mut end = quote + 1;
                    while end < characters.len()
                        && !(at(end) == Some('"')
                            && (1..=hashes).all(|hash| at(end + hash) == Some('#')))
                    {
                        end += 1;
                    }
                    end + 1 + hashes
                })
            }
            _ => None,
        };
        let end = end.map_or(index + 1, |end| end.min(characters.len()));
        let literal = end > index + 1;
        for &character in &characters[index..end] {
            code.push(if literal && character != '\n' {
                ' '
            } else {
                character
            });
        }
        index = end;
    }
    code.lines().map(str::to_owned).collect()
}

/// The index behind the closing `quote` of a text or character whose content begins at
/// `start`; a backslash takes the next character with it.
fn end_of_quoted(characters: &[char], start: usize, quote: char) -> usize {
    let mut index = start;
    while let Some(&character) = characters.get(index) {
        match character {
            '\\' => index += 2,
            _ if character == quote => return index + 1,
            _ => index += 1,
        }
    }
    characters.len()
}

/// Whether the `r` at `index` belongs to a longer name and does not begin a raw text. `br"`
/// and `cr"` begin one.
fn continues_a_name(characters: &[char], index: usize) -> bool {
    let before = |back: usize| {
        index
            .checked_sub(back)
            .and_then(|index| characters.get(index))
            .copied()
    };
    let in_name = |character: Option<char>| {
        character.is_some_and(|character| character == '_' || character.is_alphanumeric())
    };
    match before(1) {
        Some('b' | 'c') => in_name(before(2)),
        character => in_name(character),
    }
}

/// The lines of `source` that run outside tests, with their numbers, and the modules that
/// items under a test attribute declare without a body. Comment lines are left out.
///
/// An item under such an attribute, an item or a statement, ends with its line if that
/// line ends in `;` and opens no brace, otherwise where the braces it opens are closed.
fn running_lines(source: &str) -> (Vec<(usize, String)>, Vec<TestModule>) {
    let mut lines = Vec::new();
    let mut modules = Vec::new();
    let all: Vec<&str> = source.lines().collect();
    let code = code_only(source);
    let mut index = 0;
    while let Some(line) = all.get(index) {
        let trimmed = line.trim();
        // An attribute inside a text is none.
        if is_test_attribute(trimmed) && code.get(index).is_some_and(|code| code.contains("#[")) {
            // The other attributes of the item, then its first line.
            let mut path = None;
            index += 1;
            while let Some(next) = all.get(index) {
                let next = next.trim();
                if !next.starts_with("#[") {
                    break;
                }
                if let Some(rest) = next.strip_prefix("#[path = \"") {
                    path = rest.strip_suffix("\"]").map(str::to_owned);
                }
                index += 1;
            }
            let Some(first) = all.get(index) else {
                break;
            };
            let first = first.trim();
            if let Some(name) = first
                .strip_prefix("pub(crate) mod ")
                .or_else(|| first.strip_prefix("pub mod "))
                .or_else(|| first.strip_prefix("mod "))
                .and_then(|rest| rest.strip_suffix(';'))
            {
                modules.push(TestModule {
                    name: name.to_owned(),
                    path,
                });
            }
            // The item ends where the braces it opens close again.
            let mut depth: i64 = 0;
            let mut opened = false;
            while let Some(line) = code.get(index) {
                for character in line.chars() {
                    match character {
                        '{' => {
                            depth += 1;
                            opened = true;
                        }
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                index += 1;
                if (opened && depth <= 0) || (!opened && line.trim_end().ends_with(';')) {
                    break;
                }
            }
            continue;
        }
        if !trimmed.starts_with("//") {
            lines.push((index + 1, (*line).to_owned()));
        }
        index += 1;
    }
    (lines, modules)
}

/// Whether `line` is an attribute that keeps the next item to tests: `#[cfg(test)]`, or
/// `#[cfg(all(…))]` with `test` among its parts. Every other condition, with `not` or `any`
/// in particular, also holds outside tests.
fn is_test_attribute(line: &str) -> bool {
    let Some(condition) = line
        .strip_prefix("#[cfg(")
        .and_then(|rest| rest.strip_suffix(")]"))
    else {
        return false;
    };
    let condition = condition.trim();
    if condition == "test" {
        return true;
    }
    let Some(parts) = condition
        .strip_prefix("all(")
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return false;
    };
    // The parts of `all`, split at the commas outside parentheses.
    let mut depth = 0;
    let mut part = String::new();
    let mut found = false;
    for character in parts.chars().chain(std::iter::once(',')) {
        match character {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if character == ',' && depth == 0 {
            found |= part.trim() == "test";
            part.clear();
        } else {
            part.push(character);
        }
    }
    found
}

/// What the guard finds in the code that runs of `source`: one entry per call it sees.
fn found_in(source: &str) -> Vec<String> {
    let (lines, _) = running_lines(source);
    calls_in_lines(&lines)
        .into_iter()
        .map(|(_, kind)| kind)
        .collect()
}

#[test]
fn every_way_of_writing_past_the_one_way_is_seen() {
    let ways = [
        (
            "a new file",
            "fn run(path: &Path) {\n    let file = std::fs::File::create_new(path);\n}\n",
        ),
        (
            "a file written in place",
            "fn run(path: &Path) {\n    let mut file = OpenOptions::new()\n        .write(true)\n        .open(path)\n        .unwrap();\n    file.write_all(b\"half\").unwrap();\n}\n",
        ),
        (
            "a rename under another name",
            "use std::fs::rename as move_file;\nfn run() {\n    move_file(a, b).unwrap();\n}\n",
        ),
        (
            "a rename from a list of imports",
            "use std::fs::{read, rename};\nfn run() {\n    rename(a, b).unwrap();\n}\n",
        ),
        (
            "the module under another name",
            "use std::fs as disk;\nfn run() {\n    disk::write(a, b).unwrap();\n}\n",
        ),
        (
            "the module under another name in a list",
            "use std::{fs as disk, io};\nfn run() {\n    disk::write(a, b).unwrap();\n}\n",
        ),
        (
            "the module under another name after its own list",
            "use std::{\n    fs::{self as disk, File},\n    io,\n};\nfn run() {\n    disk::write(a, b).unwrap();\n}\n",
        ),
        (
            "an import after one with a comment behind it",
            "use std::io; // to write\nuse std::fs::rename as move_file;\nfn run() {\n    move_file(a, b).unwrap();\n}\n",
        ),
        (
            "every function of the module",
            "use std::fs::*;\nfn run() {\n    remove_file(a).unwrap();\n}\n",
        ),
        (
            "code that runs only outside tests",
            "#[cfg(not(any(test, feature = \"faults\")))]\nfn live() {\n    std::fs::write(a, b).unwrap();\n    std::fs::rename(a, b).unwrap();\n}\n",
        ),
        (
            "code that runs in tests and with a feature",
            "#[cfg(any(test, feature = \"faults\"))]\nfn live() {\n    std::fs::write(a, b).unwrap();\n}\n",
        ),
        (
            "switches from a variable",
            "fn run(replace: bool) {\n    let file = File::options()\n        .write(true)\n        .create(replace)\n        .truncate(replace)\n        .open(path);\n}\n",
        ),
        (
            "a file cut short in place",
            "fn run() {\n    let file = OpenOptions::new().write(true).open(path).unwrap();\n    file.set_len(0).unwrap();\n}\n",
        ),
        (
            "a copy onto a name",
            "fn run() {\n    std::fs::copy(a, b).unwrap();\n}\n",
        ),
        (
            "every function of the module inside a function",
            "fn run(path: &Path) {\n    use std::fs::*;\n    let _ = write(path, b\"\");\n}\n",
        ),
        (
            "a function handed on",
            "fn run(path: &Path) {\n    let _ = Some(path).map(std::fs::File::create);\n}\n",
        ),
        (
            "a function kept in a variable",
            "fn run() {\n    let save = fs::write;\n    save(a, b).unwrap();\n}\n",
        ),
        (
            "code after a test with a single brace in a text",
            "#[cfg(test)]\nmod tests {\n    const OPEN: &str = \"{\";\n}\nfn live() {\n    std::fs::write(a, b).unwrap();\n}\n",
        ),
        (
            "code after a test with braces in every kind of text",
            "#[cfg(test)]\nfn helper<'a>(text: &'a str) {\n    let _ = ('{', '\\'', b'{', \"\\\"{\", r\"\\\", r#\"\"{\"#);\n    /* { */\n    // {\n}\nfn live() {\n    std::fs::write(a, b).unwrap();\n}\n",
        ),
        (
            "code after a text that shows a test",
            "const SHOWN: &str = \"\n#[cfg(test)]\nmod tests {\n\";\nfn live() {\n    std::fs::write(a, b).unwrap();\n}\n",
        ),
        (
            "a rename by a call of the system",
            "fn run() {\n    unsafe { SetFileInformationByHandle(handle, class, info, size) };\n}\n",
        ),
        (
            "two names exchanged by a call of the system",
            "fn run() {\n    unsafe { renamex_np(one, other, 2) };\n}\n",
        ),
        (
            "two names exchanged past the one way",
            "use easylabs_caps::exchange_names as swap;\nfn run() {\n    swap(a, b).unwrap();\n}\n",
        ),
    ];
    let mut missed = Vec::new();
    for (way, source) in ways {
        if found_in(source).is_empty() {
            missed.push(way);
        }
    }
    assert!(missed.is_empty(), "the guard does not see: {missed:?}");
    // A reader is no writer.
    for reader in [
        "fn run() {\n    let file = File::open(path).unwrap();\n}\n",
        "fn run() {\n    let made = file.metadata().map(File::created_at);\n}\n",
        "#[cfg(test)]\nmod tests {\n    const CLOSE: &str = \"}\";\n    fn helper() {\n        std::fs::write(a, b).unwrap();\n    }\n}\n",
        "fn run() {\n    let file = OpenOptions::new()\n        .read(true)\n        .open(path)\n        .unwrap();\n}\n",
        "#[cfg(test)]\nmod tests {\n    fn helper() {\n        std::fs::write(a, b).unwrap();\n    }\n}\n",
        "#[cfg(all(test, windows))]\nfn held() {\n    std::fs::rename(a, b).unwrap();\n}\n",
    ] {
        assert_eq!(found_in(reader), Vec::<String>::new(), "{reader}");
    }
}

#[test]
fn an_import_of_something_else_is_no_writing_call() {
    // Another module whose name ends in "fs", the parts of the system modules and names
    // that another module of a list gives are not the module that writes files.
    let flagged: Vec<&str> = [
        "use super::diffs::{DiffRow, Label as RowLabel};\n",
        "use std::os::unix::fs::MetadataExt as _;\n",
        "use std::{fs::File, io::{self, Write as _}};\n",
        "use std::{fs, io::{self, copy}};\n",
    ]
    .into_iter()
    .filter(|source| !found_in(source).is_empty())
    .collect();
    assert_eq!(flagged, Vec::<&str>::new());
}
