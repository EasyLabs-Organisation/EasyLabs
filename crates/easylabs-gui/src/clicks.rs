//! Presses the buttons of an update by itself, for a walk through one with nobody at the computer
//! (`tools/package/try-update.sh`).
//!
//! It knows a button by the name a screen reader says, and presses it as a screen reader does. So
//! nothing depends on where the window lies or how large it is, and no right of the system is
//! needed for it. What it presses it tells line by line, and what the window says once an update
//! has failed.

use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate};
use egui::plugin::Plugin;
use egui::{Context, Event, FullOutput, RawInput};
use std::time::{Duration, Instant};

/// What a person presses to get a newer version, from their first start on. The language comes
/// first, so that the other names hold on every computer.
pub const WAY: [&str; 5] = [
    "English",
    "Start EasyLabs",
    "View",
    "Check for updates",
    "Update now",
];

/// How the window begins to say that an update did not happen.
pub const FAILED: &str = "The update failed.";

/// How long a button is there before it is pressed: what has just appeared may still move.
const MOMENT: Duration = Duration::from_millis(300);

/// How long it waits for a button before it tells what is there instead.
const PATIENCE: Duration = Duration::from_secs(60);

/// How often it looks at a window that rests.
const LOOK: Duration = Duration::from_millis(50);

/// Presses the buttons of [`WAY`], each as soon as it is there.
pub struct Clicks {
    tell: Box<dyn FnMut(&str) + Send + Sync>,
    /// How many buttons of the way are pressed.
    pressed: usize,
    /// Since when it waits for the next one.
    waits: Instant,
    /// Since when that one is there.
    there: Option<Instant>,
    /// Whether it told that the next one does not come.
    told: bool,
    /// Whether the window said that the update failed.
    failed: bool,
    /// The button that the next frame presses.
    press: Option<NodeId>,
}

impl Clicks {
    /// Presses the buttons and hands `tell` a line about each.
    pub fn new(tell: impl FnMut(&str) + Send + Sync + 'static) -> Self {
        Self {
            tell: Box::new(tell),
            pressed: 0,
            waits: Instant::now(),
            there: None,
            told: false,
            failed: false,
            press: None,
        }
    }
}

impl Plugin for Clicks {
    fn debug_name(&self) -> &'static str {
        "easylabs_clicks"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        // The window names its buttons only when somebody asks for that.
        ctx.enable_accesskit();
        if let Some(target_node) = self.press.take() {
            input
                .events
                .push(Event::AccessKitActionRequest(ActionRequest {
                    action: Action::Click,
                    target_tree: TreeId::ROOT,
                    target_node,
                    data: None,
                }));
        }
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        let Some(tree) = &output.platform_output.accesskit_update else {
            return;
        };
        if self.failed {
            return;
        }
        // Said at any time, also by a window that opens after an update that was cut short.
        let mut names = tree.nodes.iter().filter_map(|(_, node)| name_of(node));
        if names.any(|name| name.starts_with(FAILED)) {
            self.failed = true;
            (self.tell)(&format!("the window says: {}", all_names(tree)));
            return;
        }
        let Some(name) = WAY.get(self.pressed) else {
            return;
        };
        if let Some(button) = button(tree, name) {
            if self.there.get_or_insert_with(Instant::now).elapsed() >= MOMENT {
                (self.tell)(&format!("presses “{name}”"));
                self.press = Some(button);
                self.pressed += 1;
                self.waits = Instant::now();
                self.there = None;
            }
        } else {
            self.there = None;
            if !self.told && self.waits.elapsed() >= PATIENCE {
                self.told = true;
                (self.tell)(&format!(
                    "waits for “{name}”; there is: {}",
                    all_names(tree)
                ));
            }
        }
        ctx.request_repaint_after(LOOK);
    }
}

/// The button called `name` that can be pressed now, or the one of a few choices.
fn button(tree: &TreeUpdate, name: &str) -> Option<NodeId> {
    let mut nodes = tree.nodes.iter();
    let found = nodes.find(|(_, node)| {
        matches!(node.role(), Role::Button | Role::RadioButton)
            && node.label() == Some(name)
            && node.supports_action(Action::Click)
            && !node.is_disabled()
    });
    found.map(|(id, _)| *id)
}

/// What a screen reader says of `node`: the name of a control, or a text.
fn name_of(node: &Node) -> Option<&str> {
    node.label().or_else(|| node.value())
}

/// Everything the window says, from the top to the bottom, in one line.
fn all_names(tree: &TreeUpdate) -> String {
    let mut names: Vec<(f64, f64, &str)> = tree
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            let at = node.bounds().unwrap_or_default();
            Some((at.y0, at.x0, name_of(node)?))
        })
        .collect();
    names.sort_by(|one, other| one.0.total_cmp(&other.0).then(one.1.total_cmp(&other.1)));
    let names: Vec<&str> = names.into_iter().map(|(_, _, name)| name).collect();
    names.join(" | ").replace(['\r', '\n'], " ")
}
