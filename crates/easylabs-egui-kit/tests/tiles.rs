//! Tiles: each is one button with one name, chosen by pointer and keyboard; those of a row are
//! equally large, and no text runs over the edge of its tile, however large and long it is.

mod common;

use common::{SMALL, tab_to};
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_settings, harness_with_theme,
    rows_on_each_other, test_settings,
};
use easylabs_egui_kit::{Density, Icon, TextSize, ThemeSettings, Tile, badge, theme_of, tile_grid};
use easylabs_theme::{Rgba8, Role, Scale, ThemeKind, contrast_ratio};
use egui::accesskit::{Role as A11yRole, Toggled};
use egui::{Color32, Key, Rect, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// Tiles with everything on them, with short and long texts and with a word longer than a
/// narrow tile.
fn samples() -> Vec<Tile<'static>> {
    vec![
        Tile::new("A small text model", "Learns to go on with a sentence.")
            .icon(Icon::Text)
            .note("About 5 minutes")
            .badge("Recommended"),
        Tile::new(
            "Sort pictures into groups, even very many of them at once",
            "Recognises what a picture shows, and says it with one word. For this it needs \
             pictures that somebody has sorted already.",
        )
        .icon(Icon::Picture),
        Tile::new("Hyperparametervisualizationworkbenches", "").note("Rarely needed"),
        Tile::new("Empty project", "For all who build it themselves.")
            .badge("For experts and others"),
    ]
}

/// The tiles of [`samples`] in a window of `size`, and the last one chosen.
fn grid(settings: ThemeSettings, size: [f32; 2]) -> Harness<'static, Option<usize>> {
    harness_with_settings(settings, size, None, |ui, chosen: &mut Option<usize>| {
        let shown = tile_grid(ui, "start", "How to begin", &samples());
        *chosen = shown.or(*chosen);
    })
}

/// The settings of a test at `percent` of the text size.
fn at(percent: u16, density: Density) -> ThemeSettings {
    ThemeSettings {
        text_size: TextSize::new(percent).unwrap(),
        density,
        ..test_settings(ThemeKind::Light, Scale::default())
    }
}

/// The places of all tiles, in their order.
fn places<S>(harness: &Harness<'_, S>) -> Vec<Rect> {
    harness
        .query_all_by_role(A11yRole::Button)
        .map(|tile| tile.rect())
        .collect()
}

/// Whether two lengths are the same but for the rounding of a computer.
fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.1
}

/// How many tiles stand beside the first one, itself included.
fn in_first_row(tiles: &[Rect]) -> usize {
    tiles
        .iter()
        .filter(|tile| same(tile.top(), tiles[0].top()))
        .count()
}

#[test]
fn a_tile_is_one_button_with_a_name_and_a_description() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        let tiles = [
            Tile::new("Small model", "Learns to go on writing.")
                .icon(Icon::Text)
                .note("5 minutes")
                .badge("Recommended"),
            Tile::new("Empty", "").name("Begin with an empty project"),
        ];
        tile_grid(ui, "start", "How to begin", &tiles);
    });
    harness.run();
    harness.get_by_role_and_label(A11yRole::Group, "How to begin");
    let tile = harness.get_by_role_and_label(A11yRole::Button, "Small model");
    assert_eq!(
        tile.accesskit_node().description().as_deref(),
        Some("Learns to go on writing. 5 minutes Recommended")
    );
    assert_eq!(tile.accesskit_node().toggled(), None);
    let other = harness.get_by_role_and_label(A11yRole::Button, "Begin with an empty project");
    assert_eq!(other.accesskit_node().description(), None);
    assert!(
        harness.query_by_role(A11yRole::Label).is_none(),
        "the texts of a tile are read a second time"
    );
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn a_tile_is_chosen_by_pointer_and_by_keyboard() {
    let mut harness = grid(at(100, Density::STANDARD), [480.0, 600.0]);
    harness
        .get_by_role_and_label(A11yRole::Button, "Empty project")
        .click();
    harness.run();
    assert_eq!(*harness.state(), Some(3));

    tab_to(&mut harness, A11yRole::Button, "A small text model", 6);
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(*harness.state(), Some(0));

    // The arrow keys go to the tile on that side.
    assert_eq!(in_first_row(&places(&harness)), 2);
    harness.key_press(Key::ArrowRight);
    harness.run();
    harness.key_press(Key::Space);
    harness.run();
    assert_eq!(*harness.state(), Some(1));
    harness.key_press(Key::ArrowDown);
    harness.run();
    harness.key_press(Key::Space);
    harness.run();
    assert_eq!(*harness.state(), Some(3));
}

#[test]
fn a_tile_that_cannot_be_chosen_says_so_and_does_nothing() {
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        None,
        |ui, chosen: &mut Option<usize>| {
            let tiles = [
                Tile::new("Later", "Needs a graphics card.").enabled(false),
                Tile::new("Now", "Runs everywhere."),
            ];
            *chosen = tile_grid(ui, "ways", "Ways", &tiles).or(*chosen);
        },
    );
    let later = harness.get_by_role_and_label(A11yRole::Button, "Later");
    assert!(later.accesskit_node().is_disabled());
    later.click();
    harness.run();
    assert_eq!(*harness.state(), None);
    harness.key_press(Key::Tab);
    harness.run();
    let now = harness.get_by_role_and_label(A11yRole::Button, "Now");
    assert!(now.is_focused(), "Tab stops at a tile that does nothing");
    assert!(!now.accesskit_node().is_disabled());
}

#[test]
fn tiles_of_a_row_are_equally_large_and_hold_all_of_their_text() {
    for percent in [85, 100, 150, 200] {
        for density in [Density::COMPACT, Density::STANDARD, Density::COMFORTABLE] {
            for width in [480.0, 1000.0] {
                let mut harness = grid(at(percent, density), [width, 2400.0]);
                harness.run();
                let place = format!("{percent} % {density:?} in {width}");
                let tiles = places(&harness);
                assert_eq!(tiles.len(), samples().len(), "{place}");
                let window = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 2400.0));
                for tile in &tiles {
                    assert!(window.contains_rect(*tile), "{place}: {tile:?}");
                    assert!(same(tile.width(), tiles[0].width()), "{place}: {tiles:?}");
                    for other in &tiles {
                        let beside = same(other.top(), tile.top());
                        let fits = !beside || same(other.height(), tile.height());
                        let apart = other == tile || !other.intersects(*tile);
                        assert!(fits && apart, "{place}: {tiles:?}");
                    }
                }
                let rows = drawn_rows(&harness, |_| false);
                assert!(rows.len() > 7, "{place}: {rows:?}");
                for row in &rows {
                    let own = tiles.iter().find(|tile| tile.contains(row.ink.center()));
                    let own = own.unwrap_or_else(|| panic!("{place}: {row:?} on no tile"));
                    let clear = theme_of(&harness.ctx).metrics().gap_s;
                    assert!(own.shrink(clear).contains_rect(row.ink), "{place}: {row:?}");
                }
                let met = rows_on_each_other(&rows, 1.0);
                assert!(met.is_empty(), "{place}: {met:?}");
            }
        }
    }
}

#[test]
fn there_are_as_many_beside_each_other_as_the_room_holds() {
    let beside = |percent, width| {
        let mut harness = grid(at(percent, Density::STANDARD), [width, 1200.0]);
        harness.run();
        in_first_row(&places(&harness))
    };
    assert_eq!(beside(100, 300.0), 1);
    assert_eq!(beside(100, 480.0), 2);
    assert_eq!(beside(100, 1200.0), 4);
    assert_eq!(beside(200, 480.0), 1);
    assert_eq!(beside(200, 1200.0), 2);
}

/// Tiles to choose one of, and the one that is chosen.
fn choice() -> Harness<'static, usize> {
    harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        0,
        |ui, chosen: &mut usize| {
            let tiles = [
                Tile::new("Quick", "A first look.").selected(*chosen == 0),
                Tile::new("Thorough", "Takes longer.").selected(*chosen == 1),
            ];
            if let Some(index) = tile_grid(ui, "how", "How long", &tiles) {
                *chosen = index;
            }
        },
    )
}

/// The indexes of the tiles that have an edge in the accent colour in the last frame.
fn marked<S>(harness: &Harness<'_, S>, tiles: &[Rect]) -> Vec<usize> {
    let accent = theme_of(&harness.ctx).color(Role::Accent);
    let has_edge = |tile: &Rect| {
        harness.output().shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                Shape::Rect(edge) if edge.stroke.color == accent
                    && !edge.stroke.is_empty()
                    && tile.expand(0.5).contains_rect(edge.rect)
            )
        })
    };
    (0..tiles.len())
        .filter(|&index| has_edge(&tiles[index]))
        .collect()
}

/// The fill of the rectangle that was painted at `place` in the last frame.
#[track_caller]
fn fill<S>(harness: &Harness<'_, S>, place: Rect) -> Color32 {
    let near =
        |rect: Rect| rect.min.distance(place.min) < 1.0 && rect.max.distance(place.max) < 1.0;
    harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Rect(shape) if near(shape.rect) => Some(shape.fill),
            _ => None,
        })
        .unwrap_or_else(|| panic!("nothing is filled at {place:?}"))
}

#[test]
fn the_chosen_tile_is_marked_and_nothing_moves() {
    let mut harness = choice();
    harness.run();
    let toggled = |harness: &Harness<'_, usize>, name| {
        let tile = harness.get_by_role_and_label(A11yRole::Button, name);
        tile.accesskit_node().toggled()
    };
    assert_eq!(toggled(&harness, "Quick"), Some(Toggled::True));
    assert_eq!(toggled(&harness, "Thorough"), Some(Toggled::False));
    let before = places(&harness);
    let letters = drawn_rows(&harness, |_| false);
    assert_eq!(marked(&harness, &before), [0]);
    let rest = fill(&harness, before[1]);

    harness.hover_at(before[1].center());
    harness.run();
    assert_ne!(fill(&harness, before[1]), rest, "no answer to the pointer");
    assert_eq!(places(&harness), before);
    assert_eq!(drawn_rows(&harness, |_| false), letters, "pointed at");

    harness
        .get_by_role_and_label(A11yRole::Button, "Thorough")
        .click();
    harness.run();
    assert_eq!(toggled(&harness, "Quick"), Some(Toggled::False));
    assert_eq!(toggled(&harness, "Thorough"), Some(Toggled::True));
    assert_eq!(marked(&harness, &before), [1]);
    assert_eq!(places(&harness), before);
    assert_eq!(drawn_rows(&harness, |_| false), letters, "chosen");
    assert_idle(&mut harness);
}

#[test]
fn one_ring_follows_the_round_corners_of_the_tile_with_the_focus() {
    let mut harness = choice();
    tab_to(&mut harness, A11yRole::Button, "Thorough", 4);
    let theme = theme_of(&harness.ctx);
    let tile = places(&harness)[1];
    let rings: Vec<_> = harness
        .output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(ring) if ring.stroke.color == theme.color(Role::FocusRing) => Some(ring),
            _ => None,
        })
        .collect();
    assert_eq!(rings.len(), 1, "{rings:?}");
    assert!(rings[0].rect.contains_rect(tile), "{rings:?} at {tile:?}");
    let metrics = theme.metrics();
    assert_eq!(
        rings[0].corner_radius,
        theme.corner(metrics.radius_m + metrics.focus_gap)
    );
}

/// How well `text` is read on `ground`, both without anything shining through.
fn contrast(text: Color32, ground: Color32) -> f32 {
    let opaque = |color: Color32| {
        assert_eq!(color.a(), u8::MAX, "{color:?}");
        Rgba8::rgb(color.r(), color.g(), color.b())
    };
    contrast_ratio(opaque(text), opaque(ground))
}

/// The contrast text needs in a theme.
fn needed(kind: ThemeKind) -> f32 {
    if kind == ThemeKind::HighContrast {
        7.0
    } else {
        4.5
    }
}

#[test]
fn the_text_of_a_tile_is_read_in_every_state() {
    for kind in ThemeKind::ALL {
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, (), |ui, ()| {
            let tiles = [
                Tile::new("Quick", "A first look.").selected(true),
                Tile::new("Thorough", "Takes longer.").selected(false),
            ];
            tile_grid(ui, "how", "How long", &tiles);
        });
        harness.run();
        let theme = theme_of(&harness.ctx);
        let tiles = places(&harness);
        let mut grounds = vec![fill(&harness, tiles[0]), fill(&harness, tiles[1])];
        harness.hover_at(tiles[1].center());
        harness.run();
        grounds.push(fill(&harness, tiles[1]));
        harness.drag_at(tiles[1].center());
        harness.run();
        grounds.push(fill(&harness, tiles[1]));
        for ground in grounds {
            for ink in [Role::Text, Role::TextMuted] {
                let read = contrast(theme.color(ink), ground);
                assert!(read >= needed(kind), "{kind} {ink:?} on {ground:?}: {read}");
            }
        }
    }
}

#[test]
fn the_word_on_a_badge_is_read_on_every_surface() {
    let roles = [
        Role::Accent,
        Role::Success,
        Role::Warning,
        Role::Danger,
        Role::Info,
        Role::Text,
        Role::TextMuted,
    ];
    for kind in ThemeKind::ALL {
        for role in roles {
            let mut harness =
                harness_with_theme(kind, Scale::default(), SMALL, (), move |ui, ()| {
                    badge(ui, "Ready", role);
                });
            harness.run();
            let theme = theme_of(&harness.ctx);
            let pill = fill(&harness, harness.get_by_label("Ready").rect());
            for surface in [Role::WindowBg, Role::PaneBg, Role::RaisedBg] {
                let ground = theme.color(surface).blend(pill);
                let read = contrast(theme.color(role), ground);
                assert!(
                    read >= needed(kind),
                    "{kind} {role:?} on {surface:?}: {read}"
                );
            }
        }
    }
}

#[test]
fn a_badge_is_a_label_as_high_as_its_text_that_never_leaves_its_room() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        ui.label("A line of text");
        badge(ui, "Ready", Role::Success);
        ui.set_max_width(120.0);
        badge(
            ui,
            "A state that needs far more words than a badge has",
            Role::Warning,
        );
    });
    harness.run();
    let line = harness.get_by_label("A line of text").rect();
    let ready = harness.get_by_label("Ready").rect();
    assert!(ready.height() <= line.height() + 4.0, "{ready:?}");
    let long = harness
        .get_by_label("A state that needs far more words than a badge has")
        .rect();
    assert!(long.width() <= 120.5, "{long:?}");
    for row in drawn_rows(&harness, |_| false) {
        let on = [line, ready, long]
            .into_iter()
            .any(|place| place.expand(1.0).contains_rect(row.ink));
        assert!(on, "{row:?}");
    }
    assert_named(&harness);
    assert_idle(&mut harness);
}
