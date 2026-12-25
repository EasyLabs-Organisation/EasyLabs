//! The entry of EasyLabs in the menu of a Linux desktop: a small text file that names the
//! program, and the symbol beside it, both in the folder of the person's own applications.
//!
//! EasyLabs is a folder the person unpacked, so nobody else makes the entry. It is offered at
//! the first start and in the settings, and nothing is written before the person says so.

use crate::{GuiError, UiTexts, symbol::PICTURE};
use easylabs_i18n::Language;
use easylabs_ir::{WriteOptions, is_missing, read_bounded, write_atomic};
use std::env;
use std::path::{Path, PathBuf};

/// The name of the program, which the window tells the desktop as its own. By this name the
/// desktop finds the entry of a window, and with it the symbol.
pub const PROGRAM_NAME: &str = "easylabs-gui";

/// The most bytes of an entry that are read; those of EasyLabs are far smaller.
const MAX_ENTRY_BYTES: u64 = 64 * 1024;

/// What the menu of the desktop has of EasyLabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuState {
    /// No entry.
    Missing,
    /// An entry that starts this program.
    Here,
    /// An entry that starts EasyLabs from another folder, which may be gone.
    Elsewhere,
}

/// The entry of one EasyLabs program in the menu of the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    /// The folder of the person's own applications.
    folder: PathBuf,
    program: PathBuf,
}

impl MenuEntry {
    /// The entry for this program on this computer; none where the menu works another way, or
    /// where the system does not say which folders are the person's.
    pub fn of_system() -> Option<Self> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let data = data_folder(&|name| env::var_os(name).map(PathBuf::from))?;
        Some(Self::new(&data, env::current_exe().ok()?))
    }

    /// The entry for `program` in the menu that reads the data folder `data`
    /// (`~/.local/share`).
    pub fn new(data: &Path, program: impl Into<PathBuf>) -> Self {
        Self {
            folder: data.join("applications"),
            program: program.into(),
        }
    }

    /// The file of the entry.
    pub fn file(&self) -> PathBuf {
        self.folder.join(format!("{PROGRAM_NAME}.desktop"))
    }

    /// The file of the symbol.
    pub fn symbol(&self) -> PathBuf {
        self.folder.join(format!("{PROGRAM_NAME}.png"))
    }

    /// What the menu has now. Reads a file: only called from a background task.
    pub fn state(&self) -> MenuState {
        let entry = self.file();
        if is_missing(&entry) {
            return MenuState::Missing;
        }
        // An entry that cannot be read starts something else as far as anyone can tell.
        let text = read_bounded(&entry, MAX_ENTRY_BYTES).unwrap_or_default();
        let here = path_text(&self.program).map(try_line).is_ok_and(|wanted| {
            String::from_utf8_lossy(&text)
                .lines()
                .any(|line| line.trim_end() == wanted)
        });
        if here {
            MenuState::Here
        } else {
            MenuState::Elsewhere
        }
    }

    /// Writes the entry and its symbol, over those of an EasyLabs in another folder. Writes
    /// files: only called from a background task.
    ///
    /// # Errors
    ///
    /// [`GuiError::MenuEntry`] if the menu cannot name the folder of the program or the files
    /// cannot be written, [`GuiError::Texts`] if the texts of the window do not load.
    pub fn make(&self) -> Result<(), GuiError> {
        let symbol = self.symbol();
        let words = Words::load()?;
        let text = entry_text(path_text(&self.program)?, path_text(&symbol)?, &words);
        std::fs::create_dir_all(&self.folder).map_err(|error| refused(error.to_string()))?;
        // The symbol first: an entry never names a picture that is not there yet.
        for (file, bytes) in [(symbol, PICTURE), (self.file(), text.as_bytes())] {
            write_atomic(&file, bytes, WriteOptions { overwrite: true })
                .map_err(|error| refused(error.to_string()))?;
        }
        Ok(())
    }

    /// Takes the entry and its symbol out of the menu, whichever folder it starts. Nothing is
    /// wrong if they are not there. Only called from a background task.
    ///
    /// # Errors
    ///
    /// [`GuiError::MenuEntry`] if a file cannot be removed.
    pub fn remove(&self) -> Result<(), GuiError> {
        for file in [self.file(), self.symbol()] {
            match std::fs::remove_file(&file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(refused(error.to_string()));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn refused(reason: impl Into<String>) -> GuiError {
    GuiError::MenuEntry {
        reason: reason.into(),
    }
}

/// The folder for the data of the person's programs, as desktops look for it: what
/// `XDG_DATA_HOME` names, else `.local/share` in the home folder. A path that is not a full one
/// counts as none.
fn data_folder(variable: &dyn Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let full = |name| variable(name).filter(|path| path.is_absolute());
    full("XDG_DATA_HOME").or_else(|| Some(full("HOME")?.join(".local").join("share")))
}

/// `path` as the text of an entry, if the menu can start a program there: it has to be Unicode
/// without line breaks, and desktops disagree about how a percent sign is written.
fn path_text(path: &Path) -> Result<&str, GuiError> {
    path.to_str()
        .filter(|text| !text.contains(|sign: char| sign.is_control() || sign == '%'))
        .ok_or_else(|| {
            refused(
                "the path of the folder holds a percent sign, a control character or a name \
                 that is not Unicode",
            )
        })
}

/// `text` as a value of an entry, where a backslash begins a special sign.
fn value(text: &str) -> String {
    text.replace('\\', r"\\")
}

/// The line that names the program the desktop looks for: without it, the entry is hidden. So
/// it goes from the menu by itself when the person deletes the folder.
fn try_line(program: &str) -> String {
    format!("TryExec={}", value(program))
}

/// `program` as a command: in quotes, because its folder can have spaces, and in quotes four
/// signs need a backslash.
fn command(program: &str) -> String {
    let mut quoted = String::from("\"");
    for sign in program.chars() {
        if matches!(sign, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(sign);
    }
    quoted.push('"');
    value(&quoted)
}

/// What the entry says about EasyLabs, in English and in German: what it is, and what for.
struct Words {
    kind: [String; 2],
    comment: [String; 2],
}

impl Words {
    fn load() -> Result<Self, GuiError> {
        let texts = [UiTexts::new(Language::En)?, UiTexts::new(Language::De)?];
        let both = |key: &str| texts.each_ref().map(|texts| texts.text(key));
        Ok(Self {
            kind: both("menu.entry_kind"),
            comment: both("menu.entry_comment"),
        })
    }
}

/// The text of the entry, in the form every Linux desktop reads (the Desktop Entry
/// Specification of freedesktop.org).
fn entry_text(program: &str, symbol: &str, words: &Words) -> String {
    let [kind, kind_de] = words.kind.each_ref().map(|text| value(text));
    let [comment, comment_de] = words.comment.each_ref().map(|text| value(text));
    let lines = [
        "[Desktop Entry]".to_owned(),
        "Type=Application".to_owned(),
        "Name=EasyLabs".to_owned(),
        format!("GenericName={kind}"),
        format!("GenericName[de]={kind_de}"),
        format!("Comment={comment}"),
        format!("Comment[de]={comment_de}"),
        try_line(program),
        format!("Exec={}", command(program)),
        format!("Icon={}", value(symbol)),
        "Terminal=false".to_owned(),
        // The window takes the word of the menu that it was started there, and comes to the front.
        "StartupNotify=true".to_owned(),
        "Categories=Education;Science;ArtificialIntelligence;".to_owned(),
        format!("StartupWMClass={PROGRAM_NAME}"),
    ];
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line<'a>(text: &'a str, key: &str) -> &'a str {
        let mut found = text.lines().filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then_some(value)
        });
        let value = found.next().expect("the entry has the line");
        assert_eq!(found.next(), None, "{key} stands once");
        value
    }

    fn entry(program: &str, symbol: &str) -> String {
        entry_text(program, symbol, &Words::load().unwrap())
    }

    #[test]
    fn the_entry_says_in_both_languages_what_easylabs_is() {
        let text = entry("/a/easylabs-gui", "/i.png");
        for key in ["GenericName", "Comment"] {
            let german = line(&text, &format!("{key}[de]"));
            assert!(!line(&text, key).is_empty() && !german.is_empty(), "{text}");
            assert_ne!(line(&text, key), german, "{text}");
        }
    }

    #[test]
    fn a_folder_with_spaces_and_accents_is_named_as_it_is() {
        let program = "/srv/Café tools/EasyLabs/easylabs-gui";
        let icon = "/srv/Café tools/icons/easylabs-gui.png";
        let text = entry(program, icon);
        assert!(
            text.starts_with("[Desktop Entry]\nType=Application\n"),
            "{text}"
        );
        assert!(text.ends_with('\n'), "{text}");
        assert_eq!(line(&text, "TryExec"), program);
        assert_eq!(line(&text, "Exec"), format!("\"{program}\""));
        assert_eq!(line(&text, "Icon"), icon);
    }

    /// In a command, a sign with a meaning of its own gets a backslash, and in every value a
    /// backslash is written twice.
    #[test]
    fn signs_with_a_meaning_of_their_own_are_marked() {
        let text = entry(r#"/a$b/c"d/e`f/g\h"#, "/i");
        assert_eq!(line(&text, "TryExec"), r#"/a$b/c"d/e`f/g\\h"#);
        assert_eq!(line(&text, "Exec"), r#""/a\\$b/c\\"d/e\\`f/g\\\\h""#);
    }

    #[test]
    fn a_folder_no_menu_can_name_is_refused_with_the_reason() {
        for path in ["/a/50% off/easylabs-gui", "/a/two\nlines/easylabs-gui"] {
            let error = path_text(Path::new(path)).unwrap_err();
            assert_eq!(error.code(), "EL-GUI-019");
            assert!(!error.to_string().contains("/a/"), "{error}");
        }
    }

    #[test]
    fn the_folder_is_the_one_desktops_read() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let place = |name: &str| Path::new(root).join(name);
        let find = |data: Option<PathBuf>, home: Option<PathBuf>| {
            data_folder(&|name| match name {
                "XDG_DATA_HOME" => data.clone(),
                "HOME" => home.clone(),
                _ => None,
            })
        };
        let usual = Some(place("home").join(".local").join("share"));
        assert_eq!(find(None, Some(place("home"))), usual);
        assert_eq!(find(Some("data".into()), Some(place("home"))), usual);
        assert_eq!(find(Some("".into()), Some(place("home"))), usual);
        assert_eq!(
            find(Some(place("data")), Some(place("home"))),
            Some(place("data"))
        );
        assert_eq!(find(None, None), None);
    }
}
