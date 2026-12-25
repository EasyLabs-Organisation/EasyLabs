//! Where the automatic arrangement breaks the row of layers into lines.
//!
//! A line may end behind a layer of one node, if every wire to what follows starts from one
//! output of that node: these wires run back together between the two lines and lead down to
//! the nodes they enter. A good place is one where such a wire passes other nodes, as it does
//! around every block of a transformer: the block gets a line of its own, and the wire passes
//! above it instead of behind it. But no wire within a line may pass a node that such a wire
//! comes down to: that node stands at the top of its line and cannot make way.
//!
//! Which breaks are taken is decided as in a text: the lines come as near as they can to a
//! length that suits the size of the graph.

use crate::autolayout::{Layered, Link};
use crate::fast_hash::FastMap;
use std::ops::Range;

/// Up to this many columns, the model output among them, a graph stays in one line.
const ONE_LINE: usize = 4;
/// The fewest columns that are aimed at for a line: they fit into a small window.
const SHORT_LINE: usize = 3;
/// The most columns that are aimed at for a line: one block of a transformer.
const LONG_LINE: usize = 6;
/// A wire is a long one of its own kind from this many layers on.
const LONG_WAY: usize = 6;

/// A line of the arrangement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    /// Its layers.
    pub(crate) layers: Range<usize>,
    /// How many columns it takes: its last layer stands in the last of them, so that the
    /// wires into a longer line below run back.
    pub(crate) columns: usize,
}

impl Line {
    /// All of `layers`, with nothing between them.
    fn of(layers: Range<usize>) -> Self {
        Self {
            columns: layers.len(),
            layers,
        }
    }

    /// The column in which `layer` stands, one of its layers.
    pub(crate) fn column_of(&self, layer: usize) -> usize {
        if layer + 1 == self.layers.end {
            self.columns.saturating_sub(1)
        } else {
            layer.saturating_sub(self.layers.start)
        }
    }
}

/// Layers that stay in one line, because there is no break between them.
struct Part {
    layers: Range<usize>,
    /// How many columns a line that ends with them has to have, so that every wire into the
    /// next line runs back.
    columns: usize,
    /// Whether a wire from its last node passes nodes of the next part.
    passes: bool,
}

/// The lines for `graph`, from the first to the last. The model output counts as a node.
pub(crate) fn break_lines(graph: &Layered) -> Vec<Line> {
    let output = graph.layer.last().copied().unwrap_or(0);
    let total = graph.members.len().max(output + 1);
    let whole = || vec![Line::of(0..total)];
    if total <= ONE_LINE {
        return whole();
    }
    let shared = shared_table(graph, total);
    let mut leaving: Vec<Vec<&Link>> = vec![Vec::new(); graph.output()];
    for (index, link) in graph.links.iter().enumerate() {
        if Some(index) != shared {
            leaving[link.from].push(link);
        }
    }
    let parts = parts(graph, &leaving, output, total);
    let shared = shared.map(|index| &graph.links[index]);
    let Some(breaks) = best_breaks(graph, &parts, shared, total) else {
        return whole();
    };
    // From the last line up: a line is as long as its wires into the one below need it.
    let mut lines: Vec<Line> = Vec::with_capacity(breaks.len());
    for layers in breaks.into_iter().rev() {
        let mut line = Line::of(layers);
        if let Some(below) = lines.last()
            && let Some(end) = graph.members[line.layers.end - 1].first()
        {
            let reached = leaving[*end].iter().map(|link| graph.layer[link.to]);
            let needed = reached.map(|layer| below.column_of(layer) + 1).max();
            line.columns = line.columns.max(needed.unwrap_or(0));
        }
        lines.push(line);
    }
    lines.reverse();
    lines
}

/// The wire that carries the table of a shared embedding from the beginning of a model to its
/// end, if there is one: the only wire of its output, at a node with another output that is
/// read. It passes nearly every layer, so it does not count when the breaks are looked for.
fn shared_table(graph: &Layered, total: usize) -> Option<usize> {
    let mut readers: FastMap<(usize, usize), usize> = FastMap::default();
    for link in &graph.links {
        *readers.entry((link.from, link.port)).or_default() += 1;
    }
    let mut outputs_read = vec![0usize; graph.output()];
    for (node, _) in readers.keys() {
        outputs_read[*node] += 1;
    }
    let length = |link: &Link| graph.layer[link.to].saturating_sub(graph.layer[link.from]);
    let mut found = graph.links.iter().enumerate().filter(|(_, link)| {
        link.to != graph.output()
            && length(link) >= LONG_WAY.max(total / 2)
            && outputs_read[link.from] > 1
            && readers.get(&(link.from, link.port)) == Some(&1)
    });
    let (index, _) = found.next()?;
    // With several of them none is special.
    found.next().is_none().then_some(index)
}

/// The layers between the places where a line may end. `leaving` holds the wires that leave
/// each node, without the shared table; `output` is the layer of the model output.
fn parts(graph: &Layered, leaving: &[Vec<&Link>], output: usize, total: usize) -> Vec<Part> {
    // The layer of the last node that reads each node, and how many nodes are still read
    // behind each layer.
    let mut reach: Vec<usize> = graph.layer[..graph.output()].to_vec();
    let mut open = vec![0i64; total + 1];
    // How many wires pass each layer.
    let mut passing = vec![0i64; total + 1];
    for link in leaving.iter().flatten() {
        let (from, to) = (graph.layer[link.from], graph.layer[link.to]);
        reach[link.from] = reach[link.from].max(to);
        if to < from {
            // A wire of a ring runs back within its line: no line ends on its way.
            open[to] += 2;
            open[from] -= 2;
        } else if to > from {
            passing[from + 1] += 1;
            passing[to] -= 1;
        }
    }
    let mut wires = 0;
    for change in &mut passing {
        wires += *change;
        *change = wires;
    }
    for (node, reach) in reach.iter().enumerate() {
        open[graph.layer[node]] += 1;
        open[*reach] -= 1;
    }
    let mut parts = Vec::new();
    let mut start = 0;
    let mut still_read = 0;
    for (layer, change) in open.iter().enumerate().take(total - 1) {
        still_read += change;
        // The model output always stands beside what it reads.
        if layer + 1 == output || still_read != 1 {
            continue;
        }
        let Some([last]) = graph.members.get(layer).map(Vec::as_slice) else {
            continue;
        };
        if reach[*last] <= layer || !run_together(graph, &leaving[*last], &passing) {
            continue;
        }
        parts.push(Part {
            layers: start..layer + 1,
            columns: reach[*last] - layer,
            passes: reach[*last] > layer + 1,
        });
        start = layer + 1;
    }
    parts.push(Part {
        layers: start..total,
        columns: 0,
        passes: false,
    });
    parts
}

/// Whether `wires`, all from one node, can lead into the next line together: they start at
/// one output, and each enters a node that can stand at the top of its layer, the only one of
/// them there and with no other wire `passing`.
fn run_together(graph: &Layered, wires: &[&Link], passing: &[i64]) -> bool {
    if wires.windows(2).any(|pair| pair[0].port != pair[1].port) {
        return false;
    }
    let mut entered: Vec<(usize, usize)> = wires
        .iter()
        .map(|link| (graph.layer[link.to], link.to))
        .collect();
    entered.sort_unstable();
    entered.iter().enumerate().all(|(index, (layer, node))| {
        let next = entered.get(index + 1);
        let alone = next.is_none_or(|(other, reader)| other != layer || reader == node);
        // Those of `wires` that go further pass it in the lane above the line.
        let further = entered.len() - entered.partition_point(|(other, _)| other <= layer);
        alone && passing[*layer] == further as i64
    })
}

/// The layers of every line: the cheapest way to break the row between its `parts`. `None` if
/// there is none.
fn best_breaks(
    graph: &Layered,
    parts: &[Part],
    shared: Option<&Link>,
    total: usize,
) -> Option<Vec<Range<usize>>> {
    let aim = (total as f64).sqrt().round() as usize;
    let aim = aim.clamp(SHORT_LINE, LONG_LINE);
    // For the lines up to every part: what they cost, and with which part the last begins.
    let mut best: Vec<Option<(usize, usize)>> = vec![None; parts.len() + 1];
    best[0] = Some((0, 0));
    for end in 1..=parts.len() {
        let last = &parts[end - 1];
        let mut passed = 0;
        for start in (0..end).rev() {
            let layers = parts[start].layers.start..last.layers.end;
            if start + 1 < end {
                passed += usize::from(parts[start].passes);
                if layers.len() > 4 * aim {
                    break;
                }
            }
            let Some((before, _)) = best[start] else {
                continue;
            };
            if shared.is_some_and(|table| !leads_back(graph, table, &layers)) {
                continue;
            }
            let cost = before + cost(layers.len(), last.columns, passed, aim);
            if best[end].is_none_or(|(least, _)| cost < least) {
                best[end] = Some((cost, start));
            }
        }
    }
    let mut breaks = Vec::new();
    let mut end = parts.len();
    while end > 0 {
        let (_, start) = best[end]?;
        breaks.push(parts[start].layers.start..parts[end - 1].layers.end);
        end = start;
    }
    breaks.reverse();
    Some(breaks)
}

/// Whether the wire `table` runs back into the line with `layers`, or lies in it: it starts in
/// the first line, no further left than it ends.
fn leads_back(graph: &Layered, table: &Link, layers: &Range<usize>) -> bool {
    let (from, to) = (graph.layer[table.from], graph.layer[table.to]);
    if layers.start == 0 {
        layers.contains(&from)
    } else {
        !layers.contains(&to) || to - layers.start <= from
    }
}

/// What a line of `length` layers costs that has to have `columns` columns at least and in
/// which `passed` wires pass other nodes, where `aim` columns are aimed at. The lines are the
/// cheapest where they come near to the aim; longer ones and lines of one node are avoided.
fn cost(length: usize, columns: usize, passed: usize, aim: usize) -> usize {
    let columns = columns.max(length);
    let too_long = columns.saturating_sub(aim);
    let alone = if length == 1 { 3 * aim * aim } else { 0 };
    columns * columns
        + aim * aim
        + 3 * too_long * too_long
        + 2 * (columns - length)
        + 2 * passed
        + alone
}
