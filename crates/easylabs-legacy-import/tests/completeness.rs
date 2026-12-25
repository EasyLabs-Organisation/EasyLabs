//! The loss report of every format that EasyLabs carries is complete: each field of a
//! sample, nested ones included, is either listed as lost or reaches what the migration
//! makes, and a field the format never had is listed as lost or the file is refused.
//!
//! The test changes one field at a time and migrates the folder again. A field that is
//! not listed as lost (by itself or by a field around it) has to change a carried file, a
//! listed loss or a problem; otherwise it was dropped without a word. The values that the
//! report lists as assumed or carried elsewhere do not count, as they only show the field.
//! Then a field the format does not know is put into every object, one at a time.

#[path = "completeness/cases.rs"]
mod cases;
mod common;

use cases::{Case, case, cases, sha};
use common::{limits, put, sample, scratch};
use easylabs_legacy_import::{FileOutcome, MigrationOptions, migrate};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const UNKNOWN: &str = "zz_unknown_field";

/// The place of the key `key` inside `parent`, in the notation of the reports.
fn key_place(parent: &str, key: &str) -> String {
    let plain = !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
    match (plain, parent.is_empty()) {
        (true, true) => key.to_owned(),
        (true, false) => format!("{parent}.{key}"),
        (false, _) => format!("{parent}[{}]", Value::from(key)),
    }
}

/// One step from the whole value to a part of it.
#[derive(Clone)]
enum Step {
    Key(String),
    Item(usize),
}

/// Every place of `value`: its leaves (with the steps to them and their name in the
/// reports) and its objects. Of a list of more than eight plain values only the first and
/// the last item are taken, as the others are read the same way.
fn places(value: &Value, steps: &mut Vec<Step>, name: &str, out: &mut Places) {
    match value {
        Value::Object(map) => {
            out.objects.push((steps.clone(), name.to_owned()));
            if map.is_empty() {
                out.leaves.push((steps.clone(), name.to_owned()));
            }
            for (key, inner) in map {
                steps.push(Step::Key(key.clone()));
                places(inner, steps, &key_place(name, key), out);
                steps.pop();
            }
        }
        Value::Array(items) => {
            if items.is_empty() {
                out.leaves.push((steps.clone(), name.to_owned()));
            }
            let plain = items
                .iter()
                .all(|item| !item.is_object() && !item.is_array());
            let chosen: Vec<usize> = if plain && items.len() > 8 {
                vec![0, items.len() - 1]
            } else {
                (0..items.len()).collect()
            };
            for index in chosen {
                steps.push(Step::Item(index));
                places(&items[index], steps, &format!("{name}[{index}]"), out);
                steps.pop();
            }
        }
        _ => out.leaves.push((steps.clone(), name.to_owned())),
    }
}

#[derive(Default)]
struct Places {
    leaves: Vec<(Vec<Step>, String)>,
    objects: Vec<(Vec<Step>, String)>,
}

fn at<'a>(value: &'a mut Value, steps: &[Step]) -> &'a mut Value {
    steps.iter().fold(value, |inner, step| match step {
        Step::Key(key) => &mut inner[key.as_str()],
        Step::Item(index) => &mut inner[*index],
    })
}

/// A different value of the same kind where there is one: a number one larger, a text with
/// its last character changed (a hex digit stays a hex digit), the other switch.
fn changed(value: &Value) -> Value {
    match value {
        Value::Bool(switch) => json!(!switch),
        Value::Number(number) => match (number.as_u64(), number.as_i64(), number.as_f64()) {
            (Some(whole), _, _) => json!(whole + 1),
            (_, Some(whole), _) => json!(whole - 1),
            (_, _, Some(real)) => json!(real * 2.0 + 1.0),
            _ => json!(0),
        },
        Value::String(text) => {
            let mut text = text.clone();
            let swap = match text.pop() {
                Some('f') => 'e',
                Some(last) if last.is_ascii_hexdigit() && last != '9' => (last as u8 + 1) as char,
                Some('9') => '8',
                Some(last) => {
                    text.push(last);
                    'x'
                }
                None => 'x',
            };
            text.push(swap);
            Value::String(text)
        }
        Value::Null => json!(0),
        Value::Array(_) => json!([0]),
        Value::Object(_) => json!({ UNKNOWN: 0 }),
    }
}

/// Whether the report field `field` names `place` or a field around it; `[*]` stands for
/// every item of a list, and `(file)` for the whole file.
fn covers(field: &str, place: &str) -> bool {
    if field == "(file)" {
        return true;
    }
    let (mut field, mut place) = (field, place);
    loop {
        if let Some(rest) = field.strip_prefix("[*]") {
            let Some(open) = place.strip_prefix('[') else {
                return false;
            };
            let digits = open.bytes().take_while(u8::is_ascii_digit).count();
            let Some(after) = open[digits..].strip_prefix(']').filter(|_| digits > 0) else {
                return false;
            };
            (field, place) = (rest, after);
            continue;
        }
        match (field.chars().next(), place.chars().next()) {
            (None, None) => return true,
            (None, Some('.' | '[')) => return true,
            (Some(a), Some(b)) if a == b => {
                field = &field[a.len_utf8()..];
                place = &place[b.len_utf8()..];
            }
            _ => return false,
        }
    }
}

/// What a migration made of the folder, without the copies, the summaries, the journal
/// (which names the checksum of every copy) and the values the reports only show.
#[derive(Debug, PartialEq)]
struct Made {
    files: BTreeMap<String, Vec<u8>>,
    outcomes: Vec<String>,
}

fn walk(root: &Path, folder: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(folder).expect("folder") {
        let path = entry.expect("entry").path();
        let relative = path
            .strip_prefix(root)
            .expect("inside")
            .to_string_lossy()
            .replace('\\', "/");
        if [
            "legacy-import/original",
            "legacy-import/summaries",
            "legacy-import/report.json",
            "legacy-import/journal.jsonl",
        ]
        .iter()
        .any(|left_out| relative.starts_with(left_out))
        {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, out);
        } else {
            out.insert(relative, fs::read(&path).expect("file"));
        }
    }
}

fn shown(outcome: &FileOutcome) -> String {
    let mut outcome = outcome.clone();
    for report in &mut outcome.reports {
        for item in report.assumed.iter_mut().chain(&mut report.elsewhere) {
            item.value.clear();
        }
    }
    outcome
        .problems
        .iter_mut()
        .for_each(|problem| problem.message.clear());
    format!(
        "{:?} {:?} {:?} {:?}",
        outcome.format, outcome.made, outcome.reports, outcome.problems
    )
}

/// Migrates the folder of `case` with its subject replaced by `subject`.
fn run(case: &Case, subject: &Value, place: &Path) -> (Made, FileOutcome) {
    run_bytes(
        case,
        &serde_json::to_vec_pretty(subject).expect("json"),
        place,
    )
}

/// Migrates the folder of `case` with its subject written as `subject`.
fn run_bytes(case: &Case, subject: &[u8], place: &Path) -> (Made, FileOutcome) {
    if place.exists() {
        fs::remove_dir_all(place).expect("old run");
    }
    let (old, new) = (place.join("old"), place.join("new"));
    fs::create_dir_all(&new).expect("new");
    let folder = Path::new(case.subject).parent().unwrap_or(Path::new(""));
    put(&old, case.subject, subject);
    for (name, bytes) in &case.beside {
        let relative = if name.contains('/') {
            PathBuf::from(name)
        } else {
            folder.join(name)
        };
        put(&old, &relative.to_string_lossy(), bytes);
    }
    let options = MigrationOptions {
        name: "completeness".to_owned(),
        logical_processors: Some(8),
    };
    let migration = migrate(&old, &new, &options, &limits()).expect("migration");
    let mut files = BTreeMap::new();
    walk(&new, &new, &mut files);
    let outcome = migration
        .files
        .iter()
        .find(|outcome| outcome.path == case.subject)
        .expect("the subject")
        .clone();
    let outcomes = migration.files.iter().map(shown).collect();
    (Made { files, outcomes }, outcome)
}

/// `value` with the step `steps` changed by `change`; a sealed payload is sealed again, so
/// that the change and not the seal decides.
fn mutate(value: &Value, steps: &[Step], change: impl FnOnce(&mut Value)) -> Value {
    let mut copy = value.clone();
    change(at(&mut copy, steps));
    let resealed = matches!(steps.first(), Some(Step::Key(key)) if key == "payload")
        && copy.get("payload_sha256").is_some();
    if resealed {
        let bytes = serde_json::to_vec(&copy["payload"]).expect("payload");
        copy["payload_sha256"] = json!(sha(&bytes));
    }
    copy
}

// The cases are walked in three parts, which the test harness runs side by side, each in
// a folder of its own. Together they walk every case.

/// How many parts the cases are walked in.
const PARTS: usize = 3;

#[test]
fn every_field_of_every_carried_format_is_carried_or_listed_as_lost_part_1_of_3() {
    walk_part(0);
}

#[test]
fn every_field_of_every_carried_format_is_carried_or_listed_as_lost_part_2_of_3() {
    walk_part(1);
}

#[test]
fn every_field_of_every_carried_format_is_carried_or_listed_as_lost_part_3_of_3() {
    walk_part(2);
}

/// Every case whose position leaves `part` when divided by [`PARTS`]: each field is carried
/// or listed as lost.
fn walk_part(part: usize) {
    let root = scratch(&format!("completeness-{part}"));
    let mut silent = Vec::new();
    let mut walked = 0;
    for (_, case) in cases()
        .into_iter()
        .enumerate()
        .filter(|(position, _)| position % PARTS == part)
    {
        let place = root.join("run");
        let (base, outcome) = run(&case, &case.value, &place);
        let compact = serde_json::to_vec(&case.value).expect("json");
        assert_eq!(
            run_bytes(&case, &compact, &place).0,
            base,
            "{}: what is made does not depend on how the file is laid out, so a change that changes it is a change of a value",
            case.name
        );
        assert!(
            outcome
                .problems
                .iter()
                .all(|problem| problem.code == "EL-LEGACY-014")
                && outcome
                    .made
                    .iter()
                    .any(|path| !path.starts_with("legacy-import/summaries/")),
            "{}: the sample itself is carried (a receipt names data it does not hold, so its recipes are left out with EL-LEGACY-014): {outcome:?}",
            case.name
        );
        let lost: Vec<String> = outcome
            .reports
            .iter()
            .flat_map(|report| report.lost.iter().map(|item| item.field.clone()))
            .collect();
        let mut found = Places::default();
        places(&case.value, &mut Vec::new(), "", &mut found);
        for (steps, name) in &found.leaves {
            walked += 1;
            if lost.iter().any(|field| covers(field, name)) {
                continue;
            }
            let value = mutate(&case.value, steps, |leaf| *leaf = changed(leaf));
            let (made, _) = run(&case, &value, &place);
            if made == base {
                silent.push(format!("{}: {name} changes nothing", case.name));
            }
        }
        for (steps, name) in &found.objects {
            walked += 1;
            let value = mutate(&case.value, steps, |object| {
                if let Some(map) = object.as_object_mut() {
                    map.insert(UNKNOWN.to_owned(), json!(1));
                }
            });
            let field = key_place(name, UNKNOWN);
            let (made, changed) = run(&case, &value, &place);
            let listed = changed
                .reports
                .iter()
                .flat_map(|report| &report.lost)
                .any(|item| covers(&item.field, &field));
            // A file that no longer has the fields of its format is not taken for it: the
            // survey lists it as of no known format, and only its copy is made.
            let unrecognised = changed.format.is_none();
            if !listed && changed.problems.is_empty() && !unrecognised && made == base {
                silent.push(format!(
                    "{}: an unknown field {field} is dropped",
                    case.name
                ));
            }
        }
    }
    println!("part {}: {walked} places walked", part + 1);
    // The whole walk went through more than 300 places; each part through a third of them.
    assert!(walked > 100, "only {walked} places were walked");
    assert!(
        silent.is_empty(),
        "dropped without a word:\n{}",
        silent.join("\n")
    );
}

#[test]
fn a_sealed_file_without_its_payload_is_not_carried() {
    let root = scratch("completeness-seal");
    for subject in ["worker-output/pre-checkpoint.json", "adapt/adapter.json"] {
        let mut value = sample(subject);
        value
            .as_object_mut()
            .map(|map: &mut Map<String, Value>| map.remove("payload"));
        let case = case("sealed", "checkpoint.json", value.clone());
        let (made, outcome) = run(&case, &value, &root.join("run"));
        assert!(outcome.made.is_empty(), "{subject}: {outcome:?}");
        assert!(
            outcome.format.is_none() || !outcome.problems.is_empty(),
            "{subject}: it is not taken for a checkpoint, or a problem says why: {outcome:?}"
        );
        assert!(
            made.files.keys().all(|path| !path.starts_with("weights/")),
            "{subject}: no weights"
        );
    }
}
