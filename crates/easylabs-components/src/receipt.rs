//! The receipt of an installed entry, and what the folder of an entry is found to hold.
//!
//! The receipt is written last into the staging folder, which then becomes the folder of
//! the entry in one step. A folder without a valid receipt, or whose files do not match it,
//! is never reported as installed.

use crate::{
    CatalogError, CatalogLimits, FileSpec,
    catalog::check_file_list,
    check_entry_id, check_version, json,
    layout::{FILES_FOLDER, Found, Layout, RECEIPT_FILE, find_below},
};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

/// The version of the receipt format.
pub(crate) const RECEIPT_SCHEMA_VERSION: u32 = 1;

/// What was installed for one entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Receipt {
    pub(crate) schema_version: u32,
    pub(crate) id: String,
    pub(crate) version: String,
    /// The revision of the catalog the entry was installed from. Missing in receipts of
    /// earlier builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) catalog_revision: Option<u64>,
    /// The licence of the installed version, as agreed to. Missing in receipts of earlier
    /// builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) license: Option<String>,
    /// Where the installed version came from, as agreed to. Missing in receipts of
    /// earlier builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<String>,
    pub(crate) depends_on: Vec<String>,
    pub(crate) files: Vec<FileSpec>,
}

/// Why the folder of an entry is not a complete installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Damage {
    /// A change of the entry (an update, a repair or a removal) began and did not finish;
    /// its journal is in `journal/<id>.json`. Opening the components, installing or
    /// removing the entry carries it to its end.
    #[error("a change of the entry did not finish")]
    Unfinished,
    /// The place of the folder holds a file or a link.
    #[error("the place of the folder holds a file or a link")]
    NotAFolder,
    /// The folder has no receipt, for example after a crash while it was being removed.
    #[error("the folder has no receipt")]
    MissingReceipt,
    /// The receipt cannot be read or is not valid.
    #[error("the receipt is not valid: {detail}")]
    InvalidReceipt {
        /// What is wrong with it.
        detail: String,
    },
    /// A file of the receipt is missing or is not a regular file.
    #[error("the file \"{path}\" is missing")]
    MissingFile {
        /// The path of the file below `files`.
        path: String,
    },
    /// A file of the receipt has another size.
    #[error("the file \"{path}\" has {found} bytes instead of {expected}")]
    WrongSize {
        /// The path of the file below `files`.
        path: String,
        /// The size in the receipt.
        expected: u64,
        /// The size on disk.
        found: u64,
    },
    /// The folder cannot be read.
    #[error("the folder cannot be read: {detail}")]
    Unreadable {
        /// What the system reported.
        detail: String,
    },
    /// The last check of the checksums found these files changed: their content (or size)
    /// is not what was installed. The entry is not offered for use until it is repaired,
    /// removed, or a later check passes.
    #[error("the last check found other content in {}", crate::names::Quoted(.paths))]
    Changed {
        /// The paths of the files below `files`.
        paths: Vec<String>,
    },
}

/// What the folder of an entry holds.
pub(crate) enum Inspection {
    /// No folder.
    Absent,
    /// A folder that is not a complete installation.
    Damaged(Damage),
    /// A complete installation: the receipt is valid and every file has its size.
    Complete(Receipt),
}

/// The fault in a receipt, worded without the word "catalog".
fn receipt_detail(error: CatalogError) -> String {
    match error {
        CatalogError::Path { field, fault } => format!("{field}: {fault}"),
        CatalogError::Name { field, fault } => format!("{field}: {fault}"),
        CatalogError::Invalid { field, reason } => format!("{field}: {reason}"),
        other => other.to_string(),
    }
}

/// Reads and checks the receipt in `folder`, which has to be for the entry `id`.
pub(crate) fn read_receipt(
    layout: &Layout,
    folder: &Path,
    id: &str,
    limits: &CatalogLimits,
) -> Result<Receipt, Damage> {
    read_receipt_and_sum(layout, folder, id, limits).map(|(receipt, _)| receipt)
}

/// Reads and checks the receipt in `folder`, which has to be for the entry `id`, and gives
/// the SHA-256 checksum of its bytes with it.
pub(crate) fn read_receipt_and_sum(
    layout: &Layout,
    folder: &Path,
    id: &str,
    limits: &CatalogLimits,
) -> Result<(Receipt, String), Damage> {
    let invalid = |detail: String| Damage::InvalidReceipt { detail };
    let receipt_path = folder.join(RECEIPT_FILE);
    let bytes = match crate::pin::read_bounded(layout, &receipt_path, limits.max_catalog_bytes) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return Err(invalid(format!(
                "it is larger than {} bytes",
                limits.max_catalog_bytes
            )));
        }
        Err(error) if easylabs_ir::nothing_at(&receipt_path, &error) => {
            return Err(Damage::MissingReceipt);
        }
        Err(error) => return Err(invalid(error.to_string())),
    };
    let receipt: Receipt =
        json::decode(&bytes, RECEIPT_SCHEMA_VERSION).map_err(|fault| match fault {
            json::Fault::Syntax(detail) | json::Fault::Format(detail) => invalid(detail),
            json::Fault::Version(found) => invalid(format!("schema version {found}")),
        })?;
    if receipt.id != id {
        return Err(invalid(format!("it is for \"{}\"", receipt.id)));
    }
    check_version(&receipt.version, limits.max_name_bytes)
        .map_err(|fault| invalid(format!("version: {fault}")))?;
    for (field, value) in [("license", &receipt.license), ("source", &receipt.source)] {
        if let Some(value) = value {
            crate::catalog::check_text(field, value, limits.max_text_bytes)
                .map_err(|error| invalid(receipt_detail(error)))?;
        }
    }
    for dependency in &receipt.depends_on {
        check_entry_id(dependency, limits.max_name_bytes)
            .map_err(|fault| invalid(format!("depends_on: {fault}")))?;
    }
    check_file_list("files", id, &receipt.files, limits)
        .map_err(|error| invalid(receipt_detail(error)))?;
    Ok((receipt, crate::owned::sha256_hex(&bytes)))
}

/// Looks at the folder of the entry `id`: does it exist, is its receipt valid, does every
/// file of the receipt exist with its size, and did the last check of its checksums, if
/// one is noted for this receipt, find them all? Checksums are not computed here; that is
/// the job of `verify`, before every use.
pub(crate) fn inspect(layout: &Layout, id: &str, limits: &CatalogLimits) -> Inspection {
    match inspect_files(layout, id, limits) {
        (Inspection::Complete(receipt), Some(sum)) => {
            match crate::record::found(layout, id, &sum, limits) {
                Some(crate::record::Finding::Failed { paths }) => {
                    Inspection::Damaged(Damage::Changed { paths })
                }
                _ => Inspection::Complete(receipt),
            }
        }
        (inspection, _) => inspection,
    }
}

/// Whether the files of the complete entry `id` with `receipt` are as they were when
/// their checksums last matched.
pub(crate) fn checked(
    layout: &Layout,
    id: &str,
    receipt: &Receipt,
    limits: &CatalogLimits,
) -> crate::Checked {
    let Ok(folder) = layout.entry_folder(id) else {
        return crate::Checked::NotSince;
    };
    match read_receipt_and_sum(layout, &folder, id, limits) {
        Ok((again, sum)) if again == *receipt => {
            crate::record::freshness(layout, id, &sum, &receipt.files, limits)
        }
        _ => crate::Checked::NotSince,
    }
}

/// [`inspect`] without what the last check found, with the checksum of the receipt of a
/// complete entry.
pub(crate) fn inspect_files(
    layout: &Layout,
    id: &str,
    limits: &CatalogLimits,
) -> (Inspection, Option<String>) {
    // Nothing is looked at through a link, and the folders stay where they are meanwhile.
    let _pins = match crate::pin::store(layout) {
        Ok(pins) => pins,
        Err(error) => {
            return (
                Inspection::Damaged(Damage::Unreadable {
                    detail: error.to_string(),
                }),
                None,
            );
        }
    };
    let folder = match layout.entry_folder(id) {
        Ok(folder) => folder,
        Err(fault) => {
            return (
                Inspection::Damaged(Damage::InvalidReceipt {
                    detail: format!("the id is not valid: {fault}"),
                }),
                None,
            );
        }
    };
    match fs::symlink_metadata(&folder) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return (Inspection::Damaged(Damage::NotAFolder), None),
        Err(error)
            if easylabs_ir::nothing_at(&folder, &error) && !crate::journal::exists(layout, id) =>
        {
            return (Inspection::Absent, None);
        }
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => {
            return (Inspection::Damaged(Damage::Unfinished), None);
        }
        Err(error) => {
            return (
                Inspection::Damaged(Damage::Unreadable {
                    detail: error.to_string(),
                }),
                None,
            );
        }
    }
    if crate::journal::exists(layout, id) {
        return (Inspection::Damaged(Damage::Unfinished), None);
    }
    let (receipt, sum) = match read_receipt_and_sum(layout, &folder, id, limits) {
        Ok(read) => read,
        Err(damage) => return (Inspection::Damaged(damage), None),
    };
    let files = folder.join(FILES_FOLDER);
    for file in &receipt.files {
        let damage = match find_below(&files, &file.path) {
            Ok(Found::File(found)) if found == file.bytes => continue,
            Ok(Found::File(found)) => Damage::WrongSize {
                path: file.path.clone(),
                expected: file.bytes,
                found,
            },
            Ok(Found::Missing | Found::Folder | Found::Other) => Damage::MissingFile {
                path: file.path.clone(),
            },
            Err(error) => Damage::Unreadable {
                detail: error.to_string(),
            },
        };
        return (Inspection::Damaged(damage), None);
    }
    (Inspection::Complete(receipt), Some(sum))
}
