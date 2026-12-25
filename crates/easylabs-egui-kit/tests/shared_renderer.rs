//! The renderer of the testing helpers: harnesses keep their own pictures, draw what a
//! renderer of their own on the software renderer of the system draws, and may draw from many
//! threads at once.

use easylabs_egui_kit::testing::{renderer, software_setup};
use egui_kittest::Harness;
use egui_kittest::wgpu::WgpuTestRenderer;
use std::process::Command;
use std::sync::Barrier;

const SIZE: [f32; 2] = [240.0, 120.0];

/// How many harnesses start to draw at the same moment in [`harnesses_draw_at_once`].
const AT_ONCE: usize = 8;

/// How many times they do.
const ROUNDS: usize = 4;

fn words(title: String) -> impl FnMut(&mut egui::Ui) {
    move |ui| {
        ui.heading(&title);
        ui.label("0123456789 \u{e4}\u{f6}\u{fc}");
    }
}

fn harness(title: &str) -> Harness<'static> {
    Harness::builder()
        .with_size(SIZE)
        .renderer(renderer())
        .build_ui(words(title.to_owned()))
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS has no software renderer")]
fn harnesses_keep_their_own_pictures_and_draw_what_a_renderer_of_their_own_draws() {
    let mut first = harness("First");
    let mut second = harness("Second page");

    let first_before = first.render().expect("renders");
    let second_picture = second.render().expect("renders");
    let first_after = first.render().expect("renders");
    assert!(
        first_before == first_after,
        "drawing another harness on the same adapter leaves this one's picture as it was"
    );
    assert!(
        first_before != second_picture,
        "each harness draws its own content"
    );

    let mut alone = Harness::builder()
        .with_size(SIZE)
        .renderer(WgpuTestRenderer::from_setup(software_setup()))
        .build_ui(words("First".to_owned()));
    assert!(
        alone.render().expect("renders") == first_before,
        "the shared adapter draws what a renderer of its own on the same setup draws"
    );
}

/// Run by [`harnesses_draw_from_many_threads_at_once`] in a program of its own.
#[test]
#[ignore = "run in a program of its own, without the debug layer of the graphics driver"]
fn harnesses_draw_at_once() {
    for round in 0..ROUNDS {
        let start = Barrier::new(AT_ONCE);
        std::thread::scope(|scope| {
            for index in 0..AT_ONCE {
                let start = &start;
                scope.spawn(move || {
                    let mut harness = harness(&format!("Harness {round}.{index}"));
                    start.wait();
                    harness.render().expect("renders");
                    harness.render().expect("renders again");
                });
            }
        });
    }
}

/// Harnesses of parallel tests open their devices, draw and close at the same time. The debug
/// layer of the graphics driver, on in debug builds, hides most of what goes wrong then, so
/// the threads run in a program of their own without it.
#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS has no software renderer")]
fn harnesses_draw_from_many_threads_at_once() {
    let program = std::env::current_exe().expect("the test program knows its path");
    let output = Command::new(program)
        .args([
            "harnesses_draw_at_once",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("WGPU_VALIDATION", "0")
        .output()
        .expect("the test program starts again");
    assert!(
        output.status.success(),
        "{AT_ONCE} harnesses that draw at once {ROUNDS} times end with {}:\n{}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
