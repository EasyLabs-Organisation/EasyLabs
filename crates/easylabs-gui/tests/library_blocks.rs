//! The area Library, the blocks of a project: every block with its state in words, its source
//! and the place of a fault; one that works, led to where it is used; a variant made, compared
//! and discarded, by the keyboard too; a built-in block without a source greyed out with its
//! reason; a source saved in an editor taken over and checked again; and a folder from elsewhere
//! that is only read. How a new one is made is in `library_new_block.rs`.

mod blocks_support;
mod common;
mod library_support;

#[path = "../../easylabs-blocks/tests/common/by_hand.rs"]
mod by_hand;

use blocks_support::{LEAKY, Window, broken, checked, show_blocks};
use common::{
    WIDE, filled::filled_buttons, harness_with, open_project, project_folder, save_settings,
    scratch_folder, services_of,
};
use easylabs_api::{BlockKind, SourceFault};
use easylabs_egui_kit::testing::{assert_named, region_rect};
use easylabs_gui::{App, AreaContext, AreaView, Areas};
use easylabs_i18n::Language;
use easylabs_ir::{BlockId, SafetyProfile};
use easylabs_workbench::{
    AppSettings, Area, Arrangement, BlockInfo, CoreMethod, FakeCore, NewProject, PaneKind,
    TaskContext,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use library_support::{
    all_labels, calm, click, expect, expect_safe_answer, press_on, shows, wait_for, wait_for_text,
};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The window in English; `prepare` may change the core before the project is opened.
fn open(test: &str, prepare: impl FnOnce(&FakeCore, &Path)) -> Window {
    Window::open(test, "Blocks", |_| {}, prepare)
}

#[test]
fn every_block_is_listed_with_its_state_its_source_and_the_place_of_a_fault() {
    let mut window = open("library-blocks-states", |_, _| {});
    let harness = &mut window.harness;
    expect(harness, "Of this project · 2");
    expect(harness, "Leaky rectifier · checked, ready to use");
    expect(harness, "Broken · rejected");
    expect(harness, "Built in, for models · 1");
    // The heading says that they are built in, so a row there is the name alone.
    harness.get_by_role_and_label(Role::Button, "Linear");
    expect(harness, "1 of 2 own blocks usable");

    click(harness, "Leaky rectifier");
    expect(harness, LEAKY);
    expect(harness, "Checked, you can use it.");

    click(harness, "Broken");
    expect(
        harness,
        "Line 2, column 5: The bracket “(” is never closed.",
    );
    let labels = all_labels(harness);
    assert!(
        labels.iter().all(|label| !label.contains("[missing")),
        "{labels:?}"
    );
    assert_named(harness);
}

/// The simple view says what the check means for the person. What exactly it showed is one click
/// away there, and in view for experts.
#[test]
fn what_was_checked_is_behind_a_line_that_is_open_for_experts() {
    let shown = [
        "It computes what its source says.",
        "Its gradient agrees with a measured slope at 4 random points.",
    ];
    for arrangement in [Arrangement::Simple, Arrangement::Expert] {
        let expert = arrangement == Arrangement::Expert;
        let settings = |all: &mut AppSettings| all.workspace.arrangement = arrangement;
        let mut window = Window::open("library-blocks-checked", "Blocks", settings, |_, _| {});
        let harness = &mut window.harness;
        click(harness, "Leaky rectifier");
        expect(harness, "Checked, you can use it.");
        for sentence in shown {
            assert_eq!(
                shows(harness, sentence),
                expert,
                "{arrangement:?}: {sentence}"
            );
        }
        click(harness, "What exactly was checked");
        for sentence in shown {
            assert_eq!(
                shows(harness, sentence),
                !expert,
                "{arrangement:?}: {sentence}"
            );
        }
        // A built-in block tells it the same way.
        click(harness, "Linear");
        expect(harness, "Checked, you can use it.");
        let own = "This block belongs to EasyLabs and was tested together with it.";
        assert_eq!(shows(harness, own), !expert, "{arrangement:?}");
    }
}

/// A block that does not work leads to the file that has to be changed: that is the one filled
/// button, and nothing offers a copy of what does not work. The line of the fault is marked in the
/// source below, for a screen reader too.
#[test]
fn a_broken_block_marks_the_fault_and_leads_to_the_editor() {
    let mut window = open("library-blocks-broken", |_, _| {});
    let harness = &mut window.harness;
    click(harness, "Broken");
    assert_eq!(filled_buttons(harness), ["Open in an editor"]);
    assert!(!shows(harness, "Make a variant"));
    assert!(!shows(harness, "A variant"), "nor why there is none");

    let marked = harness.get_by_role_and_label(Role::Group, "The fault is in this line");
    marked.get_by_label("2  relu(x");
    let above = harness.get_by_label("1  # A comment.").rect();
    let gap = marked.rect().top() - above.bottom();
    assert!((-1.0..=1.0).contains(&gap), "{gap} between the lines");
    let editor = harness.get_by_label("Open in an editor").rect();
    assert!(above.top() > editor.bottom(), "the source comes next");

    // A block that works has no such mark, and can be copied.
    click(harness, "Leaky rectifier");
    expect(harness, "Open in an editor");
    expect(harness, "Make a variant");
    assert!(!shows(harness, "The fault is in this line"));
}

/// An area that stands in for `area` and writes down which block was sent there.
struct Arrivals {
    area: Area,
    log: Arrived,
}

/// The areas and the blocks that were sent there.
type Arrived = Arc<Mutex<Vec<(Area, String)>>>;

impl Arrivals {
    fn note(&self, block: &BlockId) {
        let arrived = (self.area, block.to_string());
        self.log.lock().unwrap().push(arrived);
    }
}

impl AreaView for Arrivals {
    fn area(&self) -> Area {
        self.area
    }

    fn pane_ui(&mut self, _: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {}

    fn use_in_training(&mut self, block: &BlockId, _: &mut AreaContext<'_>) {
        self.note(block);
    }

    fn put_into_graph(&mut self, block: &BlockId, _: &mut AreaContext<'_>) {
        self.note(block);
    }
}

/// What a block is made for is one click away: a loss, an optimizer and a schedule go into the
/// next run, a layer into the graph, whoever wrote it. That is the one filled button; what changes
/// the block stands beside it.
#[test]
fn a_checked_block_leads_to_where_it_is_used() {
    let log = Arrived::default();
    let stand_in = |area| {
        let log = Arc::clone(&log);
        Box::new(Arrivals { area, log })
    };
    let areas = Areas::standard()
        .with(stand_in(Area::Train))
        .with(stand_in(Area::Design));
    let mut window = Window::open_among("library-blocks-used", areas, |core, folder| {
        for (kind, name) in [
            (BlockKind::Loss, "loss"),
            (BlockKind::Optimizer, "optimizer"),
            (BlockKind::Schedule, "schedule"),
            (BlockKind::Metric, "metric"),
        ] {
            let (id, title) = (format!("my.{name}"), format!("My {name}"));
            assert!(core.add_own_block(folder, checked(kind, &id, &title, "1")));
        }
    });
    let harness = &mut window.harness;
    let (train, graph) = ("Use in training", "Insert into the graph");
    for (title, id, button, area) in [
        ("My loss", "my.loss", train, Area::Train),
        ("My optimizer", "my.optimizer", train, Area::Train),
        ("My schedule", "my.schedule", train, Area::Train),
        ("Leaky rectifier", "my.leaky", graph, Area::Design),
        ("Linear", "std.linear", graph, Area::Design),
    ] {
        click(harness, title);
        assert_eq!(filled_buttons(harness), [button], "{title}");
        expect(harness, "Make a variant");
        click(harness, button);
        assert_eq!(harness.state().state().area, area, "{title}");
        let arrived = log.lock().unwrap().pop();
        assert_eq!(arrived, Some((area, id.to_owned())), "{title}");
        harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
        calm(harness);
    }
    // Nothing in the window uses a metric of one's own, so nothing is promised.
    click(harness, "My metric");
    expect(harness, "Make a variant");
    assert!(filled_buttons(harness).is_empty());
}

/// A loss can compute what it says and still suit no dataset. Who wrote it learns that here, with
/// what to change, and not first when a run is to start.
#[test]
fn a_loss_that_suits_no_dataset_says_so_and_leads_to_its_source() {
    let mut window = open("library-blocks-unsuited", |core, folder| {
        let source = "mean(square(pred - target))";
        let mut loss = checked(BlockKind::Loss, "my.loss", "My loss", source);
        loss.refuses_tokens = true;
        assert!(core.add_own_block(folder, loss));
    });
    let harness = &mut window.harness;
    expect(harness, "My loss · checked, but does not suit the data");
    expect(harness, "1 of 3 own blocks usable");
    click(harness, "My loss");
    expect(harness, "-mean(pick(log_softmax(pred), target))");
    assert!(!shows(harness, "Use in training"));
    assert_eq!(filled_buttons(harness), ["Open in an editor"]);
}

/// What is wrong and where, in the language of the window: a name nobody knows, one that is
/// only misspelled, and a wrong number of values.
#[test]
fn a_fault_in_a_source_is_told_in_both_languages() {
    let ways = [
        (
            Language::En,
            "Blocks",
            [
                "Line 1, column 6: The formula does not know the name “y”.",
                "Line 3, column 1: There is no function “gathr”.",
                "Line 1, column 1: The number of values is wrong: “relu” takes 1, this call has 2.",
            ],
            "Did you mean “gather”?",
        ),
        (
            Language::De,
            "Bausteine",
            [
                "Zeile 1, Spalte 6: Den Namen „y“ kennt die Formel nicht.",
                "Zeile 3, Spalte 1: Eine Funktion „gathr“ gibt es nicht.",
                "Zeile 1, Spalte 1: Die Zahl der Werte stimmt nicht: „relu“ nimmt 1, dieser Aufruf hat 2.",
            ],
            "Meintest du „gather“?",
        ),
    ];
    for (language, section, sentences, question) in ways {
        let mut window = Window::open(
            "library-blocks-faults",
            section,
            |settings| settings.language = Some(language),
            |core, folder| {
                for info in faults() {
                    assert!(core.add_own_block(folder, info));
                }
            },
        );
        let harness = &mut window.harness;
        for (title, sentence) in ["Unknown", "Misspelled", "Counted"]
            .into_iter()
            .zip(sentences)
        {
            click(harness, title);
            harness.get_by_role_and_label(Role::Group, sentence);
            assert_eq!(shows(harness, question), title == "Misspelled");
            let labels = all_labels(harness);
            assert!(
                labels.iter().all(|label| !label.contains("[missing")),
                "{labels:?}"
            );
        }
    }
}

/// Three blocks that cannot be used, each for a reason of its own.
fn faults() -> [BlockInfo; 3] {
    [
        broken(
            "my.unknown",
            "Unknown",
            "relu(y)",
            (1, 6),
            SourceFault::new("EL-FORMULA-008")
                .with("name", "y")
                .with("known", "x"),
        ),
        broken(
            "my.misspelled",
            "Misspelled",
            "# A comment.\n\ngathr(x)",
            (3, 1),
            SourceFault::new("EL-SCRIPT-004")
                .with("name", "gathr")
                .with("similar", "gather"),
        ),
        broken(
            "my.counted",
            "Counted",
            "relu(x, 1)",
            (1, 1),
            SourceFault::new("EL-FORMULA-010")
                .with("function", "relu")
                .with("expected", 1)
                .with("found", 2),
        ),
    ]
}

/// What is known of a block reads like lines of text: its id stands beside the word for it,
/// and no line is further from the next than in a text with a small gap between the lines.
#[test]
fn the_facts_of_a_block_stand_line_by_line() {
    let mut window = open("library-blocks-facts", |_, _| {});
    click(&mut window.harness, "Leaky rectifier");
    let tops = [
        "Id: my.leaky",
        "Kind: layer (a part of a model)",
        "Written as: formula",
    ]
    .map(|fact| {
        let fact = window.harness.get_by_role_and_label(Role::Group, fact);
        fact.rect().top()
    });
    for pair in tops.windows(2) {
        let step = pair[1] - pair[0];
        assert!((10.0..30.0).contains(&step), "{step} in {tops:?}");
    }
}

#[test]
fn the_parts_of_a_block_have_headings_for_a_screen_reader() {
    let mut window = open("library-blocks-headings", |_, _| {});
    click(&mut window.harness, "Leaky rectifier");
    for title in ["Leaky rectifier", "State", "Source"] {
        window.harness.get_by_role_and_label(Role::Heading, title);
    }
}

/// Of the list and the details, those that are on screen.
fn panes(harness: &Harness<'static, App>) -> Vec<&'static str> {
    let shown = |pane: &&str| region_rect(harness, pane).is_some();
    ["Library", "Details"].into_iter().filter(shown).collect()
}

/// A narrow window shows one pane at a time. A block brings its details to the front there, the
/// chosen one as well, and the keyboard goes along.
#[test]
fn in_a_narrow_window_a_block_brings_its_details_to_the_front() {
    let mut window = open("library-blocks-narrow", |_, _| {});
    let harness = &mut window.harness;
    harness.set_size(vec2(640.0, 700.0));
    calm(harness);
    let back_to_the_list = |harness: &mut Harness<'static, App>| {
        // The button of the area has the same name as the tab and stands before it.
        let tab = harness
            .query_all_by_role_and_label(Role::Button, "Library")
            .next_back();
        tab.expect("the tab of the list").click();
        calm(harness);
        assert_eq!(panes(harness), ["Library"]);
    };
    assert_eq!(panes(harness), ["Library"]);
    for chosen_already in [false, true] {
        click(harness, "Leaky rectifier · checked");
        assert_eq!(panes(harness), ["Details"], "{chosen_already}");
        expect(harness, "Checked, you can use it.");
        back_to_the_list(harness);
    }
    press_on(harness, "Broken · rejected", Key::Enter);
    assert_eq!(panes(harness), ["Details"]);
    let title = harness.get_by_role_and_label(Role::Heading, "Broken");
    assert!(title.is_focused(), "the keyboard goes on at the details");
}

/// Another block begins with its name, however far down the one before was read.
#[test]
fn the_details_of_another_block_start_at_their_top() {
    let source = format!("{}{LEAKY}", "# One of many lines.\n".repeat(80));
    let mut window = open("library-blocks-top", |core, folder| {
        for (id, title) in [("my.first", "First"), ("my.second", "Second")] {
            let block = checked(BlockKind::Layer, id, title, &source);
            assert!(core.add_own_block(folder, block));
        }
    });
    let harness = &mut window.harness;
    click(harness, "First ·");
    let details = region_rect(harness, "Details").expect("the details are shown");
    harness.hover_at(details.center());
    for _ in 0..4 {
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -200.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }
    calm(harness);
    let top = |harness: &Harness<'static, App>, title: &str| {
        let title = harness.get_by_role_and_label(Role::Heading, title);
        title.rect().top()
    };
    let read_on = top(harness, "First") < details.top();
    assert!(read_on, "the name of the first one is scrolled away");
    click(harness, "Second ·");
    assert!(top(harness, "Second") >= details.top());
}

#[test]
fn a_built_in_block_without_a_source_has_no_variant_and_says_why() {
    let mut window = open("library-blocks-built-in", |_, _| {});
    click(&mut window.harness, "Linear");
    assert!(window.is_disabled("Make a variant"));
    expect(&window.harness, "It has no source text to copy yet.");
    click(&mut window.harness, "Leaky rectifier");
    assert!(!window.is_disabled("Make a variant"));
}

#[test]
fn a_variant_is_made_compared_and_discarded_with_the_keyboard() {
    let mut window = open("library-blocks-variant", |_, _| {});
    let variant = BlockId::new("my.leaky_variant_1");
    click(&mut window.harness, "Leaky rectifier");
    press_on(&mut window.harness, "Make a variant", Key::Enter);
    wait_for_text(
        &mut window.harness,
        "The variant does not differ from the original yet.",
    );
    // Two blocks have one name now, so the id behind it tells them apart.
    expect(
        &window.harness,
        "Leaky rectifier (my.leaky) · checked, ready to use",
    );
    expect(
        &window.harness,
        "Leaky rectifier (my.leaky_variant_1) · checked, ready to use",
    );

    // An editor saves the source of the variant while the window shows the blocks.
    assert!(
        window
            .core
            .edit_source(&window.folder, &variant, "relu(x) - 0.5 * relu(-x)")
    );
    window.look_again("+ relu(x) - 0.5 * relu(-x)");
    expect(&window.harness, "- relu(x) - 0.2 * relu(-x)");
    assert_eq!(window.core.calls(CoreMethod::AcceptEditedBlocks), 1);

    // Then with a fault, which is shown with its place.
    assert!(window.core.edit_source(&window.folder, &variant, "!"));
    window.look_again("(my.leaky_variant_1) · rejected");
    expect(
        &window.harness,
        "Line 1, column 1: The character “!” cannot be used in a formula.",
    );

    // It goes only after a second click.
    press_on(&mut window.harness, "Discard the variant…", Key::Enter);
    expect(&window.harness, "Really discard this variant?");
    expect_safe_answer(&window.harness, "Keep it", "Discard it");
    press_on(&mut window.harness, "Keep it", Key::Enter);
    assert_eq!(window.core.calls(CoreMethod::DiscardVariant), 0);
    let asks = "Discard the variant…";
    let asks = window.harness.get_by_role_and_label(Role::Button, asks);
    assert!(asks.is_focused(), "the keyboard is back where it came from");
    press_on(&mut window.harness, "Discard the variant…", Key::Enter);
    press_on(&mut window.harness, "Discard it", Key::Enter);
    wait_for(&mut window.harness, "the variant is gone", |harness| {
        !shows(harness, "(my.leaky_variant_1) ·")
    });
    expect(&window.harness, "Leaky rectifier · checked, ready to use");
    assert_eq!(window.core.calls(CoreMethod::DiscardVariant), 1);
}

/// In a narrow window the details cover the list. Once their variant is gone, the list is in front.
#[test]
fn in_a_narrow_window_a_discarded_variant_leads_back_to_the_list() {
    let mut window = open("library-blocks-narrow-discard", |_, _| {});
    window.harness.set_size(vec2(640.0, 700.0));
    calm(&mut window.harness);
    click(&mut window.harness, "Leaky rectifier · checked");
    click(&mut window.harness, "Make a variant");
    wait_for_text(&mut window.harness, "Discard the variant…");
    click(&mut window.harness, "Discard the variant…");
    click(&mut window.harness, "Discard it");
    // Two blocks had one name; now the row is the name alone again.
    wait_for_text(
        &mut window.harness,
        "Leaky rectifier · checked, ready to use",
    );
    assert_eq!(panes(&window.harness), ["Library"]);
}

/// Nothing changed on disk: the window looks, and reads no block again. In another area it
/// looks when it gets the focus back, as after a visit to an editor.
#[test]
fn the_blocks_are_read_again_only_after_a_change() {
    let mut window = open("library-blocks-watch", |_, _| {});
    let read = |window: &Window| window.core.calls(CoreMethod::Blocks);
    let looked = |window: &Window| window.core.calls(CoreMethod::BlocksMark);
    let (reads, looks) = (read(&window), looked(&window));
    window.clock.advance(2_000);
    let started = Instant::now();
    while looked(&window) == looks {
        window.harness.step();
        assert!(started.elapsed() < library_support::PATIENCE);
    }
    common::wait_until_idle(&mut window.harness);
    assert_eq!(read(&window), reads);

    window
        .harness
        .key_press_modifiers(Modifiers::CTRL, Key::Num1);
    calm(&mut window.harness);
    let id = BlockId::new("my.leaky");
    assert!(window.core.edit_source(&window.folder, &id, "relu(x)"));
    window.clock.advance(60_000);
    for _ in 0..5 {
        window.harness.step();
    }
    common::wait_until_idle(&mut window.harness);
    assert_eq!(read(&window), reads, "no area shows the blocks");
    for focused in [false, true] {
        window.harness.input_mut().focused = focused;
        window.harness.step();
    }
    let started = Instant::now();
    while read(&window) == reads {
        window.harness.step();
        assert!(started.elapsed() < library_support::PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(window.core.calls(CoreMethod::AcceptEditedBlocks), 1);
}

#[test]
fn a_folder_from_elsewhere_is_shown_and_neither_checked_nor_changed() {
    let mut window = open("library-blocks-foreign", |core, folder| {
        assert!(core.withdraw_approval(folder));
    });
    expect(
        &window.harness,
        "none of them runs until you approve the project",
    );
    expect(&window.harness, "Leaky rectifier · draft, not checked");
    // A built-in block does not come from the folder, so nobody has to approve it.
    window.harness.get_by_role_and_label(Role::Button, "Linear");
    click(&mut window.harness, "Leaky rectifier");
    expect(&window.harness, LEAKY);
    assert!(window.is_disabled("Make a variant"));
    expect(
        &window.harness,
        "A variant can be made once you approve the project",
    );
    let id = BlockId::new("my.leaky");
    assert!(window.core.edit_source(&window.folder, &id, "relu(x)"));
    let reads = window.core.calls(CoreMethod::Blocks);
    window.clock.advance(2_000);
    let started = Instant::now();
    while window.core.calls(CoreMethod::Blocks) == reads {
        window.harness.step();
        assert!(started.elapsed() < library_support::PATIENCE);
        std::thread::sleep(Duration::from_millis(5));
    }
    common::wait_until_idle(&mut window.harness);
    assert_eq!(window.core.calls(CoreMethod::AcceptEditedBlocks), 0);
}

/// Waits for `text` as long as the real worker may take to check the blocks of a project.
#[track_caller]
fn wait_long(harness: &mut Harness<'static, App>, text: &str) {
    let started = Instant::now();
    while !shows(harness, text) {
        harness.step();
        assert!(
            started.elapsed() < Duration::from_secs(180),
            "gave up waiting for “{text}”: {:?}",
            all_labels(harness)
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    calm(harness);
}

/// The whole way with the real core and the real worker: sources written by hand are taken
/// over by a click, and what an editor saves afterwards is checked by itself.
#[test]
fn the_real_worker_checks_what_an_editor_saves() {
    let scratch = scratch_folder("library-blocks-real");
    save_settings(&scratch, |_| {});
    let core = common::real::live_core(&scratch);
    let folder = project_folder(&scratch);
    core.create_project(
        &NewProject {
            template: "tiny-bytes".to_owned(),
            folder: folder.clone(),
            name: "Own".to_owned(),
            profile: SafetyProfile::Learning,
            language: Language::En,
        },
        &TaskContext::detached(),
    )
    .unwrap();
    by_hand::write_blocks(&folder, "formula");
    let services = services_of(core, &scratch);
    let mut harness = harness_with(services, Areas::standard(), WIDE);
    open_project(&mut harness);
    show_blocks(&mut harness, "Blocks");
    wait_long(&mut harness, "Block my.layer · changed, not taken over");
    click(&mut harness, "Block my.layer ·");
    click(&mut harness, "Take over the change and check it");
    wait_long(&mut harness, "Block my.layer · checked, ready to use");
    expect(&harness, "Block my.loss · checked, ready to use");
    expect(&harness, "Block my.schedule · checked, ready to use");

    fs::write(folder.join("blocks/my.layer.formula"), "# By hand.\nrelu(x").unwrap();
    wait_long(&mut harness, "Block my.layer · rejected");
    expect(
        &harness,
        "Line 2, column 5: The bracket “(” is never closed.",
    );
    for (source, fault) in [
        (
            "relu(y)",
            "Line 1, column 6: The formula does not know the name “y”.",
        ),
        (
            "relu(x, 1)",
            "Line 1, column 1: The number of values is wrong: “relu” takes 1, this call has 2.",
        ),
    ] {
        fs::write(folder.join("blocks/my.layer.formula"), source).unwrap();
        wait_long(&mut harness, fault);
    }
    fs::write(folder.join("blocks/my.layer.formula"), "relu(x) * 3").unwrap();
    wait_long(&mut harness, "Block my.layer · checked, ready to use");
}
