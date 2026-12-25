//! What the window shows of a text of the core: paths inside the project relative to it,
//! the other folders of the machine by what they are, never by where they are, and every
//! character that hides text or turns it around written as an escape.
//!
//! The core names the folders of the machine before it cleans and shortens a message
//! ([`KnownFolders`]); the window names them again, with the folder of the project, in every
//! text it gets. Messages end up in screenshots and reports. Every failure the window gets
//! passes through [`Shown::text`].

#[cfg(test)]
pub(crate) use easylabs_core::name_folder;
use easylabs_core::{Core, KnownFolders};
use std::path::Path;

/// The folders a message must not name, each with the name it is given instead.
#[derive(Debug, Clone, Default)]
pub(crate) struct Shown {
    folders: KnownFolders,
}

impl Shown {
    /// The folders the messages of `core` name: the settings folder, the folder of the
    /// worker program, the folder of the user and the folder for temporary files.
    pub(crate) fn of_core(core: &Core) -> Self {
        Self {
            folders: core.folders().clone(),
        }
    }

    /// These folders and `folder`, named `shown`; with `"."`, paths inside it are written
    /// relative to it.
    pub(crate) fn with(&self, folder: &Path, shown: &str) -> Self {
        Self {
            folders: self.folders.with(folder, shown),
        }
    }

    /// These folders and a folder as `written` in a message of the core, named `shown`.
    pub(crate) fn with_written(&self, written: &str, shown: &str) -> Self {
        Self {
            folders: self.folders.with_written(written, shown),
        }
    }

    /// `text` as the window shows it.
    pub(crate) fn text(&self, text: &str) -> String {
        easylabs_ir::printable(&self.folders.name(text))
    }
}

/// The last part of `folder`, as a message names a folder the user chose without the
/// folders above it.
pub(crate) fn last_part(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || "the chosen folder".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_core::{SETTINGS_FOLDER, USER_FOLDER};

    #[test]
    fn a_folder_is_named_as_shown_in_every_way_it_may_be_written() {
        let folder = Path::new(r"C:\Users\someone\lab");
        let text = r#"reading "\\?\C:\Users\someone\lab\runs\r1" and "C:/Users/someone/lab/data" and "C:\Users\someone\lab" and C:\Users\someone\lab2"#;
        assert_eq!(
            name_folder(text, folder, "."),
            r#"reading "runs\r1" and "data" and "." and C:\Users\someone\lab2"#
        );
        assert_eq!(
            name_folder(text, folder, "my lab"),
            r#"reading "my lab\runs\r1" and "my lab/data" and "my lab" and C:\Users\someone\lab2"#
        );
    }

    #[test]
    fn a_folder_is_found_in_any_case_of_its_letters() {
        let folder = Path::new(r"C:\Users\Someone\Lab");
        assert_eq!(
            name_folder(r#""c:\users\someone\lab\graphs\a.json""#, folder, "."),
            r#""graphs\a.json""#
        );
    }

    #[test]
    fn the_folders_of_the_program_and_of_the_user_are_named_by_what_they_are() {
        let shown = Shown::default()
            .with(Path::new(r"C:\Users\someone"), USER_FOLDER)
            .with(
                Path::new(r"C:\Users\someone\AppData\Local\EasyLabs"),
                SETTINGS_FOLDER,
            )
            .with(Path::new(r"C:\Users\someone\lab"), ".");
        assert_eq!(
            shown.text(
                r#""C:\Users\someone\AppData\Local\EasyLabs\trust.json", "C:\Users\someone\lab\graphs\a.json", "C:\Users\someone\Desktop\x.txt""#
            ),
            r#""<settings folder>\trust.json", "graphs\a.json", "~\Desktop\x.txt""#
        );
        assert_eq!(shown.text("evil\u{202e}nosj"), "evil\\u{202e}nosj");
    }
}
