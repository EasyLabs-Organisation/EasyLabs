//! Every notice of data taken over from elsewhere that the source of this crate carries is
//! also in `THIRD-PARTY-NOTICES.md`, which is passed on with the programs built from it.

use std::path::Path;

/// The notices at the head of `src/hf/unicode.rs`: the comment lines before the code,
/// without the comment marks, as runs of text between empty lines.
fn source_notices() -> Vec<String> {
    let source =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/hf/unicode.rs"))
            .unwrap();
    let mut text = String::new();
    for line in source.lines().skip_while(|line| line.starts_with("//!")) {
        if line.trim().is_empty() && text.is_empty() {
            continue;
        }
        let Some(comment) = line.strip_prefix("//") else {
            break;
        };
        text.push_str(comment.strip_prefix(' ').unwrap_or(comment));
        text.push('\n');
    }
    text.split("\n\n")
        .map(|paragraph| paragraph.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|paragraph| !paragraph.is_empty())
        .collect()
}

#[test]
fn the_notices_in_the_source_are_in_the_third_party_notices() {
    let notices = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../THIRD-PARTY-NOTICES.md"),
    )
    .unwrap();
    let flat = notices.split_whitespace().collect::<Vec<_>>().join(" ");
    let paragraphs = source_notices();
    // The Oniguruma licence and the Unicode licence, with their disclaimers.
    assert!(paragraphs.len() >= 8, "{paragraphs:#?}");
    for paragraph in paragraphs {
        // Lines that only say where the text comes from are not part of a notice.
        if paragraph.starts_with("The ranges are taken from")
            || paragraph.starts_with("The data of those ranges comes from")
            || paragraph.starts_with("Copyright (c) 2016-2024")
        {
            continue;
        }
        assert!(
            flat.contains(&paragraph),
            "missing in THIRD-PARTY-NOTICES.md: {paragraph}"
        );
    }
}
