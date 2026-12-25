//! Making a project with the language and the safety profile the user chose for it.

use crate::{Core, CoreError, PROJECT_FILE, Project, project::write_new, template::template_files};
use easylabs_ir::{
    Language, LeftOver, OwnFile, ProjectFile, RequestedProfile, RetryLimits, SafetyProfile,
    TomlFile, opening_limits, remove_own,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// What the user asks for when making a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRequest {
    /// The folder of the new project: empty or not there yet.
    pub folder: PathBuf,
    /// The name of the project; empty names it after its folder.
    pub name: String,
    /// The template to start from.
    pub template: String,
    /// The language of the project's contents.
    pub language: Language,
    /// The safety profile the user chose: making the project is the user's approval of the
    /// new folder up to it; a run in the free profile still needs its own confirmation.
    pub profile: SafetyProfile,
    /// The profile the project file asks for. The stricter of both holds, so a file that asks
    /// for more leaves the user room to approve more later.
    pub asks_for: SafetyProfile,
}

impl Core {
    /// Makes a project as `request` says and approves its folder up to the chosen profile.
    ///
    /// The project holds what the template brings, its graph as `graphs/main.json` and its
    /// recipe as `recipes/default.json`, and a `README.md` in the language of the project.
    ///
    /// Nothing is replaced: a folder that is not empty is refused. `easylabs.toml`, which
    /// makes the folder a project, is written last, so whoever looks sees no project or the
    /// whole one. If a file cannot be written, the files and the folders this call made are
    /// removed again, so no half project is left; a file another program put under one of
    /// the names meanwhile stays. A temporary file that could not be removed is named in
    /// [`Project::left_over`] or by the error.
    pub fn create_project_as(&self, request: &ProjectRequest) -> Result<Project, CoreError> {
        self.create_project_as_in(request)
            .map_err(self.as_given(&request.folder))
    }

    fn create_project_as_in(&self, request: &ProjectRequest) -> Result<Project, CoreError> {
        let files = template_files(&request.template, request.language)?;
        let folder = &request.folder;
        let made_folder = match fs::read_dir(folder) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    return Err(CoreError::FolderNotEmpty {
                        folder: shown(folder),
                    });
                }
                None
            }
            Err(error) if easylabs_ir::nothing_at(folder, &error) => {
                let first = first_missing(folder);
                // Nothing the user gave is wrong: the system refused, and the explanation of
                // this error says what to look at.
                fs::create_dir_all(folder).map_err(|error| CoreError::Io {
                    operation: "creating the folder",
                    path: shown(folder),
                    detail: error.to_string(),
                })?;
                Some(first)
            }
            Err(error) => {
                return Err(CoreError::Invalid {
                    what: format!("the folder \"{}\"", shown(folder)),
                    reason: format!("it could not be read: {error}"),
                });
            }
        };
        let mut written = Vec::new();
        let mut left_over = Vec::new();
        let result = self.fill(request, files, &mut written, &mut left_over);
        match result {
            Ok(mut project) => {
                project.left_over = left_over;
                Ok(project)
            }
            Err(error) => {
                for (path, own) in written.iter().rev() {
                    // Only while the name still holds the file this call wrote.
                    if let Some(own) = own {
                        let _ = remove_own(path, *own, &RetryLimits::default());
                    }
                }
                if let Ok(root) = fs::canonicalize(folder) {
                    remove_empty_folders(&root, &written);
                }
                if let Some(first) = &made_folder {
                    // `remove_dir` removes only an empty folder.
                    for made in folder.ancestors() {
                        let _ = fs::remove_dir(made);
                        if made == first {
                            break;
                        }
                    }
                }
                // A temporary file that could not be removed stays, and the folders above
                // it; the error names it.
                left_over.retain(|left| fs::symlink_metadata(&left.path).is_ok());
                Err(error.leaving(left_over))
            }
        }
    }

    fn fill(
        &self,
        request: &ProjectRequest,
        files: Vec<crate::template::TemplateFile>,
        written: &mut Vec<Written>,
        left_over: &mut Vec<LeftOver>,
    ) -> Result<Project, CoreError> {
        let root = fs::canonicalize(&request.folder).map_err(|error| CoreError::Invalid {
            what: format!("the folder \"{}\"", shown(&request.folder)),
            reason: format!("it could not be resolved: {error}"),
        })?;
        let limits = opening_limits(&self.config().hardware);
        let name = match request.name.trim() {
            "" => root.file_name().map_or_else(
                || "project".to_owned(),
                |part| part.to_string_lossy().into_owned(),
            ),
            given => given.to_owned(),
        };
        let mut project_file = ProjectFile::new(name);
        project_file.safety_profile = RequestedProfile::new(request.asks_for);
        project_file.language = request.language;
        project_file.check(&limits)?;
        let toml = project_file.to_toml()?;
        let mut write = |relative: &str, bytes: &[u8]| -> Result<(), CoreError> {
            match write_new(&root, relative, bytes, &limits) {
                Ok((path, left)) => {
                    // Read right after the file got its name; see `Written`.
                    let own = OwnFile::of_name(&path).ok();
                    written.push((path, own));
                    left_over.extend(left);
                    Ok(())
                }
                Err(error) => {
                    // The folders for it may have been made, and go with those of the others.
                    written.push((root.join(relative), None));
                    Err(error)
                }
            }
        };
        for file in &files {
            write(file.path, &file.bytes)?;
        }
        self.close_new_project(&root)?;
        // Last: only now is the folder a project.
        write(PROJECT_FILE, toml.as_bytes())?;
        self.trust_project(&root, request.profile)
    }
}

/// A file of the new project with what it is, if the system can tell files apart; without it
/// for a file that could not be written. It is read by its name right after the file got it: a
/// file another program puts under the name in that moment would count as the file written.
type Written = (PathBuf, Option<OwnFile>);

/// Removes the folders inside the project folder `root`, as the file system resolves it,
/// that the files in `written` were put in, where they are empty now. The project folder
/// itself is left to the caller. A folder that holds anything else stays.
fn remove_empty_folders(root: &Path, written: &[Written]) {
    let mut folders: Vec<&Path> = Vec::new();
    for (file, _) in written {
        let mut folder = file.parent();
        while let Some(inner) = folder {
            if inner == root || !inner.starts_with(root) {
                break;
            }
            folders.push(inner);
            folder = inner.parent();
        }
    }
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
    folders.dedup();
    for folder in folders {
        // `remove_dir` removes only an empty folder.
        let _ = fs::remove_dir(folder);
    }
}

/// How a message names a folder the user chose: by its last part only, so that no message
/// shows the folders of the machine above it, and with every character that hides text or
/// turns it around written as an escape.
fn shown(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || "the chosen folder".to_owned(),
        |name| easylabs_ir::printable(&name.to_string_lossy()),
    )
}

/// The outermost of `folder` and the folders above it that do not exist yet: the first
/// folder that making `folder` makes.
pub(crate) fn first_missing(folder: &Path) -> PathBuf {
    let mut first = folder.to_path_buf();
    for above in folder.ancestors().skip(1) {
        if above.as_os_str().is_empty() || above.symlink_metadata().is_ok() {
            break;
        }
        first = above.to_path_buf();
    }
    first
}
