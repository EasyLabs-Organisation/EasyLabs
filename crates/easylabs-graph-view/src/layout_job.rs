//! Arranging large graphs without waiting in a frame.
//!
//! [`arrange`] and [`switch_flow`] plan the new places in the frame that asks for them, and
//! the frame after builds the geometry of every moved node. For a few thousand nodes that
//! is more than a frame (measured: about 50 ms for 4096 densely wired
//! nodes, about 300 ms for 20000). A [`LayoutJob`] does both away from the frame: the host
//! makes it in the frame (a copy of the document and of the measured sizes, no geometry),
//! runs [`LayoutJob::run`] on a worker thread of its own, and puts the result in place with
//! [`PreparedLayout::install`], which swaps two values and records nothing. The canvas then
//! finds the geometry ready and measures nothing, because a move changes no text. The
//! replaced document and geometry come back as [`Replaced`], so that the host can free
//! them on the worker as well.
//!
//! The crate starts no thread itself: where work runs is the host's choice.

use crate::FlowDirection;
use crate::flow::{arrange, fit_metrics, switch_flow};
use easylabs_graph_model::{
    DocStamp, EditError, EditorConfig, GeometryCache, GraphDoc, PortCatalog, RecordedEdit,
};

/// What a job plans.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Arrange,
    SwitchFlow,
}

/// A new arrangement of the nodes, to be planned and built on a worker thread; see the
/// module documentation. A job belongs to the document it was made from.
#[derive(Debug, Clone)]
pub struct LayoutJob {
    work: Work,
    flow: FlowDirection,
    base: DocStamp,
    doc: GraphDoc,
    catalog: PortCatalog,
    config: EditorConfig,
    cache: GeometryCache,
}

impl LayoutJob {
    /// A job that does what [`arrange`] does: every node to an automatic arrangement for
    /// `flow`, with the sizes the canvas measured into `cache`. Copies the document and the
    /// measured sizes, not the geometry ([`GeometryCache::empty_like`]); that is all it
    /// costs in the frame.
    pub fn arrange(
        doc: &GraphDoc,
        catalog: &PortCatalog,
        config: &EditorConfig,
        cache: &GeometryCache,
        flow: FlowDirection,
    ) -> Self {
        Self::new(Work::Arrange, doc, catalog, config, cache, flow)
    }

    /// A job that does what [`switch_flow`] does: the document to `flow` with the places of
    /// that direction. Show the canvas in `flow` from the frame that installs the result.
    pub fn switch_flow(
        doc: &GraphDoc,
        catalog: &PortCatalog,
        config: &EditorConfig,
        cache: &GeometryCache,
        flow: FlowDirection,
    ) -> Self {
        Self::new(Work::SwitchFlow, doc, catalog, config, cache, flow)
    }

    fn new(
        work: Work,
        doc: &GraphDoc,
        catalog: &PortCatalog,
        config: &EditorConfig,
        cache: &GeometryCache,
        flow: FlowDirection,
    ) -> Self {
        Self {
            work,
            flow,
            base: doc.stamp(),
            doc: doc.clone(),
            catalog: catalog.clone(),
            config: config.clone(),
            cache: cache.empty_like(),
        }
    }

    /// Plans the new places, applies them to the copy of the document and builds its
    /// geometry, sized for the flow direction of the job. Takes as long as [`arrange`] and
    /// building the geometry from scratch; run it on a worker thread.
    pub fn run(self) -> Result<PreparedLayout, EditError> {
        let Self {
            work,
            flow,
            base,
            mut doc,
            catalog,
            config,
            mut cache,
        } = self;
        let entry = match work {
            Work::Arrange => arrange(&doc, &catalog, &config, &cache, flow)?,
            Work::SwitchFlow => switch_flow(&doc, &catalog, &config, &cache, flow),
        };
        if let Some(entry) = &entry {
            doc.apply(&entry.edit)?;
            fit_metrics(&mut cache, &config.metrics, doc.flow());
            cache.sync(&doc, &catalog);
        }
        Ok(PreparedLayout {
            base,
            entry,
            doc,
            cache,
        })
    }
}

/// The result of a [`LayoutJob`]: the arranged document with its geometry and the step for
/// the history.
#[derive(Debug, Clone)]
pub struct PreparedLayout {
    base: DocStamp,
    entry: Option<RecordedEdit>,
    doc: GraphDoc,
    cache: GeometryCache,
}

impl PreparedLayout {
    /// Whether every node was in its place already.
    pub fn changes_nothing(&self) -> bool {
        self.entry.is_none()
    }

    /// Puts the arranged document and its geometry in place of `doc` and `cache`. `None`,
    /// and nothing changes, if nothing moved, if `doc` is another document than the one
    /// the job was made from (also one at the same revision), or if `doc` changed after
    /// the job was made: then make a new job.
    pub fn install(self, doc: &mut GraphDoc, cache: &mut GeometryCache) -> Option<Installed> {
        let step = self.entry?;
        if doc.stamp() != self.base {
            return None;
        }
        let doc = std::mem::replace(doc, self.doc);
        let cache = std::mem::replace(cache, self.cache);
        Some(Installed {
            step,
            replaced: Replaced {
                _doc: doc,
                _cache: cache,
            },
        })
    }
}

/// What [`PreparedLayout::install`] did.
#[derive(Debug)]
pub struct Installed {
    /// The step to record in the history with [`History::record`], not `commit`: it is
    /// applied already.
    ///
    /// [`History::record`]: easylabs_graph_model::History::record
    pub step: RecordedEdit,
    /// The document and the geometry that were replaced.
    pub replaced: Replaced,
}

/// A replaced document with its geometry. Freeing it takes time in proportion to the graph
/// (some milliseconds for 20000 nodes); a host that keeps its frames free drops it on a
/// worker thread, for example by moving it into the closure of its next task.
#[derive(Debug)]
pub struct Replaced {
    /// Kept only to be freed where the host chooses.
    _doc: GraphDoc,
    /// Kept only to be freed where the host chooses.
    _cache: GeometryCache,
}
