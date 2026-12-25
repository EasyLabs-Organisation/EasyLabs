//! What may be opened outside the window, and how it is started: a web page in the browser
//! and a folder in the file manager.
//!
//! The system starts another program for either, so nothing reaches it that EasyLabs did not
//! decide on itself:
//!
//! - **Web pages** ([`openable_pages`]): the source and the licence of each entry of the
//!   library that ships with the program, and the page of the releases of EasyLabs, once its
//!   address is set. An address is compared as a whole with that list, so an address that
//!   came from a server, a project or another catalog is never opened.
//! - **Folders** ([`openable_folder`]): the folders of the files of loaded entries, which
//!   EasyLabs made in its own folder.
//! - **The last export** ([`openable_export`]): the one folder the last export of this session
//!   made, as long as it is still that folder.
//!
//! Neither goes through a command line. On Windows the shell is called directly
//! (`easylabs_caps::shell`); on macOS `/usr/bin/open` and elsewhere `/usr/bin/xdg-open` get
//! the target as their one argument.

use crate::GuiError;
use crate::areas::library::{library_folder, library_limits};
use crate::services::{
    is_remote_or_device, relative_text, shown_folder, web_address, without_verbatim_prefix,
};
use easylabs_components::LibraryCatalog;
use easylabs_core::EXPORT_DESCRIPTION_FILE;
use easylabs_update::ReleaseSource;
use easylabs_workbench::EasyLabsHome;
use std::path::{Path, PathBuf};

/// The longest path below the folder of the library that is shown, in bytes.
const MAX_SHOWN_PATH_BYTES: usize = 1024;

/// Every web page the opener of the program opens. The list comes from the program itself:
/// the library that ships with it and the address of its releases.
pub fn openable_pages() -> Vec<String> {
    let mut pages = Vec::new();
    if let Ok(catalog) = LibraryCatalog::built_in(&library_limits().catalog) {
        for entry in catalog.entries() {
            pages.push(entry.source.page());
            pages.push(entry.license.url.clone());
        }
    }
    // An error while the address of the releases is not set up.
    if let Ok(source) = ReleaseSource::project() {
        pages.push(source.releases_page());
    }
    pages.retain(|page| web_address(page).is_ok());
    pages.sort();
    pages.dedup();
    pages
}

/// Checks that `address` is one of [`openable_pages`], character by character. Anything else
/// is refused with `EL-GUI-014`; nothing is started for a refused address.
pub fn openable_page(address: &str) -> Result<&str, GuiError> {
    let address = web_address(address)?;
    if openable_pages().iter().any(|page| page == address) {
        Ok(address)
    } else {
        Err(GuiError::PageNotOpened {
            address: address.to_owned(),
            reason: "it is not a page of the library that ships with EasyLabs or of its releases"
                .to_owned(),
        })
    }
}

/// Checks that `folder` holds the files of a loaded entry of the library in the EasyLabs
/// folder `home`, and returns it as the file manager gets it.
///
/// It must be `library/installed/<entry>/files` there, reached through no link, beside the
/// receipt every load leaves, and pass [`shown_folder`]. Anything else is refused with
/// `EL-GUI-013`; nothing is started for a refused folder.
pub fn openable_folder(home: &EasyLabsHome, folder: &Path) -> Result<PathBuf, GuiError> {
    let refused = |reason: &str| GuiError::FolderNotShown {
        folder: folder.to_owned(),
        reason: reason.to_owned(),
    };
    const NOT_OURS: &str = "it is not the folder of a loaded entry of the library";
    // Checked before anything touches the file system: looking at a share already
    // connects to it.
    if !folder.is_absolute() {
        return Err(refused("it is not a full path"));
    }
    if is_remote_or_device(folder) {
        return Err(refused("it is on a network share or names a device"));
    }
    // The folder of the library may lie behind a link the person made; the library follows
    // it once when it is opened and names its folders from there on.
    let library = std::fs::canonicalize(library_folder(home))
        .map(without_verbatim_prefix)
        .map_err(|_| refused(NOT_OURS))?;
    let relative = relative_text(&library, folder).map_err(|_| refused(NOT_OURS))?;
    let parts: Vec<&str> = relative.split('/').collect();
    let ["installed", entry, "files"] = parts[..] else {
        return Err(refused(NOT_OURS));
    };
    let inside = |relative: &str| {
        easylabs_ir::resolve_in_project(&library, relative, MAX_SHOWN_PATH_BYTES).map_err(|error| {
            refused(match error {
                easylabs_ir::PathError::Link { .. } => "a link on the way is not followed",
                _ => NOT_OURS,
            })
        })
    };
    let receipt = inside(&format!("installed/{entry}/receipt.json"))?;
    if !std::fs::symlink_metadata(&receipt).is_ok_and(|metadata| metadata.is_file()) {
        return Err(refused(NOT_OURS));
    }
    shown_folder(&without_verbatim_prefix(inside(&relative)?)).map_err(|error| match error {
        // Named as it was asked for.
        GuiError::FolderNotShown { reason, .. } => refused(&reason),
        other => other,
    })
}

/// Checks that `folder` is the folder `made` by the last export of this session, and returns it
/// as the file manager gets it.
///
/// `made` is that folder with every link on the way resolved, noted when the export was done.
/// `folder` has to be written the same, still lead there, still hold the description every
/// export has, and pass [`shown_folder`]. Anything else is refused with `EL-GUI-013`; nothing
/// is started for a refused folder.
pub fn openable_export(made: Option<&Path>, folder: &Path) -> Result<PathBuf, GuiError> {
    let refused = |reason: &str| GuiError::FolderNotShown {
        folder: folder.to_owned(),
        reason: reason.to_owned(),
    };
    // Compared as written before anything touches the file system.
    if made != Some(folder) {
        return Err(refused("it is not the folder the last export made"));
    }
    let shown = shown_folder(folder)?;
    if shown != folder {
        return Err(refused("a link on the way leads somewhere else now"));
    }
    let description = folder.join(EXPORT_DESCRIPTION_FILE);
    if !std::fs::symlink_metadata(&description).is_ok_and(|metadata| metadata.is_file()) {
        return Err(refused("it holds no export any more"));
    }
    Ok(shown)
}

/// Opens `address` with `start` if [`openable_page`] lets it through.
pub(crate) fn open_page_with(
    address: &str,
    start: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), GuiError> {
    let page = openable_page(address)?;
    start(page).map_err(|reason| GuiError::PageNotOpened {
        address: page.to_owned(),
        reason,
    })
}

/// Shows `folder` with `start` if it is the folder `export` of the last export and
/// [`openable_export`] lets it through, or else if [`openable_folder`] does.
pub(crate) fn show_folder_with(
    home: &EasyLabsHome,
    export: Option<&Path>,
    folder: &Path,
    start: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), GuiError> {
    let shown = if export == Some(folder) {
        openable_export(export, folder)?
    } else {
        openable_folder(home, folder)?
    };
    start(&shown).map_err(|reason| GuiError::FolderNotShown {
        folder: shown.clone(),
        reason,
    })
}

/// Opens a page that passed the checks in the browser of the system.
#[cfg(windows)]
pub(crate) fn start_page(address: &str) -> Result<(), String> {
    easylabs_caps::shell::open_page(address).map_err(|error| error.to_string())
}

/// Shows a folder that passed the checks in the file manager of the system.
#[cfg(windows)]
pub(crate) fn start_folder(folder: &Path) -> Result<(), String> {
    easylabs_caps::shell::open_folder(folder).map_err(|error| error.to_string())
}

/// Opens a page that passed the checks in the browser of the system.
#[cfg(not(windows))]
pub(crate) fn start_page(address: &str) -> Result<(), String> {
    crate::services::start_and_wait(system_open(address.as_ref()))
}

/// Shows a folder that passed the checks in the file manager of the system.
#[cfg(not(windows))]
pub(crate) fn start_folder(folder: &Path) -> Result<(), String> {
    crate::services::start_and_wait(system_open(folder.as_os_str()))
}

/// The program of the system that opens a target with what the person set for it, with
/// `target` as its one argument. A checked target starts with `https://` or `/`, so it is
/// never read as an option.
#[cfg(not(windows))]
fn system_open(target: &std::ffi::OsStr) -> std::process::Command {
    use std::process::Stdio;
    const PROGRAM: &str = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "/usr/bin/xdg-open"
    };
    let mut command = std::process::Command::new(PROGRAM);
    command
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_page_starts_nothing() {
        for address in ["https://example.org/", "calc.exe", ""] {
            let result = open_page_with(address, |_| panic!("started for {address:?}"));
            assert_eq!(result.unwrap_err().code(), "EL-GUI-014");
        }
    }

    #[test]
    fn a_refused_folder_starts_nothing() {
        let home = EasyLabsHome::at(std::env::temp_dir().join("easylabs-no-such-home"));
        for folder in [std::env::temp_dir(), PathBuf::from("files")] {
            let result = show_folder_with(&home, None, &folder, |_| panic!("started"));
            assert_eq!(result.unwrap_err().code(), "EL-GUI-013");
        }
    }

    #[test]
    fn a_known_page_is_handed_on_unchanged_and_a_failure_names_it() {
        let pages = openable_pages();
        let page = pages.first().expect("the library names pages");
        let mut started = None;
        open_page_with(page, |address| {
            started = Some(address.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(started.as_ref(), Some(page));

        let error = open_page_with(page, |_| Err("no browser".to_owned())).unwrap_err();
        assert_eq!(error.copyable().as_ref(), Some(page));
        assert!(error.to_string().contains("no browser"), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn every_page_also_passes_the_check_before_the_shell() {
        for page in openable_pages() {
            easylabs_caps::shell::check_page(&page).unwrap();
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn the_program_of_the_system_gets_the_target_as_its_one_argument() {
        let command = system_open("https://example.org/a b;c".as_ref());
        assert!(Path::new(command.get_program()).starts_with("/usr/bin"));
        let arguments: Vec<_> = command.get_args().collect();
        assert_eq!(arguments, ["https://example.org/a b;c"]);
    }
}
