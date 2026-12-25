//! The copies in the folder of a run that a model is prepared from, read only if they are
//! the files the core recorded.

use crate::{
    codes,
    failure::{coded, failure},
};
use easylabs_core::Failure;
use easylabs_ir::{Graph, JsonFile, Limits, Recipe, read_in_project};
use std::path::Path;

/// The folder of a run, as an order names it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RunCopies<'a> {
    /// The project folder.
    pub(crate) project: &'a Path,
    /// The folder of the run inside the project, written with `/`.
    pub(crate) run_folder: &'a str,
    /// The name of the run.
    pub(crate) run_id: &'a str,
    /// The limits the copies are read and checked with.
    pub(crate) limits: &'a Limits,
}

impl RunCopies<'_> {
    /// The recipe, whose fingerprint has to be `sha256`, checked against the limits.
    pub(crate) fn recipe(&self, sha256: &str) -> Result<Recipe, Failure> {
        let format = |error: easylabs_ir::FormatError| coded(error.code(), &error);
        let recipe = self.read("recipe.json", sha256, |bytes| {
            let recipe = Recipe::from_json(bytes).map_err(format)?;
            let found = recipe.fingerprint().map_err(format)?;
            Ok((recipe, found))
        })?;
        recipe.check(self.limits).map_err(format)?;
        Ok(recipe)
    }

    /// The graph, whose fingerprint has to be `sha256`.
    pub(crate) fn graph(&self, sha256: &str) -> Result<Graph, Failure> {
        let format = |error: easylabs_ir::GraphError| coded(error.code(), &error);
        self.read("graph.json", sha256, |bytes| {
            let graph = Graph::from_json(bytes).map_err(format)?;
            let found = graph.fingerprint().map_err(format)?;
            Ok((graph, found))
        })
    }

    /// Reads the copy `name` and checks its fingerprint against the one the core recorded.
    fn read<T>(
        &self,
        name: &str,
        expected: &str,
        parse: impl FnOnce(&[u8]) -> Result<(T, String), Failure>,
    ) -> Result<T, Failure> {
        let bytes = read_in_project(
            self.project,
            &format!("{}/{name}", self.run_folder),
            self.limits.graph.max_text_bytes,
            self.limits.files.max_file_bytes,
        )
        .map_err(|error| coded(error.code(), &error))?;
        let (value, found) = parse(&bytes)?;
        if found != expected {
            return Err(failure(
                codes::COPY_CHANGED,
                format!(
                    "the copy {name} of the run \"{}\" is not the file the core recorded",
                    self.run_id
                ),
            ));
        }
        Ok(value)
    }
}
