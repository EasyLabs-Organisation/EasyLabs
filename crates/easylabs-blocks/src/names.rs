//! The names of the files of a block. Every file of the folder `blocks` belongs to exactly
//! one block, and its name says which.
//!
//! | File | Name |
//! |---|---|
//! | description | `<id>.block.json` |
//! | source | `<id>.formula` or `<id>.rhai` |
//! | copy of the starting point of a variant | `<id>.formula.origin` or `<id>.rhai.origin` |
//! | one of these two while it is being written | its name and `.next` |
//! | the same for a new block | its name, `.<process>-<number>` and `.next` |
//!
//! The endings differ in their last part (`json`, `formula`, `rhai`, `origin`, `next`), and
//! each last part belongs to one kind of file (for `next`: the part before it), so a name
//! has one ending only, and the id is what stands before it. Two blocks therefore never
//! share a file, also when one id is another one with a suffix, such as `w` and `w.origin`.

use crate::{BlockManifest, BlocksError, SourceLanguage};
use easylabs_ir::BlockId;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// The end of the name of a file while it is being written.
const PENDING: &str = ".next";
/// The end of the name of the copy of the starting point of a variant.
const START: &str = ".origin";

/// How the ids of the blocks that ship with EasyLabs start.
pub(crate) const BUILT_IN_FAMILY: &str = "std.";

/// Whether `id` belongs to the family of the blocks that ship with EasyLabs, in any case of
/// its letters: in a list, `std.Momentum` looks like the built-in `std.momentum`.
pub(crate) fn is_built_in(id: &BlockId) -> bool {
    id.as_str()
        .get(..BUILT_IN_FAMILY.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(BUILT_IN_FAMILY))
}

/// Refuses an id of the family of the blocks that ship with EasyLabs, in any case of its
/// letters, for a block of a project.
///
/// # Errors
///
/// [`BlocksError::ReservedId`].
pub fn check_own_id(id: &BlockId) -> Result<(), BlocksError> {
    if is_built_in(id) {
        return Err(BlocksError::ReservedId { block: id.clone() });
    }
    Ok(())
}

/// The source of the block `id` in `language`: `<id>.<extension>`.
pub(crate) fn source(id: &BlockId, language: SourceLanguage) -> String {
    format!("{id}.{}", language.extension())
}

/// The file `name` (a source or a copy of a starting point) while it is being written:
/// `<name>.next`. A file of this name belongs to the writing of the file `name`, never to
/// a person, so a new write may replace it.
pub(crate) fn pending(name: &str) -> String {
    format!("{name}{PENDING}")
}

/// The file `name` of a new block while it is being written, under a name no other window
/// and no other machine uses at the same time: `<name>.<process>-<number>.next`. Two
/// windows that make a block of the same name so never write, take or remove each other's
/// files.
pub(crate) fn own_pending(name: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // The time keeps apart two machines whose processes have the same number.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_nanos()).unwrap_or(0));
    let number = now.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
    format!("{name}.{}-{number}{PENDING}", std::process::id())
}

/// Whether `candidate` is a name [`own_pending`] gives for the file `name`.
pub(crate) fn is_own_pending(candidate: &str, name: &str) -> bool {
    let number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    candidate
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(PENDING))
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(process, count)| number(process) && number(count))
}

/// Whether `name` is the name of a file while it is being written.
pub(crate) fn is_pending(name: &str) -> bool {
    name.ends_with(PENDING)
}

/// The copy of the starting point of the variant `id`: `<id>.<extension>.origin`.
pub(crate) fn start(id: &BlockId, language: SourceLanguage) -> String {
    format!("{}{START}", source(id, language))
}

/// Every name a file of the block `id` can have, the description first.
pub(crate) fn all(id: &BlockId) -> Vec<String> {
    let mut names = vec![BlockManifest::file_name(id)];
    for language in [SourceLanguage::Formula, SourceLanguage::Script] {
        for name in [source(id, language), start(id, language)] {
            names.push(pending(&name));
            names.push(name);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The ids whose files are compared: ids that are other ids with an ending added.
    const IDS: [&str; 11] = [
        "w",
        "w.origin",
        "w.formula",
        "w.rhai",
        "w.next",
        "w.block",
        "w.formula.origin",
        "w.rhai.next",
        "w.formula.origin.next",
        "w.block.json",
        "w.json",
    ];

    #[test]
    fn no_two_blocks_share_a_file_name() {
        let mut owner: BTreeMap<String, &str> = BTreeMap::new();
        for id in IDS {
            for name in all(&BlockId::new(id)) {
                if let Some(other) = owner.insert(name.clone(), id) {
                    panic!("{name} belongs to {other} and to {id}");
                }
            }
        }
        assert_eq!(owner.len(), IDS.len() * 9);
    }

    #[test]
    fn a_name_of_one_writing_belongs_to_one_file_only() {
        let first = own_pending("w.formula");
        assert_ne!(first, own_pending("w.formula"));
        assert!(
            is_own_pending(&first, "w.formula") && is_pending(&first),
            "{first}"
        );
        for id in IDS {
            for name in all(&BlockId::new(id)) {
                assert_ne!(name, first);
                assert_eq!(is_own_pending(&first, &name), name == "w.formula", "{name}");
                assert!(!is_own_pending(&name, "w.formula"), "{name}");
            }
        }
        for other in [
            "w.formula.next",
            "w.formula.-1.next",
            "w.formula.1.next",
            "w.formula.1-2",
        ] {
            assert!(!is_own_pending(other, "w.formula"), "{other}");
        }
    }
}
