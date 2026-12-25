//! Reading and checking a catalog, and the catalog the program ships.

mod common;

use common::{bytes_of, catalog, entry, limits};
use easylabs_components::{
    Availability, CATALOG_SCHEMA_VERSION, Catalog, CatalogError, CatalogLimits, Category, GpuVendor,
};
use easylabs_ir::Language;
use serde_json::{Value, json};

fn read(document: &Value) -> Result<Catalog, CatalogError> {
    Catalog::from_json(&bytes_of(document), &limits())
}

fn two_entries() -> Value {
    catalog(
        3,
        vec![
            entry("models.tiny", "1.0.0", &[("model.bin", b"weights")], &[]),
            entry(
                "data.sample",
                "2.1.0",
                &[("train.txt", b"text"), ("split/valid.txt", b"more")],
                &["models.tiny"],
            ),
        ],
    )
}

#[test]
fn a_valid_catalog_is_read_with_all_its_parts() {
    let catalog = read(&two_entries()).unwrap();
    assert_eq!(catalog.revision(), 3);
    assert_eq!(catalog.entries().len(), 2);
    let data = catalog.entry("data.sample").unwrap();
    assert_eq!(data.version, "2.1.0");
    assert_eq!(data.category, Category::Models);
    assert_eq!(data.availability, Availability::Published);
    assert_eq!(data.files.len(), 2);
    assert_eq!(data.total_bytes(), 8);
    assert_eq!(data.depends_on, ["models.tiny"]);
    assert_eq!(data.title.get(Language::De), "Titel von data.sample");
    assert_eq!(data.title.get(Language::En), "Title of data.sample");
    assert!(catalog.entry("missing").is_none());
}

#[test]
fn writing_and_reading_again_keeps_the_catalog() {
    let first = read(&two_entries()).unwrap();
    let bytes = first.to_json().unwrap();
    let second = Catalog::from_json(&bytes, &limits()).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.fingerprint(), second.fingerprint());
}

#[test]
fn an_unknown_field_is_refused_everywhere() {
    let mut top = two_entries();
    top["signature"] = json!("x");
    let mut in_entry = two_entries();
    in_entry["entries"][0]["homepage"] = json!("x");
    let mut in_file = two_entries();
    in_file["entries"][0]["files"][0]["mode"] = json!(7);
    let mut in_requirements = two_entries();
    in_requirements["entries"][0]["requirements"]["cuda"] = json!(12);
    for document in [top, in_entry, in_file, in_requirements] {
        let error = read(&document).unwrap_err();
        assert_eq!(error.code(), "EL-COMP-004", "{error}");
        assert!(error.to_string().contains("unknown field"), "{error}");
    }
}

#[test]
fn a_key_written_twice_is_refused() {
    let text = String::from_utf8(bytes_of(&two_entries())).unwrap();
    let doubled = text.replacen("\"revision\": 3", "\"revision\": 3, \"revision\": 9", 1);
    assert_ne!(text, doubled);
    let error = Catalog::from_json(doubled.as_bytes(), &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-004", "{error}");
}

#[test]
fn a_structure_written_as_a_list_is_refused() {
    let mut document = two_entries();
    document["entries"][0]["files"][0] = json!(["model.bin", 7, "00"]);
    let error = read(&document).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-004");
    assert!(error.to_string().contains("entries[0].files[0]"), "{error}");
}

#[test]
fn a_duplicate_id_is_refused() {
    let document = catalog(
        1,
        vec![
            entry("models.tiny", "1.0.0", &[("a.bin", b"a")], &[]),
            entry("models.tiny", "2.0.0", &[("b.bin", b"b")], &[]),
        ],
    );
    let error = read(&document).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-008");
    assert_eq!(
        error,
        CatalogError::DuplicateEntry {
            id: "models.tiny".to_owned()
        }
    );
}

#[test]
fn a_dependency_cycle_is_refused_and_named() {
    let document = catalog(
        1,
        vec![
            entry("a.one", "1", &[("a", b"a")], &["a.two"]),
            entry("a.two", "1", &[("a", b"a")], &["a.three"]),
            entry("a.three", "1", &[("a", b"a")], &["a.one"]),
        ],
    );
    let error = read(&document).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-011");
    assert_eq!(
        error,
        CatalogError::DependencyCycle {
            entries: vec![
                "a.one".to_owned(),
                "a.two".to_owned(),
                "a.three".to_owned(),
                "a.one".to_owned()
            ]
        }
    );
    assert!(
        error
            .to_string()
            .contains("a.one -> a.two -> a.three -> a.one"),
        "{error}"
    );
}

#[test]
fn an_entry_that_needs_itself_is_a_cycle() {
    let document = catalog(1, vec![entry("a.one", "1", &[("a", b"a")], &["a.one"])]);
    assert!(matches!(
        read(&document).unwrap_err(),
        CatalogError::DependencyCycle { .. }
    ));
}

#[test]
fn an_unknown_dependency_is_refused() {
    let document = catalog(1, vec![entry("a.one", "1", &[("a", b"a")], &["a.missing"])]);
    let error = read(&document).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-010");
}

#[test]
fn a_dependency_listed_twice_is_refused() {
    let document = catalog(
        1,
        vec![
            entry("a.one", "1", &[("a", b"a")], &[]),
            entry("a.two", "1", &[("a", b"a")], &["a.one", "a.one"]),
        ],
    );
    assert_eq!(read(&document).unwrap_err().code(), "EL-COMP-005");
}

#[test]
fn another_schema_version_is_refused() {
    let mut document = two_entries();
    document["schema_version"] = json!(2);
    let error = read(&document).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-003");
    assert_eq!(
        error,
        CatalogError::UnsupportedSchemaVersion {
            found: 2,
            supported: CATALOG_SCHEMA_VERSION
        }
    );

    let mut missing = two_entries();
    missing.as_object_mut().unwrap().remove("schema_version");
    assert_eq!(read(&missing).unwrap_err().code(), "EL-COMP-004");
}

#[test]
fn bad_json_is_refused() {
    let error = Catalog::from_json(b"{\"schema_version\": 1,", &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-002");
    let mut trailing = bytes_of(&two_entries());
    trailing.extend_from_slice(b" {}");
    assert_eq!(
        Catalog::from_json(&trailing, &limits()).unwrap_err().code(),
        "EL-COMP-002"
    );
}

#[test]
fn the_limits_of_the_caller_apply() {
    let bytes = bytes_of(&two_entries());
    let small = CatalogLimits {
        max_catalog_bytes: 100,
        ..limits()
    };
    assert_eq!(
        Catalog::from_json(&bytes, &small).unwrap_err(),
        CatalogError::TooLarge { limit: 100 }
    );

    let one_entry = CatalogLimits {
        max_entries: 1,
        ..limits()
    };
    let error = Catalog::from_json(&bytes, &one_entry).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-005");
    assert!(error.to_string().contains("entries"), "{error}");

    let tiny_files = CatalogLimits {
        max_file_bytes: 5,
        ..limits()
    };
    let error = Catalog::from_json(&bytes, &tiny_files).unwrap_err();
    assert!(
        error.to_string().contains("entries[0].files[0].bytes"),
        "{error}"
    );

    let few_files = CatalogLimits {
        max_files_per_entry: 1,
        ..limits()
    };
    let error = Catalog::from_json(&bytes, &few_files).unwrap_err();
    assert!(error.to_string().contains("entries[1].files"), "{error}");
}

#[test]
fn availability_and_files_agree() {
    let mut no_files = two_entries();
    no_files["entries"][0]["files"] = json!([]);
    let error = read(&no_files).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-005");
    assert!(error.to_string().contains("entries[0].files"), "{error}");

    let mut announced = two_entries();
    announced["entries"][0]["availability"] = json!("not_yet_available");
    let error = read(&announced).unwrap_err();
    assert!(error.to_string().contains("entries[0].files"), "{error}");

    let mut announced_without_files = two_entries();
    announced_without_files["entries"][0]["availability"] = json!("not_yet_available");
    announced_without_files["entries"][0]["files"] = json!([]);
    announced_without_files["entries"][1]["depends_on"] = json!([]);
    read(&announced_without_files).unwrap();
}

#[test]
fn checksums_texts_and_versions_are_checked() {
    let mut bad_sum = two_entries();
    bad_sum["entries"][0]["files"][0]["sha256"] = json!("ABC");
    let error = read(&bad_sum).unwrap_err();
    assert!(
        error.to_string().contains("entries[0].files[0].sha256"),
        "{error}"
    );

    let mut empty_title = two_entries();
    empty_title["entries"][0]["title"]["de"] = json!("");
    let error = read(&empty_title).unwrap_err();
    assert!(error.to_string().contains("entries[0].title.de"), "{error}");

    let mut control = two_entries();
    control["entries"][0]["source"] = json!("https://a.invalid/\u{7}");
    let error = read(&control).unwrap_err();
    assert!(error.to_string().contains("entries[0].source"), "{error}");

    let mut version = two_entries();
    version["entries"][0]["version"] = json!("../1");
    let error = read(&version).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-007");
    assert!(error.to_string().contains("entries[0].version"), "{error}");

    let mut id = two_entries();
    id["entries"][0]["id"] = json!("..");
    assert_eq!(read(&id).unwrap_err().code(), "EL-COMP-007");
}

#[test]
fn the_built_in_catalog_is_valid_and_honest() {
    let catalog = Catalog::built_in(&limits()).unwrap();
    let ids: Vec<&str> = catalog
        .entries()
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    for expected in [
        "compute.nvidia-cuda",
        "compute.intel-openvino",
        "compute.amd-rocm",
        "compute.google-colab",
        "models.smollm2-135m-instruct",
        "models.qwen2.5-0.5b-instruct",
        "data.sample-stories",
    ] {
        assert!(
            ids.contains(&expected),
            "{expected} is missing from {ids:?}"
        );
    }
    for entry in catalog.entries() {
        // Nothing is published yet, so no entry may claim a file or a checksum.
        assert_eq!(
            entry.availability,
            Availability::NotYetAvailable,
            "{}",
            entry.id
        );
        assert!(entry.files.is_empty(), "{}", entry.id);
        assert!(entry.source.contains(".invalid/"), "{}", entry.id);
    }
    let cuda = catalog.entry("compute.nvidia-cuda").unwrap();
    assert_eq!(cuda.category, Category::Compute);
    assert_eq!(cuda.requirements.gpu_vendor, [GpuVendor::Nvidia]);
    assert_eq!(
        catalog.entry("data.sample-stories").unwrap().category,
        Category::Data
    );
}

/// The German texts speak to the reader with "du", like the rest of the program.
#[test]
fn the_german_texts_of_the_built_in_catalog_say_du() {
    let source: Value =
        serde_json::from_str(include_str!("../catalog/components.json")).expect("valid JSON");
    let mut german = Vec::new();
    collect_german(&source, &mut german);
    assert!(!german.is_empty());
    let formal = ["Ihr", "Ihre", "Ihrem", "Ihren", "Ihrer", "Ihres", "Ihnen"];
    for text in german {
        for word in text.split(|c: char| !c.is_alphabetic()) {
            assert!(!formal.contains(&word), "formal address in: {text}");
        }
    }
}

fn collect_german<'a>(value: &'a Value, into: &mut Vec<&'a str>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                match (key.as_str(), inner) {
                    ("de", Value::String(text)) => into.push(text),
                    _ => collect_german(inner, into),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_german(item, into)),
        _ => {}
    }
}
