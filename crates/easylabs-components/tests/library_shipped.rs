//! The library as it ships and what its messages carry.

mod library_support;

use easylabs_components::{CancelSignal, LibraryCatalog};
use library_support::{
    FakeServer, Reply, catalog, entry, file_url, open, plenty, scratch_folder, shipped_limits,
};
use serde_json::Value;
use std::collections::BTreeMap;

const SHIPPED: &str = include_str!("../catalog/library.json");
/// A list like the one that ships that has models as well.
const WITH_MODELS: &str = include_str!("data/library-with-models.json");

/// Two entries under one license that list different duties: one of the lists is incomplete.
#[test]
fn entries_under_one_license_name_the_same_duties() {
    for text in [SHIPPED, WITH_MODELS] {
        LibraryCatalog::from_json(text.as_bytes(), &shipped_limits()).unwrap();
        let differing = differing_duties(&serde_json::from_str(text).unwrap());
        assert!(differing.is_empty(), "{differing:#?}");
    }
}

/// The entries of `list` that name other duties than the first one under their license.
fn differing_duties(list: &Value) -> Vec<String> {
    let mut duties: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    let mut differing = Vec::new();
    for entry in list["entries"].as_array().unwrap() {
        let id = entry["id"].as_str().unwrap().to_owned();
        let license = entry["license"]["spdx"].as_str().unwrap().to_owned();
        let mut listed: Vec<String> = entry["license"]["obligations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|duty| duty.as_str().unwrap().to_owned())
            .collect();
        listed.sort();
        match duties.get(&license) {
            Some((first, known)) if *known != listed => differing.push(format!(
                "{license}: {first} names {known:?}, {id} names {listed:?}"
            )),
            Some(_) => {}
            None => {
                duties.insert(license, (id, listed));
            }
        }
    }
    differing
}

/// A refused redirect is quoted in the message with the path and query the server sent.
#[test]
fn a_message_about_a_redirect_carries_no_text_of_the_server() {
    let root = scratch_folder("shipped-redirect");
    let list = catalog(1, vec![entry("data.stories", &[("a.txt", b"text")])]);
    let library = open(&root, &list);
    let server = FakeServer::new();
    server.on(
        &file_url("a.txt"),
        vec![Reply::Redirect(
            "http://huggingface.co/x?Signature=SECRET-OF-THE-SERVER".to_owned(),
        )],
    );
    let agreement = library.offer("data.stories").unwrap().agree();
    let error = library
        .load(
            &agreement,
            &*server,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .map(|_| ())
        .unwrap_err();
    let shown = error.to_string();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(error.code(), "EL-COMP-707");
    assert!(!shown.contains("SECRET-OF-THE-SERVER"), "{shown}");
}
