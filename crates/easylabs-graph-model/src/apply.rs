//! Applying edits to a document: check first, then change, so that a refused edit changes
//! nothing.

use crate::fast_hash::FastSet;
use crate::{CanvasPoint, Edit, EditError, GraphDoc, WireEnd};
use easylabs_ir::{Node, NodeId, ParamValue, PortRef};

impl GraphDoc {
    /// Applies `edit` and counts one revision.
    ///
    /// The edit is checked against the document first: the nodes it names exist, the
    /// values it expects (`before`, `was`, `replaced`, the old place of a move) are the
    /// current ones, places and parameter values are finite. A refused edit changes
    /// nothing, also inside a [`Edit::Group`]: the parts applied so far are undone.
    ///
    /// The structure of the graph (cycles, wires to unknown ports) is not checked here; the
    /// editor shows a broken graph so that it can be repaired. [`can_connect`] checks a
    /// wire before it is made.
    ///
    /// [`can_connect`]: crate::can_connect
    pub fn apply(&mut self, edit: &Edit) -> Result<(), EditError> {
        let next = self.revision + 1;
        self.apply_at(edit, next)?;
        self.revision = next;
        Ok(())
    }

    fn apply_at(&mut self, edit: &Edit, stamp: u64) -> Result<(), EditError> {
        match edit {
            Edit::Group(edits) => {
                for (done, part) in edits.iter().enumerate() {
                    if let Err(error) = self.apply_at(part, stamp) {
                        for applied in edits[..done].iter().rev() {
                            // Each inverse undoes a part that was applied a moment ago, so
                            // it fits the document; its result carries no new information.
                            let _ = self.apply_at(&applied.inverse(), stamp);
                        }
                        return Err(error);
                    }
                }
                Ok(())
            }
            Edit::AddNode { node, at, index } => self.add_node(node, *at, *index, stamp),
            Edit::RemoveNode {
                node,
                at,
                index,
                cut,
            } => self.remove_node(node, *at, *index, cut, stamp),
            Edit::Connect { to, from, replaced } => {
                self.connect(to, from, replaced.as_ref(), stamp)
            }
            Edit::Disconnect { to, was } => self.disconnect(to, was, stamp),
            Edit::MoveNodes { moves } => self.move_nodes(moves, stamp),
            Edit::SetParam {
                node,
                name,
                before,
                after,
            } => self.set_param(node, name, before.as_ref(), after.as_ref(), stamp),
            Edit::RenameNode { from, to } => self.rename(from, to, stamp),
            Edit::ReplaceBlock {
                node,
                before,
                after,
            } => {
                let current = self.require(node)?;
                if current.block != before.0 || current.params != before.1 {
                    return Err(stale(format!(
                        "node \"{node}\" has another block or parameters"
                    )));
                }
                for (name, value) in &after.1 {
                    check_finite(node, name, value)?;
                }
                let target = self.node_mut(node)?;
                target.block = after.0.clone();
                target.params = after.1.clone();
                self.changes.edit(node.clone(), stamp);
                Ok(())
            }
            Edit::AddGraphOutput { position, from } => {
                if *position > self.graph.outputs.len() {
                    return Err(stale(format!("there is no graph output place {position}")));
                }
                self.require(&from.node)?;
                self.graph.outputs.insert(*position, from.clone());
                self.changes.wiring = stamp;
                Ok(())
            }
            Edit::RemoveGraphOutput { position, was } => self.disconnect(
                &WireEnd::GraphOutput {
                    position: *position,
                },
                was,
                stamp,
            ),
            Edit::SetGroups { before, after } => self.set_groups(before, after, stamp),
            Edit::SetStoredPlaces {
                node,
                before,
                after,
            } => self.set_stored_places(node, before, after),
            Edit::SwitchFlow { from, to } => self.switch_flow(from, to, stamp),
        }
    }

    fn require(&self, id: &NodeId) -> Result<&Node, EditError> {
        self.node(id)
            .ok_or_else(|| EditError::UnknownNode { node: id.clone() })
    }

    fn node_mut(&mut self, id: &NodeId) -> Result<&mut Node, EditError> {
        let place = self.index.get(id).copied();
        place
            .and_then(|place| self.graph.nodes.get_mut(place))
            .ok_or_else(|| EditError::UnknownNode { node: id.clone() })
    }

    fn add_node(
        &mut self,
        node: &Node,
        at: Option<CanvasPoint>,
        index: usize,
        stamp: u64,
    ) -> Result<(), EditError> {
        if self.contains(&node.id) {
            return Err(EditError::NodeExists {
                node: node.id.clone(),
            });
        }
        if index > self.graph.nodes.len() {
            return Err(stale(format!("there is no place {index} in the node list")));
        }
        if at.is_some_and(|at| !at.is_finite()) {
            return Err(EditError::NotFinite {
                what: format!("the place of node \"{}\"", node.id),
            });
        }
        for (name, value) in &node.params {
            check_finite(&node.id, name, value)?;
        }
        self.graph.nodes.insert(index, node.clone());
        self.shift_index(index + 1, |place| place + 1);
        self.index.insert(node.id.clone(), index);
        match at {
            Some(at) => self.layout.positions.insert(node.id.clone(), at.to_array()),
            None => self.layout.positions.remove(&node.id),
        };
        self.changes.edit(node.id.clone(), stamp);
        self.changes.structure = stamp;
        self.changes.wiring = stamp;
        Ok(())
    }

    fn remove_node(
        &mut self,
        node: &Node,
        at: Option<CanvasPoint>,
        index: usize,
        cut: &[(WireEnd, PortRef)],
        stamp: u64,
    ) -> Result<(), EditError> {
        self.require(&node.id)?;
        self.require_ungrouped(&node.id)?;
        if self.graph.nodes.get(index) != Some(node) {
            return Err(stale(format!(
                "node \"{}\" is not as expected at place {index}",
                node.id
            )));
        }
        if self.position(&node.id) != at {
            return Err(stale(format!("node \"{}\" stands elsewhere", node.id)));
        }
        let readers = self.readers_of_other(&node.id);
        let all_cut = readers.len() == cut.len() && readers.iter().all(|wire| cut.contains(wire));
        if !all_cut {
            return Err(stale(format!(
                "the wires that read node \"{}\" have changed",
                node.id
            )));
        }
        let mut outputs = Vec::new();
        for (end, _) in cut {
            match end {
                WireEnd::Input {
                    node: reader,
                    input,
                } => {
                    self.node_mut(reader)?.inputs.remove(input);
                    self.changes.edit(reader.clone(), stamp);
                }
                WireEnd::GraphOutput { position } => outputs.push(*position),
            }
        }
        outputs.sort_unstable_by(|a, b| b.cmp(a));
        for position in outputs {
            self.graph.outputs.remove(position);
        }
        self.graph.nodes.remove(index);
        self.index.remove(&node.id);
        self.shift_index(index, |place| place - 1);
        self.layout.positions.remove(&node.id);
        self.changes.forget(&node.id);
        self.changes.structure = stamp;
        self.changes.wiring = stamp;
        Ok(())
    }

    fn connect(
        &mut self,
        to: &WireEnd,
        from: &PortRef,
        replaced: Option<&PortRef>,
        stamp: u64,
    ) -> Result<(), EditError> {
        self.require(&from.node)?;
        match to {
            WireEnd::Input { node, input } => {
                if self.require(node)?.inputs.get(input) != replaced {
                    return Err(stale(format!("input {node}.{input} reads something else")));
                }
                self.node_mut(node)?
                    .inputs
                    .insert(input.clone(), from.clone());
                self.changes.edit(node.clone(), stamp);
            }
            WireEnd::GraphOutput { position } => match replaced {
                Some(replaced) => match self.graph.outputs.get_mut(*position) {
                    Some(current) if current == replaced => *current = from.clone(),
                    _ => {
                        return Err(stale(format!(
                            "graph output {position} reads something else"
                        )));
                    }
                },
                None => {
                    if *position != self.graph.outputs.len() {
                        return Err(stale(format!(
                            "graph output {position} is not the next place"
                        )));
                    }
                    self.graph.outputs.push(from.clone());
                }
            },
        }
        self.changes.wiring = stamp;
        Ok(())
    }

    fn disconnect(&mut self, to: &WireEnd, was: &PortRef, stamp: u64) -> Result<(), EditError> {
        match to {
            WireEnd::Input { node, input } => {
                if self.require(node)?.inputs.get(input) != Some(was) {
                    return Err(stale(format!(
                        "input {node}.{input} does not read {}.{}",
                        was.node, was.port
                    )));
                }
                self.node_mut(node)?.inputs.remove(input);
                self.changes.edit(node.clone(), stamp);
            }
            WireEnd::GraphOutput { position } => {
                if self.graph.outputs.get(*position) != Some(was) {
                    return Err(stale(format!(
                        "graph output {position} does not read {}.{}",
                        was.node, was.port
                    )));
                }
                self.graph.outputs.remove(*position);
            }
        }
        self.changes.wiring = stamp;
        Ok(())
    }

    fn move_nodes(
        &mut self,
        moves: &[(NodeId, CanvasPoint, CanvasPoint)],
        stamp: u64,
    ) -> Result<(), EditError> {
        let mut seen = FastSet::default();
        for (node, from, to) in moves {
            self.require(node)?;
            if !seen.insert(node) {
                return Err(stale(format!("node \"{node}\" is moved twice in one edit")));
            }
            if self.position(node) != Some(*from) {
                return Err(stale(format!("node \"{node}\" stands elsewhere")));
            }
            if !to.is_finite() {
                return Err(EditError::NotFinite {
                    what: format!("the place of node \"{node}\""),
                });
            }
        }
        for (node, _, to) in moves {
            self.layout.positions.insert(node.clone(), to.to_array());
            self.changes.node.insert(node.clone(), stamp);
        }
        Ok(())
    }

    fn set_param(
        &mut self,
        node: &NodeId,
        name: &str,
        before: Option<&ParamValue>,
        after: Option<&ParamValue>,
        stamp: u64,
    ) -> Result<(), EditError> {
        if self.require(node)?.params.get(name) != before {
            return Err(stale(format!("parameter {node}.{name} has another value")));
        }
        if let Some(value) = after {
            check_finite(node, name, value)?;
        }
        let params = &mut self.node_mut(node)?.params;
        match after {
            Some(value) => params.insert(name.to_owned(), value.clone()),
            None => params.remove(name),
        };
        self.changes.edit(node.clone(), stamp);
        Ok(())
    }

    fn rename(&mut self, from: &NodeId, to: &NodeId, stamp: u64) -> Result<(), EditError> {
        self.require(from)?;
        if self.contains(to) {
            return Err(EditError::NodeExists { node: to.clone() });
        }
        let place = self
            .node_index(from)
            .ok_or_else(|| EditError::UnknownNode { node: from.clone() })?;
        self.node_mut(from)?.id = to.clone();
        self.index.remove(from);
        self.index.insert(to.clone(), place);
        for node in &mut self.graph.nodes {
            let mut changed = false;
            for source in node.inputs.values_mut() {
                if source.node == *from {
                    source.node = to.clone();
                    changed = true;
                }
            }
            if changed {
                self.changes.edit(node.id.clone(), stamp);
            }
        }
        for output in &mut self.graph.outputs {
            if output.node == *from {
                output.node = to.clone();
            }
        }
        if let Some(position) = self.layout.positions.remove(from) {
            self.layout.positions.insert(to.clone(), position);
        }
        for stored in self.layout.other_flows.values_mut() {
            if let Some(position) = stored.positions.remove(from) {
                stored.positions.insert(to.clone(), position);
            }
        }
        if let Some(group) = self.member_of.remove(from) {
            if let Some(found) = self.layout.groups.get_mut(group) {
                found.members.remove(from);
                found.members.insert(to.clone());
            }
            self.member_of.insert(to.clone(), group);
            self.changes.groups = stamp;
        }
        self.changes.forget(from);
        self.changes.edit(to.clone(), stamp);
        self.changes.structure = stamp;
        self.changes.wiring = stamp;
        Ok(())
    }

    /// Changes the recorded place of every node at `start` or later in the node list.
    fn shift_index(&mut self, start: usize, change: impl Fn(usize) -> usize) {
        for node in &self.graph.nodes[start.min(self.graph.nodes.len())..] {
            if let Some(place) = self.index.get_mut(&node.id) {
                *place = change(*place);
            }
        }
    }
}

fn stale(detail: String) -> EditError {
    EditError::Stale { detail }
}

fn check_finite(node: &NodeId, name: &str, value: &ParamValue) -> Result<(), EditError> {
    match value.as_float() {
        Some(float) if !float.is_finite() => Err(EditError::NotFinite {
            what: format!("parameter {node}.{name}"),
        }),
        _ => Ok(()),
    }
}
