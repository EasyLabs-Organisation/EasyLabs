//! A mixture of experts in the area Design: the inspector says how far the settings of the
//! router and of the weights go and warns about a router that does not learn, and the
//! template with a router opens on the real core, is drawn whole and checks without a
//! problem.
//!
//! The worker of the last test is the program of this build; `cargo test --workspace` builds
//! it.

mod common;
mod design_support;

use common::real::live_core;
use common::{FixedFolder, harness_with, home, project_folder, save_settings, scratch_folder};
use design_support::{MAIN, Setup, design, graph, node, passed};
use easylabs_api::{BlockKind, BlockSpec, InputSpec, OutputSpec, ParamKind, ParamSpec};
use easylabs_gui::{App, Areas, CoreGraphStore, DesignArea, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::{ParamValue, SafetyProfile};
use easylabs_workbench::{BlockInfo, NewProject, TaskContext};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// How long the real worker may take; only a bound for a test that fails, never a reason to
/// pass.
const WORKER_PATIENCE: Duration = Duration::from_secs(300);

fn router_block() -> BlockInfo {
    let number = |name: &str| ParamSpec::required(name, ParamKind::Int, "A number of experts.");
    passed(BlockSpec {
        params: vec![
            number("experts"),
            number("top_k"),
            ParamSpec::optional(
                "renormalize",
                ParamKind::Bool,
                ParamValue::Bool(true),
                "Whether the weights add up to 1.",
            )
            .advanced(),
        ],
        inputs: vec![InputSpec::wired("x", "Features.")],
        outputs: vec![OutputSpec::new("out", "One weight per expert.")],
        ..BlockSpec::native(
            "std.moe_router",
            BlockKind::Layer,
            "Router",
            "Weighs experts.",
        )
    })
}

fn scale_block() -> BlockInfo {
    passed(BlockSpec {
        params: vec![ParamSpec::required(
            "expert",
            ParamKind::Int,
            "Which expert.",
        )],
        inputs: vec![
            InputSpec::wired("x", "The output of an expert."),
            InputSpec::wired("weights", "The weights of the router."),
        ],
        outputs: vec![OutputSpec::new("out", "The weighted output.")],
        ..BlockSpec::native(
            "std.moe_scale",
            BlockKind::Layer,
            "Weight",
            "Weighs an expert.",
        )
    })
}

/// Whether the window shows the text `key` with `args`.
fn shows(harness: &Harness<'_, App>, key: &str, args: &[(&str, &str)]) -> bool {
    let text = harness.state().texts().format(key, args);
    harness.query_all_by_label_contains(&text).next().is_some()
}

/// Types `top_k` over the value of the node chosen, which has one digit now. The field is called
/// by a word of the language of the window.
fn set_top_k(harness: &mut Harness<'_, App>, top_k: &str) {
    let title = harness.state().texts().text("design.param.top_k");
    harness
        .get_by_role_and_label(Role::TextInput, &title)
        .focus();
    harness.run();
    for key in [Key::End, Key::Backspace] {
        common::press(harness, Modifiers::NONE, key);
    }
    harness
        .get_by_role_and_label(Role::TextInput, &title)
        .type_text(top_k);
    harness.run();
    common::press(harness, Modifiers::NONE, Key::Enter);
}

#[test]
fn the_inspector_says_how_the_settings_of_a_mixture_are_meant() {
    for language in [Language::En, Language::De] {
        let mixture = graph(
            "model",
            vec![
                node("input_1", "std.input", &[], &[]),
                node(
                    "gate",
                    "std.moe_router",
                    &[("x", "input_1", "y")],
                    &[
                        ("experts", ParamValue::Int(4)),
                        ("top_k", ParamValue::Int(2)),
                    ],
                ),
                node(
                    "first",
                    "std.moe_scale",
                    &[("x", "input_1", "y"), ("weights", "gate", "out")],
                    &[("expert", ParamValue::Int(1))],
                ),
                node(
                    "loose",
                    "std.moe_scale",
                    &[("x", "input_1", "y")],
                    &[("expert", ParamValue::Int(1))],
                ),
            ],
        );
        let setup = Setup::new(mixture)
            .settings(move |settings| settings.language = Some(language))
            .core(|core| core.block(router_block()).block(scale_block()));
        let mut design = design("design-router", setup);

        design.click_node("gate");
        let warning = "design_hint.router_not_learning";
        assert!(!shows(&design.harness, warning, &[]), "{language:?}");
        set_top_k(&mut design.harness, "1");
        assert!(shows(&design.harness, warning, &[]), "{language:?}");
        design.focus_canvas("model");
        design.press(Modifiers::CTRL, Key::Z);
        assert!(!shows(&design.harness, warning, &[]), "{language:?}");

        let of_router = [("experts", "4"), ("router", "gate")];
        design.click_node("first");
        let counted = "design_hint.scale_expert_of";
        assert!(shows(&design.harness, counted, &of_router), "{language:?}");
        design.click_node("loose");
        assert!(!shows(&design.harness, counted, &of_router), "{language:?}");
        assert!(shows(&design.harness, "design_hint.scale_expert", &[]));
        // Any other block has no such line.
        design.click_node("input_1");
        assert!(!shows(&design.harness, "design_hint.scale_expert", &[]));
    }
}

/// Whether the canvas shows the node `id`.
fn drawn(harness: &Harness<'_, App>, id: &str) -> bool {
    let prefix = format!("{id} ");
    harness
        .root()
        .query_all_by(|node| {
            node.role() == Role::Group
                && node.label().is_some_and(|label| label.starts_with(&prefix))
        })
        .next()
        .is_some()
}

#[test]
fn the_template_with_a_router_opens_in_design_and_checks_without_a_problem() {
    let scratch = scratch_folder("design-moe-experts");
    save_settings(&scratch, |_| {});
    let core = live_core(&scratch);
    let folder = project_folder(&scratch);
    let request = NewProject {
        template: "moe-experts".to_owned(),
        folder: folder.clone(),
        name: "Lab".to_owned(),
        profile: SafetyProfile::Learning,
        language: Language::En,
    };
    let project = core
        .create_project(&request, &TaskContext::detached())
        .unwrap();
    let read = core.load_graph(&project, MAIN).unwrap();
    let count = |block: &str, prefix: &str| {
        read.nodes
            .iter()
            .filter(|node| node.block.as_str() == block && node.id.as_str().starts_with(prefix))
            .count()
    };
    assert_eq!(count("std.moe_router", ""), 1);
    assert_eq!(count("std.ffn", "expert"), 4);
    assert_eq!(count("std.moe_scale", ""), 4);
    // Three additions put the four experts together; the two others go around the parts.
    assert_eq!(count("std.add", "sum") + count("std.add", "experts"), 3);
    assert_eq!(count("std.add", "res"), 2);

    let store = Arc::new(CoreGraphStore::new(Arc::clone(&core)));
    let areas = Areas::standard().with(Box::new(DesignArea::with_store(store)));
    let services = Services::new(Arc::clone(&core), home(&scratch))
        .with_files(Arc::new(FixedFolder(folder)))
        .with_fonts(Arc::new(NoFonts));
    let mut harness = harness_with(services, areas, egui::vec2(1400.0, 1600.0));
    common::open_project(&mut harness);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num2);
    let started = Instant::now();
    while harness.query_all_by_label("No problems").next().is_none() {
        assert!(
            started.elapsed() < WORKER_PATIENCE,
            "the check never passed"
        );
        std::thread::sleep(Duration::from_millis(20));
        harness.step();
    }
    common::wait_until_idle(&mut harness);
    for node in &read.nodes {
        assert!(drawn(&harness, node.id.as_str()), "{} is drawn", node.id);
    }
}
