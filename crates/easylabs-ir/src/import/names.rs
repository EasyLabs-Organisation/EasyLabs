//! Names of the earlier formats as identifiers of the current one.

use super::ImportError;
use crate::{IdentifierFault, NodeId, graph_error::preview, identifier::check_characters};
use std::collections::{BTreeMap, BTreeSet};

/// `name` as an identifier: unchanged if it is one, with `_` in front if only its first
/// character stands in the way.
pub(super) fn import_name(name: &str) -> Result<String, ImportError> {
    let refused = |reason| ImportError::InvalidName {
        name: preview(name),
        reason,
    };
    match check_characters(name) {
        Ok(()) => Ok(name.to_owned()),
        Err(IdentifierFault::InvalidStart { .. }) => {
            let prefixed = format!("_{name}");
            check_characters(&prefixed).map_err(refused)?;
            Ok(prefixed)
        }
        Err(reason) => Err(refused(reason)),
    }
}

/// The nodes of a file: the name each had in the file and the id it has in the graph.
#[derive(Default)]
pub(super) struct NodeNames {
    by_old_name: BTreeMap<String, NodeId>,
    taken: BTreeSet<NodeId>,
}

impl NodeNames {
    /// Registers the node the file calls `old_name` and returns its id in the graph.
    pub(super) fn add(&mut self, old_name: &str) -> Result<NodeId, ImportError> {
        let id = NodeId::new(import_name(old_name)?);
        let fresh_id = self.taken.insert(id.clone());
        let fresh_name = self
            .by_old_name
            .insert(old_name.to_owned(), id.clone())
            .is_none();
        if fresh_id && fresh_name {
            Ok(id)
        } else {
            Err(ImportError::DuplicateNode {
                node: preview(id.as_str()),
            })
        }
    }

    /// The id of the node the file calls `target`, which `referrer` refers to.
    pub(super) fn find(&self, referrer: &str, target: &str) -> Result<NodeId, ImportError> {
        self.by_old_name
            .get(target)
            .cloned()
            .ok_or_else(|| ImportError::UnknownNode {
                node: preview(referrer),
                target: preview(target),
            })
    }
}
