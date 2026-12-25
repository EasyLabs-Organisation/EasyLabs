//! The lessons measure themselves against the places the window has really built: the list
//! comes from the views of the window ([`AreaView::built`], [`WindowView::built`]), and this
//! test holds every view to what it draws. A view that draws the placeholder "not built yet"
//! must say it is not built, and a view that draws anything else must say it is; so the list
//! cannot fall behind when an area is built, nor run ahead of it.

mod common;

use common::{
    PATIENCE, WIDE, create_project, fake_core, harness_with, open_project, save_settings,
    scratch_folder, services,
};
use easylabs_gui::windows::TryOutWindow;
use easylabs_gui::{App, AreaContext, AreaView, Areas, BuiltPlaces, not_built_yet};
use easylabs_learn::{Catalog, Place};
use easylabs_workbench::{Area, Navigation, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Ui};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// What an area draws while it cannot be used yet: the placeholder of an area that is not
/// built, and the card of Design while no computing core reads and writes graphs.
const NOT_USABLE_YET: [&str; 2] = [": not built yet", "Graphs cannot be opened yet"];

/// The place of the lessons that `area` is.
fn place_of(area: Area) -> Place {
    match area {
        Area::Start => Place::Start,
        Area::Design => Place::Design,
        Area::Data => Place::Data,
        Area::Train => Place::Train,
        Area::Compare => Place::Compare,
        Area::Library => Place::Library,
    }
}

/// The key that shows `area`.
fn key_of(area: Area) -> Key {
    match area {
        Area::Start => Key::Num1,
        Area::Design => Key::Num2,
        Area::Data => Key::Num3,
        Area::Train => Key::Num4,
        Area::Compare => Key::Num5,
        Area::Library => Key::Num6,
    }
}

fn shown_containing(harness: &Harness<'_, App>, part: &str) -> bool {
    harness
        .root()
        .query_all_by(|node| {
            node.label().is_some_and(|label| label.contains(part))
                || node.value().is_some_and(|value| value.contains(part))
        })
        .next()
        .is_some()
}

/// Steps frames until `done` holds or the patience ends.
fn until(harness: &mut Harness<'_, App>, done: impl Fn(&Harness<'_, App>) -> bool) -> bool {
    let started = Instant::now();
    loop {
        harness.step();
        if done(harness) {
            harness.run();
            return true;
        }
        if started.elapsed() > PATIENCE {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A window with the areas of `make`, a project open, in English.
fn window(test: &str, make: fn() -> Areas) -> Harness<'static, App> {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |settings| {
        settings.language = Some(easylabs_i18n::Language::En);
        settings.workspace.navigation = Navigation::TopBar;
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness_with(services(core, &scratch), make(), WIDE);
    open_project(&mut harness);
    harness
}

/// Shows every area of the window of `make` and compares what it draws with what the list
/// made from the same views says; returns the places where they disagree, and the places
/// that draw the placeholder.
fn disagreements(test: &str, make: fn() -> Areas) -> (Vec<String>, HashSet<Place>) {
    let listed = BuiltPlaces::of(&make(), &TryOutWindow::default());
    let mut harness = window(test, make);
    let mut wrong = Vec::new();
    let mut placeholders = HashSet::new();
    for area in Area::ALL {
        harness.key_press_modifiers(Modifiers::CTRL, key_of(area));
        harness.run();
        assert_eq!(harness.state().state().area, area);
        let placeholder = NOT_USABLE_YET
            .iter()
            .any(|says| shown_containing(&harness, says));
        if placeholder {
            placeholders.insert(place_of(area));
        }
        if listed.has(place_of(area)) == placeholder {
            wrong.push(format!(
                "{area:?}: draws {}, the list says {}",
                if placeholder {
                    "the placeholder"
                } else {
                    "the area"
                },
                if placeholder { "built" } else { "not built" }
            ));
        }
    }
    // The window "Try it", from Start.
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num1);
    harness.run();
    harness.key_press_modifiers(Modifiers::CTRL, Key::T);
    assert!(
        until(&mut harness, |harness| harness.state().state().try_out_open),
        "\"Try it\" opens"
    );
    let placeholder = shown_containing(&harness, "not built yet");
    if placeholder {
        placeholders.insert(Place::TryOut);
    }
    if listed.has(Place::TryOut) == placeholder {
        wrong.push(format!(
            "TryOut: draws {}, the list says {}",
            if placeholder {
                "the placeholder"
            } else {
                "the window"
            },
            if placeholder { "built" } else { "not built" }
        ));
    }
    (wrong, placeholders)
}

#[test]
fn every_place_is_listed_as_built_exactly_when_its_view_is_not_a_placeholder() {
    let (wrong, placeholders) = disagreements("places-standard", Areas::standard);
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        BuiltPlaces::standard(),
        BuiltPlaces::of(&Areas::standard(), &TryOutWindow::default())
    );
    // Today: Design cannot be used without a computing core; everything else is built.
    assert_eq!(placeholders, HashSet::from([Place::Design]));
    // Every lesson that ships is a preview exactly where its places draw the placeholder.
    let catalog = Catalog::builtin().unwrap();
    for lesson in catalog.lessons() {
        let missing: HashSet<Place> = lesson
            .missing_places(|place| BuiltPlaces::standard().has(place))
            .into_iter()
            .collect();
        let drawn: HashSet<Place> = lesson
            .places()
            .into_iter()
            .filter(|place| placeholders.contains(place))
            .collect();
        assert_eq!(missing, drawn, "lesson {}", lesson.id);
    }
}

/// The area Train as it will be one day, whose view still says it is a placeholder.
struct TrainBuiltButNotListed;

impl AreaView for TrainBuiltButNotListed {
    fn area(&self) -> Area {
        Area::Train
    }

    fn built(&self) -> bool {
        false
    }

    fn pane_ui(&mut self, ui: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {
        ui.label("Recipe, devices and runs");
    }
}

/// A placeholder for Design whose view says it is built.
struct DesignListedButPlaceholder;

impl AreaView for DesignListedButPlaceholder {
    fn area(&self) -> Area {
        Area::Design
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        not_built_yet(ui, pane, ctx);
    }
}

/// An area built and listed as built.
struct TrainBuilt;

impl AreaView for TrainBuilt {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, ui: &mut Ui, _: PaneKind, _: &mut AreaContext<'_>) {
        ui.label("Recipe, devices and runs");
    }
}

#[test]
fn the_check_finds_an_area_built_but_not_listed_and_one_listed_but_not_built() {
    let (wrong, _) = disagreements("places-unlisted", || {
        Areas::standard().with(Box::new(TrainBuiltButNotListed))
    });
    assert_eq!(wrong, ["Train: draws the area, the list says not built"]);
    let (wrong, _) = disagreements("places-unbuilt", || {
        Areas::standard().with(Box::new(DesignListedButPlaceholder))
    });
    assert_eq!(
        wrong,
        ["Design: draws the placeholder, the list says built"]
    );
    let (wrong, placeholders) = disagreements("places-train", || {
        Areas::standard().with(Box::new(TrainBuilt))
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(!placeholders.contains(&Place::Train));
    assert!(
        BuiltPlaces::of(
            &Areas::standard().with(Box::new(TrainBuilt)),
            &TryOutWindow::default()
        )
        .has(Place::Train)
    );
}

/// An area that is not built: it says so and draws the placeholder.
struct NotBuilt(Area);

impl AreaView for NotBuilt {
    fn area(&self) -> Area {
        self.0
    }

    fn built(&self) -> bool {
        false
    }

    fn pane_ui(&mut self, ui: &mut Ui, pane: PaneKind, ctx: &mut AreaContext<'_>) {
        not_built_yet(ui, pane, ctx);
    }
}

/// The standard areas with Data and Train as placeholders.
fn without_data_and_train() -> Areas {
    Areas::standard()
        .with(Box::new(NotBuilt(Area::Data)))
        .with(Box::new(NotBuilt(Area::Train)))
}

/// A window with the areas of `make` in which the first lesson is open at its first step.
fn first_lesson(test: &str, make: fn() -> Areas) -> Harness<'static, App> {
    const OPEN: &str = "Open “Train your first model”";
    let mut harness = window(test, make);
    harness.key_press_modifiers(Modifiers::CTRL, Key::Num1);
    let read = until(&mut harness, |harness| {
        harness
            .query_by_role_and_label(Role::Button, OPEN)
            .is_some()
    });
    assert!(read, "the lessons are read");
    assert!(
        !shown_containing(&harness, "preview"),
        "the list leaves it to the lesson to say what does not work"
    );
    harness
        .get_by_role_and_label(Role::Button, OPEN)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, OPEN).click();
    harness.run();
    harness
}

#[test]
fn the_lessons_follow_the_list_of_the_window_they_are_in() {
    /// The name of the pictures, the areas of the window, and what the lesson says is missing.
    type Window = (&'static str, fn() -> Areas, &'static str);
    let windows: [Window; 3] = [
        ("places-lessons-standard", Areas::standard, "Design"),
        (
            "places-lessons-missing",
            without_data_and_train,
            "Design, Data, Train",
        ),
        (
            "places-lessons-train",
            || without_data_and_train().with(Box::new(TrainBuilt)),
            "Design, Data",
        ),
    ];
    for (test, make, missing) in windows {
        let harness = first_lesson(test, make);
        let says = format!(
            "This version of EasyLabs does not have these places yet: {missing}. Steps there are a preview: you can read them, but not do them here."
        );
        assert!(shown_containing(&harness, &says), "{test}: {missing}");
    }
}
