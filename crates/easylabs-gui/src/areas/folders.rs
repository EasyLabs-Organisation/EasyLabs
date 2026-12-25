//! Folders for what a person puts somewhere: a project, an exported model. Each gets a folder
//! of its own, in the one the person keeps such things in.

use crate::{FileDialogs, UiTexts, areas::visible_line};
use easylabs_egui_kit::{Sign, status_line};
use easylabs_workbench::{Msg, TaskHandle, TaskId, TaskPoll, TaskRunner, WbError};
use egui::Ui;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How many names a new folder tries: the first alone, the others with a number.
const MOST_NAMES: u32 = 1_000;

/// `title` as the name of a folder on every system: letters, digits, spaces, `-` and `_`,
/// anything else as `-`; `id` if nothing of it is left.
pub fn folder_name(title: &str, id: &str) -> String {
    let clean = |text: &str| -> String {
        let kept: String = text
            .chars()
            .map(|character| {
                let keeps = character.is_alphanumeric() || matches!(character, ' ' | '-' | '_');
                if keeps { character } else { '-' }
            })
            .take(60)
            .collect();
        kept.trim_matches([' ', '-']).to_owned()
    };
    let mut name = clean(title);
    if name.is_empty() {
        name = clean(id);
    }
    // Windows takes such a name for a device, in every folder.
    if easylabs_ir::is_device_name(&name) {
        name.push('-');
    }
    name
}

/// The first of `name`, `name 2`, `name 3`, … that `is_free` says yes to; none if it says no to
/// so many.
fn first_free(name: &str, mut is_free: impl FnMut(&str) -> bool) -> Option<String> {
    (1..=MOST_NAMES)
        .map(|number| match number {
            1 => name.to_owned(),
            _ => format!("{name} {number}"),
        })
        .find(|candidate| is_free(candidate))
}

/// The first of `name`, `name 2`, `name 3`, … that is free in `folder`; none if so many are
/// taken or `folder` cannot be looked at. Looks at the disk.
fn free_name(folder: &Path, name: &str) -> Option<String> {
    first_free(name, |candidate| {
        easylabs_ir::is_missing(&folder.join(candidate))
    })
}

/// Whether `folder` is a project or lies in one. Looks at the disk.
pub fn in_a_project(folder: &Path) -> bool {
    folder
        .ancestors()
        .any(|above| !easylabs_ir::is_missing(&above.join(easylabs_core::PROJECT_FILE)))
}

/// The folder for something called `name` that a person wants in `chosen`: `chosen` itself if
/// it is empty or not there yet, otherwise a new one in it. Looks at the disk and makes
/// nothing; whoever writes there still checks that the folder is empty.
pub fn own_folder(chosen: PathBuf, name: &str) -> PathBuf {
    let taken = std::fs::read_dir(&chosen).is_ok_and(|mut entries| entries.next().is_some());
    match free_name(&chosen, name) {
        Some(free) if taken => chosen.join(free),
        _ => chosen,
    }
}

/// The names of everything in `folder`, in small letters: two names that differ only in
/// capital letters are one on Windows, and hard to tell apart elsewhere. None if the folder
/// is not there or cannot be read. Looks at the disk.
pub fn names_in(folder: &Path) -> BTreeSet<String> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_lowercase())
        .collect()
}

/// What something new is called, and its folder.
#[derive(Debug, PartialEq, Eq)]
pub struct Named {
    /// The name people see.
    pub name: String,
    /// The name of its folder.
    pub folder: String,
}

/// `name`, and the folder for it beside those `taken` (as [`names_in`] gives them): both with
/// the first number that is free, if the folder is taken. `id` names the folder if `name`
/// holds nothing a folder can be called.
pub fn named_beside(taken: &BTreeSet<String>, name: &str, id: &str) -> Named {
    let own = folder_name(name, id);
    let folder = first_free(&own, |candidate| !taken.contains(&candidate.to_lowercase()))
        .unwrap_or_else(|| own.clone());
    let number = folder.strip_prefix(own.as_str()).unwrap_or_default();
    Named {
        name: format!("{name}{number}"),
        folder,
    }
}

/// A folder a person chose to make projects in.
#[derive(Debug)]
pub struct Place {
    /// The folder.
    pub folder: PathBuf,
    /// The names of what is in it, as [`names_in`] gives them.
    pub names: BTreeSet<String>,
    /// Whether it is a project or lies in one, where no other project belongs.
    in_a_project: bool,
}

/// Choosing a folder to make projects in: one dialog at a time, and why the folder chosen
/// last was not taken.
#[derive(Debug, Default)]
pub struct PlaceChoice {
    choosing: Option<TaskHandle<Place>>,
    refused: Option<PathBuf>,
}

impl PlaceChoice {
    /// Whether the dialog is open.
    pub fn is_open(&self) -> bool {
        self.choosing.is_some()
    }

    /// Asks for a folder in a dialog with `title`, in the background.
    pub fn ask(&mut self, title: String, files: &Arc<dyn FileDialogs>, tasks: &TaskRunner) {
        let files = Arc::clone(files);
        let label = Msg::new("task.choose_place");
        self.refused = None;
        self.choosing = Some(tasks.spawn(label, true, move |task| {
            // A cancel withdraws the question, so that it does not wait on.
            let folder = files
                .pick_folder_until(&title, &|| task.is_cancelled())
                .ok_or(WbError::Cancelled)?;
            Ok(Place {
                names: names_in(&folder),
                in_a_project: in_a_project(&folder),
                folder,
            })
        }));
    }

    /// The folder, once the person chose one projects can be made in.
    pub fn take(&mut self) -> Option<Place> {
        let chosen = match self.choosing.as_ref()?.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(Ok(place)) => Some(place),
            TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        self.choosing = None;
        let place = chosen?;
        if place.in_a_project {
            self.refused = Some(place.folder);
            return None;
        }
        Some(place)
    }

    /// Says why the folder chosen last was not taken, if it was not.
    pub fn refusal_ui(&self, ui: &mut Ui, texts: &UiTexts) {
        if let Some(folder) = &self.refused {
            let folder = visible_line(&folder.to_string_lossy());
            let line = texts.format("place.in_a_project", &[("folder", folder.as_str())]);
            status_line(ui, Sign::Attention, &line);
        }
    }

    /// Withdraws the dialog, if it is open: nobody waits for its answer any more.
    pub fn withdraw(&self) {
        if let Some(choosing) = &self.choosing {
            choosing.cancel();
        }
    }

    /// Cancels the background task `task` if the dialog belongs to it; `true` if it does.
    pub fn cancel(&self, task: TaskId) -> bool {
        match &self.choosing {
            Some(choosing) if choosing.id() == task => choosing.cancel(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A new folder of this test, `name`, for its own files.
    fn scratch(name: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("easylabs-folders-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        base
    }

    #[test]
    fn the_name_of_a_new_folder_is_one_every_system_takes() {
        assert_eq!(folder_name("Kleines Netz", "tiny"), "Kleines Netz");
        assert_eq!(folder_name("a/b: \u{202e}c. ", "tiny"), "a-b- -c");
        assert_eq!(folder_name("..", "tiny-bytes"), "tiny-bytes");
    }

    /// `NUL` is a device in every folder on Windows: a project of this name could not be made.
    #[test]
    fn a_folder_is_never_called_like_a_device_of_windows() {
        assert_eq!(folder_name("Nul", "tiny"), "Nul-");
        assert_eq!(folder_name("com1", "tiny"), "com1-");
        assert_eq!(folder_name("Nullpunkt", "tiny"), "Nullpunkt");
    }

    #[test]
    fn only_a_folder_with_something_in_it_gets_a_new_one() {
        let base = scratch("own");
        assert_eq!(own_folder(base.clone(), "Model"), base, "not there yet");
        fs::create_dir_all(&base).unwrap();
        assert_eq!(own_folder(base.clone(), "Model"), base, "empty");
        fs::write(base.join("letter.txt"), "Dear reader").unwrap();
        assert_eq!(own_folder(base.clone(), "Model"), base.join("Model"));
        fs::create_dir(base.join("Model")).unwrap();
        assert_eq!(own_folder(base.clone(), "Model"), base.join("Model 2"));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_name_that_is_taken_and_its_folder_get_the_same_number() {
        let base = scratch("beside");
        assert!(names_in(&base).is_empty(), "not there yet");
        for name in ["My model", "my model 2", "a-b"] {
            fs::create_dir_all(base.join(name)).unwrap();
        }
        let taken = names_in(&base);
        let named = |name: &str| {
            let named = named_beside(&taken, name, "tiny");
            (named.name, named.folder)
        };
        let both = |name: &str, folder: &str| (name.to_owned(), folder.to_owned());
        assert_eq!(named("Small"), both("Small", "Small"));
        assert_eq!(named("MY MODEL"), both("MY MODEL 3", "MY MODEL 3"));
        // Another name whose folder would be called the same.
        assert_eq!(named("a/b"), both("a/b 2", "a-b 2"));
        // The longest name a folder takes still finds a free one.
        let long = "n".repeat(60);
        fs::create_dir(base.join(&long)).unwrap();
        let named = named_beside(&names_in(&base), &long, "tiny");
        assert_eq!(named.folder, format!("{long} 2"));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_folder_in_a_project_is_told_from_one_beside_it() {
        let base = scratch("inside");
        let project = base.join("project");
        fs::create_dir_all(project.join("data")).unwrap();
        fs::write(project.join(easylabs_core::PROJECT_FILE), "").unwrap();
        assert!(in_a_project(&project));
        assert!(in_a_project(&project.join("data")));
        assert!(!in_a_project(&base));
        fs::remove_dir_all(&base).unwrap();
    }
}
