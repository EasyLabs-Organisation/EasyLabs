//! What is written is readable again under the same limits: a stored catalog after a
//! restart, the receipt of an install right after it.

mod common;
use common::*;
use easylabs_components::*;
use std::fs;

fn opts() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}
#[test]
fn a_stored_catalog_that_just_fits_is_used_again_after_a_restart() {
    let dir = scratch_folder("readable-catalog");
    let p = Published::new(dir.join("src"));
    let root = dir.join("store");
    let doc = |rev| {
        serde_json::to_vec(&catalog(
            rev,
            vec![entry("model", "1", &[("m", b"m")], &[])],
        ))
        .unwrap()
    };
    let mut lim = limits();
    lim.max_catalog_bytes = doc(2).len() as u64;
    let reopen =
        || Components::open(&root, Catalog::from_json(&doc(1), &lim).unwrap(), lim).unwrap();
    fs::write(p.source().catalog_path(), doc(2)).unwrap();
    reopen().check_for_updates(&p.source()).unwrap();
    assert_eq!(reopen().catalog().revision(), 2);
    assert_eq!(reopen().catalog_origin(), CatalogOrigin::Stored);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_receipt_of_an_entry_that_just_fits_the_catalog_limit_is_read_again() {
    let dir = scratch_folder("readable-receipt");
    let p = Published::new(dir.join("src"));
    let names = (0..16).map(|i| format!("m{i}")).collect::<Vec<_>>();
    let files = names
        .iter()
        .map(|n| (n.as_str(), &b"x"[..]))
        .collect::<Vec<_>>();
    let raw = serde_json::to_vec(&catalog(1, vec![entry("model", "1", &files, &[])])).unwrap();
    let mut lim = limits();
    lim.max_catalog_bytes = raw.len() as u64;
    let a = Components::open(
        dir.join("store"),
        Catalog::from_json(&raw, &lim).unwrap(),
        lim,
    )
    .unwrap();
    for (name, data) in &files {
        p.put("model", "1", name, data);
    }
    a.install(
        &a.offer("model").unwrap(),
        &p.source(),
        &opts(),
        &mut |_| {},
        &CancelSignal::new(),
    )
    .unwrap();
    assert!(matches!(
        a.status("model", &computer()).unwrap().state,
        EntryState::Installed { .. }
    ));
    a.verify("model").unwrap();
    fs::remove_dir_all(dir).unwrap();
}
