//! What the person agrees to with one click.

use crate::{Components, Entry, InstallError};
use serde::Serialize;

/// One entry of one catalog, as it is shown before the click: source, version, licence,
/// every file with its size and SHA-256 checksum, and the entries it needs.
///
/// [`Components::install`] takes the offer the person agreed to and installs exactly it:
/// if the catalog lists the entry differently by then (another version, source, licence,
/// file, size or checksum, or other dependencies), nothing is installed
/// ([`InstallError::OfferChanged`]) and the new offer has to be shown again. Every file is
/// checked against the offer while it is loaded. The receipt keeps version, source,
/// licence and files of what was installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offer {
    /// The entry as the catalog lists it.
    pub entry: Entry,
    /// The revision of the catalog the offer was taken from.
    pub catalog_revision: u64,
}

impl Offer {
    /// The id of the entry.
    pub fn id(&self) -> &str {
        &self.entry.id
    }

    /// The size of all its files together, in bytes.
    pub fn total_bytes(&self) -> u64 {
        self.entry.total_bytes()
    }
}

impl Components {
    /// The offer of the entry `id` in the catalog in use, to show before the click. A
    /// catalog another value or process stored meanwhile is taken first if it is newer.
    pub fn offer(&self, id: &str) -> Result<Offer, InstallError> {
        let (_turn, catalog) = self.current_catalog().map_err(|error| InstallError::Io {
            operation: "locking",
            path: crate::journal::shown(&self.layout, &self.layout.locks()),
            detail: error.to_string(),
        })?;
        let entry = catalog
            .entry(id)
            .ok_or_else(|| InstallError::UnknownEntry { id: id.to_owned() })?;
        Ok(Offer {
            entry: entry.clone(),
            catalog_revision: catalog.revision(),
        })
    }
}
