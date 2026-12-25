//! Project folders: writing their files and opening one. `project_new` makes one.

use crate::{
    CoreError,
    graph_files::{GRAPH_SUFFIX, GRAPHS_FOLDER, is_layout_file},
    project_blocks::BLOCKS_FOLDER,
    publish::publish_new,
    text::shown,
    trust_store::TrustStore,
};
use easylabs_ir::{
    EffectiveProfile, Hardware, LeftOver, Limits, ProjectFile, ProjectTrust, TomlFile,
    opening_limits, resolve_in_project,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The name of the file that makes a folder a project.
pub const PROJECT_FILE: &str = "easylabs.toml";

/// An open project folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// The folder, resolved by the file system.
    pub folder: PathBuf,
    /// The content of `easylabs.toml`, its name cleaned and shortened as the core passes
    /// texts on.
    pub file: ProjectFile,
    /// What the user on this machine decided about the folder.
    pub trust: ProjectTrust,
    /// The profile in effect: the stricter of what the file asks for and what the user
    /// allows; none while the folder is open for reading only.
    pub effective: EffectiveProfile,
    /// The limits the files of the folder are read and checked with.
    pub limits: Limits,
    /// The graph files, relative to the folder: `graphs/<name>.json`.
    pub graphs: Vec<String>,
    /// The recipe files: `recipes/<name>.json`.
    pub recipes: Vec<String>,
    /// The dataset manifests: `data/<name>.json`.
    pub datasets: Vec<String>,
    /// The formulas in one file: `blocks/<id>.toml`. Blocks with a description
    /// (`blocks/<id>.block.json`) are named by [`Core::blocks`](crate::Core::blocks).
    pub blocks: Vec<String>,
    /// The temporary files that making the project could not remove, each named by its path
    /// inside the project. The project is complete all the same;
    /// [`easylabs_ir::remove_left_over`] removes them later. Empty for a project that was
    /// opened, and usually empty for one that was made.
    pub left_over: Vec<LeftOver>,
}

/// Writes a new file at `relative` inside `root`, making its folders first. Returns its path
/// and the temporary file of the write that could not be removed, named by its path inside
/// the project.
pub(crate) fn write_new(
    root: &Path,
    relative: &str,
    bytes: &[u8],
    limits: &Limits,
) -> Result<(PathBuf, Option<LeftOver>), CoreError> {
    let path = resolve_in_project(root, relative, limits.graph.max_text_bytes)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| CoreError::io("creating the folder", parent, &error))?;
    }
    // The folders may have been made just now; the path is checked again on disk.
    let path = resolve_in_project(root, relative, limits.graph.max_text_bytes)?;
    let left_over = publish_new(&path, bytes)?.map(|left| left.beside(relative));
    Ok((path, left_over))
}

/// Opens the project in `folder`. The wait for the lock of the settings ends as soon as
/// `cancelled` says yes.
pub(crate) fn open(
    store: &TrustStore,
    hardware: &Hardware,
    folder: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<Project, CoreError> {
    let root = canonical(folder)?;
    let opening = opening_limits(hardware);
    let path = resolve_in_project(&root, PROJECT_FILE, opening.graph.max_text_bytes)?;
    if path.symlink_metadata().is_err() {
        return Err(CoreError::NotAProject {
            folder: folder.display().to_string(),
        });
    }
    let mut file = ProjectFile::load(&path, opening.files.max_file_bytes)?;
    file.check(&opening)?;
    file.name = shown(&file.name);
    let trust = store.trust_of(&root, cancelled)?;
    let effective = EffectiveProfile::decide(file.safety_profile, trust);
    let limits = effective.reading_limits(hardware);
    Ok(Project {
        graphs: list_graphs(&root, &limits)?,
        recipes: list(&root, "recipes", ".json", &limits)?,
        datasets: list(&root, "data", ".json", &limits)?,
        blocks: list(
            &root,
            BLOCKS_FOLDER,
            crate::project_blocks::BLOCK_SUFFIX,
            &limits,
        )?,
        folder: root,
        left_over: Vec::new(),
        file,
        trust,
        effective,
        limits,
    })
}

/// The folder resolved by the file system.
fn canonical(folder: &Path) -> Result<PathBuf, CoreError> {
    match fs::canonicalize(folder) {
        Ok(root) if root.is_dir() => Ok(root),
        Ok(_) => Err(CoreError::NotAProject {
            folder: folder.display().to_string(),
        }),
        Err(error) if easylabs_ir::nothing_at(folder, &error) => Err(CoreError::NotAProject {
            folder: folder.display().to_string(),
        }),
        Err(error) => Err(CoreError::io("opening the folder", folder, &error)),
    }
}

/// How many files or folders of one kind are listed whatever the profile: the user made them,
/// and one that is missing from a list looks lost.
const LISTED_AT_LEAST: usize = 4_096;

/// How many files or folders of one kind a list of a project holds at most under `limits`.
pub(crate) fn most_listed(limits: &Limits) -> usize {
    limits.files.max_entries.max(LISTED_AT_LEAST)
}

/// The files `<sub>/<name><suffix>` directly in the folder `sub` of the project, sorted,
/// at most [`most_listed`] of them. Links, other entries and names that hold a control
/// character or are longer than 1024 bytes are left out.
pub(crate) fn list(
    root: &Path,
    sub: &str,
    suffix: &str,
    limits: &Limits,
) -> Result<Vec<String>, CoreError> {
    list_where(root, sub, suffix, limits, &|_| true)
}

/// The graph files of the project, as [`list`] lists them, without the files beside them that
/// hold the arrangement of a graph and end in the same way.
fn list_graphs(root: &Path, limits: &Limits) -> Result<Vec<String>, CoreError> {
    let is_graph = |name: &str| !is_layout_file(name);
    list_where(root, GRAPHS_FOLDER, GRAPH_SUFFIX, limits, &is_graph)
}

/// [`list`], only of the names `wanted` says yes to.
fn list_where(
    root: &Path,
    sub: &str,
    suffix: &str,
    limits: &Limits,
    wanted: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, CoreError> {
    let folder = resolve_in_project(root, sub, limits.graph.max_text_bytes)?;
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(CoreError::io("reading the folder", &folder, &error)),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| CoreError::io("reading the folder", &folder, &error))?;
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let shown_as_is = !name.chars().any(char::is_control) && name.len() <= 1_024;
        let listed = name.ends_with(suffix) && !name.starts_with('.') && wanted(&name);
        if is_file && shown_as_is && listed {
            names.push(format!("{sub}/{name}"));
            if names.len() >= most_listed(limits) {
                break;
            }
        }
    }
    names.sort();
    Ok(names)
}
