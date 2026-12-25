//! Which catalog is in use, and "check for updates".

use crate::{
    Catalog, CatalogError, CatalogLimits, CatalogOrigin, Components, Layout, Source, SourceError,
    StoreError, UpdateError, lock::Held,
};
use easylabs_ir::{WriteOptions, write_atomic};
use std::{
    fs,
    io::{self, Read},
    sync::{Arc, PoisonError},
};

/// What "check for updates" did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogUpdate {
    /// The catalog of the source is newer and is now in use and stored.
    Updated {
        /// The revision before.
        from: u64,
        /// The revision now.
        to: u64,
    },
    /// The source offers the catalog in use.
    UpToDate {
        /// The revision in use.
        revision: u64,
    },
}

/// Picks the catalog to use at start: the stored one if it is valid and newer than the one
/// that ships, else the one that ships.
pub(crate) fn choose_catalog(
    layout: &Layout,
    built_in: Catalog,
    limits: &CatalogLimits,
) -> Result<(Catalog, CatalogOrigin), StoreError> {
    let path = layout.catalog_file();
    let bytes =
        match fs::symlink_metadata(&path) {
            Err(error) if easylabs_ir::nothing_at(&path, &error) => {
                return Ok((built_in, CatalogOrigin::BuiltIn));
            }
            _ => crate::pin::read_bounded(layout, &path, limits.max_catalog_bytes).map_err(
                |error| StoreError::Io {
                    operation: "reading",
                    path: crate::journal::shown(layout, &path),
                    detail: error.to_string(),
                },
            )?,
        };
    let stored = match bytes {
        Some(bytes) => Catalog::from_json(&bytes, limits),
        None => Err(CatalogError::TooLarge {
            limit: limits.max_catalog_bytes,
        }),
    };
    Ok(match stored {
        Ok(stored) if stored.revision() > built_in.revision() => (stored, CatalogOrigin::Stored),
        Ok(stored) if stored.revision() < built_in.revision() => {
            let origin = CatalogOrigin::BuiltInNewerThanStored {
                stored: stored.revision(),
            };
            (built_in, origin)
        }
        Ok(_) => (built_in, CatalogOrigin::BuiltIn),
        Err(error) => (
            built_in,
            CatalogOrigin::BuiltInBecauseStoredInvalid { error },
        ),
    })
}

/// The stored catalog, if there is a valid one.
fn stored_catalog(layout: &Layout, limits: &CatalogLimits) -> Option<Catalog> {
    let bytes = crate::pin::read_bounded(layout, &layout.catalog_file(), limits.max_catalog_bytes)
        .ok()??;
    Catalog::from_json(&bytes, limits).ok()
}

/// Puts the stored catalog in use if it is valid and newer than `current`: another value or
/// process on the same root stored it meanwhile. The caller holds the catalog lock.
fn take_stored_if_newer(
    layout: &Layout,
    limits: &CatalogLimits,
    current: &mut (Arc<Catalog>, CatalogOrigin),
) {
    if let Some(stored) = stored_catalog(layout, limits)
        && stored.revision() > current.0.revision()
    {
        *current = (Arc::new(stored), CatalogOrigin::Stored);
    }
}

/// Reads the catalog the source offers, never more than `max_bytes` bytes.
fn fetch(source: &dyn Source, max_bytes: u64) -> Result<Vec<u8>, UpdateError> {
    let download = source.open_catalog()?;
    let too_large = CatalogError::TooLarge { limit: max_bytes };
    if download.length > max_bytes {
        return Err(too_large.into());
    }
    let mut bytes = Vec::new();
    download
        .reader
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| SourceError::Io {
            what: "the catalog".to_owned(),
            detail: error.to_string(),
        })?;
    if u64::try_from(bytes.len()).map_or(true, |length| length > max_bytes) {
        return Err(too_large.into());
    }
    Ok(bytes)
}

impl Components {
    /// Takes the turn on the stored catalog, waiting for another value or process that
    /// stores one, and puts in use a catalog stored meanwhile that is newer than the one in
    /// use. Returns the turn, which keeps others from storing a catalog while it is held,
    /// and the catalog now in use.
    pub(crate) fn current_catalog(&self) -> Result<(Held, Arc<Catalog>), io::Error> {
        let turn = crate::lock::catalog(&self.layout)?;
        let mut guard = self.catalog.write().unwrap_or_else(PoisonError::into_inner);
        take_stored_if_newer(&self.layout, &self.limits, &mut guard);
        let current = Arc::clone(&guard.0);
        drop(guard);
        Ok((turn, current))
    }

    /// Asks `source` for its catalog and takes it if it is valid and newer than the one in
    /// use. A taken catalog is stored, so that the next start uses it too.
    ///
    /// Refused are: a catalog that is not valid under the limits, an older revision (so a
    /// source cannot roll the list back), and the same revision with other content.
    ///
    /// Other values and processes on the same root take turns here, and a catalog that one
    /// of them stored meanwhile counts as the current one: a stored catalog is never
    /// replaced by an older one.
    pub fn check_for_updates(&self, source: &dyn Source) -> Result<CatalogUpdate, UpdateError> {
        let bytes = fetch(source, self.limits.max_catalog_bytes)?;
        let offered = Catalog::from_json(&bytes, &self.limits)?;
        let lock_path = self.layout.locks();
        let _turn = crate::lock::catalog(&self.layout).map_err(|error| UpdateError::Store {
            path: crate::journal::shown(&self.layout, &lock_path),
            detail: error.to_string(),
        })?;
        let mut guard = self.catalog.write().unwrap_or_else(PoisonError::into_inner);
        take_stored_if_newer(&self.layout, &self.limits, &mut guard);
        let current = Arc::clone(&guard.0);
        if offered.revision() < current.revision() {
            return Err(UpdateError::Older {
                current: current.revision(),
                offered: offered.revision(),
            });
        }
        if offered.revision() == current.revision() {
            return if offered.fingerprint()? == current.fingerprint()? {
                Ok(CatalogUpdate::UpToDate {
                    revision: current.revision(),
                })
            } else {
                Err(UpdateError::Conflict {
                    revision: current.revision(),
                })
            };
        }
        // The bytes as they came and were checked, not a new rendering of them: they are
        // known to be within the limit. Read back once, so that the next start uses them.
        let path = self.layout.catalog_file();
        let shown = crate::journal::shown(&self.layout, &path);
        write_atomic(&path, &bytes, WriteOptions { overwrite: true }).map_err(|error| {
            UpdateError::Store {
                path: shown.clone(),
                detail: error.to_string(),
            }
        })?;
        if stored_catalog(&self.layout, &self.limits).map(|stored| stored.revision())
            != Some(offered.revision())
        {
            return Err(UpdateError::Store {
                path: shown,
                detail: "the stored catalog cannot be read back".to_owned(),
            });
        }
        let update = CatalogUpdate::Updated {
            from: current.revision(),
            to: offered.revision(),
        };
        *guard = (Arc::new(offered), CatalogOrigin::Stored);
        Ok(update)
    }
}
