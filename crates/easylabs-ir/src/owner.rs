//! Folders of the person that belong to another account, and the one command that helps.
//!
//! That comes from starting EasyLabs with `sudo` once. What it makes then belongs to the
//! administrator, and from then on the person may read it and not change it: no setting is saved any
//! more, and no update takes place.

use easylabs_caps::is_of_another_account;
use std::{
    ffi::OsString,
    path::{Component, Path, PathBuf},
};

/// The variables that can lead to a folder of the person. Every terminal knows the first one. The
/// others may have been there for this one program only, so they count where the first one does not
/// lead, the more exact one first.
const VARIABLES: [&str; 3] = [HOME, "EASYLABS_HOME", "XDG_DATA_HOME"];
const HOME: &str = "HOME";

/// The command that gives the folder `folder` and everything in it back to the person, for a
/// terminal. `None` unless the folder, or one of `files` in it, belongs to another account than the
/// one this program runs as.
///
/// EasyLabs only names the command. It asks for a password, and what belongs to another account is
/// not for EasyLabs to change. The folder is named by a variable that leads there, for which
/// `variable` answers, or by its own name alone: a message never tells whose folder it is. One
/// without a name of its own, such as the topmost folder, gets no command.
pub fn command_to_take_back(
    folder: &Path,
    files: &[&str],
    variable: &dyn Fn(&str) -> Option<OsString>,
) -> Option<String> {
    let files = files.iter().map(|file| folder.join(file));
    let mut places = files.chain([folder.to_path_buf()]);
    places
        .any(|place| is_of_another_account(&place))
        .then(|| command(folder, variable))
        .flatten()
}

/// [`command_to_take_back`], whomever the folder belongs to.
fn command(folder: &Path, variable: &dyn Fn(&str) -> Option<OsString>) -> Option<String> {
    let own_name = folder.file_name()?;
    let below = |name: &'static str| {
        let start = std::path::absolute(PathBuf::from(variable(name)?)).ok()?;
        // Everything lies below the topmost folder: a path from there says too much.
        start.parent()?;
        let rest = folder.strip_prefix(&start).ok()?;
        Some((name, rest.to_path_buf()))
    };
    let named: Vec<String> = match VARIABLES.into_iter().find_map(below) {
        Some((name, rest)) => {
            let rest = parts(&rest);
            // A terminal that does not know the variable would read only the slash after it, which
            // is everything on the computer. With `:?` the shell refuses the command instead.
            let start = if name == HOME && !rest.is_empty() {
                format!("${name}")
            } else {
                format!("${{{name}:?}}")
            };
            std::iter::once(start).chain(rest).collect()
        }
        None => parts(Path::new(own_name)),
    };
    // The slash at the end leads through a link: without it `chown` changes the link alone and not
    // the folder it stands for.
    Some(format!("sudo chown -R \"$USER\" \"{}/\"", named.join("/")))
}

/// The names on the path `path`, as they stand between two `"` of a shell.
fn parts(path: &Path) -> Vec<String> {
    let names = path.components().filter_map(|part| match part {
        Component::Normal(_) | Component::ParentDir => Some(part.as_os_str().to_string_lossy()),
        _ => None,
    });
    let mut parts = Vec::new();
    for name in names {
        let mut part = String::new();
        for c in name.chars() {
            if matches!(c, '"' | '\\' | '$' | '`') {
                part.push('\\');
            }
            part.push(c);
        }
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::{command, command_to_take_back};
    use std::{
        ffi::OsString,
        path::{Path, PathBuf},
    };

    /// The command for `folder` with the variables `given`.
    fn with(folder: &Path, given: &[(&str, &Path)]) -> String {
        command(folder, &|name| {
            let found = given.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| OsString::from(value))
        })
        .unwrap()
    }

    /// The folder of somebody whose name no message says.
    fn ada() -> PathBuf {
        std::env::temp_dir().join("ada")
    }

    #[test]
    fn the_command_names_the_folder_without_the_name_of_the_person() {
        let home = ada();
        let data = home.join(".local").join("share");
        let settings = data.join("EasyLabs");
        let by_home = "sudo chown -R \"$USER\" \"$HOME/.local/share/EasyLabs/\"";
        assert_eq!(with(&settings, &[("HOME", &home)]), by_home);
        // A new terminal need not know the others.
        assert_eq!(
            with(&settings, &[("HOME", &home), ("XDG_DATA_HOME", &data)]),
            by_home
        );
        assert_eq!(
            with(&settings, &[("HOME", &home), ("EASYLABS_HOME", &settings)]),
            by_home
        );
        let winding = home.join("work").join("..").join("labs");
        assert_eq!(
            with(&winding, &[("HOME", &home), ("EASYLABS_HOME", &winding)]),
            "sudo chown -R \"$USER\" \"$HOME/work/../labs/\""
        );
    }

    /// `"$EASYLABS_HOME/"` without a value is `/`, everything on the computer.
    #[test]
    fn a_variable_the_terminal_may_not_know_makes_the_shell_refuse_the_command() {
        let home = ada();
        let data = std::env::temp_dir().join("labs");
        let settings = data.join("EasyLabs");
        assert_eq!(
            with(&settings, &[("HOME", &home), ("XDG_DATA_HOME", &data)]),
            "sudo chown -R \"$USER\" \"${XDG_DATA_HOME:?}/EasyLabs/\""
        );
        assert_eq!(
            with(&settings, &[("HOME", &home), ("EASYLABS_HOME", &settings)]),
            "sudo chown -R \"$USER\" \"${EASYLABS_HOME:?}/\""
        );
        assert_eq!(
            with(&home, &[("HOME", &home)]),
            "sudo chown -R \"$USER\" \"${HOME:?}/\""
        );
    }

    #[test]
    fn the_topmost_folder_gets_no_command() {
        let home = ada();
        let topmost = home.ancestors().last().unwrap().to_path_buf();
        for folder in [topmost, home.join("..")] {
            for value in [None, Some(&home), Some(&folder)] {
                let variable = |_: &str| value.map(|value| value.clone().into_os_string());
                assert_eq!(command(&folder, &variable), None, "{folder:?}: {value:?}");
            }
        }
    }

    #[test]
    fn a_folder_no_variable_leads_to_is_named_by_its_own_name() {
        let elsewhere = ada().join("easylabs-update");
        let other = std::env::temp_dir().join("bob");
        let topmost = elsewhere.ancestors().last().unwrap().to_path_buf();
        let none: &[(&str, &Path)] = &[];
        for given in [
            none,
            &[("HOME", other.as_path())],
            &[("HOME", topmost.as_path())],
            &[("HOME", Path::new(""))],
        ] {
            assert_eq!(
                with(&elsewhere, given),
                "sudo chown -R \"$USER\" \"easylabs-update/\"",
                "{given:?}"
            );
        }
    }

    /// The person types it into a shell: a sign of a name must not become a part of the command.
    #[cfg(unix)]
    #[test]
    fn no_sign_of_a_name_means_anything_to_the_shell() {
        let home = ada();
        let folder = home.join("my \"$(labs)` \\ of 2026");
        assert_eq!(
            with(&folder, &[("HOME", &home)]),
            "sudo chown -R \"$USER\" \"$HOME/my \\\"\\$(labs)\\` \\\\ of 2026/\""
        );
    }

    /// The folder the shell of this system reads out of `command` in a terminal that knows the
    /// variables `known` and no others; `None` if it refuses the command.
    #[cfg(unix)]
    fn in_a_terminal(command: &str, known: &[(&str, &Path)]) -> Option<PathBuf> {
        use std::{os::unix::ffi::OsStringExt as _, process::Command};
        // Here `sudo` changes nothing and only says which folder it was given.
        let lines = format!("sudo() {{ printf %s \"$4\"; }}\n{command}");
        let said = Command::new("/bin/sh")
            .arg("-c")
            .arg(lines)
            .env_clear()
            .env("USER", "ada")
            .envs(known.iter().copied())
            .output()
            .unwrap();
        let folder = PathBuf::from(OsString::from_vec(said.stdout));
        said.status.success().then_some(folder)
    }

    #[cfg(unix)]
    #[test]
    fn a_new_terminal_finds_the_folder_or_refuses_the_command() {
        let home = ada();
        let labs = std::env::temp_dir().join("labs");
        let own = home.join("my \"$(labs)` \\ of 2026");
        for (folder, name, value) in [
            (own.clone(), "EASYLABS_HOME", &own),
            (home.clone(), "EASYLABS_HOME", &home),
            (labs.clone(), "EASYLABS_HOME", &labs),
            (labs.join("EasyLabs"), "XDG_DATA_HOME", &labs),
        ] {
            let known: [(&str, &Path); 2] = [("HOME", &home), (name, value)];
            let command = with(&folder, &known);
            let here = in_a_terminal(&command, &known);
            assert_eq!(here.as_ref(), Some(&folder), "{command}");
            let new = in_a_terminal(&command, &known[..1]);
            let is_found = folder.starts_with(&home);
            assert_eq!(new, is_found.then_some(folder), "{command}");
        }
    }

    /// Otherwise the link alone gets another owner, and the folder behind it stays as it is.
    #[cfg(unix)]
    #[test]
    fn a_link_leads_the_command_to_its_folder() {
        use std::{fs, os::unix::fs::symlink};
        let home = std::env::temp_dir().join(format!("easylabs-owner-link-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(home.join("elsewhere")).unwrap();
        let link = home.join("EasyLabs");
        symlink(home.join("elsewhere"), &link).unwrap();
        let known: [(&str, &Path); 1] = [("HOME", &home)];
        let command = with(&link, &known);
        let named = in_a_terminal(&command, &known).unwrap();
        // `chown` looks at it in the same way: a link itself, unless a slash follows.
        let found = fs::symlink_metadata(&named);
        fs::remove_dir_all(&home).unwrap();
        assert!(found.unwrap().is_dir(), "{command}");
    }

    #[test]
    fn what_belongs_to_the_person_needs_no_command() {
        let folder = std::env::temp_dir().join(format!("easylabs-owner-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("own.lock"), b"").unwrap();
        let found = command_to_take_back(&folder, &["own.lock", "missing.lock"], &|_| None);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, None);
    }
}
