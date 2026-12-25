//! The file dialogs of the program. On Windows, on a Mac and on a Linux desktop they are the ones
//! every program there shows; elsewhere the window asks with a field for the path.

use crate::{FileDialogs, PromptFileDialogs, PromptQueue};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The file dialogs of the system the window runs on, where it has them. Elsewhere they are the
/// field for a path in the window ([`PromptFileDialogs`]).
#[derive(Debug)]
pub struct SystemFileDialogs {
    /// The field, where the system has no dialogs.
    field: Option<PromptFileDialogs>,
    /// What every dialog starts from: the window it belongs to, once that is open.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    in_front: std::sync::Mutex<rfd::FileDialog>,
    /// Which of them may be on the screen.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    turn: Turn,
}

impl Default for SystemFileDialogs {
    /// Looks once whether the system has dialogs.
    fn default() -> Self {
        Self {
            field: (!has_dialogs()).then(PromptFileDialogs::default),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            in_front: std::sync::Mutex::default(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            turn: Turn::default(),
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn has_dialogs() -> bool {
    true
}

/// On Linux the dialogs come from the portal of the desktop, or from the program `zenity`. A
/// dialog that fails looks like one the person closed, so it is asked before the first one.
#[cfg(target_os = "linux")]
fn has_dialogs() -> bool {
    let folder = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let shared = folder("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let shared: Vec<PathBuf> = std::env::split_paths(&shared).collect();
    let has_bus = folder("DBUS_SESSION_BUS_ADDRESS").is_some()
        || folder("XDG_RUNTIME_DIR").is_some_and(|run| Path::new(&run).join("bus").exists());
    (has_bus && has_portal(&shared)) || Path::new("/usr/bin/zenity").is_file()
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn has_dialogs() -> bool {
    false
}

/// Whether a desktop whose shared files lie in `shared` has a portal that chooses files: the
/// portal itself, which the desktop starts when a program asks, and a part of the desktop that
/// draws the dialog for it.
#[cfg(any(target_os = "linux", test))]
fn has_portal(shared: &[PathBuf]) -> bool {
    /// The most bytes of a description that are read; real ones have a few hundred.
    const MAX_DESCRIPTION_BYTES: u64 = 64 * 1024;
    let starts = shared.iter().any(|folder| {
        let services = folder.join("dbus-1").join("services");
        services
            .join("org.freedesktop.portal.Desktop.service")
            .is_file()
    });
    let draws = |file: PathBuf| {
        file.extension().is_some_and(|ending| ending == "portal")
            && easylabs_ir::read_bounded(&file, MAX_DESCRIPTION_BYTES).is_ok_and(|text| {
                String::from_utf8_lossy(&text).contains("org.freedesktop.impl.portal.FileChooser")
            })
    };
    starts
        && shared.iter().any(|folder| {
            let parts = folder.join("xdg-desktop-portal").join("portals");
            std::fs::read_dir(parts)
                .is_ok_and(|parts| parts.flatten().any(|part| draws(part.path())))
        })
}

/// Those of `filters` that a dialog of the system gets, on `windows` or elsewhere. Only Windows
/// needs one for all files (`*`): its dialog would offer them under an English name otherwise. A
/// Mac takes the endings word for word and would let nobody choose a file, since none ends in an
/// asterisk; `zenity` would hide every name without a dot, such as that of a key file. Without a
/// filter both show all files.
#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
fn filters_for<'a>(
    windows: bool,
    filters: &'a [(&'a str, &'a [&'a str])],
) -> impl Iterator<Item = &'a (&'a str, &'a [&'a str])> {
    filters
        .iter()
        .filter(move |(_, endings)| windows || !endings.contains(&"*"))
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
impl SystemFileDialogs {
    /// Keeps every dialog from now on in front of `window`, which takes no clicks until the
    /// dialog is answered. Without it a dialog could open behind the window.
    #[cfg(not(target_os = "macos"))]
    pub fn set_window(&self, window: &eframe::CreationContext<'_>) {
        *self.lock() = rfd::FileDialog::new().set_parent(window);
    }

    /// A Mac shows every dialog in front of the program that asks, and the program takes no clicks
    /// until it is answered.
    #[cfg(target_os = "macos")]
    pub fn set_window(&self, _window: &eframe::CreationContext<'_>) {}

    fn lock(&self) -> std::sync::MutexGuard<'_, rfd::FileDialog> {
        self.in_front
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn titled(&self, title: &str) -> rfd::FileDialog {
        self.lock().clone().set_title(title)
    }

    fn system_folder(&self, title: &str, cancelled: &dyn Fn() -> bool) -> Option<PathBuf> {
        let dialog = self.titled(title);
        let show = || on_its_own_thread(move || dialog.pick_folder());
        self.turn.ask(cancelled, show)
    }

    fn system_file(
        &self,
        title: &str,
        filters: &[(&str, &[&str])],
        folder: Option<&Path>,
    ) -> Option<PathBuf> {
        let filters = filters_for(cfg!(windows), filters);
        let mut dialog = filters.fold(self.titled(title), |dialog, (name, endings)| {
            dialog.add_filter(*name, endings)
        });
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        let show = || on_its_own_thread(move || dialog.pick_file());
        self.turn.ask(&|| false, show)
    }
}

/// Where EasyLabs has no dialogs of the system, the field takes every question before these.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
impl SystemFileDialogs {
    /// The field for a path is part of the window already.
    pub fn set_window(&self, _window: &eframe::CreationContext<'_>) {}

    fn system_folder(&self, _title: &str, _cancelled: &dyn Fn() -> bool) -> Option<PathBuf> {
        None
    }

    fn system_file(
        &self,
        _title: &str,
        _filters: &[(&str, &[&str])],
        _folder: Option<&Path>,
    ) -> Option<PathBuf> {
        None
    }
}

impl FileDialogs for SystemFileDialogs {
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        self.pick_folder_until(title, &|| false)
    }

    fn pick_folder_until(&self, title: &str, cancelled: &dyn Fn() -> bool) -> Option<PathBuf> {
        match &self.field {
            Some(field) => field.pick_folder_until(title, cancelled),
            None => self.system_folder(title, cancelled),
        }
    }

    fn pick_file(&self, title: &str, filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        match &self.field {
            Some(field) => field.pick_file(title, filters),
            None => self.system_file(title, filters, None),
        }
    }

    fn pick_file_in(
        &self,
        title: &str,
        filters: &[(&str, &[&str])],
        folder: &Path,
    ) -> Option<PathBuf> {
        match &self.field {
            Some(field) => field.pick_file_in(title, filters, folder),
            None => self.system_file(title, filters, Some(folder)),
        }
    }

    fn prompts(&self) -> Option<Arc<PromptQueue>> {
        self.field.as_ref().and_then(PromptFileDialogs::prompts)
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn not_opened(&self) -> u64 {
        self.turn.not_opened()
    }
}

/// A dialog certainly was not on the screen: its thread did not start, or fell.
#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
#[derive(Debug)]
struct NotOpened;

/// Lets one dialog onto the screen at a time, as the window does with its field for a path. A
/// second one can be asked for before the first is there and keeps the clicks from the window:
/// by the keyboard, or in another area. It waits until the first is answered.
#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
#[derive(Debug, Default)]
struct Turn {
    /// Held while a dialog is on the screen.
    screen: std::sync::Mutex<()>,
    /// How many dialogs did not open.
    not_opened: std::sync::atomic::AtomicU64,
}

#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
impl Turn {
    /// The pause between two looks whether the screen is free.
    const PAUSE: std::time::Duration = std::time::Duration::from_millis(50);

    /// The least time between asking for a dialog and somebody closing it: it has to be drawn,
    /// seen and answered. One without an answer before that was never on the screen.
    ///
    /// The time has to tell, because `rfd` answers with none both when somebody cancels and when
    /// the system refuses the dialog, and drops the error that says which of them it was.
    const SOONEST_CANCEL: std::time::Duration = std::time::Duration::from_millis(150);

    /// How many dialogs did not open since the start.
    fn not_opened(&self) -> u64 {
        self.not_opened.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The answer of the dialog that `show` shows once no other one is on the screen. If
    /// `cancelled` says so before that, it is not shown; an answer that comes after the cancel is
    /// none. A dialog that did not open is counted, and has no answer either.
    fn ask(
        &self,
        cancelled: &dyn Fn() -> bool,
        show: impl FnOnce() -> Result<Option<PathBuf>, NotOpened>,
    ) -> Option<PathBuf> {
        use std::sync::TryLockError;
        let _on_screen = loop {
            if cancelled() {
                return None;
            }
            match self.screen.try_lock() {
                Ok(free) => break free,
                // A dialog that failed is not on the screen any more.
                Err(TryLockError::Poisoned(free)) => break free.into_inner(),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Self::PAUSE),
            }
        };
        let asked = std::time::Instant::now();
        let answer = show();
        if cancelled() {
            return None;
        }
        let opened = match &answer {
            Ok(Some(_)) => true,
            Ok(None) => asked.elapsed() >= Self::SOONEST_CANCEL,
            Err(NotOpened) => false,
        };
        if !opened {
            self.not_opened
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        answer.ok().flatten()
    }
}

/// Shows a dialog on a thread that does nothing else. Windows sets a thread up for the dialogs
/// it shows, and the threads of the background tasks do other work before and after it.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn on_its_own_thread(
    show: impl FnOnce() -> Option<PathBuf> + Send + 'static,
) -> Result<Option<PathBuf>, NotOpened> {
    let shown = std::thread::Builder::new()
        .name("easylabs-file-dialog".to_owned())
        .spawn(show);
    let shown = shown.map_err(|_| NotOpened)?;
    shown.join().map_err(|_| NotOpened)
}

#[cfg(test)]
mod tests {
    use super::{NotOpened, Turn, filters_for, has_portal};
    use std::{
        cell::Cell,
        path::PathBuf,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::channel,
        },
        time::Duration,
    };

    #[test]
    fn the_next_dialog_opens_only_once_the_one_before_it_is_answered() {
        let turn = &Turn::default();
        let answered = &AtomicBool::new(false);
        let (shown, is_shown) = channel();
        let (answer, answers) = channel();
        std::thread::scope(|scope| {
            let first = scope.spawn(move || {
                turn.ask(&|| false, || {
                    shown.send(()).unwrap();
                    let folder: Option<PathBuf> = answers.recv().ok();
                    answered.store(true, Ordering::SeqCst);
                    Ok(folder)
                })
            });
            is_shown.recv().unwrap();
            let next = scope.spawn(move || {
                turn.ask(&|| false, || {
                    let alone = answered.load(Ordering::SeqCst);
                    Ok(alone.then(|| PathBuf::from("next")))
                })
            });
            // Time enough for a dialog that does not wait to open beside the first.
            std::thread::sleep(Duration::from_millis(100));
            answer.send(PathBuf::from("first")).unwrap();
            assert_eq!(first.join().unwrap(), Some(PathBuf::from("first")));
            assert_eq!(next.join().unwrap(), Some(PathBuf::from("next")));
        });
    }

    #[test]
    fn a_dialog_that_nobody_wants_any_more_does_not_open_and_its_answer_is_none() {
        let turn = Turn::default();
        let looks = Cell::new(0);
        let after_two_looks = || {
            looks.set(looks.get() + 1);
            looks.get() > 2
        };
        let on_screen = turn.screen.lock().unwrap();
        let waited = turn.ask(&after_two_looks, || panic!("it opened"));
        assert_eq!(waited, None);
        drop(on_screen);

        let cancelled = Cell::new(false);
        let late = turn.ask(&|| cancelled.get(), || {
            cancelled.set(true);
            Ok(Some(PathBuf::from("late")))
        });
        assert_eq!(late, None, "it was cancelled while the dialog was open");
        assert_eq!(
            turn.not_opened(),
            0,
            "nobody misses a dialog that is not wanted"
        );
    }

    #[test]
    fn a_dialog_that_did_not_open_is_not_taken_for_a_cancel() {
        let turn = Turn::default();
        let ask = |show: fn() -> Result<Option<PathBuf>, NotOpened>| turn.ask(&|| false, show);

        // Somebody saw it and closed it.
        let cancelled = ask(|| {
            std::thread::sleep(Turn::SOONEST_CANCEL);
            Ok(None)
        });
        assert_eq!((cancelled, turn.not_opened()), (None, 0));
        // An answer is one, however fast it comes.
        let chosen = ask(|| Ok(Some(PathBuf::from("chosen"))));
        assert_eq!(chosen, Some(PathBuf::from("chosen")));
        assert_eq!(turn.not_opened(), 0);

        // Windows refused it: nobody closes a dialog in no time.
        assert_eq!((ask(|| Ok(None)), turn.not_opened()), (None, 1));
        // Its thread did not start, or fell.
        assert_eq!((ask(|| Err(NotOpened)), turn.not_opened()), (None, 2));
    }

    /// The dialog for a key file, `id_ed25519` for example, asks for all files by their name.
    #[test]
    fn only_windows_gets_a_filter_that_lets_every_file_through() {
        let text: (&str, &[&str]) = ("Text", &["txt", "jsonl"]);
        let all: (&str, &[&str]) = ("All files", &["*"]);
        let filters = [text, all];
        let given = |windows| filters_for(windows, &filters).copied().collect::<Vec<_>>();
        assert_eq!(given(true), [text, all]);
        assert_eq!(given(false), [text]);
    }

    /// Without a part that draws it, the portal answers every question with an error, and the
    /// person would press a button that does nothing.
    #[test]
    fn a_portal_counts_only_with_a_part_that_draws_the_dialog() {
        let root = std::env::temp_dir().join(format!("easylabs-portal-{}", std::process::id()));
        let write = |file: &str, text: &str| {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        };
        let shared = [root.join("nothing here"), root.clone()];
        let chooser = "[portal]\nInterfaces=org.freedesktop.impl.portal.FileChooser;\n";
        write("xdg-desktop-portal/portals/notes.txt", chooser);
        write("xdg-desktop-portal/portals/gnome.portal", "[portal]\n");
        assert!(!has_portal(&shared), "there is no portal at all");
        write("dbus-1/services/org.freedesktop.portal.Desktop.service", "");
        assert!(!has_portal(&shared), "no part draws the dialog");
        write("xdg-desktop-portal/portals/gtk.portal", chooser);
        assert!(has_portal(&shared));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
