//! The field of a question for the name of something new. A name is proposed and marked, so
//! that another one is typed at once, without deleting the proposed one first; Enter is the
//! answer, once there is a name.

use easylabs_egui_kit::{a11y, line_field};
use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Event, Key, Ui};

/// The most characters of a name. Files and folders are called like what they hold, and many
/// programs cannot open a file whose whole path is very long.
const MAX_CHARS: usize = 60;

/// A name as it is typed.
#[derive(Debug)]
pub(crate) struct NameField {
    /// None until one was proposed.
    name: Option<String>,
    /// Whether the person changed it since the question came up.
    typed: bool,
    /// Whether the field still has to take the keyboard, with the whole name marked unless the
    /// person typed it.
    wants_keyboard: bool,
}

impl Default for NameField {
    /// A field without a name that takes the keyboard when it is first drawn.
    fn default() -> Self {
        Self {
            name: None,
            typed: false,
            wants_keyboard: true,
        }
    }
}

impl NameField {
    /// The name without the spaces around it; empty while there is none.
    pub(crate) fn name(&self) -> &str {
        self.name.as_deref().unwrap_or_default().trim()
    }

    /// Whether no name was proposed yet.
    pub(crate) fn is_new(&self) -> bool {
        self.name.is_none()
    }

    /// Proposes `name` instead of the one proposed before. What the person typed stays.
    pub(crate) fn propose(&mut self, name: String) {
        if !self.typed {
            self.name = Some(name);
        }
    }

    /// The question comes up once more, with the name it held: that one is proposed now.
    pub(crate) fn ask_again(&mut self) {
        self.typed = false;
        self.wants_keyboard = true;
    }

    /// Gives the keyboard to the field when it is drawn next.
    pub(crate) fn take_keyboard(&mut self) {
        self.wants_keyboard = true;
    }

    /// Whether the field gets the keyboard only in the next frame, which has to be asked for.
    pub(crate) fn wants_keyboard(&self) -> bool {
        self.wants_keyboard
    }

    /// Draws the field, called `label` and told from others by `id_salt`; `true` when Enter was
    /// pressed in it and there is a name.
    pub(crate) fn ui(&mut self, ui: &mut Ui, id_salt: &'static str, label: &str) -> bool {
        ui.label(label);
        let name = self.name.get_or_insert_default();
        let field = ui.add(
            line_field(name)
                .id_salt(id_salt)
                .char_limit(MAX_CHARS)
                .desired_width(f32::INFINITY),
        );
        a11y::name(ui.ctx(), field.id, label, None);
        self.typed |= field.changed();
        if std::mem::take(&mut self.wants_keyboard) {
            field.request_focus();
            // One the person typed is not marked: the next key would replace it.
            if !self.typed {
                let end = CCursor::new(name.chars().count());
                let mut state = TextEditState::load(ui.ctx(), field.id).unwrap_or_default();
                let whole = CCursorRange::two(CCursor::default(), end);
                state.cursor.set_char_range(Some(whole));
                state.store(ui.ctx(), field.id);
            }
        }
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        // The Enter that opened the question repeats itself while it is held down. That is no
        // answer.
        let repeats = |event: &Event| {
            matches!(
                event,
                Event::Key {
                    key: Key::Enter,
                    repeat: true,
                    ..
                }
            )
        };
        let held = entered && ui.input(|input| input.events.iter().any(repeats));
        let answered = entered && !held && !self.name().is_empty();
        // Enter takes the keyboard from the field, also when it is no answer.
        self.wants_keyboard |= entered && !answered;
        answered
    }
}
