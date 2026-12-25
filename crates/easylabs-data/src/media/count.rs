//! Counting what a folder holds before it is taken in.

use crate::{
    DataError, DataLimits,
    dataset::is_link,
    media::{import::source_folder, names::check_media_name},
    progress::{ProgressFn, Reporter, Stage},
};
use std::fs;

/// After how many entries at least the progress of counting is reported.
const REPORTED_ENTRIES: u64 = 1_000;

/// How much a folder holds, as [`count_media_folder`] counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaFolderCount {
    /// The files in the folder and the subfolders looked into, whatever they hold.
    pub files: u64,
    /// Everything an import looks at: files, subfolders and links. This is what
    /// `limits.media.max_source_entries` bounds.
    pub entries: u64,
    /// Whether everything was counted; `false` if there is more than was to be counted.
    pub complete: bool,
}

/// Counts what an import ([`import_media`](crate::import_media)) of the folder `source` would
/// look at, at most `most` entries, without opening a file.
///
/// The same subfolders are looked into as by the import: at most `limits.media.max_depth`
/// deep, none behind a link, none whose name cannot be used and none that cannot be read. How
/// many of the files are pictures, sounds or videos only the import finds out, because it
/// takes reading them. `progress` hears of it as [`Stage::Collecting`] and can cancel.
pub fn count_media_folder(
    source: &std::path::Path,
    limits: &DataLimits,
    most: u64,
    progress: &mut ProgressFn<'_>,
) -> Result<MediaFolderCount, DataError> {
    limits.check()?;
    let (root, shown) = source_folder(source)?;
    let mut reporter = Reporter::new(progress, Stage::Collecting, most);
    reporter.report(0)?;
    let mut count = MediaFolderCount {
        files: 0,
        entries: 0,
        complete: true,
    };
    let mut open = vec![(root, String::new(), 0_usize)];
    while let Some((folder, prefix, depth)) = open.pop() {
        let listing = match fs::read_dir(&folder) {
            Ok(listing) => listing,
            Err(error) if prefix.is_empty() => {
                return Err(DataError::io_at(&shown, "listing the folder", &error));
            }
            Err(_) => continue,
        };
        for entry in listing {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) if prefix.is_empty() => {
                    return Err(DataError::io_at(&shown, "listing the folder", &error));
                }
                Err(_) => break,
            };
            if count.entries >= most {
                count.complete = false;
                return Ok(count);
            }
            count.entries += 1;
            if count.entries.is_multiple_of(REPORTED_ENTRIES) {
                reporter.report(count.entries)?;
            }
            let path = entry.path();
            let Ok(found) = path.symlink_metadata() else {
                continue;
            };
            if is_link(&found) {
                continue;
            }
            if !found.is_dir() {
                count.files += 1;
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(|name| {
                if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}/{name}")
                }
            }) else {
                continue;
            };
            if depth < limits.media.max_depth && check_media_name(&name, &limits.media).is_ok() {
                open.push((path, name, depth + 1));
            }
        }
        reporter.report(count.entries)?;
    }
    Ok(count)
}
