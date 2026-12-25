//! At the smallest window (480 × 360) and at sizes above it, in English and German, with
//! the areas in the rail and in the header, in the simple and the expert arrangement:
//! nothing the window shows lies outside it, and every control has a name.
//!
//! The check reads every widget egui placed in the last frame. A widget that reaches past
//! the window, or that something in the window cut off, passes only if scrolling brings all of
//! it into view: a scroll area holds it that shows its bar in that direction and whose view is
//! at least as high as one control. Every node of the accessibility tree that takes input has a
//! name a screen reader can say; the hint in an empty field is not a name. No text is drawn on
//! another one, at the usual size and, in fewer windows, with larger text. The check itself is
//! tried on small windows made for it: what cannot be reached is found, what scrolls into view
//! is not.

mod common;
mod design_support;

use common::{
    PATIENCE, fake_core, harness, harness_with, home, press, save_settings, scratch_folder,
    services, wait_until_idle,
};
use design_support::{Setup, design, graph, node};
use easylabs_egui_kit::testing::{drawn_rows, harness_with_theme, rows_on_each_other};
use easylabs_egui_kit::theme_of;
use easylabs_graph_view::{canvas_id, space_id};
use easylabs_gui::dialogs::{FreeProfileGroup, FreeProfileQuestion};
use easylabs_gui::{App, AreaContext, AreaView, Areas, NoFonts, Services};
use easylabs_i18n::Language;
use easylabs_ir::{ParamValue, SafetyProfile};
use easylabs_theme::{Scale, ThemeKind};
use easylabs_workbench::{
    Area, Arrangement, Core, Dialog, Navigation, NewProject, PaneKind, TaskContext,
};
use egui::accesskit::{NodeId, Role};
use egui::{
    Id, Key, Label, Modifiers, Rangef, Rect, ScrollArea, Sense, Ui, UiBuilder, Vec2, ViewportEvent,
    ViewportId, WidgetRect, WidgetRects, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{AccessKitNode, NodeT as _, Queryable as _};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The widths of the grid, from the smallest the window allows.
const WIDTHS: [f32; 5] = [480.0, 600.0, 800.0, 1024.0, 1440.0];

/// The heights of the grid, from the smallest the window allows.
const HEIGHTS: [f32; 4] = [360.0, 450.0, 600.0, 900.0];

/// The sizes at which the texts are looked at when they are larger than usual.
const LARGE_TEXT_SIZES: [Vec2; 4] = [
    vec2(480.0, 600.0),
    vec2(800.0, 600.0),
    vec2(1024.0, 720.0),
    vec2(1440.0, 900.0),
];

/// The size a scene is opened at, between two sweeps.
const AT_WORK: Vec2 = vec2(1024.0, 720.0);

/// The arrow buttons with which the tab bar of `egui_tiles` scrolls when its tabs do not fit;
/// they stand in the row of the tab bar, next to the scroll area of the tabs.
const TAB_ARROWS: [&str; 2] = ["Scroll tabs left", "Scroll tabs right"];

/// How far a rectangle may reach past an edge: rounding to pixels.
const SLACK: f32 = 1.0;

/// How far two texts may reach into each other: letters have soft edges and stand on whole
/// pixels.
const TEXT_SLACK: f32 = 2.0;

/// How the window is set up for one sweep.
#[derive(Debug, Clone, Copy)]
struct Look {
    language: Language,
    navigation: Navigation,
    arrangement: Arrangement,
    /// The size of the text in percent. With larger text than usual only the texts are looked
    /// at, in the windows of [`LARGE_TEXT_SIZES`].
    text_size: u16,
}

impl Look {
    fn name(self) -> String {
        format!(
            "{:?}/{:?}/{:?}/{} %",
            self.language, self.navigation, self.arrangement, self.text_size
        )
    }
}

/// A node of the accessibility tree, as far as the checks need it.
struct Seen {
    role: Role,
    label: Option<String>,
    parent: Option<NodeId>,
    hidden: bool,
}

fn walk(
    node: &AccessKitNode<'_>,
    parent: Option<NodeId>,
    hidden: bool,
    into: &mut HashMap<NodeId, Seen>,
) {
    let (id, _) = node.locate();
    let hidden = hidden || node.is_hidden();
    into.insert(
        id,
        Seen {
            role: node.role(),
            // A text is named by what it says.
            label: node
                .label()
                .or_else(|| (node.role() == Role::Label).then(|| node.value()).flatten())
                .filter(|label| !label.trim().is_empty()),
            parent,
            hidden,
        },
    );
    for child in node.children() {
        walk(&child, Some(id), hidden, into);
    }
}

fn tree<S>(harness: &Harness<'_, S>) -> HashMap<NodeId, Seen> {
    let mut nodes = HashMap::new();
    walk(&harness.kittest_state().root(), None, false, &mut nodes);
    nodes
}

/// The nearest name at or above `id` in the accessibility tree.
fn named_above(nodes: &HashMap<NodeId, Seen>, mut id: NodeId) -> String {
    for _ in 0..64 {
        let Some(seen) = nodes.get(&id) else { break };
        if let Some(label) = &seen.label {
            return format!("{:?} “{label}”", seen.role);
        }
        match seen.parent {
            Some(parent) => id = parent,
            None => break,
        }
    }
    "the window".to_owned()
}

/// What went wrong, with the sizes it went wrong at.
#[derive(Default)]
struct Findings(BTreeMap<String, BTreeMap<String, String>>);

impl Findings {
    fn add(&mut self, what: String, size: Vec2, detail: String) {
        self.0
            .entry(what)
            .or_default()
            .entry(format!("{}×{}", size.x, size.y))
            .or_insert(detail);
    }

    /// Whether one of them is about the widget `name`.
    fn are_about(&self, name: &str) -> bool {
        let quoted = format!("“{name}”");
        self.0.keys().any(|what| what.contains(&quoted))
    }

    #[track_caller]
    fn assert_none(&self) {
        if self.0.is_empty() {
            return;
        }
        let mut report = format!("{} findings:\n", self.0.len());
        for (what, sizes) in &self.0 {
            let sizes: Vec<_> = sizes
                .iter()
                .map(|(size, detail)| {
                    if detail.is_empty() {
                        size.clone()
                    } else {
                        format!("{size}: {detail}")
                    }
                })
                .collect();
            report.push_str(&format!("- {what} [{}]\n", sizes.join("; ")));
        }
        panic!("{report}");
    }
}

/// What a scroll area shows in one direction.
#[derive(Debug, Clone, Copy)]
struct View {
    /// From where to where its view goes.
    whole: Rangef,
    /// As much of the view as what stands around the scroll area lets through.
    seen: Rangef,
}

/// What can be scrolled in the last frame.
struct Scrolled {
    /// The views that scroll what a ui holds, across and down, by that ui.
    contents: HashMap<Id, [Option<View>; 2]>,
    /// The rows of tabs of docked panes: they scroll sideways with arrow buttons, not a bar.
    tab_rows: HashSet<Id>,
}

/// From where to where `rect` goes in the direction `axis`: 0 is across, 1 is down.
fn along(rect: Rect, axis: usize) -> Rangef {
    if axis == 0 {
        rect.x_range()
    } else {
        rect.y_range()
    }
}

impl Scrolled {
    fn of(ctx: &egui::Context, widgets: &WidgetRects, nodes: &HashMap<NodeId, Seen>) -> Self {
        // A view lower or narrower than one control shows nothing anybody could use: a scroll
        // area of that size brings nothing into view.
        let least = theme_of(ctx).metrics().min_interactive - SLACK;
        let mut scrolled = Self {
            contents: HashMap::new(),
            tab_rows: HashSet::new(),
        };
        for (_, list) in widgets.layers() {
            // The widgets of a layer come in the order they were made. A scroll area makes the
            // ui with its content, fills it and then draws its bars: so the last thing made
            // directly in a ui before a bar is what the bar scrolls.
            let mut last_in: HashMap<Id, Id> = HashMap::new();
            for widget in list {
                let node = nodes.get(&widget.id.accesskit_id());
                if node.is_some_and(|seen| seen.role == Role::ScrollBar) {
                    let axis = usize::from(widget.rect.height() > widget.rect.width());
                    let view = View {
                        whole: along(widget.rect, axis),
                        seen: along(widget.interact_rect, axis),
                    };
                    if widget.visible
                        && view.whole.span() >= least
                        && let Some(content) = last_in.get(&widget.parent_id)
                    {
                        scrolled.contents.entry(*content).or_default()[axis] = Some(view);
                    }
                    continue;
                }
                last_in.insert(widget.parent_id, widget.id);
                let is_arrow = node.is_some_and(|seen| {
                    let label = seen.label.as_deref();
                    seen.role == Role::Button
                        && label.is_some_and(|label| TAB_ARROWS.contains(&label))
                });
                if is_arrow && widget.visible {
                    scrolled.add_tab_row(widgets, widget);
                }
            }
        }
        scrolled
    }

    /// Notes the row of tabs that `arrow` scrolls. An arrow sits in uis of its own size; the
    /// first wider one is the row, which holds the tabs too.
    fn add_tab_row(&mut self, widgets: &WidgetRects, arrow: &WidgetRect) {
        let mut up = arrow.parent_id;
        for _ in 0..8 {
            let Some(around) = widgets.get(up) else {
                break;
            };
            if around.rect.width() > arrow.rect.width() + SLACK {
                self.tab_rows.insert(up);
                break;
            }
            up = around.parent_id;
        }
    }

    /// Whether scrolling in the direction `axis` brings all of `widget` into view. Three
    /// things do not count: a scroll area the widget only stands beside, one whose content
    /// ends before the widget does, and one inside which something else cuts the widget off.
    fn brings_into_view(&self, widgets: &WidgetRects, widget: &WidgetRect, axis: usize) -> bool {
        let (full, seen) = (along(widget.rect, axis), along(widget.interact_rect, axis));
        let mut id = widget.id;
        for _ in 0..256 {
            let Some(at) = widgets.get(id) else {
                return false;
            };
            if let Some(view) = self.contents.get(&id).and_then(|views| views[axis]) {
                // `at` is the ui the view scrolls.
                let content = along(at.rect, axis);
                let held = content.min <= full.min + SLACK && full.max <= content.max + SLACK;
                let in_view = full.intersection(view.seen);
                let whole = in_view.span() <= SLACK
                    || (seen.min <= in_view.min + SLACK && in_view.max <= seen.max + SLACK);
                return held && whole;
            }
            if axis == 0 && self.tab_rows.contains(&at.parent_id) {
                return true;
            }
            if at.parent_id == id {
                return false;
            }
            id = at.parent_id;
        }
        false
    }
}

/// A part of the window that stays in view, with its name for assistive technology.
type Band = (&'static str, String);

/// The header and the status bar of the window.
fn bands(harness: &Harness<'_, App>) -> Vec<Band> {
    vec![
        ("header", text(harness, "shell.header")),
        ("status bar", text(harness, "shell.status_bar")),
    ]
}

/// Checks the last frame of `harness`, shown at `size`, as `scene`; nothing may be drawn over
/// `bands`.
fn check<S>(
    harness: &Harness<'_, S>,
    scene: &str,
    size: Vec2,
    bands: &[Band],
    findings: &mut Findings,
) {
    let ctx = &harness.ctx;
    let window = ctx.content_rect();
    assert!(
        (window.size() - size).length() < 0.5,
        "the window is {:?}, not {size:?}",
        window.size()
    );
    let nodes = tree(harness);
    let widgets = ctx.viewport(|viewport| viewport.prev_pass.widgets.clone());
    let scrolled = Scrolled::of(ctx, &widgets, &nodes);
    let describe = |mut id: Id| {
        for _ in 0..256 {
            if nodes.contains_key(&id.accesskit_id()) {
                return named_above(&nodes, id.accesskit_id());
            }
            match widgets.get(id) {
                Some(widget) if widget.parent_id != id => id = widget.parent_id,
                _ => break,
            }
        }
        "a widget outside the tree".to_owned()
    };

    for (layer, list) in widgets.layers() {
        let to_global = ctx.layer_transform_to_global(*layer);
        for placed in list {
            if !placed.visible {
                continue;
            }
            let widget = match to_global {
                Some(transform) => placed.transform(transform),
                None => *placed,
            };
            let full = widget.rect;
            if !full.is_finite() || !full.is_positive() {
                continue;
            }
            let seen = widget.interact_rect;
            if seen.is_positive() && !window.expand(SLACK).contains_rect(seen) {
                findings.add(
                    format!("{scene}: drawn outside the window: {}", describe(widget.id)),
                    size,
                    rect_text(seen),
                );
            }
            for (axis, name) in [(0, "across"), (1, "down")] {
                let cut = full.min[axis] < seen.min[axis] - SLACK
                    || full.max[axis] > seen.max[axis] + SLACK;
                if cut && !scrolled.brings_into_view(&widgets, placed, axis) {
                    let own = nodes
                        .get(&widget.id.accesskit_id())
                        .map_or_else(|| "no node".to_owned(), |seen| format!("{:?}", seen.role));
                    findings.add(
                        format!(
                            "{scene}: cut off {name} with nothing to scroll: {}",
                            describe(widget.id)
                        ),
                        size,
                        format!("{own} {} seen {}", rect_text(full), rect_text(seen)),
                    );
                }
            }
        }
    }

    // The header and the status bar stay in view: nothing else of the window's own layer
    // (the rail and the docked panes; windows and questions float above on layers of their
    // own) is drawn over the room they take.
    let bands: Vec<(&str, NodeId, Rect)> = bands
        .iter()
        .filter_map(|(name, label)| {
            let region = harness.query_by_role_and_label(Role::Region, label)?;
            let found = (*name, region.accesskit_node().locate().0, region.rect());
            Some(found)
        })
        .collect();
    let inside = |mut id: Id, band: NodeId| {
        let mut node = None;
        for _ in 0..256 {
            if nodes.contains_key(&id.accesskit_id()) {
                node = Some(id.accesskit_id());
                break;
            }
            match widgets.get(id) {
                Some(widget) if widget.parent_id != id => id = widget.parent_id,
                _ => break,
            }
        }
        for _ in 0..64 {
            match node {
                Some(at) if at == band => return true,
                Some(at) => node = nodes.get(&at).and_then(|seen| seen.parent),
                None => return false,
            }
        }
        false
    };
    for (layer, list) in widgets.layers() {
        if layer.order != egui::Order::Background {
            continue;
        }
        for widget in list {
            let seen = widget.interact_rect.shrink(SLACK);
            if !widget.visible || !seen.is_positive() {
                continue;
            }
            for (name, band, rect) in &bands {
                // What holds the whole band (the window, the panel around it) is not drawn
                // over it.
                let holds = widget.interact_rect.expand(SLACK).contains_rect(*rect);
                if seen.intersects(*rect) && !holds && !inside(widget.id, *band) {
                    findings.add(
                        format!("{scene}: drawn over the {name}: {}", describe(widget.id)),
                        size,
                        format!("{} over {}", rect_text(seen), rect_text(*rect)),
                    );
                }
            }
        }
    }

    for (id, seen) in &nodes {
        if !seen.hidden && egui::accessibility::is_input(seen.role) && seen.label.is_none() {
            let place = seen.parent.map_or_else(
                || "the window".to_owned(),
                |parent| named_above(&nodes, parent),
            );
            findings.add(
                format!("{scene}: a {:?} without a name in {place}", seen.role),
                size,
                format!("{id:?}"),
            );
        }
    }
    check_texts(harness, scene, size, findings);
}

/// Finds the texts that are drawn on other texts in the last frame. The ground of a window, a
/// menu or a tip hides what lies below it. So does every ground on the canvas of a graph, where
/// blocks and cards lie on each other as a person puts them. Anywhere else a ground hides
/// nothing: a badge that came to lie on a name is a fault, whether it has a ground or not.
fn check_texts<S>(harness: &Harness<'_, S>, scene: &str, size: Vec2, findings: &mut Findings) {
    let ctx = &harness.ctx;
    let floating: Vec<Rect> = ctx.memory(|memory| {
        let areas = memory.areas();
        memory
            .layer_ids()
            .filter(|layer| areas.is_visible(layer))
            .filter_map(|layer| memory.area_rect(layer.id))
            .collect()
    });
    let canvases: Vec<Rect> = ctx.viewport(|viewport| {
        [canvas_id(GRAPH), space_id(GRAPH)]
            .into_iter()
            .filter_map(|id| viewport.prev_pass.widgets.get(id))
            .map(|canvas| canvas.interact_rect)
            .collect()
    });
    let hides = |ground: Rect| {
        let floats = floating.iter().any(|area| {
            area.expand(TEXT_SLACK).contains_rect(ground)
                && ground.expand(TEXT_SLACK).contains_rect(*area)
        });
        floats || canvases.iter().any(|at| at.contains(ground.center()))
    };
    let rows = drawn_rows(harness, hides);
    for (below, above, place) in rows_on_each_other(&rows, TEXT_SLACK) {
        findings.add(
            format!(
                "{scene}: the text “{}” is drawn on the text “{}”",
                above.text.trim(),
                below.text.trim()
            ),
            size,
            rect_text(place),
        );
    }
}

fn rect_text(rect: Rect) -> String {
    format!(
        "{:.0},{:.0}–{:.0},{:.0}",
        rect.min.x, rect.min.y, rect.max.x, rect.max.y
    )
}

/// Shows `harness` at every size of the grid and checks each, then goes back to the size
/// scenes are opened at.
fn sweep(harness: &mut Harness<'_, App>, scene: &str, findings: &mut Findings) {
    if harness.state().settings().appearance.text_size_percent > 100 {
        for size in LARGE_TEXT_SIZES {
            harness.set_size(size);
            harness.run_steps(3);
            check_texts(harness, scene, size, findings);
        }
        harness.set_size(AT_WORK);
        harness.run_steps(3);
        return;
    }
    let bands = bands(harness);
    for height in HEIGHTS {
        for width in WIDTHS {
            let size = vec2(width, height);
            harness.set_size(size);
            harness.run_steps(3);
            check(harness, scene, size, &bands, findings);
        }
    }
    harness.set_size(AT_WORK);
    harness.run_steps(3);
}

fn text(harness: &Harness<'_, App>, key: &str) -> String {
    harness.state().texts().text(key)
}

/// The first enabled button whose name is the text `key` with anything for `slot`.
fn click_formatted(harness: &mut Harness<'_, App>, key: &str, slot: &str) {
    let marker = "\u{1}";
    let pattern = harness.state().texts().format(key, &[(slot, marker)]);
    let (before, after) = pattern.split_once(marker).expect("the text has the slot");
    let (before, after) = (before.to_owned(), after.to_owned());
    harness
        .get_all_by(move |node| {
            node.role() == Role::Button
                && !node.is_disabled()
                && node
                    .label()
                    .is_some_and(|label| label.starts_with(&before) && label.ends_with(&after))
        })
        .next()
        .unwrap_or_else(|| panic!("a button for {key}"))
        .click_accesskit();
    wait_until_idle(harness);
}

fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .click_accesskit();
    wait_until_idle(harness);
}

/// Runs the action titled by the text `key` from the command palette.
fn from_palette(harness: &mut Harness<'_, App>, key: &str) {
    let title = text(harness, key);
    let search = text(harness, "palette.search");
    press(harness, Modifiers::CTRL, Key::K);
    harness
        .get_by_role_and_label(Role::TextInput, &search)
        .type_text(&title);
    harness.run_steps(2);
    press(harness, Modifiers::NONE, Key::Enter);
}

const AREA_KEYS: [(Key, &str); 6] = [
    (Key::Num1, "start"),
    (Key::Num2, "design"),
    (Key::Num3, "data"),
    (Key::Num4, "train"),
    (Key::Num5, "compare"),
    (Key::Num6, "library"),
];

fn settings_for(look: Look) -> impl Fn(&mut easylabs_workbench::AppSettings) + Clone {
    move |settings| {
        settings.language = Some(look.language);
        settings.workspace.navigation = look.navigation;
        settings.workspace.arrangement = look.arrangement;
        settings.appearance.text_size_percent = look.text_size;
    }
}

/// "About EasyLabs": its first page, the list of the work of others (without a licence
/// file, so with the note about it) and one entry. Closes the window again.
fn about_window(harness: &mut Harness<'_, App>, look: &str, findings: &mut Findings) {
    from_palette(harness, "action_title.open_about");
    sweep(harness, &format!("{look} About EasyLabs"), findings);
    let others = text(harness, "about.tab_others");
    click(harness, &others);
    sweep(harness, &format!("{look} the list of licences"), findings);
    press(harness, Modifiers::NONE, Key::ArrowDown);
    press(harness, Modifiers::NONE, Key::Enter);
    sweep(
        harness,
        &format!("{look} an entry of the licences"),
        findings,
    );
    // Back to the list, then close.
    press(harness, Modifiers::NONE, Key::Escape);
    press(harness, Modifiers::NONE, Key::Escape);
}

/// Every area without a project, the pages of Start, the palette, the settings, "About
/// EasyLabs" and the path prompt.
fn without_project(look: Look, findings: &mut Findings) {
    let scratch = scratch_folder("layout-empty");
    save_settings(&scratch, settings_for(look));
    let core: Arc<dyn Core> = fake_core(Duration::ZERO);
    // File dialogs drawn in the window: Ctrl+O shows the path prompt.
    let services = Services::new(core, home(&scratch)).with_fonts(Arc::new(NoFonts));
    let mut harness = harness(services, AT_WORK);
    let look = look.name();
    for (key, area) in AREA_KEYS {
        press(&mut harness, Modifiers::CTRL, key);
        sweep(
            &mut harness,
            &format!("{look} {area} without a project"),
            findings,
        );
    }

    press(&mut harness, Modifiers::CTRL, Key::Num1);
    press(&mut harness, Modifiers::CTRL, Key::K);
    assert!(harness.state().state().dialogs.contains(&Dialog::Palette));
    sweep(&mut harness, &format!("{look} the palette"), findings);
    press(&mut harness, Modifiers::NONE, Key::Escape);

    press(&mut harness, Modifiers::CTRL, Key::Comma);
    sweep(&mut harness, &format!("{look} the settings"), findings);
    let close = text(&harness, "window_placeholder.close");
    click(&mut harness, &close);

    about_window(&mut harness, &look, findings);

    click_formatted(&mut harness, "lessons.open", "title");
    sweep(&mut harness, &format!("{look} a lesson"), findings);
    let back = text(&harness, "start.back_to_overview");
    click(&mut harness, &back);
    let glossary = text(&harness, "lessons.glossary");
    click(&mut harness, &glossary);
    sweep(&mut harness, &format!("{look} the glossary"), findings);

    // The search of the glossary has the keys; the shortcut is for the window.
    harness.ctx.memory_mut(|memory| {
        if let Some(focused) = memory.focused() {
            memory.surrender_focus(focused);
        }
    });
    // The task that opens a project waits for the answer: the window stays busy.
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    let path = text(&harness, "prompt.path");
    let started = Instant::now();
    while harness
        .query_by_role_and_label(Role::TextInput, &path)
        .is_none()
    {
        assert!(started.elapsed() < PATIENCE, "the path prompt is shown");
        harness.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    sweep(&mut harness, &format!("{look} the path prompt"), findings);
    // Escape cancels the prompt, and the task that waited ends.
    press(&mut harness, Modifiers::NONE, Key::Escape);
}

/// The name of the graph of the project.
const GRAPH: &str = "model";

fn one_layer() -> easylabs_ir::Graph {
    graph(
        GRAPH,
        vec![node(
            "lin_1",
            "std.linear",
            &[],
            &[("dim", ParamValue::Int(4))],
        )],
    )
}

/// Every area with a project open, then the question about unsaved changes.
fn with_project(look: Look, findings: &mut Findings) {
    let mut design = design(
        "layout-project",
        Setup::new(one_layer())
            .settings(settings_for(look))
            .size(AT_WORK),
    );
    let look = look.name();
    for (key, area) in AREA_KEYS {
        press(&mut design.harness, Modifiers::CTRL, key);
        sweep(
            &mut design.harness,
            &format!("{look} {area} with a project"),
            findings,
        );
    }
    press(&mut design.harness, Modifiers::CTRL, Key::Num1);
    let close = text(&design.harness, "window_placeholder.close");
    press(&mut design.harness, Modifiers::CTRL, Key::T);
    assert!(
        design.harness.state().state().try_out_open,
        "“Try it” opens"
    );
    from_palette(&mut design.harness, "action_title.open_settings");
    let settings_open = |harness: &Harness<'_, App>| {
        let dialogs = &harness.state().state().dialogs;
        dialogs
            .iter()
            .any(|dialog| matches!(dialog, Dialog::Settings(_)))
    };
    assert!(settings_open(&design.harness));
    sweep(
        &mut design.harness,
        &format!("{look} “Try it” and the settings"),
        findings,
    );
    // Both windows offer to close.
    for _ in 0..2 {
        design
            .harness
            .get_all_by_role_and_label(Role::Button, &close)
            .next()
            .expect("a window to close")
            .click_accesskit();
        wait_until_idle(&mut design.harness);
    }
    assert!(!design.harness.state().state().try_out_open);
    assert!(!settings_open(&design.harness));

    press(&mut design.harness, Modifiers::CTRL, Key::Num2);
    click_formatted(&mut design.harness, "design.blocks.insert", "block");
    design
        .harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    design.harness.run_steps(4);
    assert!(
        design
            .harness
            .state()
            .state()
            .dialogs
            .contains(&Dialog::UnsavedChanges),
        "closing asks about the change"
    );
    sweep(
        &mut design.harness,
        &format!("{look} the question about unsaved changes"),
        findings,
    );
}

/// An area that asks for the free profile on a click.
struct AskingArea;

impl AreaView for AskingArea {
    fn area(&self) -> Area {
        Area::Train
    }

    fn pane_ui(&mut self, ui: &mut Ui, _pane: PaneKind, ctx: &mut AreaContext<'_>) {
        let question = || FreeProfileQuestion {
            area: Area::Train,
            project: "Demo".to_owned(),
            recipe: "Recipe".to_owned(),
            resume: None,
        };
        if ui.button("Start free run").clicked() {
            ctx.ask_free_profile(question());
        }
        if ui.button("Start free group").clicked() {
            let group = FreeProfileGroup {
                name: Some("group-1".to_owned()),
                runs: 3,
            };
            ctx.ask_free_profile_for_group(question(), group);
        }
    }
}

/// The question a run or a group of runs in the free profile asks: the one `button` opens.
fn free_profile(look: Look, button: &str, findings: &mut Findings) {
    let scratch = scratch_folder("layout-free");
    save_settings(&scratch, settings_for(look));
    let core = fake_core(Duration::ZERO);
    common::create_project(&core, &scratch);
    let areas = Areas::standard().with(Box::new(AskingArea));
    let mut harness = harness_with(services(core, &scratch), areas, AT_WORK);
    common::open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num4);
    // Every pane of the area draws the button.
    harness
        .get_all_by_role_and_label(Role::Button, button)
        .next()
        .expect("the button of the area")
        .click_accesskit();
    harness.run_steps(3);
    assert!(
        harness
            .state()
            .state()
            .dialogs
            .contains(&Dialog::ConfirmFreeProfile)
    );
    sweep(
        &mut harness,
        &format!("{} the free profile question: {button}", look.name()),
        findings,
    );
}

/// A project from elsewhere: the card over every area, then the question whether it is
/// approved, with every profile to choose from.
fn from_elsewhere(look: Look, findings: &mut Findings) {
    let scratch = scratch_folder("layout-read-only");
    save_settings(&scratch, settings_for(look));
    let core = fake_core(Duration::ZERO);
    let folder = common::project_folder(&scratch);
    let request = NewProject {
        template: "tiny".to_owned(),
        folder: folder.clone(),
        name: "Demo".to_owned(),
        profile: SafetyProfile::Free,
        language: look.language,
    };
    core.create_project(&request, &TaskContext::detached())
        .expect("the project is made");
    assert!(core.withdraw_approval(&folder));
    let mut harness = harness(services(core, &scratch), AT_WORK);
    common::open_project(&mut harness);
    let look = look.name();
    for (key, area) in AREA_KEYS {
        press(&mut harness, Modifiers::CTRL, key);
        let scene = format!("{look} {area} with a project only to read");
        sweep(&mut harness, &scene, findings);
    }
    let approve = text(&harness, "approve.card_button");
    click(&mut harness, &approve);
    let scene = format!("{look} the question about approving a project");
    sweep(&mut harness, &scene, findings);
    // The choice of the profile is folded away at first; unfolded, it is swept as well.
    let learning = text(&harness, "profile.learning");
    let fold = harness
        .state()
        .texts()
        .format("approve.profile_fold", &[("profile", learning.as_str())]);
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, &fold)
        .click_accesskit();
    wait_until_idle(&mut harness);
    sweep(&mut harness, &format!("{scene}, its choice open"), findings);
}

/// The first start, in the language of the computer.
fn first_start(language: Language, findings: &mut Findings) {
    let scratch = scratch_folder("layout-first");
    let services = services(fake_core(Duration::ZERO), &scratch).with_system_language(language);
    let mut harness = harness(services, AT_WORK);
    assert!(
        harness
            .state()
            .state()
            .dialogs
            .contains(&Dialog::FirstStart)
    );
    sweep(
        &mut harness,
        &format!("{language:?} the first start"),
        findings,
    );
}

fn everything(look: Look) {
    let mut findings = Findings::default();
    without_project(look, &mut findings);
    with_project(look, &mut findings);
    free_profile(look, "Start free run", &mut findings);
    free_profile(look, "Start free group", &mut findings);
    from_elsewhere(look, &mut findings);
    let first = look.navigation == Navigation::Rail && look.arrangement == Arrangement::Simple;
    // The first start comes before the settings that make the text larger.
    if first && look.text_size == 100 {
        first_start(look.language, &mut findings);
    }
    findings.assert_none();
}

#[test]
fn english_with_the_rail_fits_every_size() {
    everything(Look {
        language: Language::En,
        navigation: Navigation::Rail,
        arrangement: Arrangement::Simple,
        text_size: 100,
    });
}

#[test]
fn german_with_the_rail_fits_every_size() {
    everything(Look {
        language: Language::De,
        navigation: Navigation::Rail,
        arrangement: Arrangement::Simple,
        text_size: 100,
    });
}

#[test]
fn english_with_the_header_fits_every_size() {
    everything(Look {
        language: Language::En,
        navigation: Navigation::TopBar,
        arrangement: Arrangement::Simple,
        text_size: 100,
    });
}

#[test]
fn german_with_the_header_fits_every_size() {
    everything(Look {
        language: Language::De,
        navigation: Navigation::TopBar,
        arrangement: Arrangement::Simple,
        text_size: 100,
    });
}

#[test]
fn english_in_the_expert_arrangement_fits_every_size() {
    everything(Look {
        language: Language::En,
        navigation: Navigation::TopBar,
        arrangement: Arrangement::Expert,
        text_size: 100,
    });
}

#[test]
fn german_in_the_expert_arrangement_fits_every_size() {
    everything(Look {
        language: Language::De,
        navigation: Navigation::Rail,
        arrangement: Arrangement::Expert,
        text_size: 100,
    });
}

#[test]
fn english_with_larger_text_lays_no_text_on_another() {
    everything(Look {
        language: Language::En,
        navigation: Navigation::TopBar,
        arrangement: Arrangement::Expert,
        text_size: 150,
    });
}

#[test]
fn german_with_the_largest_text_lays_no_text_on_another() {
    everything(Look {
        language: Language::De,
        navigation: Navigation::Rail,
        arrangement: Arrangement::Simple,
        text_size: 200,
    });
}

/// The size of the small windows the check itself is tried on.
const TRIED: Vec2 = vec2(320.0, 240.0);

/// What the check finds in a small window that shows `draw`.
fn found_in(mut draw: impl FnMut(&mut Ui)) -> Findings {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), TRIED, (), |ui, ()| {
        draw(ui)
    });
    harness.run_steps(3);
    let mut findings = Findings::default();
    check(&harness, "a small window", TRIED, &[], &mut findings);
    findings
}

/// More rows than a small window has room for, the last one named "Row 20".
fn rows(ui: &mut Ui) {
    for row in 1..=20 {
        let _ = ui.button(format!("Row {row}"));
    }
}

#[test]
fn the_check_finds_what_is_cut_off_without_scrolling() {
    let found = found_in(rows);
    assert!(found.are_about("Row 20"));
    assert!(!found.are_about("Row 1"), "the first row is in view");
}

#[test]
fn the_check_accepts_what_scrolls_into_view() {
    found_in(|ui| {
        ScrollArea::vertical().show(ui, rows);
    })
    .assert_none();
}

#[test]
fn the_check_accepts_a_scroll_area_inside_another() {
    found_in(|ui| {
        ScrollArea::vertical().id_salt("outer").show(ui, |ui| {
            ui.add_space(180.0);
            ScrollArea::vertical()
                .id_salt("inner")
                .max_height(100.0)
                .show(ui, rows);
        });
    })
    .assert_none();
}

#[test]
fn the_check_finds_a_view_lower_than_one_control() {
    let found = found_in(|ui| {
        let low = vec2(ui.available_width(), 12.0);
        ui.allocate_ui(low, |ui| {
            ScrollArea::vertical()
                .min_scrolled_height(0.0)
                .show(ui, rows);
        });
    });
    assert!(found.are_about("Row 20"));
}

#[test]
fn the_check_finds_what_only_stands_beside_a_scroll_area() {
    let found = found_in(|ui| {
        ScrollArea::vertical().max_height(80.0).show(ui, rows);
        ui.add_space(200.0);
        let _ = ui.button("Beside");
    });
    assert!(found.are_about("Beside"));
    assert!(!found.are_about("Row 20"), "the rows scroll");
}

#[test]
fn the_check_finds_what_is_cut_off_inside_a_scroll_area() {
    let found = found_in(|ui| {
        ScrollArea::vertical().show(ui, |ui| {
            let (room, _) = ui.allocate_exact_size(vec2(200.0, 40.0), Sense::hover());
            let mut fixed = ui.new_child(UiBuilder::new().max_rect(room));
            fixed.set_clip_rect(room.intersect(ui.clip_rect()));
            fixed.add_space(30.0);
            let _ = fixed.button("Half");
            rows(ui);
        });
    });
    assert!(found.are_about("Half"));
    assert!(!found.are_about("Row 20"), "the rows scroll");
}

/// A badge at the end of a name, too far to the left.
fn badge_on_a_name(ui: &mut Ui) {
    let name = ui.label("Attention with a long name").rect;
    let badge = Rect::from_center_size(name.center(), vec2(60.0, name.height()));
    ui.put(badge, Label::new("BUILT IN"));
}

#[test]
fn the_check_finds_a_text_on_another_one() {
    let found = found_in(badge_on_a_name);
    assert!(found.are_about("BUILT IN"));
    assert!(found.are_about("Attention with a long name"));
}

#[test]
fn the_check_finds_a_badge_with_a_ground_of_its_own_on_a_name() {
    let found = found_in(|ui| {
        let name = ui.label("Attention with a long name").rect;
        let badge = Rect::from_center_size(name.center(), vec2(60.0, name.height()));
        ui.painter().rect_filled(badge, 0.0, egui::Color32::BLACK);
        ui.put(badge, Label::new("BUILT IN"));
    });
    assert!(found.are_about("BUILT IN"));
}

#[test]
fn the_check_accepts_a_window_over_a_text() {
    found_in(|ui| {
        ui.label("Attention with a long name");
        egui::Window::new("Over it")
            .title_bar(false)
            .resizable(false)
            .fixed_pos(egui::pos2(10.0, 2.0))
            .show(ui.ctx(), |ui| {
                ui.label("BUILT IN");
            });
    })
    .assert_none();
}
