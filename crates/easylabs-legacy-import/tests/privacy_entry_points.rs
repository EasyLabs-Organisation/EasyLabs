//! No error, report or message of any public entry point of the importer names a place of
//! this machine or the name of its user or of the computer.
//!
//! Places are the folder an entry point reads from and the folders above it (their names
//! carry a conspicuous word), the home folder, the folders for temporary files and for the
//! data of programs. Every
//! entry point is called on every kind of damaged file, each damaged so that the error or
//! the damage quotes one of those places or names, and every kind of error is brought
//! about. Of a result, the messages are checked (the error with all its fields, the
//! reports, the summaries, the damage found, the survey, the migration and every file it
//! wrote about the old files); the data an entry point hands back (the JSON it read, the
//! graph it made) keeps the texts of the old file.
//!
//! The entry points that are given no path (they take bytes or a JSON value) cannot know
//! the folder a file came from; for them the places of this machine and the names count.

mod common;

use common::{folder_link, limits, migrate_while, put, sample, sample_bytes};
use easylabs_ir::faults::{FileSystem, on_this_thread};
use easylabs_legacy_import::{
    FileFacts, LegacyLimits, MigrationOptions, Progress, RecipeTargets, Stage, check_apart,
    check_new_folder, check_only_ours, dataset_from_human_preferences, dataset_from_manifest,
    dataset_from_text_job, detect, facts_of, import_classic, import_graph, import_job,
    import_safetensors, import_settings, import_toy_run, import_weights, migrate, migrate_watched,
    migration_state, parse_header, parse_json, read_json, read_safetensors, recipes_from_graph,
    recognize, summarize, survey, survey_watched,
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    ops::ControlFlow,
    path::{Path, PathBuf},
};

/// The word in the names of the folders the entry points read from.
const WORD: &str = "quxolotlword";

/// The labels the importer writes in place of what it hides.
const LABELS: [&str; 9] = [
    "<above the old folder>",
    "<above the new folder>",
    "<old folder>",
    "<new folder>",
    "<home>",
    "<temp>",
    "<app data>",
    "<user>",
    "<computer>",
];

/// Something that must not be shown: a text, and whether it counts only as a word of its
/// own (a name) or anywhere (a place).
#[derive(Debug, Clone)]
struct Private {
    what: String,
    text: String,
    word: bool,
}

/// Every form `place` may take in a text, in lower case.
fn forms(place: &str) -> Vec<String> {
    let plain = place.strip_prefix(r"\\?\").unwrap_or(place);
    let plain = plain.trim_end_matches(['\\', '/']);
    vec![
        plain.to_lowercase(),
        plain.replace('\\', "/").to_lowercase(),
        plain.replace('\\', "\\\\").to_lowercase(),
    ]
}

/// The places and names of this machine, as its environment names them.
fn machine() -> Vec<Private> {
    let mut private = Vec::new();
    let mut place = |what: &str, folder: String| {
        for form in forms(&folder) {
            if form.chars().count() > 3 {
                private.push(Private {
                    what: what.to_owned(),
                    text: form,
                    word: false,
                });
            }
        }
    };
    for (variable, what) in [
        ("USERPROFILE", "home"),
        ("HOME", "home"),
        ("TEMP", "temp"),
        ("TMP", "temp"),
        ("TMPDIR", "temp"),
        ("LOCALAPPDATA", "app data"),
        ("APPDATA", "app data"),
    ] {
        if let Some(folder) = std::env::var_os(variable) {
            place(what, folder.to_string_lossy().into_owned());
        }
    }
    place("temp", std::env::temp_dir().display().to_string());
    for name in names() {
        private.push(Private {
            what: "name".to_owned(),
            text: name.to_lowercase(),
            word: true,
        });
    }
    private
}

/// The names of the user and of the computer that this machine gives, at least three
/// characters long.
fn names() -> Vec<String> {
    let mut names: Vec<String> = ["USERNAME", "USER", "LOGNAME", "COMPUTERNAME", "HOSTNAME"]
        .iter()
        .filter_map(|variable| std::env::var(variable).ok())
        .collect();
    for file in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Ok(name) = fs::read_to_string(file) {
            names.push(name);
        }
    }
    names
        .into_iter()
        .map(|name| name.trim().to_owned())
        .filter(|name| name.chars().count() >= 3)
        .collect()
}

/// The private texts that `text` shows, after the labels of the importer are taken out.
fn leaks(text: &str, private: &[Private]) -> Vec<String> {
    let mut text = text.to_lowercase();
    for label in LABELS {
        text = text.replace(label, " ");
    }
    let word = |at: Option<char>| at.is_some_and(char::is_alphanumeric);
    private
        .iter()
        .filter(|private| {
            text.match_indices(private.text.as_str())
                .any(|(at, found)| {
                    !private.word
                        || (!word(text[..at].chars().next_back())
                            && !word(text[at + found.len()..].chars().next()))
                })
        })
        .map(|private| format!("{} {:?}", private.what, private.text))
        .collect()
}

/// A safetensors file with the header `header` and `data` bytes after it.
fn safetensors(header: &str, data: usize) -> Vec<u8> {
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes.extend(std::iter::repeat_n(0_u8, data));
    bytes
}

/// Every kind of damaged file, each damaged so that reading it quotes `quoted`: name and
/// content.
fn damaged_files(quoted: &str) -> Vec<(String, Vec<u8>)> {
    let text = serde_json::to_string(quoted).expect("json");
    let slash = serde_json::to_string(&quoted.replace('\\', "/")).expect("json");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |name: &str, bytes: Vec<u8>| files.push((name.to_owned(), bytes));
    add(
        "cut.json",
        format!("{{\"name\": {text}, \"nodes\": [").into_bytes(),
    );
    add(
        "twice.json",
        format!("{{{text}: 1, {text}: 2}}").into_bytes(),
    );
    add(
        "twice-slash.json",
        format!("{{{slash}: 1, {slash}: 2}}").into_bytes(),
    );
    add(
        "schema.json",
        json!({"schema": quoted}).to_string().into_bytes(),
    );
    add(
        "classic.json",
        json!({"name": quoted, "nodes": quoted, "edges": []})
            .to_string()
            .into_bytes(),
    );
    add(
        "classic-node.json",
        json!({"name": "g", "nodes": [{"id": quoted, "kind": quoted}], "edges": [{"from": quoted}]})
            .to_string()
            .into_bytes(),
    );
    add(
        "recipe.json",
        json!({"schema": "easylabs-graph-sgd-recipe-v1", "seed": quoted, "learning_rate": quoted})
            .to_string()
            .into_bytes(),
    );
    add(
        "manifest.json",
        json!({"schema": "easylabs-preference-dataset-v1", "files": [{"name": quoted, "bytes": quoted}]})
            .to_string()
            .into_bytes(),
    );
    add(
        "human.json",
        json!({"schema": "kb-human-preferences-v1", "pairs": [{"prompt": quoted, "chosen": 1, "rejected": quoted, "source": quoted}]})
            .to_string()
            .into_bytes(),
    );
    add(
        "settings.json",
        json!({"schema": "kb-native-preferences-v1", "theme": quoted, quoted: quoted})
            .to_string()
            .into_bytes(),
    );
    add(
        "run.json",
        json!({"schema": "architecture-toy-run-a01", "steps": quoted, quoted: [quoted]})
            .to_string()
            .into_bytes(),
    );
    add(
        "checkpoint.json",
        json!({"schema": "kb-openweight-logit-adapter-v1", "weights": [quoted], quoted: quoted})
            .to_string()
            .into_bytes(),
    );
    add(
        "notebook.ipynb",
        format!("{{\"cells\": [{{\"source\": {text}}}], ").into_bytes(),
    );
    add(
        "number.json",
        format!("{{\"x\": 1e999, \"y\": {text}}}").into_bytes(),
    );
    add("after.json", format!("{{}} {text}").into_bytes());
    add("lines.jsonl", format!("{text}\n").into_bytes());
    add("cut-lines.jsonl", format!("{{{text}: \n").into_bytes());
    add(
        "twice.safetensors",
        safetensors(
            &format!(
                "{{{text}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 4]}}, {text}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 4]}}}}"
            ),
            4,
        ),
    );
    add(
        "type.safetensors",
        safetensors(
            &format!("{{\"t\": {{\"dtype\": {text}, \"shape\": [1], \"data_offsets\": [0, 4]}}}}"),
            4,
        ),
    );
    add(
        "offsets.safetensors",
        safetensors(
            &format!(
                "{{{text}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 400]}}}}"
            ),
            4,
        ),
    );
    add("header.safetensors", safetensors(&format!("{{{text}: "), 4));
    add(
        "meta.safetensors",
        safetensors(
            &format!("{{\"__metadata__\": {{\"x\": {text}, \"y\": 5}}}}"),
            0,
        ),
    );
    add(
        "data.sqlite",
        format!("not a database {quoted}").into_bytes(),
    );
    add("unknown.bin", quoted.as_bytes().to_vec());
    files
}

/// What every call gave: the entry point, the codes of its errors, and every leak found.
#[derive(Default)]
struct Findings {
    calls: usize,
    codes: BTreeMap<&'static str, BTreeSet<String>>,
    leaks: Vec<String>,
}

impl Findings {
    /// Checks the messages `shown` of one call of `entry` on `case`.
    fn check(&mut self, entry: &'static str, case: &str, shown: &str, private: &[Private]) {
        self.calls += 1;
        for leak in leaks(shown, private) {
            self.leaks.push(format!(
                "{entry} on {case} shows the {leak}: {}",
                shown.chars().take(600).collect::<String>()
            ));
        }
    }

    /// Checks one result of `entry` on `case`: an error with every field, or the messages
    /// of what came back (`messages`).
    fn result<T>(
        &mut self,
        entry: &'static str,
        case: &str,
        result: Result<T, easylabs_legacy_import::LegacyError>,
        messages: impl Fn(&T) -> String,
        private: &[Private],
    ) {
        match result {
            Ok(value) => self.check(entry, case, &messages(&value), private),
            Err(error) => {
                self.codes
                    .entry(entry)
                    .or_default()
                    .insert(error.code().to_owned());
                self.check(entry, case, &format!("{error} {error:?}"), private);
            }
        }
    }

    /// Notes the codes of the problems of a migration as codes of `entry`.
    fn problems(&mut self, entry: &'static str, migration: &easylabs_legacy_import::Migration) {
        for file in &migration.files {
            for problem in &file.problems {
                self.codes
                    .entry(entry)
                    .or_default()
                    .insert(problem.code.clone());
            }
        }
    }
}

/// Every file below `folder`, with `/`, but the unchanged copies of the old files.
fn written(folder: &Path, relative: &str, found: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(folder.join(relative)) else {
        return;
    };
    for entry in entries {
        let entry = entry.expect("entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if path == "legacy-import/original" {
            continue;
        }
        if entry.file_type().expect("kind").is_dir() {
            written(folder, &path, found);
        } else {
            found.push((path.clone(), fs::read(folder.join(&path)).expect("file")));
        }
    }
}

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Privacy".to_owned(),
        logical_processors: Some(4),
    }
}

/// Every entry point that takes bytes or a JSON value, on `bytes`.
fn without_a_path(
    findings: &mut Findings,
    case: &str,
    bytes: &[u8],
    limits: &LegacyLimits,
    private: &[Private],
) {
    let report = |report: &easylabs_legacy_import::ImportReport| format!("{report:?}");
    findings.result(
        "parse_json",
        case,
        parse_json(bytes),
        |_| String::new(),
        private,
    );
    findings.result(
        "read_safetensors",
        case,
        read_safetensors(bytes, limits),
        |(header, _)| format!("{:?}", header.metadata),
        private,
    );
    findings.result(
        "import_safetensors",
        case,
        import_safetensors(bytes, limits),
        |import| format!("{:?} {:?}", import.report, import.summary),
        private,
    );
    if bytes.len() > 8 {
        findings.result(
            "parse_header",
            case,
            parse_header(&bytes[8..], 4),
            |_| String::new(),
            private,
        );
    }
    let Ok(value) = parse_json(bytes) else {
        return;
    };
    let targets = RecipeTargets {
        graph: "graphs/g.json".to_owned(),
        data: "data/pre".to_owned(),
        sft_data: "data/sft".to_owned(),
    };
    findings.result(
        "import_graph",
        case,
        import_graph(&value, limits),
        |import| report(&import.report),
        private,
    );
    findings.result(
        "import_classic",
        case,
        import_classic(&value, limits),
        |import| report(&import.report),
        private,
    );
    findings.result(
        "import_job",
        case,
        import_job(&value, None, limits),
        |import| format!("{:?} {:?}", import.report, import.summary),
        private,
    );
    findings.result(
        "import_settings",
        case,
        import_settings(&value, Some(4)),
        |import| report(&import.report),
        private,
    );
    findings.result(
        "import_toy_run",
        case,
        import_toy_run(&value, None, "run", limits),
        |import| format!("{:?} {:?}", import.report, import.summary),
        private,
    );
    findings.result(
        "import_weights",
        case,
        import_weights(&value, limits),
        |import| format!("{:?} {:?}", import.report, import.summary),
        private,
    );
    findings.result(
        "recipes_from_graph",
        case,
        recipes_from_graph(&value, Some(&value), &targets),
        |import| report(&import.report),
        private,
    );
    findings.result(
        "dataset_from_manifest",
        case,
        dataset_from_manifest(&value, "x", "data/x"),
        |import| report(&import.report),
        private,
    );
    findings.result(
        "dataset_from_human_preferences",
        case,
        dataset_from_human_preferences(&value, "x", "data/x"),
        |import| report(&import.report),
        private,
    );
    findings.result(
        "dataset_from_text_job",
        case,
        dataset_from_text_job(&value, "x", "data/x", &BTreeMap::new()),
        |import| report(&import.report),
        private,
    );
    findings.check(
        "summarize",
        case,
        &format!("{:?}", summarize("graph", &value, 2_048)),
        private,
    );
}

/// The codes of errors each entry point must have given at least once here; between them,
/// every kind of error there is.
const EXPECTED: [(&str, &[&str]); 19] = [
    ("detect", &["EL-LEGACY-001", "EL-LEGACY-010"]),
    (
        "read_json",
        &[
            "EL-LEGACY-001",
            "EL-LEGACY-002",
            "EL-LEGACY-003",
            "EL-LEGACY-010",
        ],
    ),
    (
        "survey",
        &["EL-LEGACY-001", "EL-LEGACY-010", "EL-LEGACY-013"],
    ),
    ("survey_watched", &["EL-LEGACY-016"]),
    (
        "recognize",
        &["EL-LEGACY-001", "EL-LEGACY-010", "EL-LEGACY-013"],
    ),
    ("check_apart", &["EL-LEGACY-001", "EL-LEGACY-010"]),
    ("migrate_watched", &["EL-LEGACY-016", "EL-LEGACY-017"]),
    (
        "migrate",
        &[
            "EL-LEGACY-001",
            "EL-LEGACY-002",
            "EL-LEGACY-003",
            "EL-LEGACY-005",
            "EL-LEGACY-009",
            "EL-LEGACY-010",
            "EL-LEGACY-011",
            "EL-LEGACY-012",
            "EL-LEGACY-014",
            "EL-LEGACY-015",
            "EL-LEGACY-018",
        ],
    ),
    ("migration_state", &["EL-LEGACY-012"]),
    ("check_only_ours", &["EL-LEGACY-018"]),
    ("parse_json", &["EL-LEGACY-003"]),
    ("read_safetensors", &["EL-LEGACY-009"]),
    ("import_safetensors", &["EL-LEGACY-002", "EL-LEGACY-009"]),
    ("parse_header", &["EL-LEGACY-009"]),
    ("import_graph", &["EL-LEGACY-005", "EL-LEGACY-008"]),
    ("import_classic", &["EL-LEGACY-005"]),
    ("import_job", &["EL-LEGACY-004"]),
    ("import_weights", &["EL-LEGACY-004", "EL-LEGACY-006"]),
    (
        "dataset_from_text_job",
        &["EL-LEGACY-004", "EL-LEGACY-006", "EL-LEGACY-007"],
    ),
];

/// A folder below the folder for temporary files, removed again when dropped.
///
/// The folders the entry points read from lie here and not below the folder for the files
/// of the build: the folder for temporary files is a place of this machine with a short
/// label (`<temp>`), so that the name of a folder below it still shows within the cut of a
/// preview where a place is not replaced. Below a long path (the folder of the build lies
/// in the home folder on many machines), the cut would hide such a leak.
struct BelowTemp(PathBuf);

impl BelowTemp {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("easylabs-legacy-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("a folder for temporary files");
        Self(folder)
    }
}

impl Drop for BelowTemp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn no_entry_point_names_a_place_or_a_name_of_this_machine_whatever_breaks() {
    let machine = machine();
    assert!(
        machine.iter().any(|private| private.what == "home"),
        "no home folder"
    );
    let names = names();
    eprintln!(
        "{} names of this machine are checked{}",
        names.len(),
        if names.is_empty() {
            "; NOT CHECKED: this machine gives no name of its user or computer"
        } else {
            ""
        }
    );
    let below_temp = BelowTemp::new(&format!("entry-{WORD}"));
    let base = fs::canonicalize(&below_temp.0).expect("base");
    let old = base.join(format!("old-{WORD}"));
    fs::create_dir_all(&old).expect("old");
    // What a damaged file quotes: a folder next to the one it lies in (each file lies in a
    // folder `q<number>` of the old folder), the home folder, the folders for temporary
    // files and for the data of programs, and the names.
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .expect("a home folder");
    let mut quoted = vec![
        old.join("in")
            .join("the")
            .join("folder")
            .display()
            .to_string(),
        home.join("Dokumente").display().to_string(),
        std::env::temp_dir().join("x").display().to_string(),
    ];
    for variable in ["LOCALAPPDATA", "APPDATA"] {
        if let Some(folder) = std::env::var_os(variable) {
            quoted.push(PathBuf::from(folder).join("y").display().to_string());
        }
    }
    for name in &names {
        quoted.push(format!("owned by {name} on this machine"));
    }
    // The entry points given a path know the folder they read from and the folders above
    // it: their names must not be shown either.
    let mut with_folder = machine.clone();
    with_folder.extend(
        forms(&old.display().to_string())
            .into_iter()
            .map(|text| Private {
                what: "old folder".to_owned(),
                text,
                word: false,
            }),
    );
    with_folder.push(Private {
        what: "word of the old folder".to_owned(),
        text: WORD.to_owned(),
        word: false,
    });
    let limits = limits();
    let mut findings = Findings::default();
    let mut kinds = 0;
    for (number, quote) in quoted.iter().enumerate() {
        for (name, bytes) in damaged_files(quote) {
            kinds += 1;
            let relative = format!("q{number}/{name}");
            let path = put(&old, &relative, &bytes);
            findings.result(
                "detect",
                &relative,
                detect(&path, &limits),
                // Of the catalog only the name of the format: its other texts are fixed ones
                // of the importer and may hold a word that is a name on some machine, such as
                // `runner`, the user on many machines that run tests.
                |detection| {
                    let format = detection.format_id();
                    format!("{format:?} {:?} {:?}", detection.handling, detection.damage)
                },
                &with_folder,
            );
            findings.result(
                "read_json",
                &relative,
                read_json(&path, &limits),
                |_| String::new(),
                &with_folder,
            );
            without_a_path(&mut findings, &relative, &bytes, &limits, &machine);
        }
    }
    // The survey and the migration of the whole folder.
    findings.result(
        "survey",
        "the old folder",
        survey(&old, &limits),
        |survey| serde_json::to_string(survey).expect("json"),
        &with_folder,
    );
    let away = base.join(format!("away-{WORD}"));
    put(&away, "secret.json", b"{}");
    // Never skipped: making the link needs no special right.
    folder_link(&old.join("link"), &away).expect(
        "a folder link needs no special right: a junction on Windows, a symbolic link elsewhere",
    );
    let new = base.join(format!("new-{WORD}"));
    fs::create_dir_all(&new).expect("new");
    let mut small = limits;
    small.max_summary_bytes = 2_048;
    small.max_file_bytes = 120;
    match migrate(&old, &new, &options(), &small) {
        Ok(migration) => {
            findings.problems("migrate", &migration);
            findings.check(
                "migrate",
                "the old folder",
                &serde_json::to_string(&migration).expect("json"),
                &with_folder,
            );
            let mut files = Vec::new();
            written(&new, "", &mut files);
            for (path, bytes) in files {
                findings.check(
                    "migrate",
                    &format!("the written file {path}"),
                    &String::from_utf8_lossy(&bytes),
                    &with_folder,
                );
            }
        }
        Err(error) => panic!("the migration failed: {error}"),
    }
    // Files that the survey takes for whole ones from their first bytes and that break
    // only when the migration reads them whole: JSON with a key twice, a safetensors
    // header with a key twice, each key quoting a place.
    let late = base.join(format!("late-{WORD}"));
    let pad = "x".repeat(400);
    for (number, quote) in quoted.iter().enumerate() {
        let key = serde_json::to_string(quote).expect("json");
        put(
            &late,
            &format!("q{number}/late.json"),
            format!(
                "{{\"schema\": \"easylabs-graph-sgd-recipe-v1\", \"pad\": \"{pad}\", {key}: 1, {key}: 2}}"
            )
            .as_bytes(),
        );
        put(
            &late,
            &format!("q{number}/late.safetensors"),
            &safetensors(
                &format!(
                    "{{\"pad\": {{\"dtype\": \"U8\", \"shape\": [400], \"data_offsets\": [0, 400]}}, \"__metadata__\": {{\"p\": \"{pad}\"}}, {key}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 4]}}, {key}: {{\"dtype\": \"F32\", \"shape\": [1], \"data_offsets\": [0, 4]}}}}"
                ),
                400,
            ),
        );
    }
    let late_new = base.join(format!("late-new-{WORD}"));
    fs::create_dir_all(&late_new).expect("new");
    let mut probing = limits;
    probing.max_probe_bytes = 256;
    let mut late_private = machine.clone();
    late_private.extend(
        forms(&late.display().to_string())
            .into_iter()
            .map(|text| Private {
                what: "old folder".to_owned(),
                text,
                word: false,
            }),
    );
    late_private.push(Private {
        what: "word of the old folder".to_owned(),
        text: WORD.to_owned(),
        word: false,
    });
    match migrate(&late, &late_new, &options(), &probing) {
        Ok(migration) => {
            findings.problems("migrate", &migration);
            findings.check(
                "migrate",
                "files that break when read whole",
                &serde_json::to_string(&migration).expect("json"),
                &late_private,
            );
            let mut files = Vec::new();
            written(&late_new, "", &mut files);
            for (path, bytes) in files {
                findings.check(
                    "migrate",
                    &format!("the written file {path}"),
                    &String::from_utf8_lossy(&bytes),
                    &late_private,
                );
            }
        }
        Err(error) => panic!("the migration failed: {error}"),
    }
    // Every other kind of error, each on the entry points that can give it.
    let missing = old.join("missing.json");
    findings.result(
        "detect",
        "a missing file",
        detect(&missing, &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "read_json",
        "a missing file",
        read_json(&missing, &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "survey",
        "a missing folder",
        survey(&old.join("missing"), &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "migrate",
        "a missing old folder",
        migrate(&old.join("missing"), &new, &options(), &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "migrate",
        "a missing new folder",
        migrate(&old, &old.join("missing"), &options(), &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "migration_state",
        "a missing folder",
        migration_state(&old.join("missing")),
        |state| format!("{state:?}"),
        &with_folder,
    );
    let big = put(
        &old,
        "big/big.json",
        format!("{{\"x\": {}}}", "1".repeat(400)).as_bytes(),
    );
    let mut tiny = limits;
    tiny.max_file_bytes = 64;
    tiny.max_weight_bytes = 8;
    findings.result(
        "read_json",
        "a file past its bound",
        read_json(&big, &tiny),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "import_safetensors",
        "bytes past their bound",
        import_safetensors(&safetensors("{}", 64), &tiny),
        |import| format!("{:?}", import.report),
        &machine,
    );
    let link = old.join("link");
    findings.result(
        "detect",
        "a link",
        detect(&link, &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "read_json",
        "a link",
        read_json(&link, &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "survey",
        "a link",
        survey(&link, &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "migrate",
        "folders inside each other",
        migrate(&old, &old.join("q0"), &options(), &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "migrate",
        "a finished migration",
        migrate(&old, &new, &options(), &limits),
        |_| String::new(),
        &with_folder,
    );
    // A journal that cannot be read is none of a migration, and nothing is rolled back.
    let broken = base.join(format!("journal-{WORD}"));
    put(&broken, "legacy-import/journal.jsonl", b"garbage\n");
    findings.result(
        "migrate",
        "a journal that cannot be read",
        migrate(&old, &broken, &options(), &limits),
        |_| String::new(),
        &with_folder,
    );
    findings.result(
        "check_only_ours",
        "a journal that is none",
        check_only_ours(&broken, &limits),
        |()| String::new(),
        &with_folder,
    );
    // Another migration holds the lock.
    let busy = base.join(format!("busy-{WORD}"));
    let lock = put(&busy, "legacy-import/lock", b"");
    let held = fs::OpenOptions::new()
        .write(true)
        .open(&lock)
        .expect("lock");
    held.try_lock().expect("the lock");
    findings.result(
        "migrate",
        "a migration that is running",
        migrate(&old, &busy, &options(), &limits),
        |_| String::new(),
        &with_folder,
    );
    // Whoever asks before a migration hears of the same.
    for (case, folder, code) in [
        ("a finished migration", &new, "EL-LEGACY-011"),
        ("a migration that is running", &busy, "EL-LEGACY-015"),
        ("a journal that is none", &broken, "EL-LEGACY-018"),
        ("a file", &lock, "EL-LEGACY-001"),
    ] {
        let checked = check_new_folder(folder, &limits);
        assert_eq!(
            checked.as_ref().err().map(|error| error.code()),
            Some(code),
            "{case}"
        );
        findings.result(
            "check_new_folder",
            case,
            checked,
            |state| format!("{state:?}"),
            &with_folder,
        );
    }
    drop(held);
    // A file that cannot get its name, for another reason than a full drive.
    let refusing = FileSystem {
        link: Box::new(|_, _| Err(io::Error::other("refused on purpose"))),
        ..FileSystem::default()
    };
    let refused = base.join(format!("refused-{WORD}"));
    fs::create_dir_all(&refused).expect("new");
    findings.result(
        "migrate",
        "a file that cannot get its name",
        on_this_thread(refusing, || migrate(&old, &refused, &options(), &limits)),
        |_| String::new(),
        &with_folder,
    );
    // Recipes that name a file the migration did not write: the data, which the old folder does
    // not hold, and the graph, whose name another program took while the migration ran.
    let job_old = base.join(format!("job-old-{WORD}"));
    put(&job_old, "job.json", &sample_bytes("job/job.json"));
    let job_new = base.join(format!("job-new-{WORD}"));
    let taken = base.join(format!("job-taken-{WORD}"));
    for folder in [&job_new, &taken] {
        fs::create_dir_all(folder).expect("new");
    }
    let no_data = migrate(&job_old, &job_new, &options(), &limits);
    let no_graph = migrate_while(&job_old, &taken, &options(), &limits, Stage::Copy, || {
        put(&taken, "graphs/job.json", b"existing graph");
    });
    for (entry, case, migration) in [
        ("migrate", "a recipe without its data", no_data),
        ("migrate_watched", "a recipe without its graph", no_graph),
    ] {
        let migration = migration.unwrap_or_else(|error| panic!("{case}: {error}"));
        findings.problems(entry, &migration);
        let shown = serde_json::to_string(&migration).expect("json");
        findings.check(entry, case, &shown, &with_folder);
    }
    let mut few = limits;
    few.max_folder_entries = 1;
    let mut none = limits;
    none.max_folder_entries = 0;
    findings.result(
        "survey",
        "a folder past its bound",
        survey(&old, &few),
        |_| String::new(),
        &with_folder,
    );
    // Whether a folder is an old project, and whether a new one may be made beside it.
    for (case, folder, bounds) in [
        ("a missing folder", &old.join("missing"), &limits),
        ("a link", &link, &limits),
        ("a folder past its bound", &away, &none),
    ] {
        findings.result(
            "recognize",
            case,
            recognize(folder, bounds),
            |found| format!("{found:?}"),
            &with_folder,
        );
    }
    for (case, from, to) in [
        ("a missing old folder", &old.join("missing"), &new),
        ("folders inside each other", &old, &old.join("missing/new")),
    ] {
        findings.result(
            "check_apart",
            case,
            check_apart(from, to),
            |_| String::new(),
            &with_folder,
        );
    }
    // A survey and a migration that are stopped, and a full drive.
    let mut stop = |_: Progress| ControlFlow::Break(());
    findings.result(
        "survey_watched",
        "a survey that is stopped",
        survey_watched(&old, &limits, &mut stop),
        |_| String::new(),
        &with_folder,
    );
    let stopped = base.join(format!("stopped-{WORD}"));
    fs::create_dir_all(&stopped).expect("new");
    findings.result(
        "migrate_watched",
        "a migration that is stopped",
        migrate_watched(&old, &stopped, &options(), &limits, &mut stop),
        |_| String::new(),
        &with_folder,
    );
    let full = FileSystem {
        link: Box::new(|_, _| Err(io::ErrorKind::StorageFull.into())),
        ..FileSystem::default()
    };
    let mut go_on = |_: Progress| ControlFlow::Continue(());
    findings.result(
        "migrate_watched",
        "a full drive",
        on_this_thread(full, || {
            migrate_watched(&old, &stopped, &options(), &limits, &mut go_on)
        }),
        |_| String::new(),
        &with_folder,
    );
    // The errors of the imports of values: a graph the graph importer refuses, a changed
    // checkpoint, a text job whose data is changed or missing.
    for quote in &quoted {
        let mut graph = sample("algorithmen/Graph_A.json");
        graph["layers"][5]["options"] = json!({"expression": {"nested": quote}});
        findings.result(
            "import_graph",
            "a graph the graph importer refuses",
            import_graph(&graph, &limits),
            |import| format!("{:?}", import.report),
            &machine,
        );
    }
    let mut checkpoint = sample("worker-output/pre-checkpoint.json");
    checkpoint["payload"]["weights"][3] = json!(0);
    findings.result(
        "import_weights",
        "a changed checkpoint",
        import_weights(&checkpoint, &limits),
        |import| format!("{:?}", import.report),
        &machine,
    );
    let job = sample("job/job.json");
    let mut found: BTreeMap<String, FileFacts> = ["train.txt", "sft.jsonl", "eval.jsonl"]
        .into_iter()
        .map(|name| {
            (
                name.to_owned(),
                facts_of(&sample_bytes(&format!("job/{name}"))),
            )
        })
        .collect();
    found.insert("sft.jsonl".to_owned(), facts_of(b"changed"));
    findings.result(
        "dataset_from_text_job",
        "changed data",
        dataset_from_text_job(&job, "job", "data/job", &found),
        |import| format!("{:?}", import.report),
        &machine,
    );
    found.remove("train.txt");
    findings.result(
        "dataset_from_text_job",
        "missing data",
        dataset_from_text_job(&job, "job", "data/job", &found),
        |import| format!("{:?}", import.report),
        &machine,
    );

    let mut missing_codes = Vec::new();
    for (entry, codes) in EXPECTED {
        let seen = findings.codes.get(entry).cloned().unwrap_or_default();
        for code in codes {
            if !seen.contains(*code) {
                missing_codes.push(format!("{entry} never gave {code}"));
            }
        }
    }
    let every: BTreeSet<&String> = findings.codes.values().flatten().collect();
    eprintln!(
        "{kinds} damaged files of {} kinds, {} calls; codes by entry point:",
        damaged_files("x").len(),
        findings.calls
    );
    for (entry, codes) in &findings.codes {
        eprintln!("  {entry}: {codes:?}");
    }
    if every.len() != 18 {
        missing_codes.push(format!(
            "only {} kinds of error brought about: {every:?}",
            every.len()
        ));
    }
    assert!(
        findings.leaks.is_empty() && missing_codes.is_empty(),
        "{} leaks, {} kinds of error not brought about:\n{}\n{}",
        findings.leaks.len(),
        missing_codes.len(),
        missing_codes.join("\n"),
        findings.leaks.join("\n")
    );
}
