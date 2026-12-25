//! The two files of a block as they are, for a run that keeps copies of them, and taking a
//! source into the description that another program changed.

use crate::{
    BlockLimits, BlockManifest, BlocksError, RunSource, approval_fingerprint,
    create::{read_manifest_bytes, read_source},
    names,
    paths::{self, Budget, Folder},
    project::{collisions, manifest_names},
    save,
};
use easylabs_ir::{BlockId, fingerprint};
use std::path::Path;

/// Both files of one block, read together: the source has the checksum the description
/// states. Nothing of them was compiled or run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockFiles {
    /// What a run records of the block. [`RunSource::file`] is the name the description
    /// gives the source, also if a save could not give it that name yet, so that a copy of
    /// both files under the names recorded here is a whole block again.
    pub record: RunSource,
    /// The bytes of the description.
    pub description: Vec<u8>,
    /// The text of the source.
    pub source: String,
}

/// Reads the files of the block `id` of the project at `root`, without compiling or running
/// anything of them. `None` if the project describes no such block, and for an id that
/// starts with `std.`, which always is that of a built-in block.
///
/// A folder that holds copies of both files under [`RunSource::description_file`] and
/// [`RunSource::file`] loads the block with [`load_blocks`](crate::load_blocks) as the
/// project does.
///
/// # Errors
///
/// The faults of reading the description and the source, among them
/// [`BlocksError::SourceChanged`], and [`BlocksError::IdCollides`].
pub fn block_files(
    root: &Path,
    id: &BlockId,
    limits: &BlockLimits,
) -> Result<Option<BlockFiles>, BlocksError> {
    if names::is_built_in(id) {
        return Ok(None);
    }
    let folder = Folder::open(root)?;
    let (manifest, description) = match read_manifest_bytes(&folder, id, limits) {
        Ok(read) => read,
        Err(BlocksError::UnknownBlock { .. }) => return Ok(None),
        Err(error) => return Err(error),
    };
    let name = BlockManifest::file_name(id);
    let names = manifest_names(&folder, limits.max_blocks)?;
    if let Some(other) = collisions(&names).remove(&name) {
        return Err(BlocksError::IdCollides {
            block: id.clone(),
            other,
        });
    }
    let source = read_source(&folder, &manifest, limits)?;
    Ok(Some(BlockFiles {
        record: RunSource {
            id: id.clone(),
            file: paths::shown(&manifest.source.file),
            sha256: manifest.source.sha256,
            description_file: paths::shown(&name),
            description_sha256: fingerprint(&description),
            fingerprint: approval_fingerprint(&description, source.as_bytes()),
        },
        description,
        source,
    }))
}

/// Takes the source of the block `id` as it is now into the description, if another
/// program changed it: the description then states its checksum, and the parameters of a
/// formula that can be read follow the formula. Says whether there was anything to take.
///
/// It is for a person's own project, in which an editor saved the source. Only the
/// description is written; the source file stays the editor's, so a newer text it saves at
/// the same moment is never lost, but found changed again.
///
/// # Errors
///
/// As [`write_source`](crate::write_source), without [`BlocksError::Outdated`].
pub fn accept_source(root: &Path, id: &BlockId, limits: &BlockLimits) -> Result<bool, BlocksError> {
    let folder = Folder::lock(root, false)?;
    let (manifest, _) = read_manifest_bytes(&folder, id, limits)?;
    let read = save::read_named(
        &folder,
        id,
        &manifest.source.file,
        &manifest.source.sha256,
        limits.max_file_bytes,
        &mut Budget::unbounded(),
    )?;
    if read.sha256 == manifest.source.sha256 {
        return Ok(false);
    }
    save::describe_source(&folder, id, manifest, &read.text, limits)?;
    Ok(true)
}
