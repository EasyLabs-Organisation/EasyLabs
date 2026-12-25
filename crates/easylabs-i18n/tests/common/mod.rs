//! Reads the source of the crates whose error codes need an explanation.
//!
//! The scan is deliberately simple text reading, so that it needs no extra dependency. It
//! relies on the layout `rustfmt` enforces: a code is assigned in a match arm of the form
//! `Self::Variant { .. } => "EL-XX-NNN",` inside `impl Enum { fn code(..) }`, and the fields
//! of a variant stand between its braces; the enum is looked for in the file of the `impl`
//! first, then in the other files of the crate. A crate may instead define its error enum with a
//! macro from a table of lines `Variant = "EL-XX-NNN",`; the scan reads such a table only if
//! the macro makes each variant a tuple variant and returns the code of the table. Its variants
//! have no named fields; the values that every error of a kind carries stand in brackets behind
//! the code, `Variant = "EL-XX-NNN" [name, found],`, and the macro hands these names out. A code
//! may also be reported as a `Failure` (code, message, node), which has no fields an explanation
//! could name: the scan reads such a code from a constant `const NAME: &str = "EL-XX-NNN";` and
//! from a call `Failure::new(` with the code on its line or on the next. If the source is
//! rearranged so that the scan finds nothing, the tests fail instead of passing silently.

#![allow(dead_code)]

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// A crate whose error codes are explained, and the prefix of its codes.
pub struct CodeSource {
    pub folder: &'static str,
    pub prefix: &'static str,
}

pub const SOURCES: [CodeSource; 29] = [
    CodeSource {
        folder: "easylabs-ir",
        prefix: "EL-IR-",
    },
    CodeSource {
        folder: "easylabs-api",
        prefix: "EL-API-",
    },
    CodeSource {
        folder: "easylabs-caps",
        prefix: "EL-CAPS-",
    },
    CodeSource {
        folder: "easylabs-script",
        prefix: "EL-SCRIPT-",
    },
    CodeSource {
        folder: "easylabs-components",
        prefix: "EL-COMP-",
    },
    CodeSource {
        folder: "easylabs-compare",
        prefix: "EL-CMP-",
    },
    CodeSource {
        folder: "easylabs-tokenizer",
        prefix: "EL-TOK-",
    },
    CodeSource {
        folder: "easylabs-theme",
        prefix: "EL-THEME-",
    },
    CodeSource {
        folder: "easylabs-blocks",
        prefix: "EL-BLOCKS-",
    },
    CodeSource {
        folder: "easylabs-data",
        prefix: "EL-DATA-",
    },
    CodeSource {
        folder: "easylabs-egui-kit",
        prefix: "EL-KIT-",
    },
    CodeSource {
        folder: "easylabs-formula",
        prefix: "EL-FORMULA-",
    },
    CodeSource {
        folder: "easylabs-graph-model",
        prefix: "EL-GRAPH-",
    },
    CodeSource {
        folder: "easylabs-i18n",
        prefix: "EL-I18N-",
    },
    CodeSource {
        folder: "easylabs-remote",
        prefix: "EL-REMOTE-",
    },
    CodeSource {
        folder: "easylabs-workbench",
        prefix: "EL-WB-",
    },
    CodeSource {
        folder: "easylabs-mcp",
        prefix: "EL-MCP-",
    },
    CodeSource {
        folder: "easylabs-decode",
        prefix: "EL-DECODE-",
    },
    CodeSource {
        folder: "easylabs-weights",
        prefix: "EL-WEIGHTS-",
    },
    CodeSource {
        folder: "easylabs-learn",
        prefix: "EL-LEARN-",
    },
    CodeSource {
        folder: "easylabs-gui",
        prefix: "EL-GUI-",
    },
    CodeSource {
        folder: "easylabs-devices",
        prefix: "EL-DEVICES-",
    },
    CodeSource {
        folder: "easylabs-graph-view",
        prefix: "EL-GVIEW-",
    },
    CodeSource {
        folder: "easylabs-legacy-import",
        prefix: "EL-LEGACY-",
    },
    CodeSource {
        folder: "easylabs-update",
        prefix: "EL-UPDATE-",
    },
    CodeSource {
        folder: "easylabs-core",
        prefix: "EL-CORE-",
    },
    CodeSource {
        folder: "easylabs-worker",
        prefix: "EL-WORKER-",
    },
    CodeSource {
        folder: "easylabs-engine",
        prefix: "EL-ENGINE-",
    },
    CodeSource {
        folder: "easylabs-std",
        prefix: "EL-STD-",
    },
];

/// The `crates` folder of the workspace.
pub fn crates_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crate folder lies inside the crates folder")
        .to_path_buf()
}

/// Every `.rs` file below `folder`, in a stable order.
pub fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let entries = fs::read_dir(folder)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", folder.display()));
    for entry in entries {
        let path = entry.expect("a folder entry can be read").path();
        if path.is_dir() {
            found.extend(rust_files(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    found.sort();
    found
}

/// The text of every source file (not test folders) of one crate.
pub fn source_texts(source: &CodeSource) -> Vec<(PathBuf, String)> {
    let folder = crates_folder().join(source.folder).join("src");
    rust_files(&folder)
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
            (path, text)
        })
        .collect()
}

/// Whether `code` is `prefix` followed by exactly three digits.
fn is_code(code: &str, prefix: &str) -> bool {
    code.strip_prefix(prefix)
        .is_some_and(|digits| digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The prefix of every string literal in `text` that is a code of any crate, such as
/// `EL-IR-` of `"EL-IR-001"`.
pub fn code_prefixes_in(text: &str) -> BTreeSet<&str> {
    text.match_indices("\"EL-")
        .filter_map(|(start, _)| {
            let (literal, _) = text[start + 1..].split_once('"')?;
            let (prefix, _) = literal.split_at_checked(literal.len().checked_sub(3)?)?;
            let name = prefix.strip_prefix("EL-")?.strip_suffix('-')?;
            let is_name = !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
            (is_name && is_code(literal, prefix)).then_some(prefix)
        })
        .collect()
}

/// Every string literal in `text` that is a code with `prefix`.
pub fn codes_in(text: &str, prefix: &str) -> BTreeSet<String> {
    let width = prefix.len() + 3;
    text.match_indices(prefix)
        .filter(|(start, _)| text[..*start].ends_with('"'))
        .filter_map(|(start, _)| {
            let candidate = text.get(start..start + width)?;
            let closed = text[start + width..].starts_with('"');
            (closed && is_code(candidate, prefix)).then(|| candidate.to_owned())
        })
        .collect()
}

/// The codes that a source file assigns in `fn code`, with the fields of the variant that
/// carries each code. The enum may stand in that file or in another file of the same
/// crate, `crate_texts`.
pub fn assigned_codes(
    text: &str,
    prefix: &str,
    crate_texts: &[(PathBuf, String)],
) -> BTreeMap<String, Vec<String>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut assigned = BTreeMap::new();
    for (index, line) in lines.iter().enumerate() {
        if let Some((code, values)) = table_entry(line.trim(), prefix) {
            check_table(text, code, &values);
            assigned.insert(code.to_owned(), values);
            continue;
        }
        if let Some(code) = constant(line.trim(), prefix) {
            assigned.insert(code.to_owned(), Vec::new());
            continue;
        }
        let Some((variant, code)) = arm(line.trim(), prefix) else {
            continue;
        };
        let owner = lines[..index]
            .iter()
            .rev()
            .find_map(|earlier| inherent_impl(earlier))
            .unwrap_or_else(|| panic!("no `impl` found above the arm for {code}"));
        let fields = variant_fields(&lines, owner, variant)
            .or_else(|| {
                crate_texts.iter().find_map(|(_, other)| {
                    let other: Vec<&str> = other.lines().collect();
                    variant_fields(&other, owner, variant)
                })
            })
            .unwrap_or_else(|| panic!("variant {owner}::{variant} of {code} was not found"));
        assigned.insert(code.to_owned(), fields);
    }
    assigned
}

/// `Self::Variant { .. } => "CODE",` or `Self::Variant => "CODE",` as (variant, code).
fn arm<'a>(line: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let rest = line.strip_prefix("Self::")?;
    let end = rest.find(|character: char| !character.is_ascii_alphanumeric())?;
    let variant = &rest[..end];
    let (_, after) = rest.split_once("=> \"")?;
    let code = after.split_once('"')?.0;
    is_code(code, prefix).then_some((variant, code))
}

/// `Variant = "CODE",` or `Variant = "CODE" [name, found],`, a line of the table a macro builds
/// an error enum from, as the code and the names of the values an error of the kind carries.
fn table_entry<'a>(line: &'a str, prefix: &str) -> Option<(&'a str, Vec<String>)> {
    let (variant, rest) = line.split_once(" = \"")?;
    let named = variant.starts_with(|character: char| character.is_ascii_uppercase())
        && variant
            .chars()
            .all(|character| character.is_ascii_alphanumeric());
    let (code, values) = rest.strip_suffix(',')?.split_once('"')?;
    let values = match values.trim() {
        "" => Vec::new(),
        listed => field_list(listed)?,
    };
    (named && is_code(code, prefix)).then_some((code, values))
}

/// `const NAME: &str = "CODE";`, with or without `pub`, as the code.
fn constant<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let line = line.strip_prefix("pub(crate) ").unwrap_or(line);
    let line = line.strip_prefix("pub ").unwrap_or(line);
    let (_, value) = line.strip_prefix("const ")?.split_once(": &str = \"")?;
    let code = value.strip_suffix("\";")?;
    is_code(code, prefix).then_some(code)
}

/// The codes a source file writes directly into `Failure::new(`, with the code on the line
/// of the call or on the line after it.
pub fn failure_codes(text: &str, prefix: &str) -> BTreeSet<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut found = BTreeSet::new();
    for (index, line) in lines.iter().enumerate() {
        let Some((_, after)) = line.split_once("Failure::new(") else {
            continue;
        };
        let argument = if after.is_empty() {
            lines.get(index + 1).copied().unwrap_or_default()
        } else {
            after
        };
        let code = argument
            .strip_prefix('"')
            .and_then(|rest| rest.split_once('"'))
            .map(|(code, _)| code);
        if let Some(code) = code.filter(|code| is_code(code, prefix)) {
            found.insert(code.to_owned());
        }
    }
    found
}

/// The names in `[name, found]`.
fn field_list(listed: &str) -> Option<Vec<String>> {
    let names = listed.strip_prefix('[')?.strip_suffix(']')?;
    Some(
        names
            .split(',')
            .map(|name| name.trim().to_owned())
            .collect(),
    )
}

/// Requires the table of `code` to be one the scan understands: the macro makes every variant a
/// tuple variant (`$variant(..)`), its `code` returns the code of the table (`=> $code`), and it
/// hands out the names of the `values` a line lists (`stringify!($value)`).
fn check_table(text: &str, code: &str, values: &[String]) {
    let template = text
        .lines()
        .map(str::trim)
        .find(|line| line.contains("$variant") && !line.contains("=>") && !line.contains(":ident"));
    let tuple = template.is_some_and(|line| line.contains("$variant("));
    let returns_code = text.contains("=> $code");
    let names_values = values.is_empty() || text.contains("stringify!($value)");
    assert!(
        text.contains("macro_rules!") && tuple && returns_code && names_values,
        "{code} stands in a table, but the macro that reads it is not one whose variants are \
         tuple variants with the code and the values of the table; the scan cannot tell what an \
         explanation may name"
    );
}

/// The type name of an `impl Name {` line, or `None` for other lines.
fn inherent_impl(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("impl ")?;
    if rest.contains(" for ") {
        return None;
    }
    let end =
        rest.find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))?;
    Some(&rest[..end])
}

/// The field names of `variant` inside `enum owner { .. }`.
fn variant_fields(lines: &[&str], owner: &str, variant: &str) -> Option<Vec<String>> {
    let header = lines.iter().position(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("pub(crate) ").unwrap_or(line);
        let line = line.strip_prefix("pub ").unwrap_or(line);
        line.strip_prefix("enum ")
            .and_then(|rest| rest.strip_prefix(owner))
            .is_some_and(|rest| rest.starts_with(' ') || rest.starts_with('<'))
    })?;
    let body: Vec<&str> = lines[header + 1..]
        .iter()
        .copied()
        .take_while(|line| *line != "}")
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    let start = body.iter().position(|line| {
        line.strip_prefix("    ")
            .and_then(|rest| rest.strip_prefix(variant))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', ',', '(']))
    })?;
    let from_variant = body[start..].join("\n");
    let after_name = from_variant.trim_start().strip_prefix(variant)?;
    let Some(open) = after_name.trim_start().strip_prefix('{') else {
        return Some(Vec::new());
    };
    let mut depth = 1_usize;
    let mut inside = String::new();
    for character in open.chars() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        inside.push(character);
    }
    Some(field_names(&inside))
}

/// The names of the fields in `name: Type, name: Type`, ignoring commas inside generics.
fn field_names(fields: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut depth = 0_i32;
    let mut current = String::new();
    let mut pieces = Vec::new();
    for character in fields.chars() {
        match character {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                pieces.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    pieces.push(current);
    for piece in pieces {
        let mut piece = piece.trim();
        // Attributes of a field, such as `#[source]`, stand before its name.
        while let Some(attribute) = piece.strip_prefix("#[") {
            let Some((_, after)) = attribute.split_once(']') else {
                break;
            };
            piece = after.trim_start();
        }
        let piece = piece.strip_prefix("pub ").unwrap_or(piece);
        if let Some((name, _)) = piece.split_once(':') {
            names.push(name.trim().to_owned());
        }
    }
    names
}

/// Every code of the crates in [`SOURCES`] with the fields of its error kind. The sources are
/// searched once for all tests of a program.
pub fn all_assigned_codes() -> BTreeMap<String, Vec<String>> {
    static ALL: LazyLock<BTreeMap<String, Vec<String>>> = LazyLock::new(find_assigned_codes);
    ALL.clone()
}

fn find_assigned_codes() -> BTreeMap<String, Vec<String>> {
    let mut all = BTreeMap::new();
    for source in &SOURCES {
        let texts = source_texts(source);
        for (_, text) in &texts {
            all.extend(assigned_codes(text, source.prefix, &texts));
        }
    }
    // A code an error kind assigns keeps the fields of its kind; a code that is only written
    // into a `Failure` has none.
    for source in &SOURCES {
        for (_, text) in source_texts(source) {
            for code in failure_codes(&text, source.prefix) {
                all.entry(code).or_default();
            }
        }
    }
    all
}

/// Every code that appears as a string literal anywhere in the sources of the crates in
/// [`SOURCES`]. The sources are searched once for all tests of a program.
pub fn all_mentioned_codes() -> BTreeSet<String> {
    static ALL: LazyLock<BTreeSet<String>> = LazyLock::new(find_mentioned_codes);
    ALL.clone()
}

fn find_mentioned_codes() -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for source in &SOURCES {
        for (_, text) in source_texts(source) {
            all.extend(codes_in(&text, source.prefix));
        }
    }
    all
}
