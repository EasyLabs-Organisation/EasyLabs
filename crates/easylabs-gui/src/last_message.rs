//! What a person reads when the window does not open, or has to close because of a fault, and what
//! they have to know before it opens. The window itself can say nothing then, and a program
//! started with a double click has no console that would show its error output.

use crate::areas::library::shown::visible;
use crate::{GuiError, UiTexts, system_language};
use easylabs_i18n::Language;
use easylabs_update::InstallError;
use easylabs_workbench::{AppSettings, CoreFailure, EasyLabsHome, SettingsLoad, WbError};
use std::panic::PanicHookInfo;
use std::path::Path;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};

/// The most characters of the technical details that are shown: the message window of the
/// system has no scroll bar, and the text of a graphics driver can be long.
const MAX_DETAIL_CHARS: usize = 1200;

/// The code of [`GuiError::WindowNotOpened`].
const WINDOW_CODE: &str = "EL-GUI-015";

/// What is told outside of the window of the program, mostly why it ended without the person
/// closing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastMessage {
    code: String,
    detail: String,
    /// The values of the explanation of the code, by name.
    values: Vec<(String, String)>,
}

impl LastMessage {
    /// The message for an error with the stable code `code` and the technical `detail`.
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
            values: Vec::new(),
        }
    }

    /// The message for a window that did not open, or that ended with `error`. What EasyLabs
    /// refused itself keeps its own code; everything else is [`GuiError::WindowNotOpened`].
    pub fn of_window(error: &eframe::Error) -> Self {
        if let eframe::Error::AppCreation(cause) = error
            && let Some(own) = cause.downcast_ref::<GuiError>()
        {
            return Self::from(own);
        }
        Self::from(&GuiError::WindowNotOpened {
            reason: error.to_string(),
        })
    }

    /// The message for a fault that said `detail`. A library of the system that the window needs
    /// and that is missing ends the program in the same way, but it is no fault of EasyLabs: it is
    /// [`GuiError::WindowNotOpened`].
    fn of_fault(detail: String) -> Self {
        let missing = detail.contains("Library lib") && detail.contains("could not be loaded");
        Self::from(&if missing {
            GuiError::WindowNotOpened { reason: detail }
        } else {
            GuiError::Fault { detail }
        })
    }

    /// The message for a window that did not open, with the technical details of this one.
    pub(crate) fn as_window_not_opened(&self) -> Self {
        Self::from(&GuiError::WindowNotOpened {
            reason: self.detail.clone(),
        })
    }

    /// The message for a window whose graphics driver failed and `said` why, with the technical
    /// details of this one, the fault that followed.
    pub(crate) fn as_graphics_lost(&self, said: &str) -> Self {
        Self::from(&GuiError::GraphicsLost {
            reason: format!("{said}\n{}", self.detail),
        })
    }

    /// The message for a start without `worker`, the program that computes; none if it is there,
    /// or if only its name is given, which the system looks for itself.
    ///
    /// Whoever starts the window from inside the ZIP file has only this one program, and a virus
    /// scanner may have taken the other one away. The window opens all the same, but it would say
    /// so only once something has to be computed.
    pub fn of_missing_worker(worker: &Path) -> Option<Self> {
        let named_with_folder = worker.components().count() > 1;
        // A folder that cannot be looked into proves nothing: starting the program will tell.
        let missing = named_with_folder && matches!(worker.try_exists(), Ok(false));
        missing.then(|| {
            let program = worker.file_name().unwrap_or_default();
            Self::from(&GuiError::WorkerMissing {
                program: program.to_string_lossy().into_owned(),
            })
        })
    }

    /// The stable code of the error.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The whole text in `language`: what happened, why, what to do, and the technical details
    /// with the version, for a report.
    pub fn text(&self, language: Language) -> String {
        self.text_on(language, cfg!(target_os = "linux"))
    }

    /// [`text`](Self::text) for a computer with Linux, or with another system. On Linux it names
    /// the packages a window needs: there they are parts of their own, which can be missing.
    fn text_on(&self, language: Language, linux: bool) -> String {
        let mut detail: String = self.detail.chars().take(MAX_DETAIL_CHARS).collect();
        if detail.len() < self.detail.len() {
            detail.push('…');
        }
        let detail = visible(&detail, true);
        let version = concat!("EasyLabs ", env!("CARGO_PKG_VERSION"));
        let Ok(texts) = UiTexts::new(language) else {
            // The texts themselves are damaged: this is all that can be said.
            return format!("{version}\n{}: {detail}", self.code);
        };
        let explained = texts.explained_with(&self.code, &self.values);
        let mut said = String::new();
        let packages = if linux && self.code == WINDOW_CODE {
            texts.text("last_message.linux_packages")
        } else {
            String::new()
        };
        for part in [explained.what, explained.why, explained.fix, packages] {
            if !part.is_empty() {
                said.push_str(&part);
                said.push_str("\n\n");
            }
        }
        let details = texts.text("error_part.details");
        format!("{said}{details} ({}, {version}):\n{detail}", self.code)
    }

    /// Tells the person: on the error output, and in a message window of the system where the
    /// program has no console that would show it. Returns once that window is closed.
    pub fn tell(&self, language: Language) {
        let text = self.text(language);
        eprintln!("{text}");
        // Builds for development have a console; see the first lines of `main.rs`.
        #[cfg(windows)]
        if !cfg!(debug_assertions) {
            // If even this window does not open, there is nothing left to say it with.
            let _ = easylabs_caps::shell::show_message("EasyLabs", &text);
        }
        // Whoever started it in a terminal has read it there. After a double click there is none.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if !std::io::IsTerminal::is_terminal(&std::io::stderr()) && !cfg!(debug_assertions) {
            #[cfg(target_os = "linux")]
            crate::message_window::show("EasyLabs", &text);
            #[cfg(target_os = "macos")]
            let _ = easylabs_caps::desktop::show_message("EasyLabs", &text);
        }
    }
}

impl From<&GuiError> for LastMessage {
    fn from(error: &GuiError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

impl From<WbError> for LastMessage {
    fn from(error: WbError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

impl From<InstallError> for LastMessage {
    fn from(error: InstallError) -> Self {
        let values = error.fields().into_iter();
        Self {
            values: values
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
            ..Self::new(error.code(), error.to_string())
        }
    }
}

impl From<CoreFailure> for LastMessage {
    fn from(failure: CoreFailure) -> Self {
        Self::new(failure.code, failure.message)
    }
}

/// The watch over the thread that draws the window, see [`watch_faults`].
#[derive(Debug)]
pub struct FaultWatch {
    telling: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl FaultWatch {
    /// Waits until a fault was told, which includes that the person closed the message; returns
    /// at once if there was none.
    pub fn wait(&self) {
        wait_until_told(&self.telling);
    }
}

fn wait_until_told(telling: &Mutex<Option<JoinHandle<()>>>) {
    let started = telling
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(started) = started {
        let _ = started.join();
    }
}

/// Has `tell` tell the first fault (a panic) of the calling thread, on a thread of its own and
/// at once: on its way out the program stops a run that is computing, which can take a minute,
/// and until then the window would only be gone.
///
/// It is for a thread whose fault ends the program. Faults of other threads are not told: a
/// background task that fails ends alone, and the window says so itself. Everything goes to the
/// error output as before.
pub fn watch_faults(tell: impl Fn(&LastMessage) + Send + Sync + 'static) -> FaultWatch {
    let watched = thread::current().id();
    let before = std::panic::take_hook();
    let tell = Arc::new(tell);
    let first = AtomicBool::new(true);
    let telling = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&telling);
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        if thread::current().id() != watched {
            return;
        }
        if !first.swap(false, Ordering::SeqCst) {
            // A second fault on the way out comes from the first and says nothing new. It can
            // end the program on the spot, so the message is read before.
            wait_until_told(&kept);
            return;
        }
        let message = LastMessage::of_fault(describe(info));
        let tell = Arc::clone(&tell);
        let started = thread::Builder::new()
            .name("easylabs-fault".to_owned())
            .spawn(move || tell(&message));
        *kept.lock().unwrap_or_else(PoisonError::into_inner) = started.ok();
    }));
    FaultWatch { telling }
}

/// What a fault said, and the place in the source it came from.
fn describe(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    let said = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("it gave no reason");
    match info.location() {
        Some(place) => format!("{said}\n({}:{})", place.file(), place.line()),
        None => said.to_owned(),
    }
}

/// The language to write in without a window: the one chosen in the settings of `home`, else
/// that of the computer.
pub fn language_without_window(home: Option<&EasyLabsHome>) -> Language {
    home.and_then(|home| match AppSettings::load(home) {
        SettingsLoad::Loaded(settings) => settings.language,
        SettingsLoad::Fresh | SettingsLoad::Damaged { .. } => None,
    })
    .unwrap_or_else(system_language)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_library_of_the_system_is_no_fault_of_easylabs() {
        let missing = "Library libxkbcommon-x11.so could not be loaded.\n(src/x11.rs:59)";
        let message = LastMessage::of_fault(missing.to_owned());
        assert_eq!(message.code(), WINDOW_CODE);
        assert!(message.text(Language::En).contains("libxkbcommon-x11.so"));
        let fault = LastMessage::of_fault("the list could not be loaded".to_owned());
        assert_eq!(fault.code(), "EL-GUI-016");
    }

    #[test]
    fn on_linux_a_window_that_does_not_open_names_the_packages_it_needs() {
        for language in [Language::En, Language::De] {
            let window = LastMessage::new(WINDOW_CODE, "no adapter");
            let on_linux = window.text_on(language, true);
            for package in ["mesa-vulkan-drivers", "libxkbcommon-x11"] {
                assert!(on_linux.contains(package), "{on_linux}");
                assert!(!window.text_on(language, false).contains(package));
            }
            assert!(on_linux.ends_with("no adapter"), "{on_linux}");
            let other = LastMessage::new("EL-GUI-016", "a fault");
            assert_eq!(
                other.text_on(language, true),
                other.text_on(language, false)
            );
        }
    }
}
