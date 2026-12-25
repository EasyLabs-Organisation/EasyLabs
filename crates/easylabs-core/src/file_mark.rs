//! What tells that a file changed without reading it: its size and its time.

use std::{fs::Metadata, time::UNIX_EPOCH};

/// A line about the file `name`, which is as `found` says: another one once the file has
/// another size or another time.
pub(crate) fn line(name: &str, found: &Metadata) -> String {
    let changed = found
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    format!("{name}\n{}\n{changed}\n", found.len())
}
