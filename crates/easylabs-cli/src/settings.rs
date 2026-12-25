//! The settings folder of the command line: the same folder the window uses.
//!
//! Earlier versions of the command line kept the decisions of the user in
//! `%APPDATA%\EasyLabs` on Windows and `$HOME/.config/easylabs` elsewhere. They are taken
//! over once, without replacing or removing anything; when both folders hold different
//! decisions, both stay and the user is told.

use easylabs_core::{
    HOME_VARIABLE, TakeOver, clean_text, earlier_settings_folder_with, settings_folder_with,
    take_over_settings,
};
use std::{
    env,
    ffi::OsString,
    path::{self, PathBuf},
};

/// The earlier folder as people find it, without the folders of this machine.
const EARLIER: &str = if cfg!(windows) {
    r"%APPDATA%\EasyLabs"
} else {
    "$HOME/.config/easylabs"
};

/// The settings folder, after the decisions of an earlier version were taken over. A notice
/// about the take-over names the folders of `names` as the user knows them.
pub fn folder(names: &[(PathBuf, String)]) -> Result<PathBuf, String> {
    let settings =
        settings_folder_with(&variable).map_err(|error| format!("{} ({})", error, error.code()))?;
    if let Some(earlier) = earlier_settings_folder_with(&|name| env::var_os(name))
        && let Some(notice) = notice(&take_over_settings(&settings, &earlier))
    {
        eprintln!("{}", clean_text(&crate::named(&notice, names), true, 4_096));
    }
    Ok(settings)
}

/// Where the settings are, without taking anything over; `None` if the system does not say it.
pub fn place() -> Option<PathBuf> {
    settings_folder_with(&variable).ok()
}

/// The folders of the settings the user did not write out, each with how a message names
/// it: a relative `EASYLABS_HOME` as it was typed (the core takes it from the current
/// folder), and without `EASYLABS_HOME` the folders of the system the settings lie in, by
/// the variables that name them, because they hold the name of the user. A whole
/// `EASYLABS_HOME` is named as it was typed anyway.
pub fn names() -> Vec<(PathBuf, String)> {
    if let Some(home) = env::var_os(HOME_VARIABLE) {
        let typed = PathBuf::from(&home);
        return match path::absolute(&typed) {
            Ok(whole) if !home.is_empty() && typed.is_relative() => {
                vec![(whole, typed.display().to_string())]
            }
            _ => Vec::new(),
        };
    }
    // The most particular folder first: `$XDG_DATA_HOME` usually lies in `$HOME`.
    let variables: &[&str] = if cfg!(windows) {
        &["LOCALAPPDATA", "APPDATA"]
    } else if cfg!(target_os = "macos") {
        &["HOME"]
    } else {
        &["XDG_DATA_HOME", "HOME"]
    };
    variables
        .iter()
        .filter_map(|name| {
            let folder = PathBuf::from(env::var_os(name).filter(|value| !value.is_empty())?);
            let shown = if cfg!(windows) {
                format!("%{name}%")
            } else {
                format!("${name}")
            };
            folder.is_absolute().then_some((folder, shown))
        })
        .collect()
}

/// The environment variable `name`. The command line has always taken a relative
/// `EASYLABS_HOME` from the current folder; the core wants an absolute one.
fn variable(name: &str) -> Option<OsString> {
    let value = env::var_os(name)?;
    if name != HOME_VARIABLE || value.is_empty() {
        return Some(value);
    }
    Some(path::absolute(&value).map_or(value, PathBuf::into_os_string))
}

/// What the user hears of a take-over, if anything.
fn notice(outcome: &TakeOver) -> Option<String> {
    match outcome {
        TakeOver::NothingThere | TakeOver::AlreadyKnown => None,
        TakeOver::Copied => Some(format!(
            "note: the approved project folders of an earlier version in {EARLIER} were \
             taken over; the earlier file stays where it is"
        )),
        TakeOver::KeptBoth => Some(format!(
            "note: an earlier version kept other approved project folders in {EARLIER}; \
             both were left as they are and the current ones apply. Approve a project \
             again with `easylabs trust` if it is missing"
        )),
        TakeOver::Refused(reason) => Some(format!(
            "note: the approved project folders of an earlier version in {EARLIER} were \
             not taken over: {reason}"
        )),
    }
}
