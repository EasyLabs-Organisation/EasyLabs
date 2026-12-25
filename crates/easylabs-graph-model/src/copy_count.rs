//! Counters of copies out of the document, read by the copy check of the `testing` feature.
//! Without the feature the counting compiles to nothing.

#[cfg(feature = "testing")]
use std::cell::Cell;

#[cfg(feature = "testing")]
thread_local! {
    static GRAPHS: Cell<u64> = const { Cell::new(0) };
    static NODES: Cell<u64> = const { Cell::new(0) };
}

/// Counts one copy of a whole graph.
pub(crate) fn count_graph_copy() {
    #[cfg(feature = "testing")]
    GRAPHS.with(|count| count.set(count.get() + 1));
}

/// Counts one copy of a node out of the document.
pub(crate) fn count_node_copy() {
    #[cfg(feature = "testing")]
    NODES.with(|count| count.set(count.get() + 1));
}

/// Copies of whole graphs on this thread so far.
#[cfg(feature = "testing")]
pub(crate) fn graphs() -> u64 {
    GRAPHS.with(Cell::get)
}

/// Copies of nodes out of the document on this thread so far.
#[cfg(feature = "testing")]
pub(crate) fn nodes() -> u64 {
    NODES.with(Cell::get)
}
