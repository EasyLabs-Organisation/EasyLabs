//! The click is bound to one offer: what the catalog lists differently by the time of the
//! click is not installed, and the receipt keeps what was agreed to.

mod common;

use common::{Published, catalog, computer, entry, open, scratch_folder};
use easylabs_components::{CancelSignal, EntryState, InstallError, InstallOptions, Offer};
use std::fs;

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

#[test]
fn an_offer_the_catalog_changed_after_the_click_installs_nothing() {
    let folder = scratch_folder("offer-changed");
    let published = Published::new(folder.join("source"));
    let first = catalog(1, vec![entry("model", "1", &[("m", b"m1")], &[])]);
    published.put("model", "1", "m", b"m1");
    published.put("model", "2", "m", b"m2");
    let components = open(&folder.join("store"), &first);
    let shown = components.offer("model").unwrap();
    assert_eq!(shown.entry.version, "1");
    assert_eq!(shown.entry.license, "MIT");
    assert_eq!(shown.total_bytes(), 2);

    published.set_catalog(&catalog(2, vec![entry("model", "2", &[("m", b"m2")], &[])]));
    components.check_for_updates(&published.source()).unwrap();
    let error = components
        .install(
            &shown,
            &published.source(),
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(
        error,
        InstallError::OfferChanged {
            id: "model".to_owned(),
            agreed: "1".to_owned(),
            listed: "2".to_owned()
        }
    );
    assert_eq!(error.code(), "EL-COMP-315");
    assert_eq!(
        components.status("model", &computer()).unwrap().state,
        EntryState::NotInstalled
    );
    assert!(components.leftovers().unwrap().is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_offer_whose_files_or_licence_differ_from_the_catalog_installs_nothing() {
    let folder = scratch_folder("offer-other");
    let published = Published::new(folder.join("source"));
    let document = catalog(1, vec![entry("model", "1", &[("m", b"m1")], &[])]);
    published.put("model", "1", "m", b"m1");
    let components = open(&folder.join("store"), &document);
    let listed = components.offer("model").unwrap();
    let changes: [fn(&mut Offer); 4] = [
        |offer| offer.entry.files[0].sha256 = "0".repeat(64),
        |offer| offer.entry.files[0].bytes = 3,
        |offer| offer.entry.license = "Proprietary".to_owned(),
        |offer| offer.entry.source = "https://placeholder.invalid/other".to_owned(),
    ];
    for change in changes {
        let mut offer = listed.clone();
        change(&mut offer);
        let error = components
            .install(
                &offer,
                &published.source(),
                &options(),
                &mut |_| {},
                &CancelSignal::new(),
            )
            .unwrap_err();
        assert_eq!(error.code(), "EL-COMP-315");
    }
    assert_eq!(
        components.status("model", &computer()).unwrap().state,
        EntryState::NotInstalled
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_same_entry_in_a_newer_catalog_keeps_the_agreement_and_the_receipt_keeps_it() {
    let folder = scratch_folder("offer-same");
    let published = Published::new(folder.join("source"));
    let model = entry("model", "1", &[("m", b"m1")], &[]);
    let first = catalog(1, vec![model.clone()]);
    published.put("model", "1", "m", b"m1");
    let components = open(&folder.join("store"), &first);
    let shown = components.offer("model").unwrap();
    let other = entry("data", "1", &[("d", b"d")], &[]);
    published.set_catalog(&catalog(2, vec![model, other]));
    components.check_for_updates(&published.source()).unwrap();
    let report = components
        .install(
            &shown,
            &published.source(),
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    assert_eq!(report.version, "1");
    let receipt = components
        .layout()
        .entry_folder("model")
        .unwrap()
        .join("receipt.json");
    let receipt: serde_json::Value = serde_json::from_slice(&fs::read(receipt).unwrap()).unwrap();
    assert_eq!(receipt["version"], "1");
    assert_eq!(receipt["license"], "MIT");
    assert_eq!(receipt["source"], "https://placeholder.invalid/test");
    assert_eq!(receipt["catalog_revision"], 2);
    assert_eq!(receipt["files"][0]["sha256"], shown.entry.files[0].sha256);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_offer_a_second_manager_changed_by_storing_a_newer_catalog_installs_nothing() {
    let folder = scratch_folder("offer-two-managers");
    let published = Published::new(folder.join("source"));
    let first = catalog(1, vec![entry("model", "1", &[("m", b"m1")], &[])]);
    published.put("model", "1", "m", b"m1");
    published.put("model", "2", "m", b"m2");
    let store = folder.join("store");
    let shown_here = open(&store, &first);
    let elsewhere = open(&store, &first);
    let shown = shown_here.offer("model").unwrap();
    assert_eq!(shown.entry.version, "1");

    published.set_catalog(&catalog(2, vec![entry("model", "2", &[("m", b"m2")], &[])]));
    elsewhere.check_for_updates(&published.source()).unwrap();
    let error = shown_here
        .install(
            &shown,
            &published.source(),
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(
        error,
        InstallError::OfferChanged {
            id: "model".to_owned(),
            agreed: "1".to_owned(),
            listed: "2".to_owned()
        }
    );
    assert_eq!(
        shown_here.status("model", &computer()).unwrap().state,
        EntryState::NotInstalled
    );
    // The new offer is the one to show and agree to now.
    let again = shown_here.offer("model").unwrap();
    assert_eq!(again.entry.version, "2");
    assert_eq!(shown_here.catalog().revision(), 2);
    let report = shown_here
        .install(
            &again,
            &published.source(),
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    assert_eq!(report.version, "2");
    assert!(shown_here.leftovers().unwrap().is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_offer_a_second_manager_left_unchanged_in_a_newer_catalog_still_installs() {
    let folder = scratch_folder("offer-two-managers-same");
    let published = Published::new(folder.join("source"));
    let model = entry("model", "1", &[("m", b"m1")], &[]);
    let first = catalog(1, vec![model.clone()]);
    published.put("model", "1", "m", b"m1");
    let store = folder.join("store");
    let shown_here = open(&store, &first);
    let elsewhere = open(&store, &first);
    let shown = shown_here.offer("model").unwrap();
    let other = entry("data", "1", &[("d", b"d")], &[]);
    published.set_catalog(&catalog(2, vec![model, other]));
    elsewhere.check_for_updates(&published.source()).unwrap();
    shown_here
        .install(
            &shown,
            &published.source(),
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
    let receipt = shown_here
        .layout()
        .entry_folder("model")
        .unwrap()
        .join("receipt.json");
    let receipt: serde_json::Value = serde_json::from_slice(&fs::read(receipt).unwrap()).unwrap();
    assert_eq!(receipt["catalog_revision"], 2);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_offer_shown_by_one_manager_is_refused_after_another_manager_took_a_new_catalog() {
    // Two managers of one folder, as two windows or a window and a worker would hold them.
    // The second takes catalog 2, which lists the entry in another version with the same
    // bytes; the first still holds the offer of catalog 1 that the person agreed to.
    let folder = scratch_folder("offer-two-views");
    let published = Published::new(folder.join("source"));
    let document =
        |revision, version| catalog(revision, vec![entry("model", version, &[("m", b"m")], &[])]);
    let first = document(1, "1");
    let root = folder.join("store");
    let a = open(&root, &first);
    let b = open(&root, &first);
    let offer = a.offer("model").unwrap();
    published.put("model", "1", "m", b"m");
    published.put("model", "2", "m", b"m");
    published.set_catalog(&document(2, "2"));
    b.check_for_updates(&published.source()).unwrap();
    assert_eq!(a.catalog().revision(), 1, "the first manager was not told");

    let error = a
        .install(
            &offer,
            &published.source(),
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(error.code(), "EL-COMP-315");
    assert!(matches!(
        b.status("model", &computer()).unwrap().state,
        EntryState::NotInstalled
    ));
    // The new offer is the one of catalog 2, and it needs its own agreement.
    assert_eq!(a.offer("model").unwrap().entry.version, "2");
    drop((a, b));
    fs::remove_dir_all(folder).unwrap();
}
