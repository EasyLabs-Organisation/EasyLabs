//! How the area Design looks: the program without a store of graphs says honestly that
//! graphs come with the computing core, every control is named, the area rests without
//! input, foreign names show without hidden characters, and pictures of the main states in
//! light and dark.

mod common;
mod design_support;

use common::{
    WIDE, create_project, fake_core, harness, open_project, press, reach_the_menu, save_settings,
    scratch_folder, services,
};
use design_support::{Design, Setup, design, graph, linear_block, node, passed};
use easylabs_api::{BlockKind, BlockSpec, PlanError, Source};
use easylabs_egui_kit::testing::{assert_idle, assert_named, region_rect};
use easylabs_egui_kit::theme_of;
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, NodeId, ParamValue, PortRef};
use easylabs_workbench::{
    AppSettings, Area, Arrangement, BlockTexts, CoreFailure, DockLayout, GraphCheck, LocalizedText,
    Navigation, PaneKind, SplitDir, ThemeChoice,
};
use egui::accesskit::Role;
use egui::{Color32, Key, Modifiers, Rect, Shape, TextStyle, Vec2, vec2};
use egui_kittest::SnapshotResults;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::Duration;

fn chain() -> easylabs_ir::Graph {
    graph(
        "model",
        vec![
            node("input_1", "std.input", &[], &[]),
            node(
                "lin_1",
                "std.linear",
                &[("x", "input_1", "y")],
                &[("dim", ParamValue::Int(16))],
            ),
            node(
                "lin_2",
                "std.linear",
                &[("x", "lin_1", "y")],
                &[("dim", ParamValue::Int(2))],
            ),
        ],
    )
}

#[test]
fn without_a_store_the_area_says_that_graphs_come_with_the_core() {
    let scratch = scratch_folder("design-unavailable");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    assert!(
        harness
            .query_all_by_label("Graphs cannot be opened yet")
            .next()
            .is_some(),
        "the honest state is shown"
    );
    assert_named(&harness);
    harness
        .get_by_role_and_label(Role::Button, "Go to the lessons")
        .click();
    harness.run();
    assert_eq!(harness.state().state().area, Area::Start);
}

#[test]
fn a_node_has_the_title_its_block_has_in_the_language_of_the_window() {
    let mut embedding = linear_block();
    embedding.spec.id = BlockId::new("std.embedding");
    embedding.spec.title = "Embedding".to_owned();
    embedding.texts = Some(BlockTexts {
        title: LocalizedText {
            en: "Embedding".to_owned(),
            de: "Einbettung".to_owned(),
        },
        ..BlockTexts::default()
    });
    let model = graph(
        "model",
        vec![node(
            "embed",
            "std.embedding",
            &[],
            &[("dim", ParamValue::Int(4))],
        )],
    );
    let setup = Setup::new(model).core(|core| core.block(embedding));
    let mut design = design("design-titles", setup);
    let (english, german) = ("embed – Embedding", "embed – Einbettung");
    assert!(design.shown(english), "{:#?}", design.labels());
    assert!(!design.shown(german));

    // Another language changes the open graph as well as the list of blocks beside it.
    design.click(Role::Button, "View");
    design.click(Role::Button, "Deutsch");
    assert!(design.shown(german), "{:#?}", design.labels());
    assert!(!design.shown(english));
}

/// Several blocks of one kind have the same title. In the expert arrangement each says behind it
/// what its node is called in the graph; else only the chosen one does.
#[test]
fn blocks_of_one_kind_say_the_names_of_their_nodes() {
    for (arrangement, always) in [(Arrangement::Simple, false), (Arrangement::Expert, true)] {
        let setup = Setup::new(chain())
            .settings(move |settings| settings.workspace.arrangement = arrangement);
        let mut design = design("design-node-names", setup);
        let says = |design: &Design, name: &str| {
            let place = design.place(name).expect("the node is in sight");
            let mut shapes = design.harness.output().shapes.iter();
            shapes.any(|clipped| match &clipped.shape {
                Shape::Text(text) => {
                    let at = text.visual_bounding_rect().center();
                    text.galley.text() == name && place.contains(at)
                }
                _ => false,
            })
        };
        assert_eq!(says(&design, "lin_1"), always, "{arrangement:?}");
        assert_eq!(says(&design, "lin_2"), always, "{arrangement:?}");
        design.click_node("lin_2");
        assert!(says(&design, "lin_2"), "{arrangement:?}: it is chosen");
        assert_eq!(says(&design, "lin_1"), always, "{arrangement:?}");
        assert!(!says(&design, "input_1"), "there is only one input");
    }
}

/// In the window as it opens the first time, with the areas in the bar on the left, the title of
/// every block that comes with EasyLabs and the few words on what it is for stand on one line each.
#[test]
fn the_words_on_every_block_fit_the_list() {
    for language in [Language::En, Language::De] {
        let known = match language {
            Language::En => include_str!("../../easylabs-std/texts/blocks.en.json"),
            Language::De => include_str!("../../easylabs-std/texts/blocks.de.json"),
        };
        let known: serde_json::Value = serde_json::from_str(known).unwrap();
        let layers: Vec<(&str, &str)> = known["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|block| block["kind"] == "layer")
            .filter_map(|block| Some((block["id"].as_str()?, block["title"].as_str()?)))
            .collect();
        assert!(layers.len() >= 18, "{layers:?}");
        let layer = |(id, title): &(&str, &str)| {
            passed(BlockSpec::native(id, BlockKind::Layer, title, "A layer."))
        };
        let setup = Setup::new(chain())
            .blocks(layers.iter().map(layer).collect())
            .size(vec2(1280.0, 800.0))
            .settings(move |settings| {
                settings.language = Some(language);
                settings.workspace.navigation = Navigation::default();
            });
        let design = design("design-block-words", setup);
        let ctx = &design.harness.ctx;
        let texts = design.harness.state().texts();
        let inset = 2.0 * theme_of(ctx).metrics().gap_xs;
        let fits = |words: &str, style: TextStyle, room: f32| {
            let font = style.resolve(&ctx.global_style());
            let laid_out =
                ctx.fonts_mut(|fonts| fonts.layout_no_wrap(words.to_owned(), font, Color32::WHITE));
            let needed = laid_out.size().x;
            assert!(needed <= room, "“{words}” needs {needed} of {room}");
        };
        for (id, title) in &layers {
            let name = texts.format("design.blocks.insert", &[("block", title)]);
            let row = design.harness.get_by_role_and_label(Role::Button, &name);
            let room = row.rect().width() - inset;
            fits(title, TextStyle::Body, room);
            let words = id.trim_start_matches("std.");
            let words = texts.text(&format!("design.block_line.{words}"));
            fits(&words, TextStyle::Small, room);
        }
    }
}

/// A block of somebody's own may have any title. One that is longer than the list is wide goes on
/// in a second line, and the row grows with it.
#[test]
fn a_long_title_goes_on_in_a_second_line_of_the_list() {
    const LONG: &str = "A layer with a title nobody could make any shorter";
    let block = BlockSpec::native("std.long", BlockKind::Layer, LONG, "It is long.");
    let setup = Setup::new(chain()).core(move |core| core.block(passed(block)));
    let design = design("design-blocks-long", setup);
    let found = drawn(&design, LONG);
    assert!(!found.is_empty(), "{:#?}", design.labels());
    assert!(found.iter().all(|(_, cut)| !cut), "{found:?}");
    let row = |title: &str| {
        let name = format!("Insert {title}");
        let row = design.harness.get_by_role_and_label(Role::Button, &name);
        row.rect()
    };
    let (long, short) = (row(LONG), row("Linear"));
    assert!(long.height() > short.height(), "{long:?} {short:?}");
    let [title] = places(&design, LONG)[..] else {
        panic!("the title stands in the list once: {:#?}", design.labels());
    };
    assert!(long.contains_rect(title), "{title:?} in {long:?}");
}

/// The inspector says all of what a block does, and offers no more where nothing more comes.
#[test]
fn the_inspector_says_all_of_what_a_block_does() {
    const ALL: &str = "Decides for every position which of the experts work on it and how much \
                       each of them counts, and turns that into weights that add up to 1, one for \
                       every expert, for the blocks behind it.";
    let mut layer = linear_block();
    layer.spec.id = BlockId::new("std.wordy");
    layer.spec.summary = ALL.to_owned();
    layer.texts = None;
    let model = graph("model", vec![node("wordy", "std.wordy", &[], &[])]);
    let setup = Setup::new(model).core(move |core| core.block(layer));
    let mut design = design("design-inspector-words", setup);
    design.click_node("wordy");
    let found = drawn(&design, ALL);
    assert!(!found.is_empty(), "{:#?}", design.labels());
    assert!(found.iter().all(|(_, cut)| !cut), "{found:?}");
    assert!(!design.shown("More"), "{:#?}", design.labels());
}

#[test]
fn every_control_is_named_and_the_area_rests() {
    for theme in [
        ThemeChoice::Dark,
        ThemeChoice::Light,
        ThemeChoice::HighContrast,
    ] {
        // The clock stands still, so that the automatic check comes when the test says and
        // the area is seen resting both before it and after it.
        let mut design = design(
            "design-named",
            Setup::new(chain())
                .still_clock()
                .settings(move |settings| settings.appearance.theme = theme),
        );
        assert_named(&design.harness);
        assert_idle(&mut design.harness);
        design.quiet_moment_passes();
        assert!(design.shown("No output yet"), "the automatic check ran");
        assert_named(&design.harness);
        assert_idle(&mut design.harness);
        design.click_node("lin_1");
        assert_named(&design.harness);
        assert_idle(&mut design.harness);
    }
    let mut design = design(
        "design-named-empty",
        Setup::new(graph("model", Vec::new())).still_clock(),
    );
    assert_named(&design.harness);
    assert_idle(&mut design.harness);
    design.quiet_moment_passes();
    assert!(design.shown("No output yet"), "the automatic check ran");
    assert_named(&design.harness);
    assert_idle(&mut design.harness);
}

/// The rarer tools stand in a menu, each with its name. They work on the flat canvas alone: in
/// space the menu does not open.
#[test]
fn the_rarer_tools_stand_with_their_names_in_a_menu() {
    let mut design = design("design-more-tools", Setup::new(chain()).still_clock());
    let more = |design: &Design| {
        let button = design
            .harness
            .get_by_role_and_label(Role::Button, "More tools");
        !button.accesskit_node().is_disabled()
    };
    assert!(more(&design) && !design.shown("Arrange"));
    design.click(Role::Button, "More tools");
    assert_named(&design.harness);
    for name in ["Arrange", "Left to right", "Top to bottom", "Group"] {
        assert!(design.shown(name), "{name}: {:#?}", design.labels());
    }
    assert!(design.shown_containing("Show at full size (now "));
    design.press(Modifiers::NONE, Key::Escape);
    assert!(!design.shown("Arrange"), "{:#?}", design.labels());

    design.click(Role::Button, "More tools");
    design.click(Role::Button, "Top to bottom");
    assert!(design.unsaved(), "the graph is arranged the other way");
    assert!(!design.shown("Arrange"), "a choice closes the menu");
    design.click(Role::Button, "3D view: look at the graph in space");
    assert!(!more(&design));
}

/// Escape in the menu of the rarer tools gives its button the keyboard back: whoever works
/// with the keyboard goes on where they opened it.
#[test]
fn escape_in_the_menu_of_the_rarer_tools_gives_its_button_the_keyboard() {
    let mut design = design(
        "design-more-tools-escape",
        Setup::new(chain()).still_clock(),
    );
    let focused = |design: &Design, label: &str| {
        design
            .harness
            .query_by_role_and_label(Role::Button, label)
            .is_some_and(|button| button.is_focused())
    };
    design
        .harness
        .get_by_role_and_label(Role::Button, "More tools")
        .focus();
    design.harness.run();
    design.press(Modifiers::NONE, Key::Enter);
    design.press(Modifiers::NONE, Key::ArrowDown);
    assert!(focused(&design, "Arrange"), "the first line of the menu");
    design.press(Modifiers::NONE, Key::Escape);
    assert!(!design.shown("Arrange"), "the menu is closed");
    assert!(focused(&design, "More tools"));
}

/// Large text in a small window: the choice of what feeds an input goes below its name where the
/// two do not fit side by side, and stays inside the inspector.
#[test]
fn the_choice_of_a_source_stays_inside_the_inspector_with_large_text() {
    let mut design = design(
        "design-input-large-text",
        Setup::new(chain()).settings(|settings| settings.appearance.text_size_percent = 200),
    );
    // Chosen in the wide window, where the canvas surely shows the node.
    design.click_node("lin_1");
    design.harness.set_size(vec2(800.0, 600.0));
    design.harness.run();
    design.idle();
    let inspector = region_rect(&design.harness, "Inspector").expect("the inspector is shown");
    let choice = design
        .harness
        .get_by_role_and_label(Role::ComboBox, "Input x")
        .rect();
    assert!(
        choice.left() >= inspector.left() - 0.5 && choice.right() <= inspector.right() + 0.5,
        "the choice {choice:?} leaves the inspector {inspector:?}"
    );
}

/// A model that gives nothing out cannot be trained, although nothing in it is wrong: the
/// toolbar says so and does not call it done.
#[test]
fn a_model_without_an_output_is_not_called_free_of_problems() {
    let mut complete = chain();
    complete.outputs = vec![PortRef {
        node: NodeId::new("lin_2"),
        port: "y".to_owned(),
    }];
    for (name, graph, said, not_said) in [
        ("design-no-output", chain(), "No output yet", "No problems"),
        ("design-output", complete, "No problems", "No output yet"),
    ] {
        let mut design = design(name, Setup::new(graph).still_clock());
        design.quiet_moment_passes();
        assert!(design.shown(said), "{name}: {:#?}", design.labels());
        assert!(!design.shown(not_said), "{name}: {:#?}", design.labels());
    }
}

/// A graph whose layer gets no data, and a core that finds that.
fn without_data() -> Setup {
    let nodes = vec![
        node("input_1", "std.input", &[], &[]),
        node("lin_1", "std.linear", &[], &[]),
    ];
    Setup::new(graph("model", nodes))
        .still_clock()
        .core(|core| {
            core.check_rule(|graph| {
                let mut check = GraphCheck::default();
                for node in &graph.nodes {
                    if node.block.as_str() == "std.linear" && !node.inputs.contains_key("x") {
                        check
                            .problems
                            .push(CoreFailure::from(PlanError::MissingInput {
                                node: node.id.clone(),
                                block: node.block.as_str().to_owned(),
                                input: "x".to_owned(),
                            }));
                    }
                }
                check
            })
        })
}

/// The tip on the canvas names the step of the main button above it. There is none while
/// something is wrong: that comes first.
#[test]
fn the_tip_on_the_canvas_fits_the_main_button() {
    const TIP: &str = "Almost done: click “Connect the output” above.";
    let mut open = design("design-tip-output", Setup::new(chain()).still_clock());
    open.quiet_moment_passes();
    assert!(open.shown("Connect the output"), "{:#?}", open.labels());
    assert!(open.shown(TIP), "{:#?}", open.labels());

    let mut broken = design("design-tip-problem", without_data());
    broken.press(Modifiers::NONE, Key::F7);
    let shown = broken.shown("Connect to “Input”");
    assert!(shown, "{:#?}", broken.labels());
    assert!(!broken.shown(TIP), "{:#?}", broken.labels());
}

/// Characters that change the direction of text or hide in it.
const HIDDEN: [char; 4] = ['\u{202E}', '\u{200B}', '\u{2066}', '\u{0007}'];

#[test]
fn foreign_names_show_without_hidden_characters() {
    let tricky = BlockSpec {
        ..BlockSpec::native(
            "own.tricky",
            BlockKind::Layer,
            "Tri\u{202E}cky\u{200B} layer\u{0007}",
            "A summary with \u{2066}hidden\u{2069} marks.",
        )
    };
    let setup = Setup::new(graph(
        "model\u{202E}lmth",
        vec![node(
            "lin_1",
            "std.linear",
            &[],
            &[("dim", ParamValue::Int(4))],
        )],
    ))
    .core(move |core| core.block(passed(tricky)));
    let mut design = design("design-hidden", setup);
    design.click_node("lin_1");
    let bad: Vec<String> = design
        .labels()
        .into_iter()
        .filter(|label| label.contains(HIDDEN))
        .collect();
    assert!(bad.is_empty(), "hidden characters are shown: {bad:#?}");
    assert!(design.shown_containing("Tricky"), "{:#?}", design.labels());
}

#[test]
fn the_search_for_nodes_stays_inside_a_narrow_canvas() {
    let layout = DockLayout::Split {
        dir: SplitDir::Horizontal,
        children: vec![
            (DockLayout::Pane(PaneKind::Graph), 1.0),
            (DockLayout::Pane(PaneKind::Inspector), 3.0),
        ],
    };
    let setup = Setup::new(chain())
        .size(vec2(1024.0, 720.0))
        .settings(move |settings| {
            settings.workspace.arrangement = Arrangement::Expert;
            settings.layouts.set_expert(Area::Design, layout).unwrap();
        });
    let mut design = design("design-find-narrow", setup);
    design.focus_canvas("model");
    design.press(common::CTRL, Key::F);
    let pane = region_rect(&design.harness, "Graph").unwrap();
    for (role, label) in [
        (Role::TextInput, "Search in the graph"),
        (Role::Button, "Next match"),
        (Role::Button, "Close"),
    ] {
        let place = design.harness.get_by_role_and_label(role, label).rect();
        assert!(
            pane.contains_rect(place),
            "{label} at {place:?} in {pane:?}"
        );
    }
}

/// Who came to the search with a key leaves it with one, and goes on in the graph.
#[test]
fn escape_closes_the_search_for_a_node_and_gives_the_keyboard_to_the_graph() {
    let mut design = design("design-find-escape", Setup::new(chain()));
    design.focus_canvas("model");
    design.press(common::CTRL, Key::F);
    let field = |design: &Design| {
        let found = design
            .harness
            .query_by_role_and_label(Role::TextInput, "Search in the graph");
        found.map(|field| field.is_focused())
    };
    assert_eq!(field(&design), Some(true), "the search has the keyboard");
    design.press(Modifiers::NONE, Key::Escape);
    assert_eq!(field(&design), None, "Escape closes the search");
    let canvas = easylabs_graph_view::canvas_id("model");
    let on_canvas = design.harness.ctx.memory(|memory| memory.has_focus(canvas));
    assert!(on_canvas, "the graph has the keyboard again");
}

/// Escape belongs to the field a person types in, also with a window open beside it.
#[test]
fn escape_in_a_field_of_the_graph_leaves_the_window_beside_it_open() {
    let mut design = design("design-find-beside", Setup::new(chain()));
    design.press(common::CTRL, Key::T);
    design.focus_canvas("model");
    design.press(common::CTRL, Key::F);
    let shown = |design: &Design, role: Role, label: &str| {
        let found = design.harness.query_by_role_and_label(role, label);
        found.is_some()
    };
    assert!(shown(&design, Role::TextInput, "Search in the graph"));
    design.press(Modifiers::NONE, Key::Escape);
    assert!(
        !shown(&design, Role::TextInput, "Search in the graph"),
        "Escape closes the search"
    );
    assert!(
        shown(&design, Role::Window, "Try it"),
        "“Try it” stays open"
    );
}

/// The places of the lines of text that say `text`.
fn places(design: &Design, text: &str) -> Vec<Rect> {
    design
        .harness
        .root()
        .query_all_by(|node| node.value().as_deref() == Some(text))
        .map(|node| node.rect())
        .collect()
}

/// In the list of blocks the name of a block matters more than the tag of a formula: a narrow
/// list has no tags, and none ever lies over a name. The description of a row names the source
/// in either case, also that of a built-in block, which has no tag.
#[test]
fn in_a_narrow_list_the_names_of_the_blocks_win_over_their_tags() {
    let mut widths = Vec::new();
    for (name, share, tagged) in [
        ("design-blocks-narrow", 0.85, false),
        ("design-blocks-wide", 4.0, true),
    ] {
        let layout = DockLayout::Split {
            dir: SplitDir::Horizontal,
            children: vec![
                (DockLayout::Pane(PaneKind::BlockSearch), share),
                (DockLayout::Pane(PaneKind::Graph), 4.0),
            ],
        };
        let mut long = BlockSpec::native(
            "std.shared",
            BlockKind::Layer,
            "Shared embedding",
            "Reads one table twice.",
        );
        long.source = Source::Formula("x".to_owned());
        let setup = Setup::new(chain())
            .size(vec2(1000.0, 720.0))
            .settings(move |settings| {
                settings.workspace.arrangement = Arrangement::Expert;
                settings.layouts.set_expert(Area::Design, layout).unwrap();
            })
            .core(move |core| core.block(passed(long)));
        let design = design(name, setup);
        let tags = places(&design, "FORMULA");
        assert_eq!(!tags.is_empty(), tagged, "{name}: tags at {tags:?}");
        assert!(places(&design, "BUILT IN").is_empty(), "{name}: no tag");
        for (title, source) in [
            ("Input", "Source: built in"),
            ("Linear", "Source: built in"),
            ("Shared embedding", "Source: formula"),
        ] {
            let found = places(&design, title);
            let [at] = found[..] else {
                panic!("{name}: {title} stands in the list once: {found:?}");
            };
            assert!(
                !tags.iter().any(|tag| tag.intersects(at)),
                "{name}: a tag lies over {title} at {at:?}: {tags:?}"
            );
            if title == "Shared embedding" {
                widths.push(at.width());
            }
            let insert = format!("Insert {title}");
            let row = design.harness.get_by_role_and_label(Role::Button, &insert);
            let about = row.accesskit_node().description().unwrap_or_default();
            assert!(about.ends_with(source), "{name}: {about}");
        }
    }
    assert!(
        (widths[0] - widths[1]).abs() < 0.5,
        "the longest name is whole in the narrow list too: {widths:?}"
    );
}

/// The texts drawn with `part` in them, and whether their end was cut off.
fn drawn(design: &Design, part: &str) -> Vec<(String, bool)> {
    design
        .harness
        .output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text().contains(part) => {
                Some((text.galley.text().to_owned(), text.galley.elided))
            }
            _ => None,
        })
        .collect()
}

/// The column of the blocks is the narrowest of the area. In a window of common size it holds
/// its words in both languages: what the search field asks for, and the names of the blocks.
#[test]
fn the_list_of_blocks_cuts_no_words_in_a_window_of_common_size() {
    for (language, search, title) in [
        (Language::En, "Search blocks", "Shared output head"),
        (Language::De, "Bausteine suchen", "Experten-Gewicht"),
    ] {
        let block = BlockSpec::native(
            "std.named",
            BlockKind::Layer,
            title,
            "Reads one table twice.",
        );
        let setup = Setup::new(chain())
            .size(vec2(1180.0, 740.0))
            .settings(move |settings| settings.language = Some(language))
            .core(move |core| core.block(passed(block)));
        let design = design("design-blocks-words", setup);
        for words in [search, title] {
            let found = drawn(&design, words);
            assert!(!found.is_empty(), "{words}: {:#?}", design.labels());
            assert!(found.iter().all(|(_, cut)| !cut), "{words}: {found:?}");
        }
    }
}

/// The pictures show what the window holds, not how fast the computer is: a graph is
/// checked a quiet moment after it opened, and that moment comes from the clock of the
/// window, which a test moves itself. Real time that passes changes nothing.
#[test]
fn the_state_of_a_picture_does_not_depend_on_the_time_that_passes() {
    let mut empty = design(
        "design-time",
        Setup::new(graph("model", Vec::new())).folder(NOWHERE),
    );
    assert!(empty.shown("Not checked yet"), "{:#?}", empty.labels());
    // Longer than the quiet moment after an edit, in real time.
    std::thread::sleep(Duration::from_millis(
        3 * easylabs_workbench::DEFAULT_QUIET_MS,
    ));
    empty.harness.run();
    empty.idle();
    assert!(
        empty.shown("Not checked yet"),
        "real time started a check: {:#?}",
        empty.labels()
    );
    // The clock of the window, moved by the test, does.
    empty.clock.advance(easylabs_workbench::DEFAULT_QUIET_MS);
    empty.harness.run();
    empty.idle();
    assert!(empty.shown("No output yet"), "{:#?}", empty.labels());
}

/// A folder that is nowhere, the same on every computer, so that the pictures are too. It is
/// written with `/`, which every system reads as the end of a folder name.
const NOWHERE: &str = "Q:/nowhere/demo";

/// Takes the picture `name` without the pointer in it.
fn snap(results: &mut SnapshotResults, design: &mut Design, name: String) {
    design.harness.remove_cursor();
    design.harness.run();
    common::pictures::compare(results, &mut design.harness, &name);
}

#[test]
fn pictures_of_the_main_states_in_light_dark_and_german() {
    let mut results = SnapshotResults::new();
    for (theme, language, name) in [
        (ThemeChoice::Dark, Language::En, "dark"),
        (ThemeChoice::Light, Language::En, "light"),
        (ThemeChoice::Light, Language::De, "de"),
    ] {
        let look = move |settings: &mut AppSettings| {
            settings.appearance.theme = theme;
            settings.language = Some(language);
        };
        let mut empty = design(
            "design-pictures-empty",
            Setup::new(graph("model", Vec::new()))
                .folder(NOWHERE)
                .still_clock()
                .settings(look),
        );
        snap(&mut results, &mut empty, format!("design_empty_{name}"));

        let mut chained = design(
            "design-pictures-graph",
            Setup::new(chain())
                .folder(NOWHERE)
                .still_clock()
                .settings(look),
        );
        chained.press(Modifiers::NONE, Key::F7);
        chained.click_node("lin_1");
        snap(&mut results, &mut chained, format!("design_graph_{name}"));

        let mut problems = design(
            "design-pictures-problems",
            without_data().folder(NOWHERE).settings(look),
        );
        problems.press(Modifiers::NONE, Key::F7);
        problems.click_node("lin_1");
        assert!(
            !problems.shown_containing("form.param."),
            "every message of the form has its text: {:#?}",
            problems.labels()
        );
        snap(
            &mut results,
            &mut problems,
            format!("design_problems_{name}"),
        );
    }
}

/// The question before the files of a variant are deleted.
#[test]
fn pictures_of_the_question_before_a_variant_is_deleted() {
    let mut results = SnapshotResults::new();
    for (language, name, source, make, discard, question) in [
        (
            Language::En,
            "light",
            "Source, formula",
            "Make a variant",
            "Discard the variant",
            "Its files are deleted with everything you changed in it.",
        ),
        (
            Language::De,
            "de",
            "Quelle, Formel",
            "Variante anlegen",
            "Variante verwerfen",
            "Die Variante my.linear_variant_1 wirklich verwerfen?",
        ),
    ] {
        let mut own = linear_block();
        own.spec.id = BlockId::new("my.linear");
        own.spec.source = Source::Formula("x * 2".to_owned());
        own.file = Some(std::path::PathBuf::from("blocks/my.linear.formula"));
        let setup = Setup::new(graph("model", vec![node("lin_1", "my.linear", &[], &[])]))
            .on_core()
            .folder(NOWHERE)
            .still_clock()
            .settings(move |settings| {
                settings.appearance.theme = ThemeChoice::Light;
                settings.language = Some(language);
            })
            .core(|core| core.block(own));
        let mut design = design("design-pictures-discard", setup);
        design.click_node("lin_1");
        design.click(Role::Button, source);
        design.click(Role::Button, make);
        design.click(Role::Button, discard);
        assert!(design.shown_containing(question), "{:#?}", design.labels());
        snap(&mut results, &mut design, format!("design_discard_{name}"));
    }
}

/// The sizes of window and text the menu of the canvas is looked at in.
const MENU_SIZES: [(Vec2, u16); 5] = [
    (vec2(800.0, 600.0), 100),
    (vec2(800.0, 600.0), 200),
    (vec2(640.0, 480.0), 100),
    (vec2(640.0, 480.0), 200),
    (vec2(480.0, 640.0), 200),
];

#[test]
fn every_tool_of_the_menu_of_the_canvas_can_be_reached() {
    let mut found = Vec::new();
    for language in [Language::En, Language::De] {
        for (size, percent) in MENU_SIZES {
            let setup = Setup::new(chain()).settings(move |all| {
                all.language = Some(language);
                all.appearance.text_size_percent = percent;
            });
            let mut design = design("design-menu-sizes", setup);
            design.harness.set_size(size);
            design.idle();
            // In a narrow window the panes are tabs, and the canvas is the one in front.
            let more = design.harness.state().texts().text("design.toolbar.more");
            design
                .harness
                .get_by_role_and_label(Role::Button, &more)
                .focus();
            design.harness.run();
            design.press(Modifiers::NONE, Key::Enter);
            let (names, outside) = reach_the_menu(&mut design.harness, &more);
            let case = format!("{language:?} {size:?} at {percent} %");
            // The tools, and the two lines about the files of the graph, which stand in the list
            // of the graphs only where there is one.
            assert_eq!(names.len(), 7, "{case}: {names:?}");
            found.extend(outside.into_iter().map(|entry| format!("{case}: {entry}")));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
