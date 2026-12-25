//! Checks on the source of the crate: colours and sizes live only in the theme module.

use std::fs;
use std::path::{Path, PathBuf};

/// Every `.rs` file under `folder`, sorted.
fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries =
        fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    for entry in entries {
        let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
    files.sort();
    files
}

/// The lines of code of `text`, without comments.
fn code_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().filter_map(|(index, line)| {
        let code = line.split("//").next().unwrap_or_default().trim();
        (!code.is_empty()).then_some((index + 1, code))
    })
}

/// Whether `code` holds a float literal other than 0.0, 1.0 and 100.0, such as `12.0` or
/// `0.5`. `100.0` turns a fraction into a percentage; it is a unit, not a size.
fn has_float_literal(code: &str) -> bool {
    let bytes = code.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        // A digit after a dot is a tuple field (`pair.0`), not the start of a number.
        let starts_number = bytes[index].is_ascii_digit()
            && (index == 0
                || !(bytes[index - 1].is_ascii_alphanumeric()
                    || bytes[index - 1] == b'_'
                    || bytes[index - 1] == b'.'));
        if !starts_number {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len()
            && (bytes[index].is_ascii_digit() || bytes[index] == b'.' || bytes[index] == b'_')
        {
            index += 1;
        }
        // A dot without a digit after it ends the number: `0.max(1)`, `own.0.len()`.
        let number = code[start..index].trim_end_matches('.');
        if number.contains('.') && !matches!(number, "0.0" | "1.0" | "100.0") {
            return true;
        }
    }
    false
}

#[test]
fn no_colour_and_no_size_outside_the_theme_module() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let theme = source.join("theme");
    let mut found = Vec::new();
    for file in rust_files(&source) {
        if file.starts_with(&theme) {
            continue;
        }
        let text =
            fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        for (line, code) in code_lines(&text) {
            let colour =
                code.contains("Color32::") || code.contains("Rgba::") || code.contains("from_rgb");
            let size = has_float_literal(code)
                || [
                    "CornerRadius::same(",
                    "Margin::same(",
                    "Margin::symmetric(",
                    "vec2(",
                ]
                .iter()
                .any(|call| {
                    code.split(call)
                        .skip(1)
                        .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
                });
            if colour || size {
                found.push(format!("{}:{line}: {code}", file.display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "colours or sizes outside src/theme:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_finds_what_it_looks_for() {
    assert!(has_float_literal("ui.add_space(12.0);"));
    assert!(has_float_literal("let half = width * 0.5;"));
    assert!(!has_float_literal("progress.clamp(0.0, 1.0)"));
    assert!(!has_float_literal("(fraction * 100.0).round()"));
    assert!(has_float_literal("ui.add_space(100.5);"));
    assert!(!has_float_literal("own.0.contains(&id)"));
    assert!(has_float_literal("let gap = own.0 + 4.5;"));
    assert!(!has_float_literal("let v2 = vec2_3;"));
    assert!(!has_float_literal("items.len() as f32"));
}
