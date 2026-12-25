//! A uniform grid over the canvas, so that hit tests and culling look at a few cells
//! instead of every node and wire.

use crate::fast_hash::{FastMap, FastSet};
use crate::{CanvasRect, WireId};
use easylabs_ir::NodeId;
use std::hash::Hash;

/// An item for a [`SpatialGrid`] outside the editor's own cache: a node, a wire or the
/// model output node.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemRef {
    /// A node, by id.
    Node(NodeId),
    /// A wire, by its end.
    Wire(WireId),
    /// The fixed node "Model output".
    OutputNode,
}

/// The default edge length of a cell, in canvas units: about one node wide.
pub const DEFAULT_CELL: f32 = 256.0;

/// An item that would cover more cells than this goes into a list that every query visits;
/// so a huge item costs one entry, not thousands.
const MAX_CELLS_PER_ITEM: i64 = 256;

/// Below this many candidates, duplicates are found by a linear search.
const LINEAR_DEDUP: usize = 32;

type Cell = (i32, i32);

/// A uniform grid of square cells, each listing the items whose rectangle touches it.
///
/// The editor's [`GeometryCache`](crate::GeometryCache) keeps nodes under their box and
/// wires piece by piece, under the box of each straight piece of their path, so that a long
/// wire does not fill a large block of cells.
#[derive(Debug, Clone)]
pub struct SpatialGrid<T> {
    cell: f32,
    cells: FastMap<Cell, Vec<(T, CanvasRect)>>,
    large: Vec<(T, CanvasRect)>,
}

/// The cells a rectangle touches, as inclusive ranges, and how many they are.
struct CellRange {
    x: (i32, i32),
    y: (i32, i32),
    count: i64,
}

impl CellRange {
    fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        (self.x.0..=self.x.1).flat_map(move |x| (self.y.0..=self.y.1).map(move |y| (x, y)))
    }

    fn contains(&self, (x, y): Cell) -> bool {
        (self.x.0..=self.x.1).contains(&x) && (self.y.0..=self.y.1).contains(&y)
    }
}

impl<T: Clone + Eq + Hash> SpatialGrid<T> {
    /// An empty grid with cells of `cell` canvas units; a size that is not a finite number
    /// larger than 0 is replaced by [`DEFAULT_CELL`].
    pub fn new(cell: f32) -> Self {
        let cell = if cell.is_finite() && cell > 0.0 {
            cell
        } else {
            DEFAULT_CELL
        };
        Self {
            cell,
            cells: FastMap::default(),
            large: Vec::new(),
        }
    }

    /// The edge length of a cell.
    pub fn cell_size(&self) -> f32 {
        self.cell
    }

    fn range(&self, rect: CanvasRect) -> CellRange {
        let index = |value: f32| {
            let cell = (value / self.cell).floor();
            if cell.is_nan() {
                0
            } else {
                cell.clamp(i32::MIN as f32, i32::MAX as f32) as i32
            }
        };
        let x = (index(rect.min.x), index(rect.max.x));
        let y = (index(rect.min.y), index(rect.max.y));
        let span = |(low, high): (i32, i32)| i64::from(high) - i64::from(low) + 1;
        CellRange {
            x,
            y,
            count: span(x).saturating_mul(span(y)),
        }
    }

    /// The cells of a rectangle, or `None` if it is too large or not finite.
    fn stored_range(&self, rect: CanvasRect) -> Option<CellRange> {
        let range = self.range(rect);
        (rect.is_finite() && range.count <= MAX_CELLS_PER_ITEM).then_some(range)
    }

    /// Adds `item` under the cells of `rect`. The same rectangle must be given to remove it.
    pub fn insert(&mut self, item: T, rect: CanvasRect) {
        match self.stored_range(rect) {
            Some(range) => {
                for cell in range.cells() {
                    self.cells
                        .entry(cell)
                        .or_default()
                        .push((item.clone(), rect));
                }
            }
            None => self.large.push((item, rect)),
        }
    }

    /// Removes `item` that was added with `rect`.
    pub fn remove(&mut self, item: &T, rect: CanvasRect) {
        match self.stored_range(rect) {
            Some(range) => {
                for cell in range.cells() {
                    if let Some(items) = self.cells.get_mut(&cell) {
                        if let Some(place) = items.iter().position(|(stored, _)| stored == item) {
                            items.swap_remove(place);
                        }
                        if items.is_empty() {
                            self.cells.remove(&cell);
                        }
                    }
                }
            }
            None => {
                if let Some(place) = self.large.iter().position(|(stored, _)| stored == item) {
                    self.large.swap_remove(place);
                }
            }
        }
    }

    /// Calls `visit` for every item whose rectangle touches `rect`. An item under several
    /// of the cells of `rect` is visited once per cell: for a nearest search that does not
    /// matter, and it saves the bookkeeping of [`SpatialGrid::query`]. The rectangles are
    /// kept next to the items, so that items which do not touch cost no further lookup.
    pub fn for_each(&self, rect: CanvasRect, mut visit: impl FnMut(&T)) {
        let mut each = |items: &[(T, CanvasRect)]| {
            for (item, stored) in items {
                if stored.intersects(&rect) {
                    visit(item);
                }
            }
        };
        let range = self.range(rect);
        if range.count > self.cells.len() as i64 {
            // Fewer stored cells than cells in the rectangle: walk the stored ones.
            for (cell, items) in &self.cells {
                if range.contains(*cell) {
                    each(items);
                }
            }
        } else {
            for cell in range.cells() {
                if let Some(items) = self.cells.get(&cell) {
                    each(items);
                }
            }
        }
        each(&self.large);
    }

    /// Every item whose rectangle touches `rect`, each once. The caller compares the exact
    /// shapes.
    pub fn query(&self, rect: CanvasRect) -> Vec<&T> {
        let mut all: Vec<&T> = Vec::new();
        let range = self.range(rect);
        let one_cell = range.count == 1 && self.large.is_empty();
        let range_cells = range.count <= self.cells.len() as i64;
        let lists: Vec<&[(T, CanvasRect)]> = if range_cells {
            range
                .cells()
                .filter_map(|cell| self.cells.get(&cell))
                .map(Vec::as_slice)
                .collect()
        } else {
            self.cells
                .iter()
                .filter(|(cell, _)| range.contains(**cell))
                .map(|(_, items)| items.as_slice())
                .collect()
        };
        for items in lists
            .into_iter()
            .chain(std::iter::once(self.large.as_slice()))
        {
            all.extend(
                items
                    .iter()
                    .filter(|(_, stored)| stored.intersects(&rect))
                    .map(|(item, _)| item),
            );
        }
        if one_cell {
            // One cell holds an item at most once.
            return all;
        }
        let mut found: Vec<&T> = Vec::with_capacity(all.len());
        if all.len() <= LINEAR_DEDUP {
            for item in all {
                if !found.contains(&item) {
                    found.push(item);
                }
            }
        } else {
            let mut seen: FastSet<&T> = FastSet::default();
            seen.reserve(all.len());
            for item in all {
                if seen.insert(item) {
                    found.push(item);
                }
            }
        }
        found
    }
    /// Removes every item.
    pub fn clear(&mut self) {
        self.cells.clear();
        self.large.clear();
    }
}
