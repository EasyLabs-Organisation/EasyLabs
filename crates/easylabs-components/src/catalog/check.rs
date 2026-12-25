//! The value checks of a catalog.

use super::{Availability, CatalogError, Entry, FileSpec};
use crate::{
    CatalogLimits, check_entry_id, check_relative_path, check_version,
    names::{Quoted, path_key},
};
use std::collections::{BTreeMap, BTreeSet};

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> CatalogError {
    CatalogError::Invalid {
        field: field.into(),
        reason: reason.into(),
    }
}

/// Checks every entry, that ids are unique, that every dependency is listed and that no
/// entries depend on each other in a circle.
pub(super) fn entries(entries: &[Entry], limits: &CatalogLimits) -> Result<(), CatalogError> {
    if entries.len() > limits.max_entries {
        return Err(invalid(
            "entries",
            format!(
                "{} entries are over the limit of {}",
                entries.len(),
                limits.max_entries
            ),
        ));
    }
    let mut ids = BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        check_entry(&format!("entries[{index}]"), entry, limits)?;
        if !ids.insert(entry.id.as_str()) {
            return Err(CatalogError::DuplicateEntry {
                id: entry.id.clone(),
            });
        }
    }
    for entry in entries {
        if let Some(dependency) = entry
            .depends_on
            .iter()
            .find(|dependency| !ids.contains(dependency.as_str()))
        {
            return Err(CatalogError::UnknownDependency {
                entry: entry.id.clone(),
                dependency: dependency.clone(),
            });
        }
    }
    match find_cycle(entries) {
        Some(cycle) => Err(CatalogError::DependencyCycle { entries: cycle }),
        None => Ok(()),
    }
}

/// Checks a text for people: not empty, within the limit, no control character.
pub(crate) fn text(field: &str, value: &str, max_bytes: usize) -> Result<(), CatalogError> {
    if value.is_empty() {
        return Err(invalid(field, "it is empty"));
    }
    if value.len() > max_bytes {
        let reason = format!("it is {} bytes long, the limit is {max_bytes}", value.len());
        return Err(invalid(field, reason));
    }
    if value.chars().any(char::is_control) {
        return Err(invalid(field, "it contains a control character"));
    }
    Ok(())
}

/// Checks a SHA-256 checksum: 64 lower-case hex digits.
pub(crate) fn is_sha256(value: &str) -> bool {
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    value.len() == 64 && value.bytes().all(hex)
}

fn check_entry(place: &str, entry: &Entry, limits: &CatalogLimits) -> Result<(), CatalogError> {
    let field = |name: &str| format!("{place}.{name}");
    check_entry_id(&entry.id, limits.max_name_bytes).map_err(|fault| CatalogError::Name {
        field: field("id"),
        fault,
    })?;
    let texts = [
        ("title.en", &entry.title.en),
        ("title.de", &entry.title.de),
        ("purpose.en", &entry.purpose.en),
        ("purpose.de", &entry.purpose.de),
        ("license", &entry.license),
        ("source", &entry.source),
    ];
    for (name, value) in texts {
        text(&field(name), value, limits.max_text_bytes)?;
    }
    check_version(&entry.version, limits.max_name_bytes).map_err(|fault| CatalogError::Name {
        field: field("version"),
        fault,
    })?;
    match (entry.availability, entry.files.is_empty()) {
        (Availability::Published, true) => {
            return Err(invalid(field("files"), "a published entry lists no files"));
        }
        (Availability::NotYetAvailable, false) => {
            return Err(invalid(
                field("files"),
                "an entry that is not yet available lists files; set it to \"published\"",
            ));
        }
        _ => {}
    }
    check_file_list(&field("files"), &entry.id, &entry.files, limits)?;
    check_dependencies(place, entry, limits)
}

/// Checks the files of the entry `id`, held in the field `place`: paths, sizes and
/// checksums, and that no two paths collide on disk.
pub(crate) fn check_file_list(
    place: &str,
    id: &str,
    files: &[FileSpec],
    limits: &CatalogLimits,
) -> Result<(), CatalogError> {
    if files.len() > limits.max_files_per_entry {
        return Err(invalid(
            place,
            format!(
                "{} files are over the limit of {}",
                files.len(),
                limits.max_files_per_entry
            ),
        ));
    }
    let mut keys: Vec<(String, &str)> = Vec::with_capacity(files.len());
    for (index, file) in files.iter().enumerate() {
        let field = |name: &str| format!("{place}[{index}].{name}");
        check_relative_path(&file.path, limits.max_path_bytes).map_err(|fault| {
            CatalogError::Path {
                field: field("path"),
                fault,
            }
        })?;
        if file.bytes > limits.max_file_bytes {
            return Err(invalid(
                field("bytes"),
                format!(
                    "{} bytes are over the limit of {}",
                    file.bytes, limits.max_file_bytes
                ),
            ));
        }
        if !is_sha256(&file.sha256) {
            return Err(invalid(
                field("sha256"),
                "it is not a SHA-256 checksum of 64 lower-case hex digits",
            ));
        }
        let key = path_key(&file.path);
        let collides = |earlier: &String| {
            *earlier == key
                || key.starts_with(&format!("{earlier}/"))
                || earlier.starts_with(&format!("{key}/"))
        };
        if let Some((_, other)) = keys.iter().find(|(earlier, _)| collides(earlier)) {
            return Err(CatalogError::DuplicatePath {
                entry: id.to_owned(),
                path: file.path.clone(),
                other: (*other).to_owned(),
            });
        }
        keys.push((key, &file.path));
    }
    Ok(())
}

fn check_dependencies(
    place: &str,
    entry: &Entry,
    limits: &CatalogLimits,
) -> Result<(), CatalogError> {
    let field = format!("{place}.depends_on");
    if entry.depends_on.len() > limits.max_dependencies {
        return Err(invalid(
            field,
            format!(
                "{} dependencies are over the limit of {}",
                entry.depends_on.len(),
                limits.max_dependencies
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    for (index, dependency) in entry.depends_on.iter().enumerate() {
        check_entry_id(dependency, limits.max_name_bytes).map_err(|fault| CatalogError::Name {
            field: format!("{field}[{index}]"),
            fault,
        })?;
        if !seen.insert(dependency.as_str()) {
            let twice = [dependency.clone()];
            return Err(invalid(
                field,
                format!("{} is listed more than once", Quoted(&twice)),
            ));
        }
    }
    Ok(())
}

/// The first circle of dependencies, walked from the entries in file order, as the ids
/// along it with the first id repeated at the end.
fn find_cycle(entries: &[Entry]) -> Option<Vec<String>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Open,
        Done,
    }
    let needs: BTreeMap<&str, &[String]> = entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry.depends_on.as_slice()))
        .collect();
    let mut marks: BTreeMap<&str, Mark> = BTreeMap::new();
    for root in entries {
        if marks.contains_key(root.id.as_str()) {
            continue;
        }
        // Depth-first walk without recursion: the path and, per step, the next dependency.
        let mut path: Vec<(&str, usize)> = vec![(root.id.as_str(), 0)];
        marks.insert(root.id.as_str(), Mark::Open);
        while let Some((id, next)) = path.last_mut() {
            let dependencies = needs.get(*id).copied().unwrap_or_default();
            let Some(dependency) = dependencies.get(*next) else {
                marks.insert(*id, Mark::Done);
                path.pop();
                continue;
            };
            *next += 1;
            match marks.get(dependency.as_str()) {
                Some(Mark::Done) => {}
                Some(Mark::Open) => {
                    let start = path
                        .iter()
                        .position(|(step, _)| *step == dependency.as_str())
                        .unwrap_or(0);
                    let mut cycle: Vec<String> = path[start..]
                        .iter()
                        .map(|(step, _)| (*step).to_owned())
                        .collect();
                    cycle.push(dependency.clone());
                    return Some(cycle);
                }
                None => {
                    marks.insert(dependency.as_str(), Mark::Open);
                    path.push((dependency.as_str(), 0));
                }
            }
        }
    }
    None
}
