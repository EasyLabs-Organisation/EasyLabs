//! Edits of a graph document as data, each with everything its inverse needs.

use crate::{CanvasPoint, FlowDirection, FlowState, NodeGroup, WireEnd};
use easylabs_ir::{BlockId, IdentifierFault, Node, NodeId, ParamValue, PortRef};
use std::collections::BTreeMap;

/// The block and the parameters of a node, before or after [`Edit::ReplaceBlock`].
pub type BlockChoice = (BlockId, BTreeMap<String, ParamValue>);

/// One change of a [`GraphDoc`](crate::GraphDoc).
///
/// Every edit carries what its inverse needs, so [`Edit::inverse`] is pure and undo never
/// copies the graph. [`GraphDoc::apply`](crate::GraphDoc::apply) checks that the document
/// is in the state the edit expects (the `before`, `was` and `replaced` values) and refuses
/// a stale edit with [`EditError::Stale`].
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Inserts `node` at `index` of the node list, at `at` on the canvas.
    AddNode {
        /// The new node, with its inputs.
        node: Node,
        /// Where it goes on the canvas; `None` leaves it without a place.
        at: Option<CanvasPoint>,
        /// Its place in the node list. A new node is appended; undo of a removal puts a
        /// node back at its old place, so that the fingerprint is the same again.
        index: usize,
    },
    /// Removes `node` from `index` of the node list, together with the wires that read it.
    RemoveNode {
        /// The node as it was, with its inputs.
        node: Node,
        /// Its place on the canvas, if it had one.
        at: Option<CanvasPoint>,
        /// Its place in the node list.
        index: usize,
        /// Every wire that read the node: inputs of other nodes and graph outputs. Graph
        /// outputs are removed, so the positions of later outputs move up.
        cut: Vec<(WireEnd, PortRef)>,
    },
    /// Wires `from` to `to`, in place of `replaced`. A graph output end with `replaced`
    /// `None` appends a new graph output; its position is the current number of outputs.
    Connect {
        /// The end.
        to: WireEnd,
        /// The output that is read from now on.
        from: PortRef,
        /// The output that was read before, if any.
        replaced: Option<PortRef>,
    },
    /// Removes the wire into `to`. At a graph output end this removes the output, and the
    /// positions of later outputs move up.
    Disconnect {
        /// The end.
        to: WireEnd,
        /// The output that was read.
        was: PortRef,
    },
    /// Moves nodes on the canvas: node, from, to.
    MoveNodes {
        /// Every moved node with its old and new place.
        moves: Vec<(NodeId, CanvasPoint, CanvasPoint)>,
    },
    /// Sets, changes or removes one parameter. `None` means "not stated", so the block's
    /// default applies.
    SetParam {
        /// The node.
        node: NodeId,
        /// The parameter.
        name: String,
        /// The value before.
        before: Option<ParamValue>,
        /// The value after.
        after: Option<ParamValue>,
    },
    /// Renames a node, and with it every wire that reads it, the graph outputs and its
    /// place in the layout.
    RenameNode {
        /// The old id.
        from: NodeId,
        /// The new id.
        to: NodeId,
    },
    /// Changes the block of a node and its parameters.
    ReplaceBlock {
        /// The node.
        node: NodeId,
        /// Block and parameters before.
        before: BlockChoice,
        /// Block and parameters after.
        after: BlockChoice,
    },
    /// Inserts a graph output at `position`.
    AddGraphOutput {
        /// The place in the list of graph outputs.
        position: usize,
        /// The output that is read.
        from: PortRef,
    },
    /// Removes the graph output at `position`.
    RemoveGraphOutput {
        /// The place in the list of graph outputs.
        position: usize,
        /// The output that was read.
        was: PortRef,
    },
    /// Replaces the groups of nodes: makes, dissolves, nests, collapses, opens or renames
    /// groups. Groups are few and small, so the edit carries the whole list before and
    /// after; the list after must keep the rules of [`check_groups`](crate::check_groups)
    /// and name only nodes of the document.
    SetGroups {
        /// The groups before.
        before: Vec<NodeGroup>,
        /// The groups after.
        after: Vec<NodeGroup>,
    },
    /// Changes the places `node` has stored for the other flow directions; an empty
    /// `after` leaves it none. Planned with a removal, so that a saved layout names no
    /// removed node and undo brings its places back.
    SetStoredPlaces {
        /// The node.
        node: NodeId,
        /// Its stored place per other direction, before.
        before: BTreeMap<FlowDirection, [f32; 2]>,
        /// Its stored place per other direction, after.
        after: BTreeMap<FlowDirection, [f32; 2]>,
    },
    /// Switches the flow direction together with the places of the nodes, see
    /// [`GraphDoc::plan_switch_flow`](crate::GraphDoc::plan_switch_flow).
    SwitchFlow {
        /// The direction and the places before.
        from: Box<FlowState>,
        /// The direction and the places after.
        to: Box<FlowState>,
    },
    /// Several edits as one step, applied in order and undone in reverse order.
    Group(Vec<Edit>),
}

impl Edit {
    /// The edit that undoes this one.
    pub fn inverse(&self) -> Edit {
        match self {
            Self::AddNode { node, at, index } => Self::RemoveNode {
                node: node.clone(),
                at: *at,
                index: *index,
                cut: Vec::new(),
            },
            Self::RemoveNode {
                node,
                at,
                index,
                cut,
            } => inverse_of_removal(node, *at, *index, cut),
            Self::Connect {
                to,
                from,
                replaced: Some(replaced),
            } => Self::Connect {
                to: to.clone(),
                from: replaced.clone(),
                replaced: Some(from.clone()),
            },
            Self::Connect {
                to,
                from,
                replaced: None,
            } => Self::Disconnect {
                to: to.clone(),
                was: from.clone(),
            },
            Self::Disconnect {
                to: WireEnd::GraphOutput { position },
                was,
            } => Self::AddGraphOutput {
                position: *position,
                from: was.clone(),
            },
            Self::Disconnect { to, was } => Self::Connect {
                to: to.clone(),
                from: was.clone(),
                replaced: None,
            },
            Self::MoveNodes { moves } => Self::MoveNodes {
                moves: moves
                    .iter()
                    .map(|(node, from, to)| (node.clone(), *to, *from))
                    .collect(),
            },
            Self::SetParam {
                node,
                name,
                before,
                after,
            } => Self::SetParam {
                node: node.clone(),
                name: name.clone(),
                before: after.clone(),
                after: before.clone(),
            },
            Self::RenameNode { from, to } => Self::RenameNode {
                from: to.clone(),
                to: from.clone(),
            },
            Self::ReplaceBlock {
                node,
                before,
                after,
            } => Self::ReplaceBlock {
                node: node.clone(),
                before: after.clone(),
                after: before.clone(),
            },
            Self::AddGraphOutput { position, from } => Self::RemoveGraphOutput {
                position: *position,
                was: from.clone(),
            },
            Self::RemoveGraphOutput { position, was } => Self::AddGraphOutput {
                position: *position,
                from: was.clone(),
            },
            Self::SetGroups { before, after } => Self::SetGroups {
                before: after.clone(),
                after: before.clone(),
            },
            Self::SetStoredPlaces {
                node,
                before,
                after,
            } => Self::SetStoredPlaces {
                node: node.clone(),
                before: after.clone(),
                after: before.clone(),
            },
            Self::SwitchFlow { from, to } => Self::SwitchFlow {
                from: to.clone(),
                to: from.clone(),
            },
            Self::Group(edits) => Self::Group(edits.iter().rev().map(Self::inverse).collect()),
        }
    }

    /// Whether applying the edit would change nothing: a move to the same place, a
    /// parameter set to its own value, an empty group.
    pub fn is_noop(&self) -> bool {
        match self {
            Self::MoveNodes { moves } => moves.iter().all(|(_, from, to)| from == to),
            Self::SetParam { before, after, .. } => before == after,
            Self::RenameNode { from, to } => from == to,
            Self::ReplaceBlock { before, after, .. } => before == after,
            Self::Connect { from, replaced, .. } => replaced.as_ref() == Some(from),
            Self::SetGroups { before, after } => before == after,
            Self::SetStoredPlaces { before, after, .. } => before == after,
            Self::SwitchFlow { from, to } => from == to,
            Self::Group(edits) => edits.iter().all(Self::is_noop),
            _ => false,
        }
    }
}

/// Puts a removed node back, then the graph outputs from the first position on, then the
/// inputs of other nodes.
fn inverse_of_removal(
    node: &Node,
    at: Option<CanvasPoint>,
    index: usize,
    cut: &[(WireEnd, PortRef)],
) -> Edit {
    let add = Edit::AddNode {
        node: node.clone(),
        at,
        index,
    };
    if cut.is_empty() {
        return add;
    }
    let mut outputs: Vec<(usize, &PortRef)> = cut
        .iter()
        .filter_map(|(end, from)| match end {
            WireEnd::GraphOutput { position } => Some((*position, from)),
            WireEnd::Input { .. } => None,
        })
        .collect();
    outputs.sort_by_key(|(position, _)| *position);
    let mut edits = vec![add];
    edits.extend(
        outputs
            .into_iter()
            .map(|(position, from)| Edit::AddGraphOutput {
                position,
                from: from.clone(),
            }),
    );
    edits.extend(cut.iter().filter_map(|(end, from)| match end {
        WireEnd::Input { .. } => Some(Edit::Connect {
            to: end.clone(),
            from: from.clone(),
            replaced: None,
        }),
        WireEnd::GraphOutput { .. } => None,
    }));
    Edit::Group(edits)
}

/// What kind of edit a step of the history is, for the labels "Undo: …" and "Redo: …".
/// Turned into text by [`label_of`](crate::label_of).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditLabel {
    /// A node of this block was added.
    AddNode {
        /// The block of the new node.
        block: BlockId,
    },
    /// Nodes were removed.
    RemoveNodes {
        /// How many.
        count: usize,
    },
    /// A wire was made or replaced.
    Connect,
    /// A wire was removed.
    Disconnect,
    /// Nodes were moved.
    MoveNodes {
        /// How many.
        count: usize,
    },
    /// A parameter was changed.
    SetParam {
        /// The parameter.
        name: String,
    },
    /// A node was renamed.
    RenameNode,
    /// The block of a node was replaced.
    ReplaceBlock,
    /// A graph output was added.
    AddOutput,
    /// A graph output was removed.
    RemoveOutput,
    /// Nodes were pasted.
    Paste {
        /// How many.
        count: usize,
    },
    /// Nodes were duplicated.
    Duplicate {
        /// How many.
        count: usize,
    },
    /// A group of nodes was made.
    MakeGroup,
    /// A group was dissolved; its nodes stay.
    Ungroup,
    /// A group was collapsed into one box or opened again.
    CollapseGroup {
        /// Whether it is collapsed now.
        collapsed: bool,
    },
    /// The title or the note of a group was changed.
    RenameGroup,
    /// A group was moved with everything in it.
    MoveGroup,
    /// The flow direction was switched, together with the places of the nodes.
    SwitchFlow,
}

/// Why an edit could not be planned or applied. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    /// No node has this id.
    #[error("there is no node \"{node}\"")]
    UnknownNode {
        /// The id.
        node: NodeId,
    },
    /// A node with this id exists already.
    #[error("a node \"{node}\" exists already")]
    NodeExists {
        /// The id.
        node: NodeId,
    },
    /// The name is not an identifier.
    #[error("\"{name}\" cannot be a node id: {fault}")]
    InvalidName {
        /// The refused name.
        name: String,
        /// Why.
        fault: IdentifierFault,
    },
    /// The graph has as many nodes as the safety profile allows.
    #[error("the graph may hold at most {maximum} nodes")]
    TooManyNodes {
        /// The bound of the profile.
        maximum: usize,
    },
    /// The document is not in the state the edit expects, for example because it was
    /// planned before another change.
    #[error("the edit does not fit the document any more: {detail}")]
    Stale {
        /// What did not fit.
        detail: String,
    },
    /// A place or a parameter value is not a finite number.
    #[error("{what} is not a finite number")]
    NotFinite {
        /// What was not finite.
        what: String,
    },
    /// The graph has as many outputs as the safety profile allows.
    #[error("the graph may have at most {maximum} outputs")]
    TooManyOutputs {
        /// The bound of the profile.
        maximum: usize,
    },
    /// A group needs at least one node.
    #[error("there is nothing to group")]
    NothingToGroup,
    /// No group has this id.
    #[error("there is no group \"{group}\"")]
    UnknownGroup {
        /// The id.
        group: String,
    },
    /// The groups would break a rule of [`check_groups`](crate::check_groups) or name a
    /// node the document does not have.
    #[error("the groups do not fit together: {detail}")]
    InvalidGroups {
        /// Which rule is broken.
        detail: String,
    },
}

impl EditError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownNode { .. } => "EL-GRAPH-001",
            Self::NodeExists { .. } => "EL-GRAPH-002",
            Self::InvalidName { .. } => "EL-GRAPH-003",
            Self::TooManyNodes { .. } => "EL-GRAPH-004",
            Self::Stale { .. } => "EL-GRAPH-005",
            Self::NotFinite { .. } => "EL-GRAPH-006",
            Self::TooManyOutputs { .. } => "EL-GRAPH-007",
            Self::NothingToGroup => "EL-GRAPH-008",
            Self::UnknownGroup { .. } => "EL-GRAPH-009",
            Self::InvalidGroups { .. } => "EL-GRAPH-010",
        }
    }
}
