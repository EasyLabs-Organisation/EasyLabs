//! Planning edits: turning an intention ("remove these nodes") into an [`Edit`] that
//! carries everything its inverse needs. Planning reads the document and changes nothing.

use crate::fast_hash::{FastMap, FastSet};
use crate::{CanvasPoint, Edit, EditError, GraphDoc, PortCatalog, WireEnd, fresh_node_id};
use easylabs_ir::{BlockId, GraphLimits, Node, NodeId, ParamValue, PortRef, check_identifier};
use std::collections::{BTreeMap, BTreeSet};

impl GraphDoc {
    /// A node id for a new node of `block` that no node has yet; see [`fresh_node_id`].
    pub fn fresh_node_id(
        &self,
        block: &BlockId,
        limits: &GraphLimits,
    ) -> Result<NodeId, EditError> {
        fresh_node_id(
            block,
            |candidate| self.contains(&NodeId::new(candidate)),
            limits.max_identifier_bytes,
        )
    }

    /// Adds a node of `block` at `at`, appended to the node list, without parameters (the
    /// block's defaults apply) and without wires.
    ///
    /// Refused when the graph already holds `limits.max_nodes` nodes.
    pub fn plan_add_node(
        &self,
        block: &BlockId,
        at: CanvasPoint,
        limits: &GraphLimits,
    ) -> Result<Edit, EditError> {
        if self.graph.nodes.len() >= limits.max_nodes {
            return Err(EditError::TooManyNodes {
                maximum: limits.max_nodes,
            });
        }
        if !at.is_finite() {
            return Err(EditError::NotFinite {
                what: "the place of the new node".to_owned(),
            });
        }
        let node = Node {
            id: self.fresh_node_id(block, limits)?,
            block: block.clone(),
            inputs: BTreeMap::new(),
            params: BTreeMap::new(),
        };
        Ok(Edit::AddNode {
            node,
            at: Some(at),
            index: self.graph.nodes.len(),
        })
    }

    /// Removes `nodes` and every wire that reads them.
    ///
    /// The nodes are removed from the end of the node list to the front, so that the place
    /// of each stays valid and undo puts each back where it was. One node gives one
    /// [`Edit::RemoveNode`], several give a [`Edit::Group`]. Grouped nodes first leave
    /// their groups ([`Edit::SetGroups`]); a group left with nothing is dissolved.
    pub fn plan_remove(&self, nodes: &BTreeSet<NodeId>) -> Result<Edit, EditError> {
        let mut targets = Vec::with_capacity(nodes.len());
        for id in nodes {
            let index = self
                .node_index(id)
                .ok_or_else(|| EditError::UnknownNode { node: id.clone() })?;
            targets.push((index, id));
        }
        targets.sort_unstable_by_key(|(index, _)| std::cmp::Reverse(*index));
        let readers = self.readers_of_set(nodes);
        let mut outputs: Vec<&PortRef> = self.graph.outputs.iter().collect();
        let mut removed: FastSet<&NodeId> = FastSet::default();
        let mut edits = Vec::with_capacity(targets.len());
        for (index, id) in targets {
            let Some(original) = self.graph.nodes.get(index) else {
                return Err(EditError::UnknownNode { node: id.clone() });
            };
            let mut node = Self::copy_node(original);
            node.inputs
                .retain(|_, source| !removed.contains(&source.node));
            let mut cut: Vec<(WireEnd, PortRef)> = readers
                .get(id)
                .into_iter()
                .flatten()
                .filter(|(reader, _, _)| !removed.contains(reader) && *reader != id)
                .map(|(reader, input, from)| {
                    let end = WireEnd::Input {
                        node: (*reader).clone(),
                        input: (*input).clone(),
                    };
                    (end, (*from).clone())
                })
                .collect();
            for (position, from) in outputs.iter().enumerate() {
                if from.node == *id {
                    cut.push((WireEnd::GraphOutput { position }, (*from).clone()));
                }
            }
            outputs.retain(|from| from.node != *id);
            let stored = self.stored_places(id);
            if !stored.is_empty() {
                edits.push(Edit::SetStoredPlaces {
                    node: id.clone(),
                    before: stored,
                    after: BTreeMap::new(),
                });
            }
            edits.push(Edit::RemoveNode {
                node,
                at: self.position(id),
                index,
                cut,
            });
            removed.insert(id);
        }
        if let Some(leave) = self.plan_leave_groups(nodes) {
            edits.insert(0, leave);
        }
        Ok(single_or_group(edits))
    }

    /// Wires `from` to `to`, replacing what `to` read before. A graph output end at the
    /// position after the last output appends a new output.
    ///
    /// Only checks that the nodes exist; whether the wire makes sense is [`can_connect`].
    ///
    /// [`can_connect`]: crate::can_connect
    pub fn plan_connect(&self, from: PortRef, to: WireEnd) -> Result<Edit, EditError> {
        self.node(&from.node)
            .ok_or_else(|| EditError::UnknownNode {
                node: from.node.clone(),
            })?;
        let replaced = match &to {
            WireEnd::Input { node, input } => self
                .node(node)
                .ok_or_else(|| EditError::UnknownNode { node: node.clone() })?
                .inputs
                .get(input)
                .cloned(),
            WireEnd::GraphOutput { position } => {
                let count = self.graph.outputs.len();
                if *position > count {
                    return Err(EditError::Stale {
                        detail: format!("there is no graph output place {position}"),
                    });
                }
                self.graph.outputs.get(*position).cloned()
            }
        };
        Ok(Edit::Connect { to, from, replaced })
    }

    /// Removes the wire into `to`; at a graph output end, the output itself.
    pub fn plan_disconnect(&self, to: &WireEnd) -> Result<Edit, EditError> {
        if let Some(node) = to.node().filter(|node| !self.contains(node)) {
            return Err(EditError::UnknownNode { node: node.clone() });
        }
        let was = self
            .source_of(to)
            .cloned()
            .ok_or_else(|| EditError::Stale {
                detail: "nothing is wired there".to_owned(),
            })?;
        Ok(Edit::Disconnect {
            to: to.clone(),
            was,
        })
    }

    /// Moves nodes to new places. Each node needs a place already.
    pub fn plan_move(&self, targets: &[(NodeId, CanvasPoint)]) -> Result<Edit, EditError> {
        let mut moves = Vec::with_capacity(targets.len());
        for (node, to) in targets {
            if !self.contains(node) {
                return Err(EditError::UnknownNode { node: node.clone() });
            }
            if !to.is_finite() {
                return Err(EditError::NotFinite {
                    what: format!("the place of node \"{node}\""),
                });
            }
            let from = self.position(node).ok_or_else(|| EditError::Stale {
                detail: format!("node \"{node}\" has no place yet"),
            })?;
            moves.push((node.clone(), from, *to));
        }
        Ok(Edit::MoveNodes { moves })
    }

    /// Sets the parameter `name` of `node` to `value`; `None` removes it, so that the
    /// block's default applies.
    pub fn plan_set_param(
        &self,
        node: &NodeId,
        name: &str,
        value: Option<ParamValue>,
    ) -> Result<Edit, EditError> {
        let current = self
            .node(node)
            .ok_or_else(|| EditError::UnknownNode { node: node.clone() })?;
        if value
            .as_ref()
            .and_then(ParamValue::as_float)
            .is_some_and(|float| !float.is_finite())
        {
            return Err(EditError::NotFinite {
                what: format!("parameter {node}.{name}"),
            });
        }
        Ok(Edit::SetParam {
            node: node.clone(),
            name: name.to_owned(),
            before: current.params.get(name).cloned(),
            after: value,
        })
    }

    /// Renames `from` to `to`. The edit carries every wire, graph output and the place in
    /// the layout along. Renaming a node to its own name is an empty group.
    pub fn plan_rename(
        &self,
        from: &NodeId,
        to: &NodeId,
        limits: &GraphLimits,
    ) -> Result<Edit, EditError> {
        if !self.contains(from) {
            return Err(EditError::UnknownNode { node: from.clone() });
        }
        if from == to {
            return Ok(Edit::Group(Vec::new()));
        }
        check_identifier(to.as_str(), limits.max_identifier_bytes).map_err(|fault| {
            EditError::InvalidName {
                name: to.to_string(),
                fault,
            }
        })?;
        if self.contains(to) {
            return Err(EditError::NodeExists { node: to.clone() });
        }
        Ok(Edit::RenameNode {
            from: from.clone(),
            to: to.clone(),
        })
    }

    /// Gives `node` another block with new parameters.
    ///
    /// If the new block is in `catalog`, wires that would no longer fit are cut in the same
    /// step: inputs of the node that the block does not have or that come from the data,
    /// and wires and graph outputs that read an output the block does not have. For a block
    /// outside the catalog nothing is cut.
    pub fn plan_replace_block(
        &self,
        node: &NodeId,
        block: BlockId,
        params: BTreeMap<String, ParamValue>,
        catalog: &PortCatalog,
    ) -> Result<Edit, EditError> {
        let current = self
            .node(node)
            .ok_or_else(|| EditError::UnknownNode { node: node.clone() })?;
        if let Some((name, _)) = params
            .iter()
            .find(|(_, value)| value.as_float().is_some_and(|float| !float.is_finite()))
        {
            return Err(EditError::NotFinite {
                what: format!("parameter {node}.{name}"),
            });
        }
        let mut edits = Vec::new();
        if let Some(ports) = catalog.get(&block) {
            for (input, from) in &current.inputs {
                if ports.input(input).is_none_or(|port| port.from_batch) {
                    edits.push(Edit::Disconnect {
                        to: WireEnd::Input {
                            node: node.clone(),
                            input: input.clone(),
                        },
                        was: from.clone(),
                    });
                }
            }
            let mut outputs = Vec::new();
            for (end, from) in self.readers_of_other(node) {
                if ports.has_output(&from.port) {
                    continue;
                }
                match end {
                    WireEnd::Input { .. } => edits.push(Edit::Disconnect { to: end, was: from }),
                    WireEnd::GraphOutput { .. } => outputs.push((end, from)),
                }
            }
            // Later graph outputs first, so that the earlier positions stay valid.
            outputs.reverse();
            edits.extend(
                outputs
                    .into_iter()
                    .map(|(to, was)| Edit::Disconnect { to, was }),
            );
        }
        edits.push(Edit::ReplaceBlock {
            node: node.clone(),
            before: (current.block.clone(), current.params.clone()),
            after: (block, params),
        });
        Ok(single_or_group(edits))
    }

    /// Appends a graph output that reads `from`. Refused when the graph already has
    /// `limits.max_outputs` outputs.
    pub fn plan_add_output(&self, from: PortRef, limits: &GraphLimits) -> Result<Edit, EditError> {
        if self.graph.outputs.len() >= limits.max_outputs {
            return Err(EditError::TooManyOutputs {
                maximum: limits.max_outputs,
            });
        }
        if !self.contains(&from.node) {
            return Err(EditError::UnknownNode {
                node: from.node.clone(),
            });
        }
        Ok(Edit::AddGraphOutput {
            position: self.graph.outputs.len(),
            from,
        })
    }

    /// Removes the graph output at `position`; later outputs move up.
    pub fn plan_remove_output(&self, position: usize) -> Result<Edit, EditError> {
        let was = self
            .graph
            .outputs
            .get(position)
            .cloned()
            .ok_or_else(|| EditError::Stale {
                detail: format!("there is no graph output {position}"),
            })?;
        Ok(Edit::RemoveGraphOutput { position, was })
    }

    /// Like [`GraphDoc::readers_of`], without the inputs of the node itself (a node that
    /// reads itself is a broken graph, but it must still be removable).
    pub(crate) fn readers_of_other(&self, id: &NodeId) -> Vec<(WireEnd, PortRef)> {
        let mut readers = self.readers_of(id);
        readers.retain(|(end, _)| end.node() != Some(id));
        readers
    }

    /// For every node of `set`, the inputs of all nodes that read it, in node list order:
    /// reader, input, source.
    fn readers_of_set<'a>(
        &'a self,
        set: &BTreeSet<NodeId>,
    ) -> FastMap<&'a NodeId, Vec<(&'a NodeId, &'a String, &'a PortRef)>> {
        let mut readers: FastMap<&NodeId, Vec<_>> = FastMap::default();
        for node in &self.graph.nodes {
            for (input, from) in &node.inputs {
                if set.contains(&from.node) {
                    readers
                        .entry(&from.node)
                        .or_default()
                        .push((&node.id, input, from));
                }
            }
        }
        readers
    }
}

/// One edit as itself, several as a group.
fn single_or_group(mut edits: Vec<Edit>) -> Edit {
    if edits.len() == 1
        && let Some(edit) = edits.pop()
    {
        return edit;
    }
    Edit::Group(edits)
}
