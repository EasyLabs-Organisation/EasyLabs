//! What a collapsed group says of itself: the blocks in it, the number of its nodes and its
//! note. The box shows it, and a screen reader reads the same.

use crate::text_cache::TextCache;
use crate::{CanvasTexts, GraphCanvas};
use easylabs_egui_kit::KitTheme;
use easylabs_graph_model::{Arg, GraphDoc, Msg, NodeGroup, PortCatalog};
use easylabs_ir::{BlockId, NodeId};
use egui::{Context, FontId};

/// The lines below the title widen a box to at most this many times the smallest width of a
/// node; what is longer is cut there. The title is never cut.
const WIDEST_LINES: f32 = 2.0;

/// The blocks of `members` by their titles, in the order of the graph, each once; one that is
/// there several times with its number ("2 × Linear").
pub(crate) fn blocks_in(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    texts: &CanvasTexts,
    members: &[NodeId],
) -> String {
    let mut found: Vec<(&BlockId, i64)> = Vec::new();
    for node in members.iter().filter_map(|member| doc.node(member)) {
        match found.iter_mut().find(|(block, _)| **block == node.block) {
            Some((_, count)) => *count += 1,
            None => found.push((&node.block, 1)),
        }
    }
    texts.join(found.into_iter().map(|(block, count)| {
        let title = catalog
            .get(block)
            .map_or_else(|| block.to_string(), |ports| ports.title.clone());
        if count == 1 {
            return title;
        }
        let several = Msg::new("graph_view.group.several")
            .with("count", Arg::Int(count))
            .with("block", Arg::Text(title));
        texts.render(&several)
    }))
}

/// The number of nodes in `group`, and its note.
pub(crate) fn number_and_note(texts: &CanvasTexts, group: &NodeGroup, members: usize) -> String {
    let count = u64::try_from(members).unwrap_or(u64::MAX);
    let number = texts.render(&Msg::new("graph.canvas.nodes").with("count", Arg::Count(count)));
    texts.join([number, group.note.clone().unwrap_or_default()])
}

impl GraphCanvas<'_> {
    /// Reports the width every collapsed group needs for its title and its lines at zoom 1.
    /// The tag is not counted: it is drawn only where it fits.
    pub(crate) fn measure_groups(&mut self, ctx: &Context, theme: &KitTheme, text: &mut TextCache) {
        let (fonts, m) = (theme.fonts(), theme.metrics());
        let body = FontId::proportional(fonts.body);
        let small = FontId::proportional(fonts.small);
        let around = 2.0 * m.gap_s + m.gap_xs;
        let doc = self.doc;
        for group in doc.groups() {
            if !group.collapsed || doc.group_hidden_by(&group.id).is_some() {
                continue;
            }
            let mut members = doc.group_nodes(&group.id);
            members.retain(|node| doc.position(node).is_some());
            let lines = [
                blocks_in(doc, self.catalog, self.catalog_texts, &members),
                number_and_note(self.catalog_texts, group, members.len()),
            ];
            let widest = lines
                .iter()
                .map(|line| text.width(ctx, line, &small) + around)
                .fold(0.0, f32::max)
                .min(WIDEST_LINES * self.config.metrics.min_width);
            let title = text.width(ctx, &group.title, &body) + around;
            self.cache
                .set_group_width(&group.id, title.max(widest).ceil());
        }
    }
}
