//! Finding nodes by name and going to them, wherever they are on the canvas: the way to a
//! node that is out of sight (and therefore not drawn) besides the arrow keys.

use crate::{
    CanvasPoint, EditorContext, EditorOutcome, EditorState, Focus, Gesture, GraphDoc, PortCatalog,
};
use easylabs_ir::NodeId;

/// The nodes whose id or block title contains `query`, ignoring case, in the order of the
/// node list. An empty query finds nothing.
pub fn find_nodes(doc: &GraphDoc, catalog: &PortCatalog, query: &str) -> Vec<NodeId> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    doc.graph()
        .nodes
        .iter()
        .filter(|node| {
            node.id.as_str().to_lowercase().contains(&query)
                || catalog
                    .ports_of(node, doc.graph())
                    .title
                    .to_lowercase()
                    .contains(&query)
        })
        .map(|node| node.id.clone())
        .collect()
}

impl EditorState {
    /// Puts the focus on `node`, moves the view so that it is in sight and says where the
    /// focus is, as after a step with the arrow keys. Nothing happens for an unknown node.
    pub fn focus_node(&mut self, context: &EditorContext<'_>, node: &NodeId) -> EditorOutcome {
        self.reconcile(context);
        if !context.doc.contains(node) {
            return EditorOutcome::default();
        }
        self.connect = None;
        self.focus_on(context, Focus::Node(node.clone()))
    }

    /// Does what a click on `chosen` does, for someone who has no pointer: a node is
    /// selected alone; whatever it is gets the focus, comes into sight and is described.
    /// Nothing happens for something the document does not have.
    pub fn choose(&mut self, context: &EditorContext<'_>, chosen: Focus) -> EditorOutcome {
        self.reconcile(context);
        if chosen == Focus::None || !chosen.exists_in(context.doc, context.catalog) {
            return EditorOutcome::default();
        }
        if let Focus::Node(node) = &chosen {
            self.selection.set([node.clone()]);
        }
        self.connect = None;
        self.focus_on(context, chosen)
    }

    /// Starts dragging `nodes` with the pointer at `grab`, as a press on a node would: the
    /// moves until the release are one step of the history. The selection stays as it is.
    /// Used by a drawing layer for boxes it draws itself, such as collapsed groups.
    pub fn drag_nodes(
        &mut self,
        doc: &GraphDoc,
        nodes: impl IntoIterator<Item = NodeId>,
        grab: CanvasPoint,
    ) {
        let origins = nodes
            .into_iter()
            .filter_map(|node| {
                let at = doc.position(&node)?;
                Some((node, at))
            })
            .collect();
        self.gesture = Gesture::NodeDrag {
            gesture: self.new_gesture(),
            origins,
            grab,
        };
    }
}
