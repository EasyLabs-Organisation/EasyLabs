//! What putting an entry right takes: whether installing the version the catalog lists (a
//! load, a repair or an update) and removing the entry do what they promise, judged from
//! the folder of the entry as it is now.
//!
//! The state of an entry carries this judgement, and every install takes the same one
//! before it begins and once more before it changes the folder, so that an action is
//! offered only where it cures, and one that could not is refused before anything is
//! loaded.
//!
//! - A version is never replaced by the version of an older catalog. The receipt names
//!   the catalog it came from; it is read also when files of the entry are damaged, and
//!   one that names a newer catalog than the one in use stops every install from it
//!   ([`Reinstall::NewerCatalog`]).
//! - Files of the receipt that are not as it lists them, as far as that shows without
//!   reading them (another size, a folder or a link in their place) or as a noted check
//!   found (other content), are moved aside inside the folder of the entry by an install
//!   the person agreed to, and kept there ([`Reinstall::Ready`]).
//! - Anything that is not provably EasyLabs's and stands where a file of the entry goes is
//!   never moved or deleted; the person has to do that ([`Reinstall::MoveAway`]).

use crate::{
    CatalogLimits, Damage, FileSpec, Layout,
    layout::{FILES_FOLDER, RECEIPT_FILE, join_relative, list_below},
    names::path_key,
    owned::{Held, held},
    receipt::read_receipt_and_sum,
    record::{Finding, found},
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// What installing the version the catalog lists does to an entry now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reinstall {
    /// It puts that version in place. The paths in `set_aside` (below the folder of the
    /// entry) hold files of the receipt that are not as the receipt lists them; they are
    /// moved, inside the folder of the entry, to `changed-<n>/` with the first free `n`,
    /// and kept there. Anything else that is not EasyLabs's stays where it is.
    Ready {
        /// What is moved aside, as paths below the folder of the entry.
        set_aside: Vec<String>,
    },
    /// It is refused until the person moves or deletes these, paths below the folder of
    /// the entry ("." is the place of the folder itself): they are not provably EasyLabs's
    /// and stand where a file of the entry goes, so EasyLabs never moves or deletes them.
    MoveAway {
        /// What stands in the way, as paths below the folder of the entry.
        paths: Vec<String>,
    },
    /// It is refused: the installed version came from a newer catalog than the one in use,
    /// and installing from that would go back to an older version.
    NewerCatalog {
        /// The revision of the catalog the installed version came from.
        installed_from: u64,
        /// The revision of the catalog in use.
        current: u64,
    },
    /// It is refused: an interrupted change of the entry cannot be finished, or its folder
    /// cannot be read. EasyLabs changes nothing more there.
    Stuck {
        /// Why, as the system or the check of the journal said it.
        detail: String,
    },
}

/// What the actions on an entry do for it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Remedy {
    /// What installing the version the catalog lists does.
    pub install: Reinstall,
    /// Whether removing the entry deletes something in its folder: the files a valid
    /// receipt lists, as long as they are unchanged, and the receipt; without a valid
    /// receipt no file there is provably EasyLabs's, and only a folder that holds no file
    /// at all goes.
    pub remove: bool,
}

impl Remedy {
    /// Whether installing the version the catalog lists puts it in place.
    pub fn install_cures(&self) -> bool {
        matches!(self.install, Reinstall::Ready { .. })
    }

    fn stuck(detail: String) -> Self {
        Self {
            install: Reinstall::Stuck { detail },
            remove: false,
        }
    }
}

/// Changes whose journal could not be finished, by root and id, with the reason. An entry
/// listed here is shown as stuck until its journal is gone.
type StuckChanges = BTreeMap<(PathBuf, String), String>;

static STUCK: Mutex<StuckChanges> = Mutex::new(BTreeMap::new());

fn stuck_changes() -> MutexGuard<'static, StuckChanges> {
    STUCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Remembers that the journal of the entry `id` could not be finished, and why.
pub(crate) fn remember_stuck(layout: &Layout, id: &str, detail: String) {
    stuck_changes().insert((layout.root().to_path_buf(), id.to_owned()), detail);
}

/// Forgets that the journal of the entry `id` could not be finished: it was finished now.
pub(crate) fn forget_stuck(layout: &Layout, id: &str) {
    stuck_changes().remove(&(layout.root().to_path_buf(), id.to_owned()));
}

/// Judges what installing the files `new` of catalog revision `current` and removing do
/// for the entry `id` now. Only the receipt and the noted check are read; files are read
/// only where no receipt says what they are, to take over files with exactly the content
/// of the new ones.
pub(crate) fn assess(
    layout: &Layout,
    limits: &CatalogLimits,
    id: &str,
    new: &[FileSpec],
    current: u64,
) -> Remedy {
    let folder = match layout.entry_folder(id) {
        Ok(folder) => folder,
        Err(fault) => return Remedy::stuck(fault.to_string()),
    };
    if crate::journal::exists(layout, id) {
        let remembered = stuck_changes()
            .get(&(layout.root().to_path_buf(), id.to_owned()))
            .cloned();
        if let Some(detail) = remembered {
            return Remedy::stuck(detail);
        }
        // An install or a removal carries the change to its end before anything else.
        return match crate::journal::read(layout, id, limits) {
            Ok(_) => Remedy {
                install: Reinstall::Ready {
                    set_aside: Vec::new(),
                },
                remove: true,
            },
            Err(error) => Remedy::stuck(crate::install::unfinished(id, error).to_string()),
        };
    }
    let _pins = match crate::pin::store(layout) {
        Ok(pins) => pins,
        Err(error) => return Remedy::stuck(error.to_string()),
    };
    match fs::symlink_metadata(&folder) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Remedy {
                install: Reinstall::MoveAway {
                    paths: vec![crate::components::ROOT_SHOWN.to_owned()],
                },
                remove: false,
            };
        }
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => {
            return Remedy {
                install: Reinstall::Ready {
                    set_aside: Vec::new(),
                },
                remove: false,
            };
        }
        Err(error) => return Remedy::stuck(error.to_string()),
    }
    judge(layout, limits, id, &folder, new, current)
        .unwrap_or_else(|error| Remedy::stuck(error.to_string()))
}

/// What is at a place below the folder `files`, without following links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Missing,
    File(u64),
    Folder,
    /// A link or anything else that is neither a regular file nor a real folder.
    Other,
}

fn item(path: &Path) -> io::Result<Item> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(Item::File(metadata.len())),
        Ok(metadata) if metadata.is_dir() => Ok(Item::Folder),
        Ok(_) => Ok(Item::Other),
        Err(error) if easylabs_ir::nothing_at(path, &error) => Ok(Item::Missing),
        Err(error) => Err(error),
    }
}

/// Whether `inner` is `outer` or lies below it (keys of [`path_key`]).
fn at_or_below(inner: &str, outer: &str) -> bool {
    inner == outer || inner.starts_with(&format!("{outer}/"))
}

fn judge(
    layout: &Layout,
    limits: &CatalogLimits,
    id: &str,
    folder: &Path,
    new: &[FileSpec],
    current: u64,
) -> io::Result<Remedy> {
    let files = folder.join(FILES_FOLDER);
    let mut blocking: BTreeSet<String> = BTreeSet::new();
    // The files of a valid receipt, and the paths a noted check found changed.
    let (listed, failed, receipt_valid) = match read_receipt_and_sum(layout, folder, id, limits) {
        Ok((receipt, sum)) => {
            if let Some(installed_from) = receipt.catalog_revision
                && installed_from > current
            {
                return Ok(Remedy {
                    install: Reinstall::NewerCatalog {
                        installed_from,
                        current,
                    },
                    remove: true,
                });
            }
            let failed = match found(layout, id, &sum, limits) {
                Some(Finding::Failed { paths }) => paths,
                _ => Vec::new(),
            };
            (receipt.files, failed, true)
        }
        Err(Damage::MissingReceipt) => (Vec::new(), Vec::new(), false),
        Err(Damage::InvalidReceipt { .. }) => {
            blocking.insert(RECEIPT_FILE.to_owned());
            (Vec::new(), Vec::new(), false)
        }
        Err(other) => return Err(io::Error::other(other.to_string())),
    };
    let remove = receipt_valid || list_below(folder)?.is_empty();
    match item(&files)? {
        Item::Missing | Item::Folder => {}
        Item::File(_) | Item::Other => {
            blocking.insert(FILES_FOLDER.to_owned());
            return Ok(Remedy {
                install: Reinstall::MoveAway {
                    paths: blocking.into_iter().collect(),
                },
                remove,
            });
        }
    }
    let failed: BTreeSet<String> = failed.iter().map(|path| path_key(path)).collect();
    let new_keys: Vec<String> = new.iter().map(|spec| path_key(&spec.path)).collect();

    // Each listed file is EasyLabs's as far as it shows (it goes when the new version
    // comes), or detectably not as listed (it is moved aside where the new version needs
    // its place), or missing.
    let mut going: BTreeSet<String> = BTreeSet::new();
    let mut aside: BTreeMap<String, String> = BTreeMap::new();
    for spec in &listed {
        let key = path_key(&spec.path);
        let deviates = match item(&join_relative(&files, &spec.path))? {
            Item::Missing => continue,
            Item::File(size) => size != spec.bytes || failed.contains(&key),
            Item::Folder | Item::Other => true,
        };
        if !deviates {
            going.insert(key);
        } else if new_keys
            .iter()
            .any(|new| at_or_below(new, &key) || at_or_below(&key, new))
        {
            aside.insert(key, format!("{FILES_FOLDER}/{}", spec.path));
        }
    }
    // A place is free for a new file once what goes and what is moved aside is gone.
    let leaves = |key: &str| going.contains(key) || aside.contains_key(key);
    for spec in new {
        let parts: Vec<&str> = spec.path.split('/').collect();
        let mut path = files.clone();
        for (index, part) in parts.iter().enumerate() {
            path.push(part);
            let so_far = parts[..=index].join("/");
            let key = path_key(&so_far);
            let last = index + 1 == parts.len();
            let found = item(&path)?;
            if found == Item::Missing || leaves(&key) {
                break;
            }
            match found {
                Item::Folder if !last => continue,
                Item::Folder => {
                    // A folder where the file goes is free only if it holds files and all
                    // of them go: then it is emptied and goes with them. An empty folder
                    // stays, as anything EasyLabs did not empty itself.
                    let inside = list_below(&path)?;
                    if inside.is_empty()
                        || !inside
                            .iter()
                            .all(|below| leaves(&path_key(&format!("{so_far}/{below}"))))
                    {
                        blocking.insert(format!("{FILES_FOLDER}/{so_far}"));
                    }
                }
                Item::File(size)
                    if last
                        && !receipt_valid
                        && size == spec.bytes
                        && held(layout, &files, spec, limits)? == Held::Own => {}
                _ => {
                    blocking.insert(format!("{FILES_FOLDER}/{so_far}"));
                }
            }
            break;
        }
    }
    let install = if blocking.is_empty() {
        Reinstall::Ready {
            set_aside: aside.into_values().collect(),
        }
    } else {
        Reinstall::MoveAway {
            paths: blocking.into_iter().collect(),
        }
    };
    Ok(Remedy { install, remove })
}
