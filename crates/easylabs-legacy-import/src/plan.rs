//! New files that name other new files, and how they are written so that every name holds.
//!
//! A recipe names a graph and a dataset manifest, and a manifest names its data files with
//! their checksums. Such a file is written only once every file it names has been written
//! by the same migration with exactly the content meant; otherwise it is left out, and the
//! report of the old file says which file it would have named and why that one is missing.

use crate::{
    FileFacts, ImportReport, LegacyError, migrate::FileOutcome, places::report_places,
    redact::redact, report::shorten, target::Target,
};
use serde_json::Value;
use std::collections::BTreeSet;

/// A file that a new file names, with the content it has to have.
pub(crate) struct Need {
    /// The path inside the new folder, written with `/`.
    pub path: String,
    /// The checksum and size meant, or `None` if the import could not make the file.
    pub facts: Option<FileFacts>,
    /// The field of the old file that names the file, reported as lost with it.
    pub field: Option<String>,
}

/// A new file, made but not yet written, and the files it names.
pub(crate) struct Planned {
    /// The path inside the new folder, written with `/`.
    pub path: String,
    /// The content.
    pub bytes: Vec<u8>,
    /// The files it names.
    pub needs: Vec<Need>,
    /// The fields of the old file whose values it holds, with those values; a field that
    /// no written file holds is reported as lost when the file is left out.
    pub carries: Vec<(String, Value)>,
}

impl Planned {
    /// A file that names no other file.
    pub(crate) fn alone(path: String, bytes: Vec<u8>) -> Self {
        Self {
            path,
            bytes,
            needs: Vec::new(),
            carries: Vec::new(),
        }
    }
}

/// Writes the files `planned` of one old file of `format` into `target`, each once the
/// files it names are written with the content meant, and records the result in
/// `outcome`.
///
/// A file is tried again after another file of the same old file was written, so their
/// order does not matter. A file that is left out, because a file it names is missing or
/// because it cannot be written itself, gets a problem and, in one more report of
/// `format`, the entry `(<path>)`, the field of every file it would have named in vain,
/// and every field whose value it would have held that no written file holds. A field the
/// reports of `outcome` list as carried elsewhere moves to the lost ones then.
///
/// The texts of a written file that name a place of this machine are listed in a report of
/// their own ([`ImportReport::places`]).
pub(crate) fn publish(
    planned: Vec<Planned>,
    format: &str,
    target: &mut Target,
    outcome: &mut FileOutcome,
) {
    let mut pending = planned;
    let mut held = BTreeSet::new();
    let mut places = ImportReport::new(format);
    // Files that could not be written, with the reason.
    let mut failed: Vec<(Planned, String)> = Vec::new();
    loop {
        let before = pending.len();
        let mut waiting = Vec::new();
        for file in pending {
            if file.needs.iter().all(|need| unmet(target, need).is_none()) {
                match target.write(&file.path, &file.bytes) {
                    Ok(()) => {
                        report_places(&file.path, &file.bytes, &mut places);
                        held.extend(file.carries.into_iter().map(|(field, _)| field));
                        outcome.made.push(file.path);
                    }
                    Err(error) => {
                        let reason = format!(
                            "it could not be written ({}): {}",
                            error.code(),
                            shorten(&error.to_string())
                        );
                        outcome.problems.push(error.into());
                        failed.push((file, reason));
                    }
                }
            } else {
                waiting.push(file);
            }
        }
        let done = waiting.len() == before;
        pending = waiting;
        if done {
            break;
        }
    }
    if !places.places.is_empty() {
        outcome.reports.push(places);
    }
    if pending.is_empty() && failed.is_empty() {
        return;
    }
    let mut report = ImportReport::new(format);
    let mut fields = BTreeSet::new();
    let mut not_carried: Vec<(String, String)> = Vec::new();
    let mut left_out: Vec<(Planned, String, bool)> = failed
        .into_iter()
        .map(|(file, reason)| (file, reason, false))
        .collect();
    for file in pending {
        let mut reasons = Vec::new();
        for need in &file.needs {
            let Some(reason) = unmet(target, need) else {
                continue;
            };
            if let Some(field) = need
                .field
                .as_ref()
                .filter(|field| fields.insert((*field).clone()))
            {
                report.lose_shown(field.clone(), need.path.clone(), &reason);
                not_carried.push((field.clone(), reason.clone()));
            }
            reasons.push(reason);
        }
        left_out.push((file, reasons.join("; "), true));
    }
    for (file, reason, named_missing) in left_out {
        for (field, value) in &file.carries {
            if !held.contains(field) && fields.insert(field.clone()) {
                let why = format!(
                    "only {} would hold it, and it is not written",
                    shorten(&file.path)
                );
                report.lose(field.clone(), value, &why);
                not_carried.push((field.clone(), why));
            }
        }
        report.lose_shown(
            format!("({})", redact(&file.path)),
            "not written".to_owned(),
            &reason,
        );
        if named_missing {
            outcome.problems.push(
                LegacyError::Reference {
                    path: crate::error::Place::inside(&file.path),
                    reason: reason.into(),
                }
                .into(),
            );
        }
    }
    for (field, reason) in &not_carried {
        for earlier in &mut outcome.reports {
            earlier.not_carried_elsewhere(field, reason);
        }
    }
    outcome.reports.push(report);
}

/// Why `need` is not met in `target`, or `None` if it is.
fn unmet(target: &Target, need: &Need) -> Option<String> {
    let path = shorten(&need.path);
    let Some(meant) = &need.facts else {
        return Some(format!(
            "it would name {path}, which could not be made from the old files"
        ));
    };
    match target.facts(&need.path) {
        Some(written) if written == meant => None,
        Some(_) => Some(format!(
            "it would name {path}, which this migration wrote with other content than the old file states"
        )),
        None => Some(format!(
            "it would name {path}, which this migration did not write"
        )),
    }
}
