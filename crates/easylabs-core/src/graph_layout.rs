//! A graph together with where its nodes stand: `graphs/<name>.json` and, beside it,
//! `graphs/<name>.layout.json` ([`GraphLayout`]).
//!
//! The graph is the file that matters. It is written first, and nothing about the
//! arrangement keeps it from being read or saved: an arrangement that is missing, damaged or
//! of a newer version is reported beside the graph ([`LayoutFile`]), and one that could not
//! be written is reported beside the saved graph ([`GraphSaved::layout_error`]).

use crate::{
    Core, CoreError, Project,
    graph_files::{GRAPHS_FOLDER, LAYOUT_SUFFIX, graph_bytes, graph_file, graph_name, read_graph},
    project_write::{check_json_size, json_bytes},
    saved_file::is_missing,
};
use easylabs_graph_model::GraphLayout;
use easylabs_ir::{
    Graph, LeftOver, Limits, PathError, ReadError, RetryLimits, WriteError, WriteOptions,
    read_in_project, rename_file, resolve_in_project, write_in_project,
};
use std::path::Path;

/// How many names are tried for an arrangement that is set aside.
const MOST_SET_ASIDE: u32 = 1_000;

/// A graph as it was read, with its arrangement.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphFile {
    /// The graph.
    pub graph: Graph,
    /// What identifies the content of the graph file ([`Graph::fingerprint`]). Saving with
    /// [`GraphBase::Read`] replaces the file only while it still has this content.
    pub fingerprint: String,
    /// Where its nodes stand.
    pub layout: LayoutFile,
}

/// The arrangement beside a graph.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutFile {
    /// There is none.
    Missing,
    /// It was read.
    Read(GraphLayout),
    /// There is one that cannot be used: it is damaged, of a newer version, or could not be
    /// read. It stays as it is until the graph is saved.
    Unusable(CoreError),
}

/// What a graph that is saved was made from, and so which file it may replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphBase {
    /// The graph is new: its file must not be there.
    New,
    /// The graph was read from its file or saved to it, which then had this fingerprint
    /// ([`GraphFile::fingerprint`], [`GraphSaved::fingerprint`]). A file with another content
    /// was changed by someone else and is not replaced; one that is gone is made again.
    Read(String),
    /// Whatever is there is replaced, because the user said so.
    Any,
}

/// A graph that was saved.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphSaved {
    /// What identifies the content of the graph file now, for the next save.
    pub fingerprint: String,
    /// Why the arrangement was not saved, if it was not. The graph is saved all the same.
    pub layout_error: Option<CoreError>,
    /// Where the arrangement that was there and could not be used is kept now, relative to
    /// the project.
    pub set_aside: Option<String>,
    /// The temporary files of the writes that could not be removed.
    /// [`easylabs_ir::remove_left_over`] removes them later. Usually empty.
    pub left_over: Vec<LeftOver>,
}

impl Core {
    /// Reads the graph file `relative` of `project` as [`Core::load_graph`] does, and the
    /// arrangement beside it. Only the graph can fail: what is wrong with the arrangement
    /// is said in [`GraphFile::layout`].
    pub fn load_graph_with_layout(
        &self,
        project: &Project,
        relative: &str,
    ) -> Result<GraphFile, CoreError> {
        self.load_graph_with_layout_in(project, relative)
            .map_err(self.within(project))
    }

    fn load_graph_with_layout_in(
        &self,
        project: &Project,
        relative: &str,
    ) -> Result<GraphFile, CoreError> {
        let project = self.open_project(&project.folder)?;
        let limits = &project.limits;
        let name = graph_name(relative, limits)?;
        let graph = read_graph(&project.folder, relative, limits)?;
        let layout = match read_layout(&project.folder, &layout_path(&name), limits) {
            Ok(Some(layout)) => LayoutFile::Read(layout),
            Ok(None) => LayoutFile::Missing,
            Err(error) => LayoutFile::Unusable(self.within(&project)(error)),
        };
        Ok(GraphFile {
            fingerprint: graph.fingerprint()?,
            graph,
            layout,
        })
    }

    /// Writes `graph` to the graph file `relative` of `project` under the rules of
    /// [`Core::save_graph`], and then `layout` beside it.
    ///
    /// `base` says what the graph was made from. A file that someone else changed or made
    /// meanwhile is not replaced ([`CoreError::GraphChanged`]); one that already holds
    /// `graph` is no conflict. The file is looked at right before it is replaced; a program
    /// that writes it in that very moment is not noticed.
    ///
    /// If the graph is saved and the arrangement cannot be, the call succeeds and
    /// [`GraphSaved::layout_error`] says why. An arrangement that is there and cannot be used
    /// is kept under another name ([`GraphSaved::set_aside`]) before it is replaced.
    pub fn save_graph_with_layout(
        &self,
        project: &Project,
        relative: &str,
        graph: &Graph,
        layout: &GraphLayout,
        base: &GraphBase,
    ) -> Result<GraphSaved, CoreError> {
        self.save_graph_with_layout_in(project, relative, graph, layout, base)
            .map_err(self.within(project))
    }

    fn save_graph_with_layout_in(
        &self,
        project: &Project,
        relative: &str,
        graph: &Graph,
        layout: &GraphLayout,
        base: &GraphBase,
    ) -> Result<GraphSaved, CoreError> {
        let (project, limits) = self.writable(project)?;
        let root = &project.folder;
        let name = graph_name(relative, &limits)?;
        let bytes = graph_bytes(graph, relative, &limits)?;
        let file = graph_file(root, relative, &limits);
        let (fingerprint, left) = file.save(&bytes, base, || CoreError::GraphChanged {
            file: relative.to_owned(),
        })?;
        let mut saved = GraphSaved {
            fingerprint,
            layout_error: None,
            set_aside: None,
            left_over: left.into_iter().collect(),
        };
        match write_layout(
            root,
            &layout_path(&name),
            layout,
            &limits,
            &mut saved.set_aside,
        ) {
            Ok(left) => saved.left_over.extend(left),
            Err(error) => saved.layout_error = Some(self.within(&project)(error)),
        }
        Ok(saved)
    }
}

/// The file that holds the arrangement of the graph `name`, relative to the project.
fn layout_path(name: &str) -> String {
    format!("{GRAPHS_FOLDER}/{name}{LAYOUT_SUFFIX}")
}

/// Reads the arrangement `relative` inside `root`; none if there is no such file.
fn read_layout(
    root: &Path,
    relative: &str,
    limits: &Limits,
) -> Result<Option<GraphLayout>, CoreError> {
    if is_missing(root, relative, limits)? {
        return Ok(None);
    }
    let bytes = read_in_project(
        root,
        relative,
        limits.graph.max_text_bytes,
        json_bytes(limits),
    )?;
    Ok(Some(GraphLayout::from_json(&bytes)?))
}

/// Whether `error`, from [`read_layout`], says that the file was read and holds nothing this
/// build can use. Any other error says nothing about its content.
fn is_unusable_content(error: &CoreError) -> bool {
    matches!(
        error,
        CoreError::Layout(_) | CoreError::Path(PathError::Read(ReadError::TooLarge { .. }))
    )
}

/// Writes `layout` to `relative` inside `root`. A file that is there and holds nothing this
/// build can use is given another name first, which `set_aside` takes, also when the write
/// fails after it. Returns the temporary file of the write that stays.
fn write_layout(
    root: &Path,
    relative: &str,
    layout: &GraphLayout,
    limits: &Limits,
    set_aside: &mut Option<String>,
) -> Result<Option<LeftOver>, CoreError> {
    let bytes = layout.to_json()?;
    check_json_size(&bytes, relative, limits)?;
    match read_layout(root, relative, limits) {
        Ok(_) => {}
        Err(error) if is_unusable_content(&error) => {
            *set_aside = Some(set_layout_aside(root, relative, limits)?);
        }
        // Whether what is there may be replaced is not known.
        Err(error) => return Err(error),
    }
    let (_, written) = write_in_project(
        root,
        relative,
        limits.graph.max_text_bytes,
        &bytes,
        WriteOptions { overwrite: true },
    )?;
    Ok(written.left_over)
}

/// Gives the arrangement `relative` inside `root` the first free name
/// `<relative>.old-<number>`, which it returns. The new name no longer ends as the file of a
/// graph or an arrangement does, so nothing reads it as one.
fn set_layout_aside(root: &Path, relative: &str, limits: &Limits) -> Result<String, CoreError> {
    let max_path = limits.graph.max_text_bytes;
    let from = resolve_in_project(root, relative, max_path)?;
    for number in 1..=MOST_SET_ASIDE {
        let aside = format!("{relative}.old-{number}");
        if !is_missing(root, &aside, limits)? {
            continue;
        }
        let to = resolve_in_project(root, &aside, max_path)?;
        let keep = WriteOptions { overwrite: false };
        match rename_file(&from, &to, keep, &RetryLimits::default()) {
            Ok(()) => return Ok(aside),
            // Another program took the name meanwhile.
            Err(WriteError::Exists { .. }) => {}
            Err(error) => return Err(error.with_shown(&aside).into()),
        }
    }
    Err(CoreError::Invalid {
        what: format!("the file \"{relative}\""),
        reason: format!(
            "it holds no arrangement this build reads and could not be kept under another \
             name: {MOST_SET_ASIDE} earlier ones are there; remove those you do not need"
        ),
    })
}
