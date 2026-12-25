//! Lessons a person writes: read from a folder, strictly, as untrusted input.

mod common;

use common::{TempFolder, lesson, limits};
use easylabs_learn::{Catalog, Origin};

fn refused_codes(report: &easylabs_learn::OwnReport) -> Vec<(String, &'static str)> {
    report
        .refused
        .iter()
        .map(|refused| (refused.file.clone(), refused.error.code()))
        .collect()
}

#[test]
fn own_lessons_are_added_after_the_built_in_ones_and_marked_as_own() {
    let folder = TempFolder::new("own-basic");
    folder.write("b-second.toml", &lesson("own-second", "[\"own-first\"]"));
    folder.write("a-first.toml", &lesson("own-first", "[\"first-model\"]"));
    folder.write("notes.txt", "not a lesson");
    let mut catalog = Catalog::builtin().expect("built in");
    let built_in = catalog.lessons().len();
    let report = catalog.load_own(folder.path(), &limits()).expect("folder");
    assert_eq!(report.added, ["own-first", "own-second"]);
    assert!(report.refused.is_empty(), "{:?}", report.refused);
    assert_eq!(catalog.lessons().len(), built_in + 2);
    let own = catalog.lesson("own-first").expect("added");
    assert_eq!(own.origin, Origin::Own);
    assert_eq!(
        catalog.lesson("first-model").expect("built in").origin,
        Origin::BuiltIn
    );
    assert_eq!(catalog.lessons()[built_in].id, "own-first");
}

#[test]
fn an_own_lesson_cannot_replace_a_built_in_one() {
    let folder = TempFolder::new("own-shadow");
    folder.write("mine.toml", &lesson("first-model", "[]"));
    let mut catalog = Catalog::builtin().expect("built in");
    let before = catalog
        .lesson("first-model")
        .expect("built in")
        .title
        .clone();
    let report = catalog.load_own(folder.path(), &limits()).expect("folder");
    assert!(report.added.is_empty());
    assert_eq!(
        refused_codes(&report),
        [("mine.toml".to_owned(), "EL-LEARN-014")]
    );
    let after = catalog.lesson("first-model").expect("still there");
    assert_eq!(after.title, before);
    assert_eq!(after.origin, Origin::BuiltIn);
}

#[test]
fn a_broken_file_is_refused_on_its_own_and_the_others_are_read() {
    let folder = TempFolder::new("own-broken");
    folder.write("a.toml", &lesson("own-a", "[]"));
    folder.write("b.toml", "schema_version = 1\nid = ");
    folder.write(
        "c.toml",
        &lesson("own-c", "[]").replace("de = \"Ziel.\"\n", ""),
    );
    folder.write("d.toml", &lesson("own-a", "[]"));
    folder.write(
        "e.toml",
        &[0xff_u8, 0xfe, 0x00, 0x41]
            .iter()
            .map(|b| *b as char)
            .collect::<String>(),
    );
    std::fs::write(folder.join("f.toml"), [0xff_u8, 0xfe, 0x00, 0x41]).expect("write bytes");
    let mut catalog = Catalog::builtin().expect("built in");
    let report = catalog.load_own(folder.path(), &limits()).expect("folder");
    assert_eq!(report.added, ["own-a"]);
    let codes = refused_codes(&report);
    let names: Vec<&str> = codes.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["b.toml", "c.toml", "d.toml", "e.toml", "f.toml"]);
    assert_eq!(codes[0].1, "EL-LEARN-001");
    assert_eq!(codes[1].1, "EL-LEARN-004");
    assert_eq!(codes[2].1, "EL-LEARN-007");
    assert_eq!(codes[4].1, "EL-LEARN-012", "bytes that are not UTF-8");
}

#[test]
fn own_lessons_that_need_a_refused_or_circular_lesson_are_refused() {
    let folder = TempFolder::new("own-needs");
    folder.write("a.toml", &lesson("own-a", "[\"own-b\"]"));
    folder.write("b.toml", &lesson("own-b", "[\"own-a\"]"));
    folder.write("c.toml", &lesson("own-c", "[\"own-missing\"]"));
    folder.write("d.toml", &lesson("own-d", "[\"own-c\"]"));
    folder.write("e.toml", &lesson("own-e", "[\"own-f\"]"));
    folder.write("f.toml", &lesson("own-f", "[]"));
    let mut catalog = Catalog::builtin().expect("built in");
    let report = catalog.load_own(folder.path(), &limits()).expect("folder");
    assert_eq!(
        report.added,
        ["own-e", "own-f"],
        "the order of the files does not matter"
    );
    let codes = refused_codes(&report);
    assert_eq!(
        codes,
        [
            ("a.toml".to_owned(), "EL-LEARN-009"),
            ("b.toml".to_owned(), "EL-LEARN-009"),
            ("c.toml".to_owned(), "EL-LEARN-008"),
            ("d.toml".to_owned(), "EL-LEARN-008"),
        ]
    );
    let ids: Vec<&str> = catalog
        .lessons()
        .iter()
        .map(|lesson| lesson.id.as_str())
        .collect();
    let own_e = ids.iter().position(|id| *id == "own-e").expect("e");
    let own_f = ids.iter().position(|id| *id == "own-f").expect("f");
    assert!(
        own_e < own_f,
        "own lessons keep the order of their file names"
    );
}

#[test]
fn the_limits_of_the_caller_apply_to_the_folder_and_to_each_file() {
    let folder = TempFolder::new("own-limits");
    for index in 0..3 {
        folder.write(
            &format!("{index}.toml"),
            &lesson(&format!("own-{index}"), "[]"),
        );
    }
    let mut small = limits();
    small.max_files = 2;
    let mut catalog = Catalog::builtin().expect("built in");
    let error = catalog
        .load_own(folder.path(), &small)
        .expect_err("three files, two allowed");
    assert_eq!(error.code(), "EL-LEARN-013");
    assert_eq!(
        catalog.lessons().len(),
        Catalog::builtin().expect("built in").lessons().len(),
        "nothing was added"
    );

    let big = format!("{}\n# {}\n", lesson("own-big", "[]"), "x".repeat(400));
    folder.write("3.toml", &big);
    let mut small = limits();
    small.max_file_bytes = u64::try_from(big.len()).expect("fits") - 1;
    let report = catalog.load_own(folder.path(), &small).expect("folder");
    assert_eq!(report.added, ["own-0", "own-1", "own-2"]);
    assert_eq!(
        refused_codes(&report),
        [("3.toml".to_owned(), "EL-LEARN-011")]
    );
}

#[test]
fn a_missing_folder_has_no_lessons_and_a_file_is_not_a_folder() {
    let folder = TempFolder::new("own-missing");
    let mut catalog = Catalog::builtin().expect("built in");
    let file = folder.write("file.toml", "x");
    for missing in ["not-there", "not-there/below", "file.toml/below"] {
        let report = catalog
            .load_own(&folder.join(missing), &limits())
            .expect("no folder, no lessons");
        assert!(report.added.is_empty() && report.refused.is_empty());
    }
    assert_eq!(
        catalog
            .load_own(&file, &limits())
            .expect_err("a file")
            .code(),
        "EL-LEARN-012"
    );
}

#[test]
fn loading_the_folder_twice_does_not_add_the_lessons_twice() {
    let folder = TempFolder::new("own-twice");
    folder.write("a.toml", &lesson("own-a", "[]"));
    let mut catalog = Catalog::builtin().expect("built in");
    catalog.load_own(folder.path(), &limits()).expect("first");
    folder.write("b.toml", &lesson("own-b", "[]"));
    let report = catalog.load_own(folder.path(), &limits()).expect("second");
    assert_eq!(report.added, ["own-a", "own-b"]);
    let count = catalog
        .lessons()
        .iter()
        .filter(|lesson| lesson.id == "own-a")
        .count();
    assert_eq!(count, 1, "own lessons are replaced as a whole");
}

#[test]
fn mangled_files_never_crash_the_reader() {
    // A small deterministic generator, so that the test needs no extra crate.
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let source = lesson("own-fuzz", "[]");
    let bytes = source.as_bytes();
    for _ in 0..400 {
        let mut mangled = bytes.to_vec();
        let changes = 1 + (next() % 8) as usize;
        for _ in 0..changes {
            let at = (next() % mangled.len() as u64) as usize;
            match next() % 3 {
                0 => mangled[at] = (next() % 128) as u8,
                1 => {
                    mangled.remove(at);
                }
                _ => mangled.insert(at, b"[]{}\"=\n,."[(next() % 9) as usize]),
            }
        }
        let text = String::from_utf8_lossy(&mangled);
        let _ = easylabs_learn::read_lesson("fuzz.toml", &text, &limits());
    }
    let deep = format!(
        "schema_version = 1\nid = {}1{}",
        "[".repeat(5000),
        "]".repeat(5000)
    );
    let result = easylabs_learn::read_lesson("deep.toml", &deep, &limits());
    assert!(result.is_err());
}
