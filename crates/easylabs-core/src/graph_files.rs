//! Reading and writing the graph files of a project, `graphs/<name>.json`.

use crate::{
    Core, CoreError, Project,
    project_write::{check_json_size, json_bytes, name_in},
    saved_file::NamedFile,
};
use easylabs_ir::{Graph, LeftOver, Limits, read_in_project};
use std::path::Path;

/// The folder of a project that holds its graphs.
pub const GRAPHS_FOLDER: &str = "graphs";

/// The end of the name of a graph file.
pub(crate) const GRAPH_SUFFIX: &str = ".json";

/// The end of the name of the file beside a graph that says where its nodes stand:
/// `graphs/<name>.layout.json` for `graphs/<name>.json`.
pub const LAYOUT_SUFFIX: &str = ".layout.json";

/// Whether the file name or path `file` is one of an arrangement and not of a graph. Upper
/// and lower case count as the same, as they do for the names of files on Windows.
pub(crate) fn is_layout_file(file: &str) -> bool {
    file.len()
        .checked_sub(LAYOUT_SUFFIX.len())
        .and_then(|start| file.get(start..))
        .is_some_and(|end| end.eq_ignore_ascii_case(LAYOUT_SUFFIX))
}

/// What saving a graph may do to a file that is already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphWrite {
    /// Only a new file is written; an existing one is an error and stays as it is.
    New,
    /// An existing file is replaced in one step, the way an editor saves; a missing one
    /// is made.
    Replace,
}

impl Core {
    /// Reads the graph file `relative` of `project`, `graphs/<name>.json`.
    ///
    /// The path has to stay inside the project folder and pass through no link; the file is
    /// read with the limits the project is read with.
    pub fn load_graph(&self, project: &Project, relative: &str) -> Result<Graph, CoreError> {
        self.load_graph_in(project, relative)
            .map_err(self.within(project))
    }

    fn load_graph_in(&self, project: &Project, relative: &str) -> Result<Graph, CoreError> {
        let project = self.open_project(&project.folder)?;
        graph_name(relative, &project.limits)?;
        read_graph(&project.folder, relative, &project.limits)
    }

    /// Writes `graph` to the graph file `relative` of `project`, `graphs/<name>.json`.
    ///
    /// The graph has to keep the limits of the profile in effect, and the project has to be
    /// approved by the user (a folder open for reading only is not changed). The file is
    /// written in one step, so a reader sees the old or the new graph, never a part;
    /// `write` says whether an existing file may be replaced.
    /// [`Core::save_graph_with_layout`] replaces a file only while it still is the one that
    /// was read.
    ///
    /// Returns the temporary file of the write that could not be removed, if one stays; the
    /// graph is complete, and [`easylabs_ir::remove_left_over`] removes that file later.
    pub fn save_graph(
        &self,
        project: &Project,
        relative: &str,
        graph: &Graph,
        write: GraphWrite,
    ) -> Result<Option<LeftOver>, CoreError> {
        self.save_graph_in(project, relative, graph, write)
            .map_err(self.within(project))
    }

    fn save_graph_in(
        &self,
        project: &Project,
        relative: &str,
        graph: &Graph,
        write: GraphWrite,
    ) -> Result<Option<LeftOver>, CoreError> {
        let (project, limits) = self.writable(project)?;
        graph_name(relative, &limits)?;
        let bytes = graph_bytes(graph, relative, &limits)?;
        write_graph(&project.folder, relative, &bytes, write, &limits)
    }
}

/// The name of the graph file `relative`: `<name>` of `graphs/<name>.json`. A name that
/// belongs to the arrangement of a graph ([`LAYOUT_SUFFIX`]) is refused.
pub(crate) fn graph_name(relative: &str, limits: &Limits) -> Result<String, CoreError> {
    let name = name_in(relative, GRAPHS_FOLDER, GRAPH_SUFFIX, limits)?;
    if is_layout_file(relative) {
        return Err(CoreError::Invalid {
            what: format!("the path \"{}\"", easylabs_ir::printable(relative)),
            reason: format!(
                "a name that ends in \"{LAYOUT_SUFFIX}\" belongs to the arrangement of a graph"
            ),
        });
    }
    Ok(name)
}

/// Reads the graph file `relative`, whose name was checked with [`graph_name`].
pub(crate) fn read_graph(root: &Path, relative: &str, limits: &Limits) -> Result<Graph, CoreError> {
    let bytes = read_in_project(
        root,
        relative,
        limits.graph.max_text_bytes,
        json_bytes(limits),
    )?;
    Ok(Graph::from_json(&bytes)?)
}

/// `graph` as the bytes of the file `relative`, if it keeps `limits` and can be read again.
pub(crate) fn graph_bytes(
    graph: &Graph,
    relative: &str,
    limits: &Limits,
) -> Result<Vec<u8>, CoreError> {
    easylabs_ir::order(graph, &limits.graph)?;
    let bytes = graph.to_json()?;
    // The graph is written only if it can be read again.
    check_json_size(&bytes, relative, limits)?;
    Ok(bytes)
}

/// The graph file `relative` inside `root`, whose name was checked with [`graph_name`].
pub(crate) fn graph_file<'a>(
    root: &'a Path,
    relative: &'a str,
    limits: &'a Limits,
) -> NamedFile<'a> {
    NamedFile {
        root,
        folder: GRAPHS_FOLDER,
        relative,
        limits,
        identity: |bytes| Ok(Graph::from_json(bytes)?.fingerprint()?),
    }
}

/// Writes `bytes` to the graph file `relative` inside `root`, and makes its folder first if
/// it is missing.
fn write_graph(
    root: &Path,
    relative: &str,
    bytes: &[u8],
    write: GraphWrite,
    limits: &Limits,
) -> Result<Option<LeftOver>, CoreError> {
    graph_file(root, relative, limits).write(bytes, write)
}

#[cfg(test)]
mod tests {
    use super::is_layout_file;

    #[test]
    fn the_file_of_an_arrangement_is_told_from_the_file_of_a_graph() {
        for layout in [
            "main.layout.json",
            "graphs/main.layout.json",
            "Main.LAYOUT.Json",
        ] {
            assert!(is_layout_file(layout), "{layout}");
        }
        for graph in ["main.json", "layout.json", "main.layout", "ä.json", ""] {
            assert!(!is_layout_file(graph), "{graph}");
        }
    }
}
