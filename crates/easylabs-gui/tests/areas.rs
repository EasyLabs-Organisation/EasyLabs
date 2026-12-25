//! The six areas: chosen by mouse in the header and in the rail, and by Ctrl+1 to Ctrl+6; the
//! rail in narrow and low windows and with large text; the empty state of an area that needs a
//! project, whose main button opens the last one; the menu behind the name of the project; rest in
//! every area; tabs in a narrow window.

mod common;

use common::{
    PATIENCE, WIDE, create_project, create_project_in, fake_core, filled::filled_buttons,
    gated::GatedCore, harness, open_project, press, project_folder, save_settings, scratch_folder,
    services, services_of,
};
use easylabs_egui_kit::testing::{assert_idle, drawn_rows, region_rect};
use easylabs_egui_kit::theme_of;
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::{Area, Arrangement, Navigation};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Shape, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::{Duration, Instant};

const NAMES: [(Area, &str); 6] = [
    (Area::Start, "Start"),
    (Area::Design, "Design"),
    (Area::Data, "Data"),
    (Area::Train, "Train"),
    (Area::Compare, "Compare"),
    (Area::Library, "Library"),
];

#[test]
fn every_area_opens_by_mouse_in_the_header() {
    let scratch = scratch_folder("mouse-header");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::TopBar;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    assert!(
        region_rect(&harness, "Areas").is_none(),
        "no rail in this mode"
    );
    for (area, name) in NAMES.iter().rev() {
        harness.get_by_role_and_label(Role::Button, name).click();
        harness.run();
        assert_eq!(harness.state().state().area, *area);
    }
}

#[test]
fn every_area_opens_by_mouse_in_the_rail() {
    let scratch = scratch_folder("mouse-rail");
    save_settings(&scratch, |settings| {
        settings.workspace.navigation = Navigation::Rail;
    });
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    let rail = region_rect(&harness, "Areas").expect("the rail is shown");
    for (area, name) in NAMES.iter().rev() {
        let button = harness.get_by_role_and_label(Role::Button, name);
        assert!(rail.contains_rect(button.rect()), "{name} is in the rail");
        button.click();
        harness.run();
        assert_eq!(harness.state().state().area, *area);
    }
}

/// With large text the rail is as wide as its longest name: none is broken into two lines or
/// cut short.
#[test]
fn a_name_in_the_rail_takes_one_line_with_large_text_too() {
    for language in [Language::En, Language::De] {
        let scratch = scratch_folder("rail-large");
        save_settings(&scratch, |settings| {
            settings.language = Some(language);
            settings.workspace.navigation = Navigation::Rail;
            settings.appearance.text_size_percent = 200;
        });
        let harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
        let texts = harness.state().texts();
        let names = Area::ALL.map(|area| texts.text(&format!("area.{}", area.name())));
        let heights = names.each_ref().map(|name| {
            let button = harness.get_by_role_and_label(Role::Button, name);
            button.rect().height()
        });
        let line = theme_of(&harness.ctx).fonts().button;
        assert!(
            heights.iter().all(|height| *height < 2.0 * line),
            "{language:?}: {heights:?} for letters {line} high"
        );
        let written = written_in(&harness, &texts.text("shell.areas"));
        for name in &names {
            assert!(
                written.contains(name),
                "{language:?}: {name} in {written:?}"
            );
        }
    }
}

/// The rows of text to be seen in the region `name`.
fn written_in(harness: &Harness<'_, App>, name: &str) -> Vec<String> {
    let region = region_rect(harness, name).expect("the region is shown");
    drawn_rows(harness, |_| false)
        .into_iter()
        .filter(|row| region.contains(row.ink.center()))
        .map(|row| row.text)
        .collect()
}

/// A narrow window keeps its room for the area: the rail shows the pictures alone. A screen
/// reader still reads every name, and the tip of a button tells it too.
#[test]
fn a_narrow_window_has_a_rail_of_pictures_that_keep_their_names() {
    let scratch = scratch_folder("rail-narrow");
    save_settings(&scratch, |_| {});
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    let wide = region_rect(&harness, "Areas").unwrap();
    assert!(written_in(&harness, "Areas").contains(&"Library".to_owned()));
    harness.set_size(vec2(480.0, 360.0));
    harness.run();
    let rail = region_rect(&harness, "Areas").unwrap();
    assert!(
        rail.width() < wide.width() / 2.0,
        "{rail:?} beside {wide:?}"
    );
    let written = written_in(&harness, "Areas");
    assert!(written.is_empty(), "{written:?}");
    for (number, (area, name)) in NAMES.iter().enumerate().rev() {
        let button = harness.get_by_role_and_label(Role::Button, name);
        assert!(
            rail.contains_rect(button.rect()),
            "{name} without scrolling"
        );
        let tip = button.accesskit_node().description().unwrap_or_default();
        let head = format!("{name} (Ctrl+{})", number + 1);
        assert!(tip.starts_with(&head), "{name}: {tip}");
        button.click();
        harness.run();
        assert_eq!(harness.state().state().area, *area);
    }
}

/// The settings are no area: they stand at the right end of the header, not in the rail, and open
/// a window.
#[test]
fn the_settings_open_from_the_right_end_of_the_header() {
    let scratch = scratch_folder("header-settings");
    save_settings(&scratch, |_| {});
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    let rail = region_rect(&harness, "Areas").unwrap();
    let header = region_rect(&harness, "Header").unwrap();
    // There is one such button, so none is left in the rail.
    let settings = harness.get_by_role_and_label(Role::Button, "Settings");
    let place = settings.rect();
    assert!(header.contains_rect(place), "{place:?} in {header:?}");
    assert!(!rail.intersects(place), "{place:?} beside {rail:?}");
    let view = harness.get_by_role_and_label(Role::Button, "View").rect();
    assert!(place.left() > view.right(), "{place:?} after {view:?}");
    settings.click();
    common::wait_until_idle(&mut harness);
    harness.get_by_role_and_label(Role::Window, "Settings");
}

/// A window too low for every button of the rail scrolls it, up to the last area at its end.
#[test]
fn in_a_low_window_the_whole_rail_is_in_reach() {
    let scratch = scratch_folder("rail-low");
    save_settings(&scratch, |settings| {
        settings.appearance.text_size_percent = 200;
    });
    let size = vec2(480.0, 360.0);
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), size);
    for name in ["Library", "Start", "Library"] {
        harness
            .get_by_role_and_label(Role::Button, name)
            .scroll_to_me();
        harness.run();
        let rail = region_rect(&harness, "Areas").unwrap().expand(1.0);
        let place = harness.get_by_role_and_label(Role::Button, name).rect();
        assert!(rail.contains_rect(place), "{name} at {place:?} in {rail:?}");
    }
}

#[test]
fn ctrl_and_a_digit_opens_each_area() {
    let scratch = scratch_folder("ctrl-digit");
    save_settings(&scratch, |_| {});
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    let keys = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
    ];
    for (key, (area, _)) in keys.into_iter().zip(NAMES).rev() {
        press(&mut harness, Modifiers::CTRL, key);
        assert_eq!(harness.state().state().area, area);
    }
}

#[test]
fn an_area_that_needs_a_project_says_so_and_offers_the_way() {
    let scratch = scratch_folder("needs-project");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    harness.get_by_role_and_label(Role::Group, "Train needs a project");
    assert!(region_rect(&harness, "Loss curve").is_none());

    harness
        .get_by_role_and_label(Role::Button, "Open project…")
        .click();
    common::settle(&mut harness, "the project opens and its work ends", |app| {
        app.state().project.is_some() && !app.is_busy()
    });
    assert!(harness.query_by_label("Train needs a project").is_none());
    assert!(region_rect(&harness, "Loss curve").is_some());
    harness.get_by_label("Project Demo");
}

/// Whoever comes back goes on with the project opened last: one click, without a folder to
/// look for, and the area that was asked for is shown.
#[test]
fn the_project_opened_last_is_the_main_way_out_of_an_area_without_one() {
    let scratch = scratch_folder("needs-project-last");
    let last = scratch.join("Four experts");
    save_settings(&scratch, |settings| {
        let older = scratch.join("An older one");
        settings.recent_projects = [&last, &older]
            .map(|folder| folder.display().to_string())
            .to_vec();
    });
    let core = fake_core(Duration::ZERO);
    create_project_in(&core, &last);
    // The folder dialog would choose this one.
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    let main = "Open “Four experts”";
    assert_eq!(filled_buttons(&harness), [main]);
    let folder = harness
        .get_by_role_and_label(Role::Button, main)
        .accesskit_node()
        .description();
    assert_eq!(folder, Some(last.display().to_string()));
    let both = ["New project from a template…", "Open project…"]
        .map(|label| harness.get_by_role_and_label(Role::Button, label).rect());
    assert!(
        both[0].right() < both[1].left() && (both[0].center().y - both[1].center().y).abs() < 1.0,
        "side by side: {both:?}"
    );

    harness.get_by_role_and_label(Role::Button, main).click();
    common::settle(&mut harness, "the project opens and its work ends", |app| {
        app.state().project.is_some() && !app.is_busy()
    });
    let state = harness.state().state();
    assert_eq!(state.project.as_ref().unwrap().info.folder, last);
    assert_eq!(state.area, Area::Train);
    assert!(region_rect(&harness, "Loss curve").is_some());
}

#[test]
fn without_a_project_opened_before_a_new_one_is_the_main_way() {
    let scratch = scratch_folder("needs-project-first");
    save_settings(&scratch, |_| {});
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    let main = "New project from a template…";
    assert_eq!(filled_buttons(&harness), [main]);
    harness.get_by_role_and_label(Role::Button, "Open project…");
    harness.get_by_role_and_label(Role::Button, main).click();
    common::wait_until_idle(&mut harness);
    assert_eq!(harness.state().state().area, Area::Start);
}

/// One project is opened at a time: a second click asks for nothing.
#[test]
fn while_a_project_opens_no_other_one_can_be_asked_for() {
    let scratch = scratch_folder("needs-project-busy");
    save_settings(&scratch, |settings| {
        settings.recent_projects = vec![project_folder(&scratch).display().to_string()];
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let (core, gate) = GatedCore::new(core);
    let mut harness = harness(services_of(core, &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    let ways = [
        "Open “project”",
        "New project from a template…",
        "Open project…",
    ];
    let can_be_chosen = |harness: &Harness<'_, App>| {
        ways.map(|label| {
            let button = harness.get_by_role_and_label(Role::Button, label);
            !button.accesskit_node().is_disabled()
        })
    };
    assert_eq!(can_be_chosen(&harness), [true; 3]);
    harness.get_by_role_and_label(Role::Button, ways[0]).click();
    harness.step();
    gate.wait_for_arrival();
    harness.step();
    assert_eq!(can_be_chosen(&harness), [false; 3]);

    gate.open();
    common::settle(&mut harness, "the project opens and its work ends", |app| {
        app.state().project.is_some() && !app.is_busy()
    });
    assert!(harness.query_by_label("Train needs a project").is_none());
}

#[test]
fn in_a_low_window_large_text_leaves_both_ways_to_a_project_in_reach() {
    let scratch = scratch_folder("needs-project-low");
    save_settings(&scratch, |settings| {
        settings.appearance.text_size_percent = 200;
    });
    let size = vec2(480.0, 450.0);
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), size);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    let header = region_rect(&harness, "Header").unwrap();
    let status_bar = region_rect(&harness, "Status bar").unwrap();
    for label in ["New project from a template…", "Open project…"] {
        harness
            .get_by_role_and_label(Role::Button, label)
            .scroll_to_me();
        harness.run();
        let place = harness.get_by_role_and_label(Role::Button, label).rect();
        assert!(
            header.bottom() <= place.top() && place.bottom() <= status_bar.top(),
            "{label} at {place:?}"
        );
    }
}

/// Waits until the area on screen rests: the library reads its files when it is first shown, on
/// a runner of its own, and the end of that wakes the window.
#[track_caller]
fn wait_until_read(harness: &mut Harness<'_, App>) {
    const READING: &str = "Reading the library on this computer…";
    let started = Instant::now();
    // The library says it at the place of what is read, and the status bar as well.
    while harness.query_all_by_label(READING).next().is_some() {
        assert!(started.elapsed() < PATIENCE, "gave up waiting: {READING}");
        std::thread::sleep(Duration::from_millis(1));
        harness.step();
    }
    common::wait_until_idle(harness);
}

#[test]
fn every_area_rests_with_and_without_a_project() {
    let scratch = scratch_folder("rest");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    let keys = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
    ];
    for key in keys {
        press(&mut harness, Modifiers::CTRL, key);
        wait_until_read(&mut harness);
        assert_idle(&mut harness);
    }
    open_project(&mut harness);
    common::wait_until_idle(&mut harness);
    for key in keys {
        press(&mut harness, Modifiers::CTRL, key);
        wait_until_read(&mut harness);
        assert_idle(&mut harness);
    }
}

#[test]
fn a_narrow_window_shows_the_panes_as_tabs() {
    let scratch = scratch_folder("narrow");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let size = vec2(700.0, 600.0);
    let mut harness = harness(services(core, &scratch), size);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    assert!(
        region_rect(&harness, "Graph").is_some(),
        "the model comes first"
    );
    for tab in ["Blocks", "Graph", "Inspector", "Source"] {
        harness.get_by_role_and_label(Role::Button, tab).click();
        harness.run();
        let pane = region_rect(&harness, tab).unwrap_or_else(|| panic!("{tab} is shown"));
        assert!(pane.width() > 500.0, "{tab} gets the width: {pane:?}");
    }
    assert!(
        region_rect(&harness, "Graph").is_none(),
        "one pane at a time"
    );
}

/// From every area one gets to another project: behind the name of the open one stand those
/// opened before it, and the ways to a new one, to another folder and to none.
#[test]
fn the_name_of_the_project_leads_to_the_other_ones() {
    let scratch = scratch_folder("project-menu");
    let before = scratch.join("Four experts");
    save_settings(&scratch, |settings| {
        settings.recent_projects = vec![before.display().to_string()];
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    create_project_in(&core, &before);
    let mut harness = harness(services(core, &scratch), WIDE);
    let click = |harness: &mut Harness<'_, App>, button: &str| {
        harness.get_by_role_and_label(Role::Button, button).click();
        common::wait_until_idle(harness);
    };
    let offered = |harness: &Harness<'_, App>, button: &str| {
        let found = harness.query_by_role_and_label(Role::Button, button);
        found.is_some()
    };
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    click(&mut harness, "Project Demo");
    for way in [
        "New project from a template…",
        "Open project…",
        "Change limits…",
        "Close project",
    ] {
        assert!(offered(&harness, way), "{way}");
    }
    // The open one, called after its folder like the others, is not among them.
    assert!(!offered(&harness, "project"));
    click(&mut harness, "Four experts");
    common::settle(&mut harness, "the other project opens", |app| {
        let project = app.state().project.as_ref();
        project.is_some_and(|project| project.info.folder == before) && !app.is_busy()
    });
    assert_eq!(harness.state().state().area, Area::Train);
    assert!(!offered(&harness, "Close project"), "the menu is closed");

    click(&mut harness, "Project Demo");
    assert!(offered(&harness, "project"), "now the one from before");
    click(&mut harness, "Close project");
    assert!(harness.state().state().project.is_none());
    click(&mut harness, "Choose a project");
    assert!(!offered(&harness, "Close project"), "nothing to close");
    assert!(!offered(&harness, "Change limits…"), "no project has any");
    assert!(offered(&harness, "Four experts") && offered(&harness, "project"));
}

/// Every page of Start begins with a title of its own, so the pane around it shows none; for a
/// screen reader it has its name all the same. Where panes are moved by their headers, each has
/// one.
#[test]
fn the_main_pane_of_start_shows_no_title_above_the_one_of_its_page() {
    for (arrangement, titled) in [(Arrangement::Simple, false), (Arrangement::Expert, true)] {
        let scratch = scratch_folder(&format!("start-title-{arrangement:?}"));
        save_settings(&scratch, |settings| {
            settings.workspace.arrangement = arrangement;
            // With it Start has a second pane, whose header stays.
            settings.recent_projects = vec!["Q:/nowhere/old-project".to_owned()];
        });
        let harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
        assert!(region_rect(&harness, "Learn and begin").is_some());
        let title = harness.query_by_role_and_label(Role::Label, "Learn and begin");
        assert_eq!(title.is_some(), titled, "{arrangement:?}");
        harness.get_by_role_and_label(Role::Label, "Recent projects");
    }
}

/// The tabs lie flat on the ground of the panes. A bar below its title, and not a colour alone,
/// marks the one whose pane is shown.
#[test]
fn only_the_tab_of_the_pane_shown_has_a_bar_below_its_title() {
    const TABS: [&str; 4] = ["Blocks", "Graph", "Inspector", "Source"];
    let scratch = scratch_folder("tab-bar");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), vec2(700.0, 600.0));
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    let accent = theme_of(&harness.ctx).color(ColorRole::Accent);
    for shown in TABS {
        harness.get_by_role_and_label(Role::Button, shown).click();
        harness.run();
        // Off the tabs, so that none of them shows as pointed at.
        harness.hover_at(pos2(350.0, 400.0));
        harness.run();
        let marked = TABS.map(|name| {
            let tab = harness.get_by_role_and_label(Role::Button, name).rect();
            harness.output().shapes.iter().any(|clipped| {
                let Shape::Rect(bar) = &clipped.shape else {
                    return false;
                };
                bar.fill == accent
                    && (bar.rect.bottom() - tab.bottom()).abs() < 1.0
                    && (bar.rect.width() - tab.width()).abs() < 1.0
                    && (bar.rect.center().x - tab.center().x).abs() < 1.0
            })
        });
        assert_eq!(marked, TABS.map(|name| name == shown), "{shown}");
    }
}

#[test]
fn a_row_of_tabs_ends_where_the_headers_beside_it_end() {
    for percent in [100, 150] {
        let scratch = scratch_folder("tabs-beside");
        save_settings(&scratch, |settings| {
            settings.appearance.text_size_percent = percent;
        });
        let core = fake_core(Duration::ZERO);
        create_project(&core, &scratch);
        let mut harness = harness(services(core, &scratch), WIDE);
        open_project(&mut harness);
        press(&mut harness, Modifiers::CTRL, Key::Num2);
        let header = theme_of(&harness.ctx).metrics().header_height;
        let graph = region_rect(&harness, "Graph").unwrap();
        let below_tabs = region_rect(&harness, "Inspector").unwrap();
        let difference = below_tabs.top() - (graph.top() + header);
        assert!(difference.abs() < 1.5, "{percent} %: {difference}");
    }
}

#[test]
fn a_row_of_tabs_is_higher_than_its_text() {
    for percent in [100, 200] {
        let scratch = scratch_folder("tabs-large");
        save_settings(&scratch, |settings| {
            settings.appearance.text_size_percent = percent;
        });
        let core = fake_core(Duration::ZERO);
        create_project(&core, &scratch);
        let mut harness = harness(services(core, &scratch), vec2(700.0, 600.0));
        open_project(&mut harness);
        press(&mut harness, Modifiers::CTRL, Key::Num2);
        harness.get_by_role_and_label(Role::Button, "Graph").click();
        harness.run();
        let letters = theme_of(&harness.ctx).fonts().button;
        let tab = harness.get_by_role_and_label(Role::Button, "Graph").rect();
        assert!(
            tab.height() >= letters + 4.0,
            "{percent} %: {tab:?} for letters {letters} high"
        );
        let pane = region_rect(&harness, "Graph").unwrap();
        assert!(pane.top() >= tab.bottom() - 1.0, "{pane:?} below {tab:?}");
    }
}
