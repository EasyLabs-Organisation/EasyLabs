//! What can go wrong in the window itself, each kind with a stable code `EL-GUI-NNN`.

use crate::areas::library::shown::visible;
use std::path::{Path, PathBuf};

/// An error of the window.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum GuiError {
    /// The texts of the window do not load; a fault of the program, not of the user.
    #[error("the texts of the window do not load: {reason}")]
    Texts {
        /// What the text files said.
        reason: String,
    },
    /// The design values do not load; a fault of the program.
    #[error("the design values do not load: {reason}")]
    Design {
        /// What the design files said.
        reason: String,
    },
    /// The list of actions does not load; a fault of the program.
    #[error("the list of actions does not load: {reason}")]
    Actions {
        /// What the list said.
        reason: String,
    },
    /// The background tasks could not be started.
    #[error("the background tasks could not be started: {reason}")]
    Tasks {
        /// What the task runner said.
        reason: String,
    },
    /// A font file of the bundle is missing.
    #[error("the font file {path} is missing")]
    FontMissing {
        /// The file that was looked for.
        path: PathBuf,
    },
    /// A font file could not be read.
    #[error("the font file {path} could not be read: {reason}")]
    FontRead {
        /// The file.
        path: PathBuf,
        /// What the system said.
        reason: String,
    },
    /// A font file is larger than a font can sensibly be.
    #[error("the font file {path} has {bytes} bytes; at most {limit} are read")]
    FontTooLarge {
        /// The file.
        path: PathBuf,
        /// Its size.
        bytes: u64,
        /// The largest size read.
        limit: u64,
    },
    /// No editor could be started for a file.
    #[error("no editor could be started for {path}: {reason}")]
    OpenerFailed {
        /// The file.
        path: PathBuf,
        /// What the system said.
        reason: String,
    },
    /// A file of the lessons in the EasyLabs folder (the tasks ticked off by hand, the folder
    /// of own lessons) cannot be read, cannot be used, or cannot be written.
    #[error("the file {path} of the lessons cannot be used: {reason}")]
    LearningFile {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// A project was to be made from a template, but there is no source of templates yet.
    #[error("there are no templates yet: they come with the computing core")]
    NoTemplates,
    /// A graph was to be read or saved, or a variant made, but there is nothing to do it
    /// with yet: reading and writing graphs comes with the computing core.
    #[error("graphs cannot be read or saved yet: this comes with the computing core")]
    NoGraphStore,
    /// A file was not opened in an editor, because it is not a text or source file inside
    /// the project folder on a local disk.
    #[error("{path} is not opened: {reason}")]
    OpenerRefused {
        /// The file as it was asked for.
        path: PathBuf,
        /// Why it was refused.
        reason: String,
    },
    /// A folder was not shown in the file manager: EasyLabs did not make it, it is not a
    /// folder on a local disk, or the file manager did not start. The message names the
    /// folder by its own name only, never the folders of the computer above it.
    #[error("the folder \"{}\" was not shown: {reason}", own_name(.folder))]
    FolderNotShown {
        /// The folder as it was asked for.
        folder: PathBuf,
        /// Why it was not shown.
        reason: String,
    },
    /// A web page was not opened in the browser: the program does not name it itself, or
    /// the browser did not start.
    #[error("the web page {} was not opened: {reason}", visible(.address, false))]
    PageNotOpened {
        /// The address as it was asked for; the message shows its hidden characters.
        address: String,
        /// Why it was not opened.
        reason: String,
    },
    /// The window of the program did not open, or its drawing ended with an error.
    #[error("the window could not be opened: {reason}")]
    WindowNotOpened {
        /// What the system or the graphics driver said.
        reason: String,
    },
    /// The program had to end because of a fault in itself (a panic).
    #[error("a fault in the program ended it: {detail}")]
    Fault {
        /// What the fault said and where in the source it happened.
        detail: String,
    },
    /// The program that computes does not lie where it belongs, usually because the window was
    /// started from inside the ZIP file: Windows then unpacks that one program alone.
    #[error("the program \"{program}\" is not in its folder")]
    WorkerMissing {
        /// The name of the program, without its folder.
        program: String,
    },
    /// The driver of the graphics card failed or was restarted while the window was open. Nothing
    /// draws the window any more, so the program had to end.
    #[error("the graphics driver failed or was restarted: {reason}")]
    GraphicsLost {
        /// What the driver said, and the fault that followed.
        reason: String,
    },
    /// The entry in the menu of the desktop was not made or not removed. The message names no
    /// folder of the computer.
    #[error("the entry in the menu was not changed: {reason}")]
    MenuEntry {
        /// What is wrong with the folder of the program, or what the system said.
        reason: String,
    },
    /// Something is wrong with a graph, and its model has no output besides: this one counts
    /// among the problems of the graph.
    #[error("no block is connected to the output of the model")]
    NoModelOutput,
}

/// The own name of `folder` with every hidden character made visible, without the folders
/// above it.
fn own_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    visible(&name.to_string_lossy(), false)
}

impl GuiError {
    /// What the person can copy to open it themselves: the address of a web page or the full
    /// path of a folder. `None` for every other error, and for text with hidden characters,
    /// which would not be what the person sees.
    pub fn copyable(&self) -> Option<String> {
        let text = match self {
            Self::FolderNotShown { folder, .. } => folder.to_str()?.to_owned(),
            Self::PageNotOpened { address, .. } => address.clone(),
            _ => return None,
        };
        (!text.is_empty() && visible(&text, false) == text).then_some(text)
    }

    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Texts { .. } => "EL-GUI-001",
            Self::Design { .. } => "EL-GUI-002",
            Self::Actions { .. } => "EL-GUI-003",
            Self::Tasks { .. } => "EL-GUI-004",
            Self::FontMissing { .. } => "EL-GUI-005",
            Self::FontRead { .. } => "EL-GUI-006",
            Self::FontTooLarge { .. } => "EL-GUI-007",
            Self::OpenerFailed { .. } => "EL-GUI-008",
            Self::LearningFile { .. } => "EL-GUI-009",
            Self::NoTemplates => "EL-GUI-010",
            Self::OpenerRefused { .. } => "EL-GUI-011",
            Self::NoGraphStore => "EL-GUI-012",
            Self::FolderNotShown { .. } => "EL-GUI-013",
            Self::PageNotOpened { .. } => "EL-GUI-014",
            Self::WindowNotOpened { .. } => "EL-GUI-015",
            Self::Fault { .. } => "EL-GUI-016",
            Self::WorkerMissing { .. } => "EL-GUI-017",
            Self::GraphicsLost { .. } => "EL-GUI-018",
            Self::MenuEntry { .. } => "EL-GUI-019",
            Self::NoModelOutput => "EL-GUI-020",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_kind_has_its_own_code_in_the_right_form() {
        let path = PathBuf::from("x");
        let every_kind = [
            GuiError::Texts {
                reason: String::new(),
            },
            GuiError::Design {
                reason: String::new(),
            },
            GuiError::Actions {
                reason: String::new(),
            },
            GuiError::Tasks {
                reason: String::new(),
            },
            GuiError::FontMissing { path: path.clone() },
            GuiError::FontRead {
                path: path.clone(),
                reason: String::new(),
            },
            GuiError::FontTooLarge {
                path: path.clone(),
                bytes: 0,
                limit: 0,
            },
            GuiError::OpenerFailed {
                path: path.clone(),
                reason: String::new(),
            },
            GuiError::LearningFile {
                path: path.clone(),
                reason: String::new(),
            },
            GuiError::OpenerRefused {
                path: path.clone(),
                reason: String::new(),
            },
            GuiError::FolderNotShown {
                folder: path,
                reason: String::new(),
            },
            GuiError::PageNotOpened {
                address: String::new(),
                reason: String::new(),
            },
            GuiError::NoTemplates,
            GuiError::NoGraphStore,
            GuiError::WindowNotOpened {
                reason: String::new(),
            },
            GuiError::Fault {
                detail: String::new(),
            },
            GuiError::WorkerMissing {
                program: String::new(),
            },
            GuiError::GraphicsLost {
                reason: String::new(),
            },
            GuiError::MenuEntry {
                reason: String::new(),
            },
            GuiError::NoModelOutput,
        ];
        let codes: BTreeSet<&str> = every_kind.iter().map(GuiError::code).collect();
        assert_eq!(codes.len(), every_kind.len());
        for code in codes {
            assert!(code.starts_with("EL-GUI-") && code.len() == 10, "{code}");
        }
    }

    #[test]
    fn a_folder_is_named_by_its_own_name_and_copied_whole() {
        let folder = PathBuf::from("someone").join("library").join("files");
        let error = GuiError::FolderNotShown {
            folder: folder.clone(),
            reason: "a reason".to_owned(),
        };
        assert_eq!(
            error.to_string(),
            "the folder \"files\" was not shown: a reason"
        );
        assert_eq!(error.copyable().as_deref(), folder.to_str());
    }

    #[test]
    fn an_address_with_hidden_characters_is_shown_as_it_is_and_not_copied() {
        let error = GuiError::PageNotOpened {
            address: "https://exa\u{202E}mple.org/".to_owned(),
            reason: "a reason".to_owned(),
        };
        assert!(error.to_string().contains("[U+202E]"), "{error}");
        assert_eq!(error.copyable(), None);
    }
}
