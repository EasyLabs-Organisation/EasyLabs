//! The window "About EasyLabs" of the program shows the licence bundle. Its reader is
//! included here and given the bundle of the real workspace, so that the writer and the
//! reader of the format cannot drift apart.

#[allow(dead_code)]
#[path = "../../../crates/easylabs-gui/src/windows/about/licences.rs"]
mod licences;

use easylabs_publish_check::bundle;
use easylabs_publish_check::selection::System;
use licences::{Component, Kind};
use std::path::PathBuf;

fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Name, version and licence of the packages in `list`.
fn packages(list: &[Component]) -> Vec<(String, String, String)> {
    list.iter()
        .filter(|one| one.kind == Kind::Package)
        .map(|one| (one.name.clone(), one.version.clone(), one.licence.clone()))
        .collect()
}

#[test]
fn the_window_reads_the_bundles_of_the_workspace_completely() {
    for system in System::ALL {
        window_reads(system);
    }
}

fn window_reads(system: System) {
    let made = bundle::build(&workspace(), system).unwrap();
    let rendered = bundle::render(&made);
    let read = licences::parse(rendered.as_bytes())
        .unwrap_or_else(|rejected| panic!("the window refuses the bundle: {rejected:?}"));

    let written: Vec<(String, String, String)> = made
        .entries
        .iter()
        .map(|entry| {
            let package = &entry.package;
            (
                package.name.clone(),
                package.version.clone(),
                package.stated(),
            )
        })
        .collect();
    assert_eq!(packages(&read.list), written);

    // Every package keeps all of its texts, word for word.
    let shown = read.list.iter().filter(|one| one.kind == Kind::Package);
    for (one, entry) in shown.zip(&made.entries) {
        assert_eq!(one.texts.len(), entry.texts.len(), "{}", one.name);
        for (reference, written) in one.texts.iter().zip(&entry.texts) {
            assert_eq!(
                read.text(reference.text),
                made.texts[written.text].body,
                "{} {}",
                one.name,
                one.version
            );
        }
        assert_eq!(
            one.source.as_deref(),
            Some(entry.source_url.as_str()),
            "{}",
            one.name
        );
        assert_eq!(one.repository, entry.repository, "{}", one.name);
    }

    let fonts = read.list.iter().filter(|one| one.kind == Kind::Font);
    assert_eq!(fonts.count(), made.fonts.len());
    let taken = read.list.iter().any(|one| one.kind == Kind::TakenOver);
    assert_eq!(taken, !made.taken_over.is_empty());

    // Without the file the window shows the list of the notices: the packages of the
    // programs for Windows, which is what the notices mark.
    if system != System::Windows {
        return;
    }
    let notices = std::fs::read_to_string(workspace().join("THIRD-PARTY-NOTICES.md")).unwrap();
    let short = licences::short_list(&notices);
    let mut short = packages(&short.list);
    let mut written = written;
    short.sort();
    written.sort();
    assert_eq!(short, written);
}
