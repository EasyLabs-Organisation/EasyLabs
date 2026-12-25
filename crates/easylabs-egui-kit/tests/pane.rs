//! The pane: a named region with a quiet header, or without one.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_theme, region_rect, rows_on_each_other,
};
use easylabs_egui_kit::{Metrics, pane, pane_below_tab, pane_without_header, theme, theme_of};
use easylabs_theme::{Role as ColorRole, Scale, ThemeKind};
use egui::accesskit::Role;
use egui::{FontId, Rect, ScrollArea, Shape, TextFormat, TextStyle, Ui, UiBuilder, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

#[test]
fn a_pane_is_a_named_region_with_its_place_in_the_window() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        None,
        |ui, body: &mut Option<egui::Rect>| {
            let inner = pane(ui, "library", "Library", "15 of 15", |ui| {
                let _ = ui.button("Adam");
                ui.max_rect()
            });
            *body = Some(inner.inner);
        },
    );
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, SMALL.into());
    let region =
        region_rect(&harness, "Library").unwrap_or_else(|| panic!("the pane has no named region"));
    assert!(window.expand(0.5).contains_rect(region), "{region:?}");
    assert!(
        region.width() > SMALL[0] * 0.9 && region.height() > SMALL[1] * 0.9,
        "{region:?}"
    );

    // The status is the description of the region and is shown as text.
    let node = harness.get_by_role_and_label(Role::Region, "Library");
    assert_eq!(
        node.accesskit_node().description().as_deref(),
        Some("15 of 15")
    );
    harness.get_by_label("15 of 15");

    // The body lies inside the region, below the header, with padding to the edges.
    let body = harness
        .state()
        .unwrap_or_else(|| panic!("the body was not drawn"));
    let title = harness.get_by_role_and_label(Role::Label, "Library").rect();
    assert!(region.contains_rect(body), "{body:?} outside {region:?}");
    assert!(body.top() >= title.bottom(), "the body overlaps the header");
    assert!(body.left() > region.left() && body.right() < region.right());
    let button = harness.get_by_role_and_label(Role::Button, "Adam").rect();
    assert!(body.contains_rect(button));
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn two_panes_side_by_side_are_two_regions() {
    let harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        [640.0, 320.0],
        (),
        |ui, ()| {
            ui.columns(2, |columns| {
                if let [left, right] = columns {
                    pane(left, "graph", "Graph", "3 nodes", |_| ());
                    pane(right, "source", "Source", "12 lines", |_| ());
                }
            });
        },
    );
    let graph = region_rect(&harness, "Graph").unwrap_or_else(|| panic!("no Graph region"));
    let source = region_rect(&harness, "Source").unwrap_or_else(|| panic!("no Source region"));
    let shared = graph.intersect(source);
    assert!(
        shared.width() <= 0.5 || shared.height() <= 0.5,
        "{graph:?} / {source:?}"
    );
    assert!(graph.right() <= source.left() + 0.5);
}

/// Whether a pane named "Blocks" in a window `width` wide shows its `status`; no text of it may
/// lie on another one.
fn shows_status(width: u16, status: &'static str) -> bool {
    let size = [f32::from(width), 120.0];
    let harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        size,
        (),
        move |ui, ()| {
            pane(ui, "blocks", "Blocks", status, |_| ());
        },
    );
    let rows = drawn_rows(&harness, |_| true);
    let on_each_other = rows_on_each_other(&rows, 0.5);
    assert!(
        on_each_other.is_empty(),
        "{width} wide with “{status}”: {on_each_other:?}"
    );
    let first = status.chars().next();
    rows.iter().any(|row| row.text.chars().next() == first)
}

#[test]
fn a_status_is_left_out_where_it_would_lie_on_the_title() {
    for status in ["12", "all of them are ready"] {
        let shown: Vec<bool> = (48..=240)
            .step_by(8)
            .map(|width| shows_status(width, status))
            .collect();
        assert_eq!(shown.first(), Some(&false), "“{status}” in the narrowest");
        assert_eq!(shown.last(), Some(&true), "“{status}” in the widest");
        assert!(
            shown.is_sorted(),
            "“{status}” stays from the first width with room for it on: {shown:?}"
        );
    }
}

/// Twenty buttons one below the other: more than any pane of these tests shows at once.
fn buttons(ui: &mut Ui) {
    for number in 1..=20 {
        let _ = ui.button(format!("Button {number}"));
    }
}

/// What a pane said about itself when it was drawn last.
struct Drawn {
    header: Rect,
    body: Rect,
    metrics: Metrics,
}

/// A pane named "List" in a window of `size`, its body drawn by `body`.
fn list(size: [f32; 2], body: fn(&mut Ui)) -> Harness<'static, Option<Drawn>> {
    harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        size,
        None,
        move |ui, drawn| {
            let shown = pane(ui, "list", "List", "", |ui| {
                let room = ui.max_rect();
                body(ui);
                room
            });
            *drawn = Some(Drawn {
                header: shown.header,
                body: shown.inner,
                metrics: *theme(ui).metrics(),
            });
        },
    )
}

/// What the pane of [`list`] said about itself.
#[track_caller]
fn drawn<'a>(harness: &'a Harness<'_, Option<Drawn>>) -> &'a Drawn {
    harness.state().as_ref().expect("the pane was drawn")
}

/// Where the button `label` stands, in view or not.
#[track_caller]
fn button<S>(harness: &Harness<'_, S>, label: &str) -> Rect {
    harness.get_by_role_and_label(Role::Button, label).rect()
}

/// How many scroll bars are shown.
fn scroll_bars<S>(harness: &Harness<'_, S>) -> usize {
    harness.query_all_by_role(Role::ScrollBar).count()
}

#[test]
fn a_pane_below_its_tab_does_not_say_its_title_again() {
    for status in ["3 nodes", ""] {
        let harness = harness_with_theme(
            ThemeKind::Dark,
            Scale::default(),
            SMALL,
            None,
            move |ui, drawn| {
                let shown = pane_below_tab(ui, "graph", "Graph", status, |ui| ui.max_rect());
                *drawn = Some(Drawn {
                    header: shown.header,
                    body: shown.inner,
                    metrics: *theme(ui).metrics(),
                });
            },
        );
        let region = region_rect(&harness, "Graph").expect("the pane is a region");
        let title = harness.query_by_role_and_label(Role::Label, "Graph");
        assert!(title.is_none(), "“{status}”: the title stands there again");
        let Drawn {
            header,
            body,
            metrics,
        } = drawn(&harness);
        if status.is_empty() {
            assert!(!header.is_positive(), "{header:?}");
            let above = body.top() - region.top();
            assert!((above - metrics.pane_padding).abs() < 0.1, "{above}");
        } else {
            assert_eq!(header.height(), metrics.header_height);
            harness.get_by_role_and_label(Role::Label, status);
        }
    }
}

#[test]
fn a_pane_without_a_header_keeps_its_name_and_gives_its_room_to_the_body() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        None,
        |ui, drawn| {
            let shown = pane_without_header(ui, "start", "Overview", "3 projects", |ui| {
                let room = ui.max_rect();
                buttons(ui);
                room
            });
            *drawn = Some(Drawn {
                header: shown.header,
                body: shown.inner,
                metrics: *theme(ui).metrics(),
            });
        },
    );
    let region = region_rect(&harness, "Overview").expect("the pane is a region");
    let node = harness.get_by_role_and_label(Role::Region, "Overview");
    assert_eq!(
        node.accesskit_node().description().as_deref(),
        Some("3 projects")
    );
    for text in ["Overview", "3 projects"] {
        let label = harness.query_by_role_and_label(Role::Label, text);
        assert!(label.is_none(), "“{text}” stands there");
    }
    let Drawn {
        header,
        body,
        metrics,
    } = drawn(&harness);
    assert!(!header.is_positive(), "{header:?}");
    let above = body.top() - region.top();
    assert!((above - metrics.pane_padding).abs() < 0.1, "{above}");

    // It scrolls as every pane does.
    assert_eq!(scroll_bars(&harness), 1);
    harness
        .get_by_role_and_label(Role::Button, "Button 20")
        .scroll_to_me();
    harness.run();
    let last = button(&harness, "Button 20");
    assert!(region.contains_rect(last), "{last:?} outside {region:?}");
    assert_eq!(region_rect(&harness, "Overview"), Some(region));
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn the_header_is_no_bar_and_has_a_line_only_in_high_contrast() {
    for kind in ThemeKind::ALL {
        let harness = harness_with_theme(kind, Scale::default(), SMALL, None, |ui, drawn| {
            let shown = pane(ui, "list", "List", "3 of 3", |ui| ui.max_rect());
            *drawn = Some(Drawn {
                header: shown.header,
                body: shown.inner,
                metrics: *theme(ui).metrics(),
            });
        });
        let header = drawn(&harness).header;
        let mut lines = 0;
        for clipped in &harness.output().shapes {
            match &clipped.shape {
                Shape::Rect(shape) => {
                    let as_high = (shape.rect.height() - header.height()).abs() < 1.0;
                    assert!(
                        !(as_high && shape.rect.intersects(header)),
                        "{kind:?}: {shape:?} lies behind the title"
                    );
                }
                Shape::LineSegment { points, .. } => {
                    let below = points
                        .iter()
                        .all(|point| (point.y - header.bottom()).abs() < 1.0);
                    lines += usize::from(below);
                }
                _ => {}
            }
        }
        let expected = usize::from(kind == ThemeKind::HighContrast);
        assert_eq!(lines, expected, "{kind:?}");
    }
}

#[test]
fn what_goes_on_below_the_pane_fades_into_its_ground() {
    for kind in [ThemeKind::Light, ThemeKind::Dark, ThemeKind::HighContrast] {
        let mut harness = harness_with_theme(kind, Scale::default(), SMALL, (), |ui, ()| {
            pane(ui, "list", "List", "", |ui| {
                for number in 0..30 {
                    ui.label(format!("Line {number}"));
                }
            });
        });
        harness.run();
        let kit = theme_of(&harness.ctx);
        let ground = kit.color(ColorRole::PaneBg);
        let mut fades = Vec::new();
        let mut foot = 0.0_f32;
        for clipped in &harness.output().shapes {
            match &clipped.shape {
                Shape::Mesh(mesh) => {
                    fades.push((mesh.calc_bounds(), mesh.vertices.iter().map(|at| at.color)));
                }
                // The pane itself, which does not reach the edge of the window.
                Shape::Rect(pane) if pane.fill == ground => foot = foot.max(pane.rect.bottom()),
                _ => {}
            }
        }
        // Nothing stands above the first line, so there is a fade at the lower edge alone.
        let expected = usize::from(kind != ThemeKind::HighContrast);
        assert_eq!(fades.len(), expected, "{kind:?}");
        for (place, mut colours) in fades {
            assert!(
                (place.bottom() - foot).abs() < 2.0,
                "{kind:?}: {place:?} above {foot}"
            );
            assert!(
                (place.height() - kit.scroll_fade()).abs() < 1.0,
                "{place:?}"
            );
            assert!(colours.any(|colour| colour == ground), "{kind:?}");
        }
    }
}

#[test]
fn the_title_has_the_letters_of_a_heading_and_the_status_is_quieter() {
    let harness = harness_with_theme(ThemeKind::Light, Scale::default(), SMALL, (), |ui, ()| {
        // Any letters that are not those of running text.
        let size = TextStyle::Heading.resolve(ui.style()).size;
        let styles = &mut ui.style_mut().text_styles;
        styles.insert(TextStyle::Heading, FontId::monospace(size));
        pane(ui, "list", "List", "3 of 3", |_| ());
    });
    let format = |text: &str| -> TextFormat {
        let shapes = &harness.output().shapes;
        shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Text(shape) if shape.galley.text() == text => {
                    let section = shape.galley.job.sections.first();
                    section.map(|section| section.format.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("“{text}” is not drawn"))
    };
    let kit = theme_of(&harness.ctx);
    let (title, status) = (format("List"), format("3 of 3"));
    assert_eq!(title.font_id, FontId::monospace(kit.fonts().body));
    assert_eq!(title.color, kit.color(ColorRole::Text));
    assert_eq!(status.font_id, FontId::proportional(kit.fonts().small));
    assert_eq!(status.color, kit.color(ColorRole::TextMuted));
}

#[test]
fn the_bar_of_a_pane_stands_in_the_padding_and_takes_nothing_from_the_body() {
    let long = list(SMALL, buttons);
    let short = list(SMALL, |ui| {
        let _ = ui.button("One");
    });
    assert_eq!(scroll_bars(&long), 1);
    assert_eq!(scroll_bars(&short), 0);
    let body = drawn(&long).body;
    assert_eq!(body.x_range(), drawn(&short).body.x_range());
    let bar = long.get_by_role(Role::ScrollBar).rect();
    assert!(body.right() <= bar.left(), "{bar:?} lies on {body:?}");

    // What scrolls inside the body has the bars of the theme.
    let inside = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        false,
        |ui, same| {
            let bars = ui.spacing().scroll;
            *same = pane(ui, "list", "List", "", |ui| ui.spacing().scroll == bars).inner;
        },
    );
    assert!(*inside.state(), "the bars inside a pane are others");
}

#[test]
fn what_is_taller_than_the_pane_is_reached_by_scrolling() {
    let mut harness = list(SMALL, buttons);
    let region = region_rect(&harness, "List").expect("the pane is a region");
    let title = harness.get_by_role_and_label(Role::Label, "List").rect();
    assert!(button(&harness, "Button 20").top() > region.bottom());
    assert_eq!(scroll_bars(&harness), 1);

    harness
        .get_by_role_and_label(Role::Button, "Button 20")
        .scroll_to_me();
    harness.run();
    let last = button(&harness, "Button 20");
    assert!(region.contains_rect(last), "{last:?} outside {region:?}");
    // Room enough: the header stays where it is.
    let header = drawn(&harness).header;
    assert_eq!(header.min, region.min);
    assert!(last.top() >= header.bottom(), "{last:?} under {header:?}");
    let title_now = harness.get_by_role_and_label(Role::Label, "List").rect();
    assert_eq!(title_now, title);
    // What scrolls does not make the region larger than the pane.
    assert_eq!(region_rect(&harness, "List"), Some(region));
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn a_body_that_fills_the_pane_stands_as_without_scrolling() {
    // Also where a pane does not start at a whole pixel, as between dragged panes.
    for start in [8.0, 8.3, 8.5, 8.8] {
        let place = Rect::from_min_size(pos2(start, start), vec2(400.0, 251.4));
        let harness = harness_with_theme(
            ThemeKind::Dark,
            Scale::default(),
            SMALL,
            None,
            move |ui, drawn| {
                ui.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                    let shown = pane(ui, "list", "List", "", |ui| {
                        let room = ui.max_rect();
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, buttons);
                        room
                    });
                    *drawn = Some(Drawn {
                        header: shown.header,
                        body: shown.inner,
                        metrics: *theme(ui).metrics(),
                    });
                });
            },
        );
        let Drawn {
            header,
            body,
            metrics,
        } = drawn(&harness);
        let below = Rect::from_min_max(header.left_bottom(), place.max);
        let expected = below.shrink(metrics.pane_padding);
        // egui keeps places as multiples of 1/32 of a point.
        assert!(
            (body.min - expected.min).length() < 0.05 && (body.max - expected.max).length() < 0.05,
            "{start}: {body:?} instead of {expected:?}"
        );
        // The bar of the list itself, and none of the pane.
        assert_eq!(scroll_bars(&harness), 1, "{start}");
    }
}

#[test]
fn a_low_pane_scrolls_its_header_along_and_offers_the_body_its_whole_height() {
    let mut harness = list([SMALL[0], 100.0], buttons);
    let region = region_rect(&harness, "List").expect("the pane is a region");
    let Drawn {
        header,
        body,
        metrics,
    } = drawn(&harness);
    assert_eq!(header.min, region.min);
    assert_eq!(header.height(), metrics.header_height);
    let whole = region.height() - metrics.pane_padding - metrics.pane_padding;
    assert!(
        (body.height() - whole).abs() < 0.1,
        "{body:?} in {region:?}"
    );

    harness
        .get_by_role_and_label(Role::Button, "Button 20")
        .scroll_to_me();
    harness.run();
    let last = button(&harness, "Button 20");
    assert!(region.contains_rect(last), "{last:?} outside {region:?}");
    let title = harness.get_by_role_and_label(Role::Label, "List").rect();
    assert!(title.bottom() <= region.top(), "{title:?} in {region:?}");
    assert!(!drawn(&harness).header.is_positive());
    assert_eq!(region_rect(&harness, "List"), Some(region));
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn the_keyboard_and_the_folds_stay_when_the_header_lets_go() {
    let mut harness = list(SMALL, |ui| {
        ui.collapsing("More", |ui| ui.button("Inside"));
    });
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, "More")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Inside")
        .focus();
    harness.run();
    for height in [100.0, SMALL[1]] {
        harness.set_size(vec2(SMALL[0], height));
        harness.run();
        assert!(
            harness
                .get_by_role_and_label(Role::Button, "Inside")
                .is_focused(),
            "the focus is lost at a height of {height}"
        );
    }
}
