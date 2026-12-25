//! The EasyLabs folder of the user: settings and downloaded components.

use crate::WbError;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// The name of the environment variable that moves the EasyLabs folder, for tests and for
/// a portable installation.
pub const HOME_VARIABLE: &str = "EASYLABS_HOME";

/// The EasyLabs folder of the user: `%LOCALAPPDATA%\EasyLabs` on Windows,
/// `$HOME/Library/Application Support/EasyLabs` on macOS, unless [`HOME_VARIABLE`] names
/// another folder.
///
/// Nothing is created when the folder is found; the first save creates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EasyLabsHome {
    root: PathBuf,
}

impl EasyLabsHome {
    /// The folder of this user, from the environment of the program.
    pub fn resolve() -> Result<Self, WbError> {
        Self::resolve_with(&|name| std::env::var_os(name))
    }

    /// The folder found through `variable`, which answers for an environment variable.
    /// `EASYLABS_HOME` wins; otherwise the usual place of the system:
    /// `%LOCALAPPDATA%\EasyLabs` on Windows, `$HOME/Library/Application Support/EasyLabs` on
    /// macOS, `$XDG_DATA_HOME/EasyLabs` or `$HOME/.local/share/EasyLabs` elsewhere. A relative
    /// `EASYLABS_HOME` is taken from the current folder, as the command line and the core take
    /// it; the folders of the system must be absolute paths.
    pub fn resolve_with(variable: &dyn Fn(&str) -> Option<OsString>) -> Result<Self, WbError> {
        if let Some(given) = variable(HOME_VARIABLE) {
            let given = if given.is_empty() {
                given
            } else {
                std::path::absolute(&given).map_or(given, PathBuf::into_os_string)
            };
            return absolute(HOME_VARIABLE, given).map(Self::at);
        }
        system_folder(variable).map(Self::at)
    }

    /// The folder `root`, as it is.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder itself.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The settings file, `settings.json`.
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// The folder of downloaded components, `components`.
    pub fn components_folder(&self) -> PathBuf {
        self.root.join("components")
    }
}

/// `value` of the variable `name` as a path, if it is a non-empty absolute path.
fn absolute(name: &str, value: OsString) -> Result<PathBuf, WbError> {
    let path = PathBuf::from(value);
    if path.as_os_str().is_empty() {
        return Err(WbError::HomeUnknown {
            reason: format!("{name} is empty"),
        });
    }
    if !path.is_absolute() {
        return Err(WbError::HomeUnknown {
            reason: format!("{name} is not an absolute path"),
        });
    }
    Ok(path)
}

#[cfg(windows)]
fn system_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, WbError> {
    let local = variable("LOCALAPPDATA").ok_or_else(|| WbError::HomeUnknown {
        reason: "LOCALAPPDATA is not set".to_owned(),
    })?;
    Ok(absolute("LOCALAPPDATA", local)?.join("EasyLabs"))
}

/// Only `HOME` counts on macOS, as in the core: a program started from the Finder gets no
/// variable of the shell.
#[cfg(target_os = "macos")]
fn system_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, WbError> {
    let home = variable("HOME").ok_or_else(|| WbError::HomeUnknown {
        reason: "HOME is not set".to_owned(),
    })?;
    Ok(absolute("HOME", home)?
        .join("Library")
        .join("Application Support")
        .join("EasyLabs"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_folder(variable: &dyn Fn(&str) -> Option<OsString>) -> Result<PathBuf, WbError> {
    if let Some(data) = variable("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        return Ok(absolute("XDG_DATA_HOME", data)?.join("EasyLabs"));
    }
    let home = variable("HOME").ok_or_else(|| WbError::HomeUnknown {
        reason: "neither XDG_DATA_HOME nor HOME is set".to_owned(),
    })?;
    Ok(absolute("HOME", home)?
        .join(".local")
        .join("share")
        .join("EasyLabs"))
}
