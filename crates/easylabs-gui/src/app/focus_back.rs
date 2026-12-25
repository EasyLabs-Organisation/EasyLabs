//! The keyboard goes back where it was: a question, the palette or a window takes it while it
//! is open, and once that is closed, the control that had it before gets it again. Without
//! this, whoever works with the keyboard alone starts at the top of the window after every
//! answer. A control that goes as soon as it is pressed, such as "Cancel" of a task, hands the
//! keyboard on to the next one.

use super::App;
use easylabs_egui_kit::focus::{by_keyboard, controls, place_of};
use easylabs_workbench::Dialog;
use egui::{Id, Key, Order, Popup};

/// A window over the areas, which gives the keyboard back when it closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    Settings,
    TryOut,
    About,
    Updates,
    Agents,
}

/// The controls that may get the keyboard once a window closed, tried in this order: the one
/// that had it when the window opened, and the one of an area or of the frame of the window
/// that had it last. That one is tried where the first is gone, as an entry of a menu or of
/// the palette is.
type Openers = [Option<Id>; 2];

/// A control that was pressed with the keyboard and may go with that.
#[derive(Debug)]
struct Pressed {
    control: Id,
    /// The pass it was pressed in, which drew it.
    pass: u64,
    next: Next,
}

/// Who gets the keyboard once the control that was pressed is gone.
#[derive(Debug)]
enum Next {
    /// The first of these that is still there.
    Control(Vec<Id>),
    /// The page of the area shown.
    Page,
}

/// What the window remembers of the keyboard while a question, the palette or a window is
/// open.
#[derive(Debug, Default)]
pub(super) struct FocusBack {
    /// Whether a question or the palette was open at the end of the last frame.
    open: bool,
    /// The control that had the keyboard before it opened, until the control has it back.
    origin: Option<Id>,
    /// The control of an area or of the frame of the window that had the keyboard last, while a
    /// menu, the palette or a question takes it. Work in a window over the areas ends that.
    behind: Option<Id>,
    /// The windows open at the end of the last frame, the one opened first first.
    windows: Vec<(Over, Openers)>,
    /// A window closed: who gets the keyboard, once nothing holds it back.
    returning: Option<Openers>,
    /// A control was pressed that may go with that, until it is known whether it did.
    pressed: Option<Pressed>,
}

impl App {
    /// Remembers who had the keyboard when a question or the palette opens, and gives it back
    /// after it closed. Called at the end of a frame, before the focus of the frame is noted.
    ///
    /// Something else that took the keyboard meanwhile keeps it, and a control that is no
    /// longer there or cannot be used gets nothing.
    pub(super) fn give_focus_back(&mut self) {
        let open = self.question_open() || self.state.dialogs.contains(&Dialog::Palette);
        let was_open = std::mem::replace(&mut self.ui.focus_back.open, open);
        let focus = self.ctx.memory(|memory| memory.focused());
        if open {
            if !was_open && let Some(focus) = focus {
                // The question may have the keyboard already; then it was elsewhere in the
                // frame before. An entry of a menu that asked is gone with its menu, and the
                // keyboard goes back to what had it before that menu.
                let before = [Some(focus), self.ui.last_focus, self.ui.focus_back.behind]
                    .into_iter()
                    .flatten()
                    .find(|id| self.is_behind_questions(*id));
                self.ui.focus_back.origin = before.or(self.ui.focus_back.origin);
            }
            return;
        }
        let Some(origin) = self.ui.focus_back.origin else {
            return;
        };
        // Something else took the keyboard meanwhile, or a menu that opened meanwhile has it.
        let in_menu = Popup::is_any_open(&self.ctx);
        if in_menu || focus.is_some_and(|id| self.is_behind_questions(id)) {
            self.ui.focus_back.origin = None;
            return;
        }
        if was_open {
            // What is behind a question takes no focus until a frame was drawn without it.
            self.ctx.request_repaint();
            return;
        }
        // The key that gave the answer is let go first: held down it would press the control
        // that gets the keyboard back, and that may ask the same question again.
        if self.holds_a_key_that_presses() {
            return;
        }
        self.ui.focus_back.origin = None;
        if self.takes_the_keyboard(origin) {
            self.ctx.memory_mut(|memory| memory.request_focus(origin));
            self.ctx.request_repaint();
        }
    }

    /// Remembers who had the keyboard when a window over the areas opens, and gives it back
    /// after the window closed. Called at the end of a frame, before the focus of the frame is
    /// noted.
    ///
    /// A control that is still there and has the keyboard keeps it.
    pub(super) fn give_focus_back_after_windows(&mut self) {
        let focus = self.ctx.memory(|memory| memory.focused());
        // Whoever clicks in a window takes the keyboard from what is behind it, and only with the
        // click: until the frame before, that had it. What the click opened is there already, and
        // must not give the keyboard back to what was behind the window.
        let clicked_in_window = self.clicked_in_a_window();
        let openers = [self.ui.last_focus, self.ui.focus_back.behind].map(|opener| {
            opener.filter(|id| !clicked_in_window || self.order_of(*id) != Some(Order::Background))
        });
        let open = self.windows_over();

        let mut windows = std::mem::take(&mut self.ui.focus_back.windows);
        let closed = windows
            .iter()
            .find(|(window, _)| !open.contains(window))
            .map(|(_, openers)| *openers);
        windows.retain(|(window, _)| open.contains(window));
        // A window that takes the place of another gives the keyboard back to what that one was
        // opened from: its own way in went with the other.
        let openers = closed.unwrap_or(openers);
        let mut opened = false;
        for window in open {
            if windows.iter().all(|(known, _)| *known != window) {
                windows.push((window, openers));
                opened = true;
            }
        }
        let over = !windows.is_empty()
            || self.question_open()
            || self.state.dialogs.contains(&Dialog::Palette)
            || Popup::is_any_open(&self.ctx);
        self.ui.focus_back.windows = windows;

        let place = focus.and_then(|id| self.order_of(id));
        // The person works in a window now. What they open from it gives the keyboard back to it
        // and never to what is behind both: there, Escape would no longer close the window.
        let in_window =
            place == Some(Order::Middle) || (focus.is_none() && self.ui.front.is_some());
        // Nothing has the keyboard and nothing is over the areas: the person left it. While a key
        // that presses is held it may only be on its way back from a menu, and what the entry
        // of that menu asks can come up before the key is let go.
        let left = focus.is_none()
            && !over
            && closed.is_none()
            && self.ui.focus_back.returning.is_none()
            && !self.holds_a_key_that_presses();
        if place == Some(Order::Background) {
            self.ui.focus_back.behind = focus;
        } else if in_window || left || clicked_in_window {
            self.ui.focus_back.behind = None;
        }

        // A window that opened now takes the keyboard from whoever waited for it.
        if opened {
            self.ui.focus_back.returning = None;
            return;
        }
        if let Some(openers) = closed {
            // What the window showed is still there in this frame; the next one is without it.
            self.ui.focus_back.returning = Some(openers);
            self.ctx.request_repaint();
            return;
        }
        let Some(openers) = self.ui.focus_back.returning else {
            return;
        };
        if focus.is_some_and(|id| self.takes_the_keyboard(id)) {
            self.ui.focus_back.returning = None;
            return;
        }
        if self.keyboard_is_held_back() {
            return;
        }
        self.ui.focus_back.returning = None;
        let back = openers
            .into_iter()
            .flatten()
            .find(|id| self.takes_the_keyboard(*id));
        if let Some(back) = back {
            self.ctx.memory_mut(|memory| memory.request_focus(back));
            self.ctx.request_repaint();
        }
    }

    /// The control that has the keyboard was pressed and may go with that: then the first one
    /// after it that is still there gets the keyboard. Called in the frame of the press, once all
    /// of the window is drawn.
    pub(super) fn keyboard_to_next_control(&mut self) {
        let focus = self.ctx.memory(|memory| memory.focused());
        let Some((layer, _)) = focus.and_then(|id| place_of(&self.ctx, id)) else {
            return;
        };
        let after = controls(&self.ctx, layer)
            .into_iter()
            .skip_while(|id| Some(*id) != focus)
            .skip(1);
        self.note_press(Next::Control(after.collect()));
    }

    /// The first start is over: the page behind it gets the keyboard.
    pub(super) fn keyboard_to_page(&mut self) {
        self.note_press(Next::Page);
    }

    fn note_press(&mut self, next: Next) {
        let focus = self.ctx.memory(|memory| memory.focused());
        if let Some(control) = focus.filter(|_| by_keyboard(&self.ctx)) {
            self.ui.focus_back.pressed = Some(Pressed {
                control,
                pass: self.ctx.cumulative_pass_nr(),
                next,
            });
        }
    }

    /// Hands the keyboard on from a control that went as it was pressed. Called at the end of a
    /// frame, after the questions and the windows took the keyboard or gave it back.
    ///
    /// Something else that took the keyboard meanwhile keeps it.
    pub(super) fn hand_the_keyboard_on(&mut self) {
        let Some(pressed) = &self.ui.focus_back.pressed else {
            return;
        };
        if pressed.pass == self.ctx.cumulative_pass_nr() {
            // What the press did shows in the next frame.
            self.ctx.request_repaint();
            return;
        }
        let focus = self.ctx.memory(|memory| memory.focused());
        let has_it = focus.is_some_and(|id| self.takes_the_keyboard(id));
        if has_it || self.takes_the_keyboard(pressed.control) {
            self.ui.focus_back.pressed = None;
            return;
        }
        if self.keyboard_is_held_back() {
            return;
        }
        let Some(pressed) = self.ui.focus_back.pressed.take() else {
            return;
        };
        match pressed.next {
            Next::Control(after) => {
                let next = after.into_iter().find(|id| self.takes_the_keyboard(*id));
                if let Some(next) = next {
                    self.ctx.memory_mut(|memory| memory.request_focus(next));
                }
            }
            Next::Page => {
                self.with_area(self.state.area, |view, _| view.take_keyboard());
            }
        }
        self.ctx.request_repaint();
    }

    /// The windows over the areas that are open.
    fn windows_over(&self) -> Vec<Over> {
        let settings = self
            .state
            .dialogs
            .iter()
            .any(|dialog| matches!(dialog, Dialog::Settings(_)));
        [
            (Over::Settings, settings),
            (Over::TryOut, self.state.try_out_open),
            (Over::About, self.ui.about.is_open()),
            (Over::Updates, self.ui.update.is_open()),
            (Over::Agents, self.ui.agents.is_open()),
        ]
        .into_iter()
        .filter_map(|(window, open)| open.then_some(window))
        .collect()
    }

    /// Whether somebody clicked in a window over the areas in this frame.
    fn clicked_in_a_window(&self) -> bool {
        let clicked = self.ctx.input(|input| {
            let clicked = input.pointer.any_click();
            clicked.then(|| input.pointer.interact_pos()).flatten()
        });
        clicked
            .and_then(|at| self.ctx.layer_id_at(at))
            .is_some_and(|layer| layer.order == Order::Middle)
    }

    /// Whether nobody gets the keyboard now: a question, the palette or an open list has it, or
    /// the key that closed a window or pressed a control is still held down.
    fn keyboard_is_held_back(&self) -> bool {
        self.question_open()
            || self.state.dialogs.contains(&Dialog::Palette)
            || Popup::is_any_open(&self.ctx)
            || self.holds_a_key_that_presses()
    }

    /// Whether a key that presses a control, or the one that closes a window, is held down.
    fn holds_a_key_that_presses(&self) -> bool {
        self.ctx.input(|input| {
            [Key::Enter, Key::Space, Key::Escape]
                .iter()
                .any(|key| input.keys_down.contains(key))
        })
    }

    /// Whether the control `id` was drawn in this frame and can be used.
    fn takes_the_keyboard(&self, id: Id) -> bool {
        self.ctx.viewport(|viewport| {
            let widget = viewport.this_pass.widgets.get(id);
            widget.is_some_and(|widget| widget.enabled)
        })
    }

    /// Where the control `id` stands: in an area or the frame of the window, in a window over
    /// the areas, or in a question, the palette or an open list.
    fn order_of(&self, id: Id) -> Option<Order> {
        place_of(&self.ctx, id).map(|(layer, _)| layer.order)
    }

    /// Whether the control `id` stands in an area, in the frame of the window or in a window
    /// over the areas, not in a question, the palette or an open list.
    fn is_behind_questions(&self, id: Id) -> bool {
        matches!(self.order_of(id), Some(Order::Background | Order::Middle))
    }
}
