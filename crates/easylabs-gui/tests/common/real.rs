//! The real core with the real worker, for the tests that go the whole way.

use super::{CTRL, home, press, wait_until_idle};
use easylabs_core::{CoreConfig, WorkerProgram};
use easylabs_gui::App;
use easylabs_ir::{Hardware, ParamValue, Recipe};
use easylabs_live::{LiveCore, TIMES};
use easylabs_workbench::Core;
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// The worker of this build.
fn worker() -> PathBuf {
    let own = std::env::current_exe().unwrap();
    let path = own
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join(format!("easylabs-worker{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.is_file(),
        "the worker {} is missing; build it first with `cargo build -p easylabs-worker` \
         (`cargo test --workspace` builds it)",
        path.display()
    );
    path
}

/// The core as the program makes it, with its settings inside `scratch`.
pub fn live_core(scratch: &Path) -> Arc<dyn Core> {
    gateway(scratch)
}

/// The path of the recipe in a project made from a template.
pub const RECIPE: &str = "recipes/default.json";

/// As few steps as a test asks for that needs a run and not what its model learns. The learning
/// rate of `recipe` has to warm up before the last of them.
pub fn few_steps(recipe: &Recipe) -> u64 {
    let warm_up = match recipe.schedule.params.get("warmup") {
        Some(ParamValue::Int(steps)) => steps.unsigned_abs(),
        _ => 0,
    };
    warm_up + 4
}

/// Types `steps` over what the field for the steps holds in the recipe on screen.
#[track_caller]
pub fn set_steps(harness: &mut Harness<'_, App>, steps: u64) {
    let field = harness.state().texts().text("train.field.steps");
    let steps = steps.to_string();
    harness
        .get_by_role_and_label(Role::TextInput, &field)
        .scroll_to_me();
    wait_until_idle(harness);
    harness
        .get_by_role_and_label(Role::TextInput, &field)
        .focus();
    wait_until_idle(harness);
    press(harness, CTRL, Key::A);
    harness
        .get_by_role_and_label(Role::TextInput, &field)
        .type_text(&steps);
    wait_until_idle(harness);
    press(harness, Modifiers::NONE, Key::Enter);
    let typed = harness
        .get_by_role_and_label(Role::TextInput, &field)
        .value();
    assert_eq!(typed, Some(steps));
}

/// [`live_core`] for a test that also prepares something with the core behind the window.
pub fn gateway(scratch: &Path) -> Arc<LiveCore> {
    Arc::new(LiveCore::new(CoreConfig {
        settings: home(scratch).root().to_path_buf(),
        hardware: Hardware { memory_mib: 8_192 },
        worker: WorkerProgram::new(worker()),
        times: TIMES,
    }))
}
