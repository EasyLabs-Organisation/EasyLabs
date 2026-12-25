//! What every change to the files of a project needs first: the project read again from
//! disk, and the approval of the user to change it.

use crate::{Core, CoreError, Project};
use easylabs_ir::{Limits, MAX_JSON_BYTES, TrustError};

impl Core {
    /// `project` read again from its folder, with the limits of the profile in effect for
    /// it. A folder that is open for reading only is refused: the files of a project from
    /// elsewhere are not changed before the user allowed runs in it.
    pub(crate) fn writable(&self, project: &Project) -> Result<(Project, Limits), CoreError> {
        let project = self.open_project(&project.folder)?;
        let Some(profile) = project.effective.profile() else {
            return Err(CoreError::Trust(TrustError::ReadOnly));
        };
        let limits = profile.limits(&self.config().hardware);
        Ok((project, limits))
    }
}

/// The most bytes a JSON file of a project is read or written with: what the profile allows,
/// and never more than a JSON document may have ([`MAX_JSON_BYTES`]). A writer keeps the
/// bound its reader keeps, so what the core writes it reads again; and a reader refuses a
/// larger file before it reads it, also where the profile sets no bound.
pub(crate) fn json_bytes(limits: &Limits) -> u64 {
    limits
        .files
        .max_file_bytes
        .min(u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX))
}

/// Refuses to write `bytes` as the JSON file `relative` if they could not be read again
/// ([`json_bytes`]).
pub(crate) fn check_json_size(
    bytes: &[u8],
    relative: &str,
    limits: &Limits,
) -> Result<(), CoreError> {
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let most = json_bytes(limits);
    if size > most {
        return Err(CoreError::Invalid {
            what: format!("the file \"{relative}\""),
            reason: format!("it would have {size} bytes, more than the {most} bytes it may have"),
        });
    }
    Ok(())
}

/// `relative` split into the folder `folder`, a name and the ending `suffix`, if it has
/// exactly that form and the name is a file identifier.
pub(crate) fn name_in(
    relative: &str,
    folder: &str,
    suffix: &str,
    limits: &Limits,
) -> Result<String, CoreError> {
    let refused = |reason: String| CoreError::Invalid {
        what: format!("the path \"{}\"", easylabs_ir::printable(relative)),
        reason,
    };
    let name = relative
        .strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|rest| rest.strip_suffix(suffix))
        .ok_or_else(|| refused(format!("it has to be {folder}/<name>{suffix}")))?;
    easylabs_ir::check_file_identifier(name, limits.graph.max_identifier_bytes)
        .map_err(|fault| refused(format!("the name is not usable: {fault}")))?;
    Ok(name.to_owned())
}
