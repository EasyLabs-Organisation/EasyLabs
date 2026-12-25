//! The heights of the nodes in one line of the automatic arrangement.
//!
//! From left to right every node goes level with what it reads: the wires of a chain are
//! straight, and a sum stands in the middle of its terms. Where a wire passes a layer, the
//! nodes there hang below it. In every line but the first the nodes that are read from the line
//! above stand at the top, because the wires come down to them from there.

use crate::autolayout::{Layered, Link};
use crate::layout_lines::Line;
use crate::{CanvasPoint, CanvasRect, CanvasVec, wire_path};

/// How far above and below a wire that passes a layer its nodes stay away from it.
const CLEAR: f32 = 12.0;
/// The outputs whose wires may pass one layer and still get their way kept free: with more of
/// them the nodes would drift apart.
const MOST_PASSING: usize = 6;
/// How often wires may pass a layer in one line, all together. With more of them the graph is
/// so large that nobody follows a single wire, and arranging it would take long.
const MOST_PASSED: usize = 20_000;
/// How often the nodes of a line make way for wires that do not run straight, for each of its
/// layers and at most.
const ROUNDS: (usize, usize) = (4, 200);
/// How often a box makes way for others before it goes below all of them.
const STEPS: usize = 8;

/// A stretch of height, from the upper to the lower end.
type Band = (f32, f32);

/// What the heights in a line are found from.
pub(crate) struct Rows<'a> {
    graph: &'a Layered,
    /// The wires into every node and, as the last, into the model output.
    into: Vec<Vec<&'a Link>>,
    /// Where the columns begin and end.
    columns: &'a [(f32, f32)],
    /// Between two nodes of one layer.
    gap: f32,
}

/// The wires within a line that pass layers on their way; nothing where they are too many to
/// make way for.
#[derive(Default)]
struct Passing<'a> {
    wires: Vec<&'a Link>,
    /// For every layer of the line, one wire of each output whose wires pass it.
    over: Vec<Vec<&'a Link>>,
}

impl<'a> Rows<'a> {
    pub(crate) fn new(graph: &'a Layered, columns: &'a [(f32, f32)], gap: f32) -> Self {
        let mut into = vec![Vec::new(); graph.output() + 1];
        for link in &graph.links {
            into[link.to].push(link);
        }
        Self {
            graph,
            into,
            columns,
            gap,
        }
    }

    fn height(&self, node: usize) -> f32 {
        self.graph.shapes[node].rect.height()
    }

    /// Whether `node` reads a node in a line above `line`.
    fn is_entered(&self, line: &Line, node: usize) -> bool {
        let mut read = self.into[node]
            .iter()
            .map(|link| self.graph.layer[link.from]);
        read.any(|layer| layer < line.layers.start)
    }

    /// Gives the nodes in `line` their heights in `heights`, the highest at 0, and returns how
    /// high the line is.
    pub(crate) fn place(&self, line: &Line, heights: &mut [f32]) -> f32 {
        let start = line.layers.start;
        let passing = self.passing(line);
        // Where nodes have to stay away besides the straight way of the wires, by layer.
        let mut taken: Vec<Vec<Band>> = vec![Vec::new(); line.layers.len()];
        let mut from = start;
        let (each, most) = ROUNDS;
        for _ in 0..(each * line.layers.len()).min(most) {
            self.sweep(line, from, &passing, &taken, heights);
            let Some((layer, bands)) = self.first_covered(line, &passing, heights) else {
                break;
            };
            // What stands further right moves along, so what was found there is over.
            for bands in &mut taken[layer - start + 1..] {
                bands.clear();
            }
            taken[layer - start].extend(bands);
            from = layer;
        }
        let nodes = || self.graph.layers_of(line).flat_map(|(_, nodes)| nodes);
        let top = nodes().map(|node| heights[*node]).reduce(f32::min);
        let ends = nodes().map(|node| heights[*node] + self.height(*node));
        let ends = ends.chain(self.output_bottom(line, heights));
        let (Some(top), Some(bottom)) = (top, ends.reduce(f32::max)) else {
            return 0.0;
        };
        for node in nodes() {
            heights[*node] -= top;
        }
        bottom - top
    }

    /// How far down the model output reaches if it stands in `line`: level with what it reads,
    /// or below what stands there, where the geometry of a document has it.
    fn output_bottom(&self, line: &Line, heights: &[f32]) -> Option<f32> {
        let graph = self.graph;
        let read = self.into[graph.output()].first()?;
        let (source, layer) = (graph.layer[read.from], graph.layer[graph.output()]);
        if !line.layers.contains(&source) || !line.layers.contains(&layer) {
            return None;
        }
        // Only the heights count: what stands in the same layer stands above or below it.
        let boxed = |top: f32, height: f32| {
            CanvasRect::from_min_size(CanvasPoint::new(0.0, top), CanvasVec::new(1.0, height))
        };
        let nodes = graph.members.get(layer).into_iter().flatten();
        let beside: Vec<CanvasRect> = nodes
            .map(|node| boxed(heights[*node], self.height(*node)))
            .collect();
        let top = heights[read.from] + read.leaves - graph.output_shape.slots.first()?.y;
        let wanted = boxed(top, graph.output_shape.rect.height());
        Some(make_way(wanted, self.gap, || beside.iter().copied()).max.y)
    }

    /// The wires that pass layers within `line`.
    fn passing(&self, line: &Line) -> Passing<'a> {
        let layer = &self.graph.layer;
        let start = line.layers.start;
        let output = Some(self.graph.output()).filter(|node| line.layers.contains(&layer[*node]));
        let nodes = self.graph.layers_of(line).flat_map(|(_, nodes)| nodes);
        let wires: Vec<&Link> = nodes
            .copied()
            .chain(output)
            .flat_map(|node| &self.into[node])
            .copied()
            .filter(|link| layer[link.from] >= start && layer[link.to] > layer[link.from] + 1)
            .collect();
        let passed = |link: &Link| layer[link.from] + 1..layer[link.to];
        if wires.iter().map(|link| passed(link).len()).sum::<usize>() > MOST_PASSED {
            return Passing::default();
        }
        let mut over: Vec<Vec<&Link>> = vec![Vec::new(); line.layers.len()];
        for link in &wires {
            for layer in passed(link) {
                let over = &mut over[layer - start];
                let known = over
                    .iter()
                    .any(|other| (other.from, other.port) == (link.from, link.port));
                if !known {
                    over.push(*link);
                }
            }
        }
        if over.iter().any(|outputs| outputs.len() > MOST_PASSING) {
            return Passing::default();
        }
        Passing { wires, over }
    }

    /// One pass over the layers of `line` from left to right, beginning with the layer `from`.
    fn sweep(
        &self,
        line: &Line,
        from: usize,
        passing: &Passing<'_>,
        taken: &[Vec<Band>],
        heights: &mut [f32],
    ) {
        let start = line.layers.start;
        // Nothing stands above the nodes the wires from the line above come down to.
        let highest = if start == 0 { f32::NEG_INFINITY } else { 0.0 };
        let layers = self.graph.layers_of(line);
        for (layer, nodes) in layers.filter(|(layer, _)| *layer >= from) {
            let mut bands = taken[layer - start].clone();
            for link in passing.over.get(layer - start).into_iter().flatten() {
                let at = heights[link.from] + link.leaves;
                bands.push((at - CLEAR, at + CLEAR));
            }
            let mut wished: Vec<(f32, usize)> = nodes
                .iter()
                .map(|node| (self.wish(line, *node, passing, heights, highest), *node))
                .collect();
            wished.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut next = highest;
            let mut moved = 0.0;
            for (wish, node) in &wished {
                let height = self.height(*node);
                let mut at = f32::max(*wish, next);
                while let Some(below) = below_bands(&bands, at, height) {
                    at = below;
                }
                heights[*node] = at;
                moved += at - wish;
                next = at + height + self.gap;
            }
            // A stack of nodes that push each other down is centred on where they belong.
            if bands.is_empty()
                && !nodes.iter().any(|node| self.is_entered(line, *node))
                && let Some((_, first)) = wished.first()
            {
                let up = (moved / wished.len() as f32).min(heights[*first] - highest);
                for (_, node) in &wished {
                    heights[*node] -= up;
                }
            }
        }
    }

    /// The height at which `node` stands best: at the top if a wire comes from the line above;
    /// else level with the longest wire that passes others on its way to it; else in the
    /// middle of what it reads.
    fn wish(
        &self,
        line: &Line,
        node: usize,
        passing: &Passing<'_>,
        heights: &[f32],
        highest: f32,
    ) -> f32 {
        if self.is_entered(line, node) {
            return f32::NEG_INFINITY;
        }
        let layer = &self.graph.layer;
        let level = |link: &Link| heights[link.from] + link.leaves - link.enters;
        // A wire of a ring comes from the right; it does not count.
        let read = self.into[node]
            .iter()
            .filter(|link| layer[link.from] < layer[node]);
        let longest = read
            .clone()
            .filter(|link| !passing.wires.is_empty() && layer[node] > layer[link.from] + 1)
            .min_by_key(|link| layer[link.from]);
        if let Some(link) = longest {
            return level(link).max(highest);
        }
        let levels: Vec<f32> = read.map(|link| level(link)).collect();
        if levels.is_empty() {
            0.0
        } else {
            (levels.iter().sum::<f32>() / levels.len() as f32).max(highest)
        }
    }

    /// The first layer from the left in which a wire of `passing` runs behind a node, and the
    /// heights such wires take up there.
    fn first_covered(
        &self,
        line: &Line,
        passing: &Passing<'_>,
        heights: &[f32],
    ) -> Option<(usize, Vec<Band>)> {
        let graph = self.graph;
        let mut first: Option<(usize, Vec<Band>)> = None;
        for link in &passing.wires {
            // The model output node makes way by itself.
            if link.to == graph.output() {
                continue;
            }
            let (source, target) = (graph.layer[link.from], graph.layer[link.to]);
            let (left, _) = self.columns[line.column_of(source)];
            let from = CanvasPoint::new(
                left + graph.shapes[link.from].rect.width(),
                heights[link.from] + link.leaves,
            );
            let (right, _) = self.columns[line.column_of(target)];
            let to = CanvasPoint::new(right, heights[link.to] + link.enters);
            let path = wire_path(from, to);
            // Further right than what was found already nothing is of interest.
            let end = first
                .as_ref()
                .map_or(target, |(found, _)| target.min(found + 1));
            for layer in source + 1..end {
                let Some((high, low)) = band_in(&path, self.columns[line.column_of(layer)]) else {
                    continue;
                };
                let covered = graph.members[layer].iter().any(|node| {
                    let at = heights[*node];
                    at < low + CLEAR / 2.0 && at + self.height(*node) > high - CLEAR / 2.0
                });
                if covered {
                    let band = (high - CLEAR, low + CLEAR);
                    match &mut first {
                        Some((found, bands)) if *found == layer => bands.push(band),
                        _ => first = Some((layer, vec![band])),
                    }
                    break;
                }
            }
        }
        first
    }
}

/// The heights the wire along `path` takes up between the two ends of a column.
fn band_in(path: &[CanvasPoint], (left, right): (f32, f32)) -> Option<Band> {
    path.windows(2)
        .filter(|piece| piece[1].x >= left && piece[0].x <= right)
        .map(|piece| {
            let (a, b) = (piece[0].y, piece[1].y);
            (a.min(b), a.max(b))
        })
        .reduce(|all, piece| (all.0.min(piece.0), all.1.max(piece.1)))
}

/// The lower end of the bands that a node of `height` at `at` lies on, if it lies on any.
fn below_bands(bands: &[Band], at: f32, height: f32) -> Option<f32> {
    bands
        .iter()
        .filter(|(upper, lower)| at < *lower && at + height > *upper)
        .map(|(_, lower)| *lower)
        .reduce(f32::max)
}

/// `wanted`, moved straight down until none of `others` is nearer to it than half of `gap`.
pub(crate) fn make_way<I: Iterator<Item = CanvasRect>>(
    wanted: CanvasRect,
    gap: f32,
    others: impl Fn() -> I,
) -> CanvasRect {
    let at = |top: f32| wanted.translate(CanvasVec::new(0.0, top - wanted.min.y));
    let mut place = wanted;
    for _ in 0..STEPS {
        let around = place.expand(gap / 2.0);
        let in_the_way = others().filter(|rect| rect.intersects(&around));
        let Some(bottom) = in_the_way.map(|rect| rect.max.y).reduce(f32::max) else {
            return place;
        };
        place = at(bottom + gap);
    }
    let lowest = others().map(|rect| rect.max.y).reduce(f32::max);
    lowest.map_or(place, |bottom| at(place.min.y.max(bottom + gap)))
}
