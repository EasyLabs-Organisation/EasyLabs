//! The area Library, "Models & data": the list that ships shown as cards without any
//! request, one below the other beside the details of the chosen entry, or before them as tabs
//! in a narrow window, and the way through them with the keyboard; an entry that is not released
//! explained, the consent before a load, progress, stop and going on, deletion, the look at the
//! source, and graphics adapters the detection could not tell apart. Every request ends in a
//! transport in memory.

mod common;
mod library_support;
mod models_support;

use common::{WIDE, fake_core, harness_with, save_settings, scratch_folder, services};
use easylabs_devices::GraphicsDevice;
use easylabs_egui_kit::testing::{drawn_rows, region_rect};
use easylabs_egui_kit::theme::proportions::READING_WIDTH_LINES;
use easylabs_egui_kit::theme_of;
use easylabs_gui::areas::LibraryArea;
use easylabs_gui::{App, Areas, LibraryNetwork, Services};
use egui::{
    Color32, Key, Modifiers, Rect, Shape, TextStyle, Vec2, ViewportCommand, ViewportEvent,
    ViewportId, accesskit::Role, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use library_support::{
    FixedDetector, all_labels, calm, click, expect, expect_safe_answer, fixed_inventory, press_on,
    shows, wait_for, wait_for_text,
};
use models_support::{
    Gate, ModelServer, REVISION, Reply, Space, TestEntry, catalog, content, file_url, metadata_url,
    plenty, shipped, with_models,
};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Services with `server` as the network of the library and plenty of room.
fn services_with(scratch: &Path, server: &Arc<ModelServer>) -> Services {
    let transport: Arc<ModelServer> = Arc::clone(server);
    services(fake_core(Duration::ZERO), scratch).with_library_network(LibraryNetwork {
        transport,
        space: plenty(),
    })
}

/// A window so narrow that the panes of an area are tabs.
const NARROW: Vec2 = vec2(640.0, 700.0);

/// A window with `area`, the area Library in front, after the library was read.
fn open(scratch: &Path, services: Services, area: LibraryArea) -> Harness<'static, App> {
    open_at(WIDE, scratch, services, area)
}

/// [`open`] with a window of `size`.
fn open_at(
    size: Vec2,
    scratch: &Path,
    services: Services,
    area: LibraryArea,
) -> Harness<'static, App> {
    save_settings(scratch, |_| {});
    let areas = Areas::standard().with(Box::new(area));
    let mut harness = harness_with(services, areas, size);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num6);
    calm(&mut harness);
    wait_for_text(&mut harness, "Nothing is downloaded before you agree");
    harness
}

fn area() -> LibraryArea {
    LibraryArea::new(FixedDetector::new())
}

/// A test catalog with one released dataset of `bytes` in one file.
fn stories(bytes: &[u8]) -> (TestEntry, String) {
    let entry = TestEntry::dataset("data.stories", "Short stories", &[("train.txt", bytes)]);
    let url = file_url(&entry.repository, "train.txt");
    (entry, url)
}

/// The fold of the list that ships with what can only be looked at.
const ONLY_TO_LOOK_AT: &str = "Only to look at · 2";

/// Whether the button `label` is filled in the accent colour, as the next step of a view is.
#[track_caller]
fn is_filled(harness: &Harness<'static, App>, label: &str) -> bool {
    fn is_ground(shape: &Shape, place: Rect, color: Color32) -> bool {
        match shape {
            Shape::Rect(ground) => {
                ground.fill == color
                    && ground.rect.min.distance(place.min) < 2.0
                    && ground.rect.max.distance(place.max) < 2.0
            }
            Shape::Vec(shapes) => shapes.iter().any(|shape| is_ground(shape, place, color)),
            _ => false,
        }
    }
    let accent = theme_of(&harness.ctx).color(easylabs_theme::Role::Accent);
    let place = harness.get_by_role_and_label(Role::Button, label).rect();
    let shapes = &harness.output().shapes;
    shapes
        .iter()
        .any(|clipped| is_ground(&clipped.shape, place, accent))
}

/// Whether something whose name holds `text` begins between the heights `from` and `to`.
fn stands_between(harness: &Harness<'static, App>, text: &str, from: f32, to: f32) -> bool {
    harness
        .query_all_by_label_contains(text)
        .any(|node| (from..to).contains(&node.rect().min.y))
}

#[test]
fn the_list_that_ships_is_shown_as_cards_and_nothing_is_sent() {
    let scratch = scratch_folder("models-built-in");
    let server = ModelServer::new();
    let mut harness = open(&scratch, services_with(&scratch, &server), area());
    for name in [
        "TinyStories (small)",
        "Ready for training · 1",
        ONLY_TO_LOOK_AT,
    ] {
        expect(&harness, name);
    }
    // Every entry that ships can be loaded.
    click(&mut harness, ONLY_TO_LOOK_AT);
    for entry in shipped().entries() {
        expect(&harness, &format!("Download…: {}", entry.name));
    }
    // The button says that nothing of them is here. Only what is here says so itself.
    assert!(
        !shows(&harness, "Not downloaded"),
        "{:?}",
        all_labels(&harness)
    );
    // It holds no models. The list says so and offers no filter that would find nothing.
    expect(
        &harness,
        "There are no models in this version yet, only datasets.",
    );
    for nothing in ["Models ·", "Not available yet"] {
        assert!(!shows(&harness, nothing), "“{nothing}” is offered");
    }
    let filter = harness.query_by_role_and_label(Role::Button, "Models");
    assert!(filter.is_none(), "“Models” is offered");
    assert!(server.requests().is_empty(), "opening sends no request");
    // Opening the area leaves no note about a command line that does not exist yet.
    assert!(
        !shows(&harness, "is not available yet"),
        "{:?}",
        all_labels(&harness)
    );
    // Without a source of components the old section and its button are not offered.
    assert!(!shows(&harness, "Download the catalog from the source"));
    assert!(harness.query_all_by_label("Components").next().is_none());
}

/// Whoever wants to train needs none of what can only be looked at. It stands closed at the end
/// of the cards; its details say first what it is not for, and nothing there looks like the next
/// step.
#[test]
fn what_can_only_be_looked_at_is_closed_at_the_end_and_says_what_it_is_not_for() {
    const NOT_FOR: &str = "You cannot train with this yet.";
    const DOLLY: &str = "databricks-dolly-15k";
    let scratch = scratch_folder("models-only-look");
    let server = ModelServer::new();
    let mut harness = open(&scratch, services_with(&scratch, &server), area());
    assert!(is_filled(&harness, "Agree and download (18.5 MB)"));
    assert!(!shows(&harness, NOT_FOR));
    assert!(!shows(&harness, DOLLY), "{:?}", all_labels(&harness));
    let fold = harness.get_by_role_and_label(Role::DisclosureTriangle, ONLY_TO_LOOK_AT);
    let last = harness
        .query_all_by_role(Role::ListItem)
        .map(|card| card.rect().bottom())
        .fold(0.0, f32::max);
    assert!(fold.rect().top() >= last, "below the last card");

    click(&mut harness, ONLY_TO_LOOK_AT);
    expect(&harness, "You cannot train with these yet.");
    click(&mut harness, &format!("Download…: {DOLLY}"));
    let told = harness.get_by_role_and_label(Role::Label, NOT_FOR).rect();
    let agree = "Agree and download (12.5 MB)";
    let button = harness.get_by_role_and_label(Role::Button, agree).rect();
    assert!(told.bottom() <= button.top(), "{told:?} and {button:?}");
    assert!(!is_filled(&harness, agree));
    assert!(server.requests().is_empty());
}

/// What a search finds is in sight, also if it can only be looked at.
#[test]
fn a_search_opens_what_can_only_be_looked_at() {
    const DOLLY: &str = "Download…: databricks-dolly-15k";
    let scratch = scratch_folder("models-search-look");
    let server = ModelServer::new();
    let long = area().with_library_catalog(with_models());
    let mut harness = open(&scratch, services_with(&scratch, &server), long);
    assert!(!shows(&harness, DOLLY));
    let search = harness.get_by_role_and_label(Role::TextInput, "Search the library");
    search.focus();
    calm(&mut harness);
    harness.event(egui::Event::Text("dolly".to_owned()));
    calm(&mut harness);
    expect(&harness, DOLLY);
    for _ in 0.."dolly".len() {
        harness.key_press(Key::Backspace);
    }
    calm(&mut harness);
    assert!(!shows(&harness, DOLLY), "it is closed as before");
}

#[test]
fn an_entry_that_is_not_released_says_why_and_cannot_be_loaded() {
    let scratch = scratch_folder("models-held");
    let server = ModelServer::new();
    let held = area().with_library_catalog(with_models());
    let mut harness = open(&scratch, services_with(&scratch, &server), held);
    for group in [
        "Models · 4",
        "Ready for training · 1",
        "Only to look at · 2",
        "Apache-2.0",
    ] {
        expect(&harness, group);
    }
    assert!(!shows(&harness, "There are no models"));
    harness.get_by_role_and_label(Role::Button, "Models");
    click(&mut harness, "Why not yet?: SmolLM2-135M");
    expect(&harness, "Not available yet");
    // Whoever hears the window goes from part to part by its headings.
    for title in ["Ready for training · 1", "Why it cannot be downloaded yet"] {
        harness.get_by_role_and_label(Role::Heading, title);
    }
    expect(&harness, "Checksums not checked at the source yet:");
    expect(
        &harness,
        "A later version of EasyLabs brings the missing values.",
    );
    assert!(
        !shows(&harness, "Agree and download ("),
        "an entry that cannot be loaded offers no load"
    );
    assert!(server.requests().is_empty());
}

/// A short list is seen at a glance and offers no search; a longer one is searched by typing.
#[test]
fn a_longer_list_can_be_searched_and_a_short_one_offers_no_search() {
    const SEARCH: &str = "Search the library";
    const HELD: &str = "Why not yet?: SmolLM2-135M";
    const FOUND: &str = "TinyStories (small)";
    let server = ModelServer::new();
    let scratch = scratch_folder("models-short");
    let harness = open(&scratch, services_with(&scratch, &server), area());
    let field = harness.query_by_role_and_label(Role::TextInput, SEARCH);
    assert!(field.is_none(), "a short list offers a search");

    let scratch = scratch_folder("models-search");
    let long = area().with_library_catalog(with_models());
    let mut harness = open(&scratch, services_with(&scratch, &server), long);
    expect(&harness, HELD);
    expect(&harness, FOUND);
    harness
        .get_by_role_and_label(Role::TextInput, SEARCH)
        .focus();
    calm(&mut harness);
    harness.event(egui::Event::Text("tinystories".to_owned()));
    calm(&mut harness);
    expect(&harness, FOUND);
    assert!(!shows(&harness, HELD), "{:?}", all_labels(&harness));
    expect(&harness, "1 of 7");
}

#[test]
fn the_offer_names_version_source_size_license_and_every_checksum_before_the_click() {
    let scratch = scratch_folder("models-offer");
    let bytes = content(2_000, 3);
    let (entry, _) = stories(&bytes);
    let server = ModelServer::new();
    let area = area().with_library_catalog(catalog(1, &[entry]));
    let mut harness = open(&scratch, services_with(&scratch, &server), area);
    click(&mut harness, "Download…: Short stories");
    expect(
        &harness,
        "Download Short stories from huggingface.co? It takes 1.95 KB.",
    );
    expect(
        &harness,
        "With your click you agree to the license Apache-2.0.",
    );
    // The question and the license stand before the button that agrees to both.
    let question = harness
        .get_by_label_contains("Download Short stories from huggingface.co? It takes 1.95 KB.")
        .rect();
    let agree = harness
        .get_by_role_and_label(Role::Button, "Agree and download (1.95 KB)")
        .rect();
    assert!(stands_between(
        &harness,
        "Apache-2.0",
        question.min.y,
        agree.min.y
    ));
    // Everything else the click agrees to stands in the fold of the offer, above the details.
    click(&mut harness, "Exactly what is downloaded");
    let fold = |title: &str| {
        harness
            .get_by_role_and_label(Role::DisclosureTriangle, title)
            .rect()
    };
    let (offer, details) = (
        fold("Exactly what is downloaded"),
        fold("Details and license"),
    );
    for needed in [
        "train.txt",
        &format!("https://huggingface.co/datasets/example/data-stories/tree/{REVISION}"),
        &REVISION[..12],
        &easylabs_ir::fingerprint(&bytes),
    ] {
        assert!(
            stands_between(&harness, needed, offer.min.y, details.min.y),
            "the offer does not name “{needed}”: {:?}",
            all_labels(&harness)
        );
    }
    assert!(server.requests().is_empty());
}

#[test]
fn a_load_needs_the_consent_shows_progress_can_be_stopped_and_goes_on() {
    let scratch = scratch_folder("models-load");
    let bytes = content(300_000, 7);
    let (entry, url) = stories(&bytes);
    let gate = Gate::new();
    let server = ModelServer::new();
    server.on(
        &url,
        vec![
            Reply::Held(bytes.clone(), 100_000, Arc::clone(&gate)),
            Reply::File(bytes.clone()),
        ],
    );
    let area = area().with_library_catalog(catalog(1, &[entry]));
    let mut harness = open(&scratch, services_with(&scratch, &server), area);
    expect(&harness, "Short stories");
    click(&mut harness, "Download…: Short stories");
    expect(&harness, "Download Short stories from huggingface.co?");
    expect(&harness, "Apache-2.0");

    // Choosing the card and opening the folds send nothing: only the button agrees.
    click(&mut harness, "Exactly what is downloaded");
    click(&mut harness, "Details and license");
    assert!(
        server.requests().is_empty(),
        "nothing is loaded without the click"
    );

    click(&mut harness, "Agree and download (");
    wait_for(&mut harness, "the load reaches the gate", |_| {
        gate.reached()
    });
    wait_for_text(&mut harness, "Downloading…");
    // The hint under the state speaks of the load that runs, not of the one to start.
    calm(&mut harness);
    expect(&harness, "You can stop at any time; what came so far stays");
    assert!(!shows(&harness, "“Download” fetches it from its source."));
    let stop = harness
        .query_all_by_label("Cancel")
        .next()
        .unwrap_or_else(|| panic!("a way to stop: {:?}", all_labels(&harness)));
    stop.click();
    calm(&mut harness);
    gate.open();
    wait_for_text(&mut harness, "The download was stopped");
    expect(&harness, "Partly downloaded");

    click(&mut harness, "Go on downloading");
    wait_for_text(&mut harness, "Downloaded and checked:");
    let requests = server.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0].range_from, None);
    let from = requests[1].range_from.expect("the second request goes on");
    assert!((100_000..300_000).contains(&from), "went on from {from}");
    click(&mut harness, "Files and deleting");
    expect(&harness, "Takes on this computer");
}

#[test]
fn a_loaded_entry_is_deleted_only_after_a_second_click() {
    let scratch = scratch_folder("models-delete");
    let bytes = content(5_000, 3);
    let (entry, url) = stories(&bytes);
    let server = ModelServer::new();
    server.on(&url, vec![Reply::File(bytes)]);
    let area = area().with_library_catalog(catalog(1, &[entry]));
    let mut harness = open(&scratch, services_with(&scratch, &server), area);
    click(&mut harness, "Download…: Short stories");
    click(&mut harness, "Agree and download (");
    wait_for_text(&mut harness, "Downloaded and checked:");
    // Without a project the dataset cannot go into one yet.
    expect(&harness, "Open a project first.");
    expect(&harness, "Go to Start");
    click(&mut harness, "Files and deleting");
    expect(&harness, "Show the files");
    // Where the files are, written the same way on every system.
    expect(&harness, ": library/installed/data.stories/files");
    expect(&harness, "Copy the path");

    click(&mut harness, "Delete");
    expect(&harness, "Delete Short stories? This frees");
    expect_safe_answer(&harness, "Keep it", "Yes, delete");
    click(&mut harness, "Keep it");
    let asks = harness.get_by_role_and_label(Role::Button, "Delete");
    assert!(asks.is_focused(), "the keyboard is back where it came from");
    click(&mut harness, "Delete");
    expect(&harness, "Downloaded and checked");
    click(&mut harness, "Yes, delete");
    wait_for_text(&mut harness, "Deleted. Files removed: 1.");
    assert!(!shows(&harness, "Downloaded and checked"));
    expect(&harness, "Download…: Short stories");
    assert_eq!(server.requests().len(), 1, "deleting sends nothing");
}

#[test]
fn asking_the_source_marks_a_newer_version_and_loads_nothing() {
    let scratch = scratch_folder("models-check");
    let (entry, _) = stories(&content(1_000, 1));
    let metadata = metadata_url(&entry.repository);
    let server = ModelServer::new();
    server.on(
        &metadata,
        vec![Reply::Json(
            "{\"sha\":\"fedcba9876543210fedcba9876543210fedcba98\"}".to_owned(),
        )],
    );
    let area = area().with_library_catalog(catalog(1, &[entry]));
    let mut harness = open(&scratch, services_with(&scratch, &server), area);
    click(&mut harness, "More: space and newer versions");
    click(&mut harness, "Check the sources for newer versions");
    wait_for_text(&mut harness, "Newer at the source: 1.");
    expect(&harness, "The source has a newer version");
    let urls: Vec<String> = server
        .requests()
        .iter()
        .map(|request| request.url.to_string())
        .collect();
    assert_eq!(urls, vec![metadata]);
}

#[test]
fn graphics_adapters_that_may_be_one_card_are_marked() {
    let scratch = scratch_folder("models-same-card");
    let mut inventory = fixed_inventory();
    let mut second: GraphicsDevice = inventory.graphics[0].clone();
    second.id = "gpu1".to_owned();
    second.name = "Test Graphics (seen again)".to_owned();
    second.may_be_same_as = vec!["gpu0".to_owned()];
    inventory.graphics[0].may_be_same_as = vec!["gpu1".to_owned()];
    inventory.graphics.push(second);
    let detector = Arc::new(FixedDetector {
        inventory,
        limits: Mutex::new(Vec::new()),
    });
    let server = ModelServer::new();
    let mut harness = open(
        &scratch,
        services_with(&scratch, &server),
        LibraryArea::new(detector),
    );
    click(&mut harness, "Computer");
    wait_for_text(&mut harness, "Your computer can train");
    expect(
        &harness,
        "may be the same card as Test Graphics (seen again)",
    );
    click(&mut harness, "Test Graphics (seen again) · usable");
    expect(&harness, "May be the same card as Test Graphics.");
    expect(
        &harness,
        "could not tell for sure whether these are one card or two",
    );
}

/// The file alone would fit, but not with the reserve a load leaves free: said before the
/// click, not only after it.
#[test]
fn room_for_the_file_but_not_for_the_reserve_is_said_before_the_click() {
    for (free, warned) in [(100_000_000, true), (600_000_000, false)] {
        let scratch = scratch_folder("models-reserve");
        let (entry, _) = stories(&content(3_000_000, 4));
        let server = ModelServer::new();
        let transport: Arc<ModelServer> = Arc::clone(&server);
        let services =
            services(fake_core(Duration::ZERO), &scratch).with_library_network(LibraryNetwork {
                transport,
                space: Arc::new(Space(free)),
            });
        let area = area().with_library_catalog(catalog(1, &[entry]));
        let mut harness = open(&scratch, services, area);
        click(&mut harness, "Download…: Short stories");
        assert_eq!(
            shows(&harness, "There may not be enough room: 95.4 MB are free"),
            warned,
            "{free}: {:?}",
            all_labels(&harness)
        );
        assert_eq!(
            shows(&harness, "The download asks for 515 MB"),
            warned,
            "{free}"
        );
    }
}

#[test]
fn too_little_room_names_both_sizes_once_and_the_result_stands_in_sight() {
    let scratch = scratch_folder("models-no-room");
    let (entry, _) = stories(&content(3_000_000, 4));
    let server = ModelServer::new();
    let transport: Arc<ModelServer> = Arc::clone(&server);
    let services =
        services(fake_core(Duration::ZERO), &scratch).with_library_network(LibraryNetwork {
            transport,
            space: Arc::new(Space(1_000_000)),
        });
    let area = area().with_library_catalog(catalog(1, &[entry]));
    let mut harness = open(&scratch, services, area);
    // One entry is one entry.
    click(&mut harness, "More: space and newer versions");
    expect(&harness, "Built-in list, version 1 · 1 entry");
    assert!(!shows(&harness, "1 entries"));
    click(&mut harness, "Download…: Short stories");
    expect(
        &harness,
        "There may not be enough room: 977 KB are free on this disk.",
    );
    click(&mut harness, "Agree and download (");
    wait_for_text(&mut harness, "The download did not work");
    calm(&mut harness);
    // The file and a reserve, so that the disk does not fill up completely.
    expect(
        &harness,
        "There is not enough free space on the disk: 515 MB are needed",
    );
    assert!(!shows(&harness, "MB bytes"), "{:?}", all_labels(&harness));
    assert!(server.requests().is_empty(), "nothing was sent");
    // The result is at the top of the details, not scrolled away with the button.
    let details = harness
        .get_by_role_and_label(Role::Region, "Details")
        .rect();
    for node in harness.query_all_by_label("The download did not work") {
        let result = node.rect();
        assert!(
            result.min.y >= details.min.y && result.max.y <= details.max.y,
            "the result at {result:?} is outside the details at {details:?}"
        );
    }
}

/// Asks the window to close, as its X does, and draws one frame.
fn request_close(harness: &mut Harness<'static, App>) {
    let viewports = &mut harness.input_mut().viewports;
    let events = &mut viewports.entry(ViewportId::ROOT).or_default().events;
    events.push(ViewportEvent::Close);
    harness.step();
}

/// Whether the last frame gave the window `command`.
fn commanded(harness: &Harness<'static, App>, command: &ViewportCommand) -> bool {
    let viewports = &harness.output().viewport_output;
    viewports
        .get(&ViewportId::ROOT)
        .is_some_and(|viewport| viewport.commands.contains(command))
}

/// A window in which "Short stories" loads and waits at the gate.
fn loading(name: &str) -> (Harness<'static, App>, Arc<Gate>) {
    let scratch = scratch_folder(name);
    let bytes = content(300_000, 7);
    let (entry, url) = stories(&bytes);
    let gate = Gate::new();
    let server = ModelServer::new();
    server.on(&url, vec![Reply::Held(bytes, 100_000, Arc::clone(&gate))]);
    let area = area().with_library_catalog(catalog(1, &[entry]));
    let mut harness = open(&scratch, services_with(&scratch, &server), area);
    click(&mut harness, "Download…: Short stories");
    click(&mut harness, "Agree and download (");
    wait_for(&mut harness, "the load reaches the gate", |_| {
        gate.reached()
    });
    (harness, gate)
}

/// How many rows of text to be seen in the details hold `text`.
fn rows_in_details(harness: &Harness<'static, App>, text: &str) -> usize {
    let details = region_rect(harness, "Details").expect("the details are shown");
    drawn_rows(harness, |_| false)
        .iter()
        .filter(|row| details.contains(row.ink.center()) && row.text.contains(text))
        .count()
}

/// The progress and the result say the state with their numbers. A mark above them that says the
/// same would only be one more thing to read.
#[test]
fn the_details_say_once_that_an_entry_loads_and_that_it_is_here() {
    let (mut harness, gate) = loading("models-said-once");
    wait_for_text(&mut harness, "Downloading…");
    calm(&mut harness);
    let labels = all_labels(&harness);
    assert_eq!(rows_in_details(&harness, "Downloading…"), 1, "{labels:?}");

    gate.open();
    wait_for_text(&mut harness, "Downloaded and checked:");
    calm(&mut harness);
    let labels = all_labels(&harness);
    let said = rows_in_details(&harness, "Downloaded and checked");
    assert_eq!(said, 1, "{labels:?}");
}

/// The label of the control that has the keyboard focus.
fn focused(harness: &Harness<'static, App>) -> Option<String> {
    harness
        .root()
        .children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .and_then(|node| node.accesskit_node().label())
}

#[test]
fn closing_during_a_load_names_it_and_keeps_the_window_unless_the_person_breaks_it_off() {
    let (mut harness, gate) = loading("models-close");
    request_close(&mut harness);
    assert!(commanded(&harness, &ViewportCommand::CancelClose));
    calm(&mut harness);
    expect(&harness, "Close the window and stop the download?");
    expect(&harness, "Downloading Short stories");
    expect(&harness, "does not count as installed");
    assert_eq!(focused(&harness).as_deref(), Some("Keep the window open"));

    // A second close passes the question as little as the first one did.
    request_close(&mut harness);
    assert!(commanded(&harness, &ViewportCommand::CancelClose));

    click(&mut harness, "Keep the window open");
    assert!(!shows(&harness, "Close the window and stop the download?"));
    expect(&harness, "You can stop at any time");

    request_close(&mut harness);
    calm(&mut harness);
    harness
        .query_all_by_label("Stop and close")
        .next()
        .expect("the question is asked again")
        .click();
    let mut closes = false;
    for _ in 0..20 {
        harness.step();
        closes |= commanded(&harness, &ViewportCommand::Close);
    }
    assert!(closes, "the window closes without waiting for the load");
    // The close comes back from the system and is not asked about again.
    request_close(&mut harness);
    assert!(!commanded(&harness, &ViewportCommand::CancelClose));
    gate.open();
}

#[test]
fn a_load_that_ends_while_the_question_is_open_lets_the_window_close() {
    let (mut harness, gate) = loading("models-close-ended");
    request_close(&mut harness);
    calm(&mut harness);
    expect(&harness, "Close the window and stop the download?");
    gate.open();
    let started = std::time::Instant::now();
    while !commanded(&harness, &ViewportCommand::Close) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the window did not close"
        );
        std::thread::sleep(Duration::from_millis(2));
        harness.step();
    }
    assert!(!shows(&harness, "Close the window and stop the download?"));
}

#[test]
fn the_list_that_ships_opens_with_the_dataset_to_learn_from_and_sends_nothing() {
    let scratch = scratch_folder("models-offered-first");
    let server = ModelServer::new();
    let harness = open(&scratch, services_with(&scratch, &server), area());
    // Its details stand beside the cards at once.
    expect(
        &harness,
        "Download TinyStories (small) from huggingface.co?",
    );
    // The file is one for checking models. Whoever is to train with it reads what becomes of that.
    expect(&harness, "one part for learning, one for checking");
    assert!(server.requests().is_empty());
}

/// Whether the pane `name` is on screen.
fn has_pane(harness: &Harness<'static, App>, name: &str) -> bool {
    harness
        .query_by_role_and_label(Role::Region, name)
        .is_some()
}

#[test]
fn the_cards_stand_in_one_column_beside_the_details_of_the_chosen_one() {
    let scratch = scratch_folder("models-two-columns");
    let server = ModelServer::new();
    let mut harness = open(&scratch, services_with(&scratch, &server), area());
    click(&mut harness, ONLY_TO_LOOK_AT);
    let pane = |name: &str| harness.get_by_role_and_label(Role::Region, name).rect();
    let (list, details) = (pane("Library"), pane("Details"));
    assert!(list.right() <= details.left(), "{list:?} and {details:?}");
    let cards: Vec<Rect> = harness
        .query_all_by_role(Role::ListItem)
        .map(|card| card.rect())
        .collect();
    assert_eq!(cards.len(), shipped().entries().len());
    for card in &cards {
        assert!(
            list.left() <= card.left() && card.right() <= list.right(),
            "the card {card:?} stands in {list:?}"
        );
    }
    for pair in cards.windows(2) {
        assert!(
            pair[0].bottom() <= pair[1].top(),
            "one below the other: {pair:?}"
        );
    }
    // What the library is stands there once, above the cards.
    let intro = harness.get_by_label_contains("Nothing is downloaded before you agree");
    assert!(intro.rect().bottom() <= cards[0].top());
    // A screen reader hears which card is the chosen one.
    let chosen: Vec<Option<bool>> = harness
        .query_all_by_role(Role::ListItem)
        .map(|card| card.accesskit_node().is_selected())
        .collect();
    assert_eq!(chosen, [Some(true), Some(false), Some(false)]);
}

#[test]
fn the_details_are_no_wider_than_a_line_that_reads_well() {
    let scratch = scratch_folder("models-reading-width");
    let server = ModelServer::new();
    let size = vec2(2400.0, 900.0);
    let harness = open_at(size, &scratch, services_with(&scratch, &server), area());
    let body = TextStyle::Body.resolve(&harness.ctx.global_style());
    let line = harness.ctx.fonts_mut(|fonts| fonts.row_height(&body));
    let widest = line * READING_WIDTH_LINES + 1.0;
    let details = harness.get_by_role_and_label(Role::Region, "Details");
    assert!(details.rect().width() > 1.5 * widest, "there is more room");
    let texts: Vec<Rect> = details
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Label)
        .map(|node| node.rect())
        .collect();
    assert!(texts.len() > 3, "{:?}", all_labels(&harness));
    for text in texts {
        assert!(text.width() <= widest, "{text:?} is wider than {widest}");
    }
}

#[test]
fn without_a_dataset_to_learn_from_the_first_card_is_the_chosen_one() {
    let scratch = scratch_folder("models-first-card");
    let entries = [
        TestEntry::dataset(
            "data.questions",
            "Questions",
            &[("questions.jsonl", b"{}\n")],
        ),
        TestEntry::model(
            "model.tiny",
            "Tiny model",
            &[("model.safetensors", b"numbers")],
        ),
    ];
    let server = ModelServer::new();
    // The cards begin with the models, wherever they stand in the list.
    let area = area().with_library_catalog(catalog(1, &entries));
    let harness = open(&scratch, services_with(&scratch, &server), area);
    expect(&harness, "Download Tiny model from huggingface.co?");
    assert!(server.requests().is_empty());
}

#[test]
fn in_a_narrow_window_a_card_brings_its_details_to_the_front() {
    let scratch = scratch_folder("models-narrow");
    let bytes = content(5_000, 3);
    let (entry, url) = stories(&bytes);
    let letters: &[(&str, &[u8])] = &[("letters.txt", b"Dear reader")];
    let other = TestEntry::dataset("data.letters", "Old letters", letters);
    let server = ModelServer::new();
    server.on(&url, vec![Reply::File(bytes)]);
    let area = area().with_library_catalog(catalog(1, &[entry, other]));
    let services = services_with(&scratch, &server);
    let mut harness = open_at(NARROW, &scratch, services, area);
    // The cards stand in front, although one of them is the chosen one from the start.
    assert!(has_pane(&harness, "Library") && !has_pane(&harness, "Details"));

    click(&mut harness, "Download…: Short stories");
    assert!(has_pane(&harness, "Details") && !has_pane(&harness, "Library"));
    click(&mut harness, "Agree and download (");
    wait_for_text(&mut harness, "Downloaded and checked:");
    click(&mut harness, "Back to all entries");
    assert!(has_pane(&harness, "Library") && !has_pane(&harness, "Details"));

    // The card itself, in its middle, beside its button.
    harness
        .get_by_role_and_label(Role::ListItem, "Old letters")
        .click();
    calm(&mut harness);
    expect(&harness, "Download Old letters from huggingface.co?");
    click(&mut harness, "Back to all entries");

    // The button of an entry that is here says “Details”.
    click(&mut harness, "Details: Short stories");
    assert!(has_pane(&harness, "Details"));
    expect(&harness, "Files and deleting");
}

/// Whether the control of `role` named `name` has the keyboard focus: a card and the title of its
/// details bear the same name.
fn has_keys(harness: &Harness<'static, App>, role: Role, name: &str) -> bool {
    harness
        .query_by_role_and_label(role, name)
        .is_some_and(|node| node.accesskit_node().is_focused())
}

#[test]
fn the_arrow_keys_go_from_card_to_card_and_enter_goes_into_the_details() {
    let scratch = scratch_folder("models-keys");
    let (first, _) = stories(&content(2_000, 1));
    let letters: &[(&str, &[u8])] = &[("letters.txt", b"Dear reader")];
    let second = TestEntry::dataset("data.letters", "Old letters", letters);
    let server = ModelServer::new();
    let area = area().with_library_catalog(catalog(1, &[first, second]));
    let mut harness = open(&scratch, services_with(&scratch, &server), area);
    harness
        .get_by_role_and_label(Role::ListItem, "Short stories")
        .focus();
    calm(&mut harness);
    assert!(has_keys(&harness, Role::ListItem, "Short stories"));
    harness.key_press(Key::ArrowDown);
    calm(&mut harness);
    assert!(has_keys(&harness, Role::ListItem, "Old letters"));
    // Going past a card chooses nothing yet.
    expect(&harness, "Download Short stories from huggingface.co?");

    harness.key_press(Key::Enter);
    calm(&mut harness);
    expect(&harness, "Download Old letters from huggingface.co?");
    // The keyboard is at the title, where another Enter agrees to nothing, and Tab goes on.
    assert!(has_keys(&harness, Role::Heading, "Old letters"));
    harness.key_press(Key::Enter);
    calm(&mut harness);
    assert!(server.requests().is_empty());
    harness.key_press(Key::Tab);
    calm(&mut harness);
    assert_eq!(focused(&harness).as_deref(), Some("Read the license"));
}

#[test]
fn in_a_narrow_window_the_keyboard_goes_into_the_details_and_back_to_the_card() {
    let scratch = scratch_folder("models-narrow-keys");
    let server = ModelServer::new();
    let services = services_with(&scratch, &server);
    let mut harness = open_at(NARROW, &scratch, services, area());
    press_on(&mut harness, ONLY_TO_LOOK_AT, Key::Enter);
    let name = "databricks-dolly-15k";
    harness.get_by_role_and_label(Role::ListItem, name).focus();
    calm(&mut harness);
    harness.key_press(Key::Enter);
    calm(&mut harness);
    expect(
        &harness,
        "Download databricks-dolly-15k from huggingface.co?",
    );
    assert!(has_keys(&harness, Role::Heading, name));
    // The fold is open when the cards come back.
    press_on(&mut harness, "Back to all entries", Key::Enter);
    assert!(has_keys(&harness, Role::ListItem, name));
    assert!(server.requests().is_empty());
}
