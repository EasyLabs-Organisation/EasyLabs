//! What the program with the window does around its window: before it opens
//! ([`Installation::before_window`]), and once it is closed because the person agreed to an
//! update ([`Prepared::replace`]).
//!
//! Whatever becomes of an update, the person has a window again. If it did not happen that is
//! the old one, and it says why ([`Note`]).

use crate::{
    AFTER_UPDATE, Begun, InUse, InstallError, Installation, Machine, Opened, Prepared, Version,
    clean_line, lock::PAUSE, prepare::file_name_of,
};
use std::{ffi::OsString, thread, time::Duration};

/// The argument in front of a [`Note`].
const NOTE: &str = "--update-note";

/// The most values of a note, and the most characters of each.
const MAX_FIELDS: usize = 8;
const MAX_VALUE_CHARS: usize = 400;

/// Why an update did not happen, as one program of EasyLabs tells it to the window it starts:
/// the code of the reason with the values of its explanation. The window has the words for it
/// in the language of the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    code: String,
    fields: Vec<(String, String)>,
}

impl Note {
    /// The note about `error`.
    pub fn of(error: &InstallError) -> Self {
        let fields = error.fields().into_iter();
        Self {
            code: error.code().to_owned(),
            fields: fields
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        }
    }

    /// The stable code of the reason.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The values of its explanation, by name.
    pub fn fields(&self) -> &[(String, String)] {
        &self.fields
    }

    /// The arguments that tell a window this note.
    pub fn arguments(&self) -> Vec<OsString> {
        let mut arguments = vec![OsString::from(NOTE), OsString::from(&self.code)];
        let fields = self.fields.iter();
        arguments.extend(fields.map(|(name, value)| OsString::from(format!("{name}={value}"))));
        arguments
    }

    /// The note in `arguments`, if there is one. Anybody can start the window with any
    /// arguments: only a code of an update counts, and its values are cleaned and shortened
    /// like every text from outside.
    pub fn read(arguments: &[OsString]) -> Option<Self> {
        let [first, code, fields @ ..] = arguments else {
            return None;
        };
        let code = code.to_str()?;
        let digits = code.strip_prefix("EL-UPDATE-")?;
        let is_code = digits.len() == 3 && digits.bytes().all(|byte| byte.is_ascii_digit());
        if first != NOTE || !is_code {
            return None;
        }
        let is_name = |name: &str| {
            let plain = |byte: u8| byte.is_ascii_lowercase() || byte == b'_';
            !name.is_empty() && name.len() <= 32 && name.bytes().all(plain)
        };
        let fields = fields.iter().filter_map(|field| {
            let (name, value) = field.to_str()?.split_once('=')?;
            let value = clean_line(value, MAX_VALUE_CHARS).text;
            is_name(name).then(|| (name.to_owned(), value))
        });
        Some(Self {
            code: code.to_owned(),
            fields: fields.take(MAX_FIELDS).collect(),
        })
    }
}

/// How the program with the window goes on before its window opens.
// A program holds one of these, once, at its start: its size costs nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Open {
    /// The window opens.
    Now {
        /// What keeps an update of another program away while the window is open, or why there is
        /// nothing to keep away. Also what is held can say that EasyLabs cannot replace itself
        /// here ([`InUse::hindrance`]).
        in_use: Result<InUse, InstallError>,
        /// Why an update did not happen, if this window is to say so.
        note: Option<Note>,
    },
    /// The window opens beside the old program, which waits until it says that it is open
    /// ([`Installation::window_is_open`]). After that it begins like every program
    /// ([`Installation::begin_after_exchange`]).
    Awaited,
    /// The window of the version that is there now was started, and this program ends.
    Elsewhere,
}

impl Installation {
    /// What the program with the window does first, as the version `current` and with its
    /// `arguments`: it begins like every program ([`Installation::begin`]), with `patience` for
    /// an exchange another program is making.
    ///
    /// # Errors
    ///
    /// Those of [`Installation::begin`], and [`InstallError::Silent`] if the window of the
    /// version that is there now cannot be started. No window opens then.
    pub fn before_window(
        &self,
        current: &Version,
        arguments: &[OsString],
        machine: &dyn Machine,
        patience: Duration,
    ) -> Result<Open, InstallError> {
        // Without an exchange nobody waits: somebody gave the argument by hand, or the exchange is
        // over, and the folder may hold another version than this one by now.
        let from_exchange = arguments == [AFTER_UPDATE];
        if from_exchange && self.is_unsettled() {
            return Ok(Open::Awaited);
        }
        let begun = self.begin_with(current, patience, Duration::ZERO, from_exchange)?;
        let (Begun::Go { interrupted, .. } | Begun::Again { interrupted }) = &begun;
        // What the program that started this one says is more than that it was cut short.
        let note = Note::read(arguments)
            .or_else(|| interrupted.then(|| Note::of(&InstallError::Interrupted)));
        match begun {
            Begun::Go { in_use, .. } => Ok(Open::Now { in_use, note }),
            Begun::Again { .. } => {
                self.start_window(note.as_ref(), machine)?;
                Ok(Open::Elsewhere)
            }
        }
    }

    /// Keeps the program of a window that an update waits for ([`Open::Awaited`]) there while
    /// `next` stands in for it: the same program, started once more because this one could not
    /// draw its window. The program that waits sees only the one it started, and takes the update
    /// back once that one has ended.
    ///
    /// Returns once `next` has said that it is open or has ended, and once nobody waits any more.
    pub fn stay_for(&self, next: &mut dyn Opened) {
        while self.is_unsettled() && !self.new_window_is_open() && !next.has_ended() {
            thread::sleep(PAUSE);
        }
    }

    /// Starts the window that is there now, with `note` if it has something to say.
    fn start_window(&self, note: Option<&Note>, machine: &dyn Machine) -> Result<(), InstallError> {
        let arguments = note.map(Note::arguments).unwrap_or_default();
        machine
            .start(&self.window(), &arguments)
            .map(|_| ())
            .map_err(|error| InstallError::silent(file_name_of(self.system().window()), error))
    }
}

impl Prepared {
    /// Puts this version in the place of the old one, for the old program once its window is
    /// closed: the exchange ([`Prepared::exchange`]), and if it does not happen, the old window
    /// with the reason. The program ends afterwards.
    ///
    /// # Errors
    ///
    /// [`InstallError::Silent`] if not even the old window can be started again. Its files are
    /// back, or the next start puts them back.
    pub fn replace(
        &self,
        in_use: InUse,
        machine: &dyn Machine,
        patience: Duration,
    ) -> Result<(), InstallError> {
        let Err(failed) = self.exchange(&in_use, machine, patience) else {
            return Ok(());
        };
        // Others may begin again, first of all the window that is started here.
        drop(in_use);
        let note = Note::of(&failed.why);
        self.installation().start_window(Some(&note), machine)
    }
}
