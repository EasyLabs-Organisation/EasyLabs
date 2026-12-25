//! Names and descriptions of the elements in the accessibility tree, kept between frames.
//!
//! egui wants every element of the tree again in every frame, but its name and description
//! change only with the content: a node that only moved, or a view that only panned, keeps
//! its texts. They are made anew only for elements that came into sight and after a change
//! that touches them: nodes, wires or groups added, removed or rewired, a node's block or
//! parameters, other ports or titles of the blocks, a new answer of the core, another
//! language. Texts not used in a frame are dropped, so the store never holds more than about
//! one frame of elements.

use easylabs_graph_model::{Annotations, GraphDoc, PortAddr, PortCatalog, WireId};
use easylabs_ir::{Language, NodeId};
use std::collections::{HashMap, HashSet};

/// What one element is, for finding its texts again.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum ElementKey {
    /// The canvas itself.
    Canvas,
    /// A node.
    Node(NodeId),
    /// A port of a node.
    Port(PortAddr),
    /// A wire.
    Wire(WireId),
    /// A place of the model output node.
    Slot(usize),
    /// A group of nodes.
    Group(String),
}

impl ElementKey {
    /// The node the element belongs to, if any.
    fn node(&self) -> Option<&NodeId> {
        match self {
            Self::Node(node) => Some(node),
            Self::Port(port) => Some(port.node()),
            _ => None,
        }
    }
}

/// What the kept texts were made for, beyond the revision of the document.
#[derive(Debug, Clone)]
struct MadeFor {
    /// The answer of the core, whole: a graph that did not change can be checked again, and the
    /// answer name other problems or other shapes, as many as before.
    annotations: Option<Annotations>,
    /// Whether the answer was current: texts of problems say when it is not.
    current: bool,
    /// The ports and titles of the blocks ([`PortCatalog::stamp`]).
    catalog: u64,
    language: Language,
}

/// The kept texts: name and joined description per element.
#[derive(Debug, Clone, Default)]
pub(crate) struct Descriptions {
    made_for: Option<MadeFor>,
    revision: u64,
    kept: HashMap<ElementKey, (String, String)>,
    used: HashMap<ElementKey, (String, String)>,
    made: usize,
}

impl Descriptions {
    /// Starts a frame: forgets what the changes since the last frame touch.
    pub(crate) fn begin(
        &mut self,
        doc: &GraphDoc,
        annotations: Option<&Annotations>,
        catalog: &PortCatalog,
        language: Language,
    ) {
        // What the last frame used is what this frame may keep.
        self.kept = std::mem::take(&mut self.used);
        self.made = 0;
        let (current, catalog) = (
            annotations.is_some_and(|found| found.is_current(doc)),
            catalog.stamp(),
        );
        let same = self.made_for.as_ref().is_some_and(|before| {
            before.annotations.as_ref() == annotations
                && before.current == current
                && before.catalog == catalog
                && before.language == language
        });
        let changes = doc.changes_since(self.revision);
        if !same || changes.structure || changes.wiring || changes.groups {
            self.kept.clear();
        } else if !changes.nodes.is_empty() {
            let touched: HashSet<&NodeId> = changes.nodes.iter().collect();
            self.kept
                .retain(|key, _| key.node().is_none_or(|node| !touched.contains(node)));
            if !changes.edited.is_empty() {
                // A collapsed group names the blocks in it.
                self.kept
                    .retain(|key, _| !matches!(key, ElementKey::Group(_)));
            }
            // The canvas names the number of problems, which may name nodes.
            self.kept.remove(&ElementKey::Canvas);
        }
        if !same {
            self.made_for = Some(MadeFor {
                annotations: annotations.cloned(),
                current,
                catalog,
                language,
            });
        }
        self.revision = doc.revision();
    }

    /// The texts of `key`, kept or made now with `make`.
    pub(crate) fn get(
        &mut self,
        key: ElementKey,
        make: impl FnOnce() -> Option<(String, String)>,
    ) -> Option<(String, String)> {
        let found = match self.kept.remove(&key) {
            Some(found) => found,
            None => {
                self.made += 1;
                make()?
            }
        };
        self.used.insert(key, found.clone());
        Some(found)
    }

    /// How many texts were made in this frame.
    pub(crate) fn made(&self) -> usize {
        self.made
    }
}
