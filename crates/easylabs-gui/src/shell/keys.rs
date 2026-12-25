//! From egui's keys to the key combinations of the action list ([`KeyChord`]).

use super::view_controls::SizeStep;
use easylabs_workbench::{ActionId, KeyChord, Keymap, ShortcutScope};
use egui::{Event, Key, Modifiers};

/// The name in `KEY_NAMES` of `key`, if the action list knows the key.
pub fn key_name(key: Key) -> Option<&'static str> {
    use Key as K;
    Some(match key {
        K::A => "A",
        K::B => "B",
        K::C => "C",
        K::D => "D",
        K::E => "E",
        K::F => "F",
        K::G => "G",
        K::H => "H",
        K::I => "I",
        K::J => "J",
        K::K => "K",
        K::L => "L",
        K::M => "M",
        K::N => "N",
        K::O => "O",
        K::P => "P",
        K::Q => "Q",
        K::R => "R",
        K::S => "S",
        K::T => "T",
        K::U => "U",
        K::V => "V",
        K::W => "W",
        K::X => "X",
        K::Y => "Y",
        K::Z => "Z",
        K::Num0 => "0",
        K::Num1 => "1",
        K::Num2 => "2",
        K::Num3 => "3",
        K::Num4 => "4",
        K::Num5 => "5",
        K::Num6 => "6",
        K::Num7 => "7",
        K::Num8 => "8",
        K::Num9 => "9",
        K::F1 => "F1",
        K::F2 => "F2",
        K::F3 => "F3",
        K::F4 => "F4",
        K::F5 => "F5",
        K::F6 => "F6",
        K::F7 => "F7",
        K::F8 => "F8",
        K::F9 => "F9",
        K::F10 => "F10",
        K::F11 => "F11",
        K::F12 => "F12",
        K::Enter => "Enter",
        K::Escape => "Escape",
        K::Tab => "Tab",
        K::Space => "Space",
        K::Backspace => "Backspace",
        K::Delete => "Delete",
        K::Insert => "Insert",
        K::Home => "Home",
        K::End => "End",
        K::PageUp => "PageUp",
        K::PageDown => "PageDown",
        K::ArrowUp => "ArrowUp",
        K::ArrowDown => "ArrowDown",
        K::ArrowLeft => "ArrowLeft",
        K::ArrowRight => "ArrowRight",
        K::Plus => "Plus",
        K::Minus => "Minus",
        K::Equals => "Equals",
        K::Comma => "Comma",
        K::Period => "Period",
        K::Slash => "Slash",
        K::Backslash => "Backslash",
        K::Semicolon => "Semicolon",
        K::Quote => "Quote",
        K::OpenBracket => "OpenBracket",
        K::CloseBracket => "CloseBracket",
        K::Backtick => "Backtick",
        _ => return None,
    })
}

/// The combination of `key` with `modifiers`. Ctrl is the command key of the platform.
pub fn chord(key: Key, modifiers: Modifiers) -> Option<KeyChord> {
    let name = key_name(key)?;
    KeyChord::new(
        name,
        modifiers.command || modifiers.ctrl,
        modifiers.shift,
        modifiers.alt,
    )
    .ok()
}

/// The actions that the keys pressed this frame mean at `at`. Their key events are taken
/// out of the input, so that no control reacts to them as well. `skip` leaves an action's
/// keys to the controls (for example "Undo" while a text field has the focus).
pub fn take_actions(
    ctx: &egui::Context,
    keymap: &Keymap,
    at: ShortcutScope,
    skip: impl Fn(ActionId, &KeyChord) -> bool,
) -> Vec<ActionId> {
    ctx.input_mut(|input| {
        let mut found = Vec::new();
        input.events.retain(|event| {
            let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let Some(chord) = chord(*key, *modifiers) else {
                return true;
            };
            let Some(action) = keymap.by_shortcut(&chord, at) else {
                return true;
            };
            if skip(action, &chord) {
                return true;
            }
            found.push(action);
            false
        });
        found
    })
}

/// The step of the size of the window that `key` with `modifiers` stands for, as in a browser.
/// Shift does not count: many keyboards have the plus sign only with it.
fn size_step(key: Key, modifiers: Modifiers) -> Option<SizeStep> {
    if !(modifiers.command || modifiers.ctrl) || modifiers.alt {
        return None;
    }
    match key {
        Key::Plus | Key::Equals => Some(SizeStep::Larger),
        Key::Minus => Some(SizeStep::Smaller),
        Key::Num0 => Some(SizeStep::Standard),
        _ => None,
    }
}

/// The steps of the size of the window that the keys pressed this frame ask for. Their key
/// events are taken out of the input. An action and the canvas come first: ask only after they
/// had their turn.
pub fn take_size_steps(ctx: &egui::Context) -> Vec<SizeStep> {
    ctx.input_mut(|input| {
        let mut steps = Vec::new();
        input.events.retain(|event| {
            let Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let step = size_step(*key, *modifiers);
            steps.extend(step);
            step.is_none()
        });
        steps
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_and_a_digit_make_the_chord_of_an_area() {
        let chord = chord(Key::Num2, Modifiers::CTRL).unwrap();
        assert_eq!(chord.to_string(), "Ctrl+2");
        let chord = super::chord(Key::Z, Modifiers::CTRL | Modifiers::SHIFT).unwrap();
        assert_eq!(chord.to_string(), "Ctrl+Shift+Z");
    }

    #[test]
    fn the_keys_of_the_size_need_ctrl_and_do_not_mind_shift() {
        let with_shift = Modifiers::CTRL | Modifiers::SHIFT;
        for modifiers in [Modifiers::CTRL, Modifiers::COMMAND, with_shift] {
            assert_eq!(size_step(Key::Plus, modifiers), Some(SizeStep::Larger));
            assert_eq!(size_step(Key::Equals, modifiers), Some(SizeStep::Larger));
            assert_eq!(size_step(Key::Minus, modifiers), Some(SizeStep::Smaller));
            assert_eq!(size_step(Key::Num0, modifiers), Some(SizeStep::Standard));
            assert_eq!(size_step(Key::Num1, modifiers), None);
        }
        // Without Ctrl they are text, and with Ctrl and Alt they may be a sign of the keyboard.
        for modifiers in [Modifiers::NONE, Modifiers::CTRL | Modifiers::ALT] {
            assert_eq!(size_step(Key::Num0, modifiers), None);
        }
    }

    #[test]
    fn every_name_is_one_the_action_list_knows() {
        for key in Key::ALL {
            if let Some(name) = key_name(*key) {
                assert!(
                    easylabs_workbench::KEY_NAMES.contains(&name),
                    "{key:?} -> {name}"
                );
            }
        }
    }
}
