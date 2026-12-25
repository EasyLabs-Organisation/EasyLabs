//! What the picture, layout and accessibility tests of the areas Data, Train and Compare
//! share: the looks a picture is taken in, a project folder that is the same on every
//! computer, taking a picture without the pointer, whether something is in view in its pane,
//! and two checks over the whole window: every control has a name, and nothing leaves the
//! window or the pane it belongs to.

#![allow(dead_code)]

use easylabs_egui_kit::testing::region_rect;
use easylabs_egui_kit::theme_of;
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, ThemeChoice};
use egui::accesskit::Role;
use egui::{Rect, Vec2, vec2};
use egui_kittest::kittest::NodeT as _;
use egui_kittest::{Harness, SnapshotResults};

/// A folder that is nowhere, the same on every computer, so that the pictures are too: the
/// header of the window shows the folder of the project, the command line quotes it where a
/// shell has to, and both stay as they are with `/`, which every system reads as the end of a
/// folder name.
pub const NOWHERE: &str = "Q:/nowhere/demo";

/// The size of a laptop window.
pub const WIDE: Vec2 = vec2(1280.0, 800.0);

/// The smallest size the window allows.
pub const SMALLEST: Vec2 = vec2(480.0, 360.0);

/// Window sizes from the smallest the window allows to a large screen, for the checks of
/// the layout.
pub const SIZES: [Vec2; 6] = [
    SMALLEST,
    vec2(640.0, 480.0),
    vec2(800.0, 600.0),
    vec2(1024.0, 700.0),
    WIDE,
    vec2(1920.0, 1080.0),
];

/// One look a picture is taken in.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// The end of the name of the picture.
    pub name: &'static str,
    pub size: Vec2,
    pub language: Language,
    pub theme: ThemeChoice,
}

impl Look {
    /// Writes the language and the theme of this look into `settings`.
    pub fn apply(self, settings: &mut AppSettings) {
        settings.language = Some(self.language);
        settings.appearance.theme = self.theme;
    }
}

/// The looks of the main pictures: wide and smallest, English and German, light, and one
/// dark.
pub const LOOKS: [Look; 5] = [
    Look {
        name: "wide_en",
        size: WIDE,
        language: Language::En,
        theme: ThemeChoice::Light,
    },
    Look {
        name: "wide_de",
        size: WIDE,
        language: Language::De,
        theme: ThemeChoice::Light,
    },
    Look {
        name: "wide_en_dark",
        size: WIDE,
        language: Language::En,
        theme: ThemeChoice::Dark,
    },
    Look {
        name: "small_en",
        size: SMALLEST,
        language: Language::En,
        theme: ThemeChoice::Light,
    },
    Look {
        name: "small_de",
        size: SMALLEST,
        language: Language::De,
        theme: ThemeChoice::Light,
    },
];

/// The look of the pictures of further states: wide, German, light.
pub const WIDE_DE: Look = LOOKS[1];

/// Takes the picture `name` without the pointer in it, and compares it the way every picture
/// of the window is compared.
pub fn snap(results: &mut SnapshotResults, harness: &mut Harness<'_, App>, name: &str) {
    harness.remove_cursor();
    harness.run();
    crate::common::pictures::compare(results, harness, name);
}

/// Resizes the window to `size` and lets it come to rest.
pub fn resize(harness: &mut Harness<'_, App>, size: Vec2) {
    harness.set_size(size);
    harness.run();
}

/// Fails unless all of `rect` is in view in the pane `pane`, whose content ends its padding
/// before its edge.
#[track_caller]
pub fn assert_in_view(harness: &Harness<'_, App>, pane: &str, rect: Rect, what: &str) {
    let padding = theme_of(&harness.ctx).metrics().pane_padding;
    let view = region_rect(harness, pane)
        .expect("the pane is shown")
        .shrink(padding);
    assert!(
        view.expand(2.0 * SLACK).contains_rect(rect),
        "{what}: {rect:?} is not in view in {pane:?}, {view:?}"
    );
}

/// The roles of nodes a person acts on or reads as one thing, each of which needs a name.
const NEEDS_NAME: [Role; 13] = [
    Role::Button,
    Role::CheckBox,
    Role::RadioButton,
    Role::ComboBox,
    Role::TextInput,
    Role::MultilineTextInput,
    Role::SpinButton,
    Role::Slider,
    Role::Link,
    Role::Tab,
    Role::Image,
    Role::ProgressIndicator,
    Role::Region,
];

/// Fails if a visible control, picture, progress bar or region has no accessible name,
/// naming each with its role and place.
#[track_caller]
pub fn assert_every_control_named(harness: &Harness<'_, App>) {
    let mut unnamed = harness.unnamed_widgets();
    for node in harness.root().children_recursive() {
        let node = node.accesskit_node();
        if node.is_hidden() || !NEEDS_NAME.contains(&node.role()) {
            continue;
        }
        let named = node.label().is_some_and(|label| !label.trim().is_empty())
            || node
                .data()
                .placeholder()
                .is_some_and(|hint| !hint.trim().is_empty());
        if !named {
            unnamed.push(format!("{:?} at {:?}", node.role(), node.raw_bounds()));
        }
    }
    unnamed.sort();
    unnamed.dedup();
    assert!(
        unnamed.is_empty(),
        "{} control(s) without an accessible name:\n{}",
        unnamed.len(),
        unnamed.join("\n")
    );
}

/// The place of a node in logical points.
fn rect_of(node: &egui_kittest::kittest::AccessKitNode<'_>, points_per_pixel: f32) -> Option<Rect> {
    let bounds = node.bounding_box()?;
    Some(Rect::from_min_max(
        egui::pos2(
            bounds.x0 as f32 * points_per_pixel,
            bounds.y0 as f32 * points_per_pixel,
        ),
        egui::pos2(
            bounds.x1 as f32 * points_per_pixel,
            bounds.y1 as f32 * points_per_pixel,
        ),
    ))
}

/// How far a rectangle may stick out, for rounding.
const SLACK: f32 = 0.5;

/// Fails if a node with a place reaches past the left, right or top edge of the window of
/// `size`, or past the left, right or top edge of the region (pane, bar) it lies in.
///
/// The bottom edge is not checked: the panes scroll their content, so a part of it below
/// the pane is reached by scrolling, not lost. Nothing in the areas scrolls sideways, so a
/// node beyond a side edge is cut off for good.
#[track_caller]
pub fn assert_inside(harness: &Harness<'_, App>, size: Vec2, what: &str) {
    let points_per_pixel = 1.0 / harness.ctx.pixels_per_point();
    let window = Rect::from_min_size(egui::Pos2::ZERO, size);
    let mut outside = Vec::new();
    for node in harness.root().children_recursive() {
        let node = node.accesskit_node();
        if node.is_hidden() {
            continue;
        }
        let Some(rect) = rect_of(&node, points_per_pixel) else {
            continue;
        };
        if rect.width() <= 0.0 && rect.height() <= 0.0 {
            continue;
        }
        let label = node.label().unwrap_or_default();
        if rect.left() < window.left() - SLACK
            || rect.right() > window.right() + SLACK
            || rect.top() < window.top() - SLACK
        {
            outside.push(format!(
                "{:?} {label:?} at {rect:?} leaves the window",
                node.role()
            ));
            continue;
        }
        let region = std::iter::successors(node.parent(), |parent| parent.parent())
            .find(|parent| parent.role() == Role::Region);
        if let Some(region) = region
            && let Some(frame) = rect_of(&region, points_per_pixel)
            && (rect.left() < frame.left() - SLACK
                || rect.right() > frame.right() + SLACK
                || rect.top() < frame.top() - SLACK)
        {
            outside.push(format!(
                "{:?} {label:?} at {rect:?} leaves the region {:?} at {frame:?}",
                node.role(),
                region.label().unwrap_or_default()
            ));
        }
    }
    assert!(
        outside.is_empty(),
        "{what} at {size:?}: {} node(s) out of place:\n{}",
        outside.len(),
        outside.join("\n")
    );
}

/// Every text of the window, for a check of missing texts and English leftovers: the names of
/// the controls and what the plain texts say.
pub fn labels(harness: &Harness<'_, App>) -> Vec<String> {
    harness
        .root()
        .children_recursive()
        .filter_map(|node| {
            let node = node.accesskit_node();
            // A plain text has its words as its value, and once more in a part for each line.
            if node.role() == Role::TextRun {
                return None;
            }
            node.label().or_else(|| node.value())
        })
        .collect()
}

/// Whether `word` is a key of the texts that starts with `prefix`, like `train.run.title`. The
/// prefix alone is the last word of a sentence ("… to train.").
fn is_key(word: &str, prefix: &str) -> bool {
    word.trim_start_matches(|c: char| !c.is_alphanumeric())
        .strip_prefix(prefix)
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_lowercase()))
}

/// Fails if a text of the window is the marker of a missing text or a raw key of the
/// texts of an area.
#[track_caller]
pub fn assert_no_raw_texts(harness: &Harness<'_, App>, prefixes: &[&str]) {
    let raw: Vec<String> = labels(harness)
        .into_iter()
        .filter(|label| {
            label.contains("[missing")
                || prefixes
                    .iter()
                    .any(|prefix| label.split_whitespace().any(|word| is_key(word, prefix)))
        })
        .collect();
    assert!(raw.is_empty(), "raw or missing texts: {raw:#?}");
}
