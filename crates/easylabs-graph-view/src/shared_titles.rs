//! The titles several nodes of a graph have. Such a title does not say which node is meant, so
//! the name of the node stands behind it.
//!
//! Looking for them costs time in proportion to the graph, so it happens only after a change of
//! the graph or of the blocks.

use easylabs_graph_model::{GraphDoc, PortCatalog};
use std::collections::HashSet;

/// The titles several nodes of one document have. Kept between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedTitles {
    titles: HashSet<String>,
    /// The revision of the document and the stamp of the blocks they were last looked for in.
    found_in: Option<(u64, u64)>,
    /// How often the titles were other ones than before.
    version: u64,
}

impl SharedTitles {
    /// Looks for the titles in `doc` as it is now, with the titles its blocks have in `catalog`.
    pub(crate) fn follow(&mut self, doc: &GraphDoc, catalog: &PortCatalog) {
        let now = Some((doc.revision(), catalog.stamp()));
        if self.found_in == now {
            return;
        }
        self.found_in = now;
        let titles = catalog.shared_titles(doc.graph());
        let same = titles.len() == self.titles.len()
            && titles.iter().all(|title| self.titles.contains(*title));
        if !same {
            self.titles = titles.into_iter().map(str::to_owned).collect();
            self.version += 1;
        }
    }

    /// Whether several nodes have `title`.
    pub(crate) fn contains(&self, title: &str) -> bool {
        self.titles.contains(title)
    }

    /// A number that stays the same as long as the titles do.
    pub(crate) fn version(&self) -> u64 {
        self.version
    }
}
