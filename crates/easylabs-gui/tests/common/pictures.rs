//! Comparison pictures that come out the same on every computer.
//!
//! The window is drawn by the software renderer of the system (on Windows WARP, the
//! "Microsoft Basic Render Driver"), never by a graphics card: graphics cards and their
//! drivers smooth the edges of letters and round corners each a little differently, and the
//! stored pictures were drawn by the software renderer. The renderer is the shared one of
//! [`easylabs_egui_kit::testing::renderer`]: its backends and their options are fixed and not
//! read from the environment (`WGPU_BACKEND` and the like), so that a variable of one computer
//! cannot pick another way, and only one harness at a time talks to the driver. The scale is
//! the one of the harness (one pixel per point) and the fonts are the ones built into the
//! program, so neither the screen nor the fonts installed on a computer reach the pictures.

use easylabs_egui_kit::testing::{Pictures, renderer, software_renderer_exists};
use egui_kittest::{Harness, LazyRenderer, SnapshotResults};
use std::io::Write as _;

/// The renderer of every harness of these tests: made only when a picture is taken.
pub fn software_renderer() -> LazyRenderer {
    renderer()
}

/// The stored pictures of the window.
fn pictures() -> Pictures {
    Pictures::new(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"),
        env!("CARGO_TARGET_TMPDIR"),
    )
}

/// Compares what `harness` shows with the stored picture `name`. Without the software
/// renderer the pictures cannot be drawn the same way: the comparison is then not made,
/// and the error output says so, past the capture of the test harness.
pub fn compare<S>(results: &mut SnapshotResults, harness: &mut Harness<'_, S>, name: &str) {
    if !software_renderer_exists() {
        let _ = writeln!(
            std::io::stderr(),
            "NOT CHECKED: the picture {name} was not compared, this \
             computer has no software renderer to draw it with"
        );
        return;
    }
    results.add(pictures().compare(harness, name));
}
