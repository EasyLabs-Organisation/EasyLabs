//! Fitting the geometry to the frame before anything is drawn: sizes for the flow
//! direction, the shape of the wires, rows for problem texts, and the widths the texts of
//! the nodes and wires need.
//!
//! Measuring every node costs time in proportion to the graph, so it happens only when
//! something every text depends on changed: the fonts and sizes, the language, the known
//! tensor shapes, the settings that change texts, the titles several nodes share, or the set
//! of nodes. After other edits only the nodes whose block, parameters or inputs changed are
//! measured ([`DocChanges::edited`](easylabs_graph_model::DocChanges::edited)); a move
//! measures nothing. The box of a collapsed group is measured when a group or the content of a
//! node changed. In frames without a change nothing is measured and the sync of the cache
//! returns at once.

use crate::flow::fit_metrics;
use crate::paint_nodes::Measure;
use crate::shared_titles::SharedTitles;
use crate::text_cache::{TextCache, WidthStyle, eighths};
use crate::{FlowDirection, GraphCanvas, ShapeLabels, ShapeNotation, shape_text};
use easylabs_egui_kit::KitTheme;
use easylabs_graph_model::{Annotations, DocStamp, GeometryCache, LayoutSpacing};
use easylabs_ir::{Node, NodeId, PortRef};
use egui::{Context, FontId};
use std::collections::HashSet;

/// What the sizes of the nodes were measured for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MeasuredFor {
    revision: u64,
    style: WidthStyle,
    shapes: Option<(DocStamp, usize)>,
    notation: ShapeNotation,
    labels: ShapeLabels,
    /// The version of the titles several nodes have: such a node has room for its name.
    shared_titles: u64,
}

/// Gives every node with a problem one row below its ports for the text (from left to
/// right; from top to bottom the text stays below the node) and takes it from the others.
/// Costs time in proportion to the problems, not to the graph.
fn set_footers(cache: &mut GeometryCache, annotations: Option<&Annotations>, enabled: bool) {
    let mut wanted: HashSet<&NodeId> = HashSet::new();
    if let Some(annotations) = annotations.filter(|_| enabled) {
        wanted.extend(
            annotations
                .node_problems
                .iter()
                .filter(|(_, problems)| !problems.is_empty())
                .map(|(node, _)| node),
        );
        wanted.extend(
            annotations
                .port_problems
                .iter()
                .filter(|(_, problems)| !problems.is_empty())
                .map(|(port, _)| port.node()),
        );
    }
    let gone: Vec<NodeId> = cache
        .nodes_with_footer()
        .filter(|node| !wanted.contains(node))
        .cloned()
        .collect();
    for node in gone {
        cache.set_footer_rows(&node, 0);
    }
    for node in wanted {
        cache.set_footer_rows(node, 1);
    }
}

impl GraphCanvas<'_> {
    /// Fits the geometry to this frame and syncs it with the document. Returns the number of
    /// nodes measured in this frame.
    pub(crate) fn prepare(
        &mut self,
        ctx: &Context,
        theme: &KitTheme,
        text: &mut TextCache,
        shared_titles: &SharedTitles,
        measured: &mut Option<MeasuredFor>,
    ) -> usize {
        let left_to_right = self.settings.flow == FlowDirection::LeftToRight;
        if fit_metrics(self.cache, &self.config.metrics, self.settings.flow) {
            *measured = None;
        }
        self.cache.set_wire_shape(self.settings.wire_shape);
        set_footers(self.cache, self.annotations, left_to_right);
        let mut did_measure = 0;
        if left_to_right {
            let (fonts, m) = (theme.fonts(), theme.metrics());
            let sizes = [
                fonts.body,
                fonts.small,
                m.gap_xs,
                m.gap_s,
                m.gap_m,
                m.stripe_width,
                ctx.pixels_per_point(),
            ];
            let style = WidthStyle {
                sizes: sizes.into_iter().map(eighths).collect(),
                language: self.catalog_texts.language(),
                catalog: self.catalog.stamp(),
                tags: self.settings.block_tags,
            };
            text.use_width_style(style.clone());
            let wanted = MeasuredFor {
                revision: self.doc.revision(),
                style,
                shapes: self
                    .annotations
                    .map(|found| (found.stamp, found.port_types.len())),
                notation: self.settings.notation,
                labels: self.settings.shape_labels,
                shared_titles: shared_titles.version(),
            };
            if measured.as_ref() != Some(&wanted) {
                let nodes = self.to_measure(measured.as_ref(), &wanted);
                if nodes.is_none() || self.groups_changed(measured.as_ref()) {
                    self.measure_groups(ctx, theme, text);
                }
                did_measure = self.measure(ctx, theme, text, shared_titles, nodes.as_deref());
                *measured = Some(wanted);
            }
        }
        self.cache.sync(self.doc, self.catalog);
        did_measure
    }

    /// Whether the text of a collapsed group may be another one than after `before`: the groups
    /// changed, or the block of a node did.
    fn groups_changed(&self, before: Option<&MeasuredFor>) -> bool {
        before.is_none_or(|before| {
            let changes = self.doc.changes_since(before.revision);
            changes.groups || !changes.edited.is_empty()
        })
    }

    /// The nodes to measure after `before`: `None` for all of them. All are measured the
    /// first time, after a change of fonts, sizes, language, settings, blocks, known shapes or
    /// shared titles, and after nodes were added, removed or renamed. Otherwise only the nodes
    /// whose content changed (not those that only moved), and after a change of the wires also
    /// every node of an unknown block (its ports come from the wires). A cache without the width
    /// of the first node is measured anew: it was made for this document a moment ago.
    fn to_measure(
        &self,
        before: Option<&MeasuredFor>,
        wanted: &MeasuredFor,
    ) -> Option<Vec<NodeId>> {
        let before = before?;
        let same_look = before.style == wanted.style
            && before.shapes == wanted.shapes
            && before.notation == wanted.notation
            && before.labels == wanted.labels
            && before.shared_titles == wanted.shared_titles;
        let graph = self.doc.graph();
        let fresh_cache = graph
            .nodes
            .first()
            .is_some_and(|node| self.cache.width_of(&node.id).is_none());
        let changes = self.doc.changes_since(before.revision);
        if !same_look || fresh_cache || changes.structure {
            return None;
        }
        let mut nodes = changes.edited;
        if changes.wiring {
            let unknown = graph
                .nodes
                .iter()
                .filter(|node| self.catalog.get(&node.block).is_none())
                .filter(|node| !nodes.contains(&node.id))
                .map(|node| node.id.clone());
            nodes.extend(unknown.collect::<Vec<_>>());
        }
        Some(nodes)
    }

    /// Reports the width of `nodes` (`None`: every node), of the model output node, and of
    /// the widest tensor shape at the wires leaving each of them. Returns the number of
    /// nodes measured.
    fn measure(
        &mut self,
        ctx: &Context,
        theme: &KitTheme,
        text: &mut TextCache,
        shared_titles: &SharedTitles,
        nodes: Option<&[NodeId]>,
    ) -> usize {
        let measure = Measure {
            ctx,
            theme,
            texts: self.catalog_texts,
            settings: self.settings,
        };
        let (fonts, m) = (theme.fonts(), theme.metrics());
        let mono = FontId::monospace(fonts.small);
        let radius = self.cache.metrics().port_radius;
        // The room a text at a wire needs between two layers: its padding and the port
        // markers at both ends, as `paint_wires` lays it out at zoom 1.
        let around = 2.0 * m.gap_s + 2.0 * (radius + m.gap_xs);
        let labels = self.settings.shape_labels != ShapeLabels::Never;
        // The next node may have been placed before this one had to say its name. A name takes at
        // most half of the gap between them.
        let least = self.config.metrics.min_width;
        let most = 0.5 * LayoutSpacing::default().column_gap;
        let graph = self.doc.graph();
        let chosen: Vec<&Node> = match nodes {
            None => graph.nodes.iter().collect(),
            Some(nodes) => nodes.iter().filter_map(|id| self.doc.node(id)).collect(),
        };
        for node in &chosen {
            let ports = self.catalog.ports_of(node, graph);
            let look = self.decor.looks.get(&node.block);
            let width = if ports.known {
                text.block_width(&node.block, |text| {
                    measure.block(text, look, &ports, radius)
                })
            } else {
                measure.block(text, look, &ports, radius)
            };
            // The room is there also while the name is not: choosing a node changes no width.
            let name = if shared_titles.contains(&ports.title) {
                measure.name(text, node.id.as_str())
            } else {
                0.0
            };
            self.cache
                .set_width(&node.id, width.with(name, least, most));
            let widest = self
                .annotations
                .filter(|_| labels)
                .map(|annotations| {
                    ports
                        .outputs
                        .iter()
                        .filter_map(|port| {
                            let source = PortRef {
                                node: node.id.clone(),
                                port: port.clone(),
                            };
                            let shape = annotations.shape_of(&source)?;
                            let written = shape_text(shape, self.settings.notation);
                            Some(text.width(ctx, &written, &mono))
                        })
                        .fold(0.0, f32::max)
                })
                .unwrap_or(0.0);
            let room = if widest > 0.0 { widest + around } else { 0.0 };
            self.cache.set_label_width(&node.id, room);
        }
        self.cache.set_output_width(measure.output(text));
        chosen.len()
    }
}
