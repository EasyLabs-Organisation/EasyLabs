//! A template: a small project that is ready to train, with everything a beginner needs to
//! know about it.

use crate::{
    Bilingual, SampleData, StdError,
    catalog::{GRAPH_FILE, RECIPE_FILE},
};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, Graph, JsonFile, Language, Recipe, SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};

/// How much a template expects of the person who opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// For the first hour: nothing is expected.
    Beginner,
    /// For someone who has trained a template and read a loss curve.
    Intermediate,
    /// For someone who knows the parts of a transformer.
    Advanced,
}

/// The description of a template, as `template.json` states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplateMeta {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The name of the template; an identifier.
    pub id: String,
    /// How much the template expects.
    pub level: Level,
    /// A short name for people.
    pub title: Bilingual,
    /// What the model learns and from what, in one sentence.
    pub summary: Bilingual,
    /// What the model does and what the data is, in a few sentences.
    pub description: Bilingual,
    /// What one learns by training and changing the template.
    pub learn: Vec<Bilingual>,
    /// What one could change next, one suggestion per entry.
    pub next: Vec<Bilingual>,
    /// Where the sample data comes from.
    pub data_origin: Bilingual,
    /// The text of every token id the model reads, in the order of the ids. Empty when the
    /// data is plain text, whose tokens are its bytes.
    pub vocabulary: Vec<String>,
    /// The name of every class the model answers with, in the order of the class ids.
    /// Empty when the model answers with tokens of [`TemplateMeta::vocabulary`].
    #[serde(default)]
    pub classes: Vec<Bilingual>,
}

/// One file of a template, as it is built into the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateFile {
    /// The path inside a project made from the template, written with `/`.
    pub path: &'static str,
    /// The content.
    pub bytes: &'static [u8],
}

/// A template, read and ready to be listed, shown or written as a project.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    meta: TemplateMeta,
    graph: Graph,
    recipe: Recipe,
    english: ProjectFiles,
    german: ProjectFiles,
}

/// What a project in one language gets.
#[derive(Debug, Clone, PartialEq)]
struct ProjectFiles {
    dataset: DatasetManifest,
    files: Vec<TemplateFile>,
}

/// The name of the description file of a template, which a project does not get.
pub(crate) const META_FILE: &str = "template.json";

impl Template {
    /// Reads a template from its built-in files, given by their paths inside a project: the
    /// files for a project in English and those for one in German, which differ in the data
    /// only. `folder` names the folder of the template for messages.
    pub(crate) fn read(
        folder: &str,
        english: Vec<TemplateFile>,
        german: Vec<TemplateFile>,
    ) -> Result<Self, StdError> {
        let file = |path: &str| content(folder, &english, path);
        let failed = |path: &str| {
            let shown = format!("{folder}/{path}");
            move |error: &dyn std::fmt::Display| StdError::built_in(&shown, error)
        };
        let meta: TemplateMeta =
            serde_json::from_slice(file(META_FILE)?).map_err(|error| failed(META_FILE)(&error))?;
        meta.check().map_err(|reason| failed(META_FILE)(&reason))?;
        let recipe =
            Recipe::from_json(file(RECIPE_FILE)?).map_err(|error| failed(RECIPE_FILE)(&error))?;
        if recipe.graph != GRAPH_FILE {
            return Err(failed(RECIPE_FILE)(&format!(
                "it names the graph \"{}\", a template has \"{GRAPH_FILE}\"",
                recipe.graph
            )));
        }
        let graph = Graph::from_json(file(&recipe.graph)?)
            .map_err(|error| failed(&recipe.graph)(&error))?;
        let project = |files: Vec<TemplateFile>| -> Result<ProjectFiles, StdError> {
            let dataset = DatasetManifest::from_json(content(folder, &files, &recipe.data)?)
                .map_err(|error| failed(&recipe.data)(&error))?;
            meta.check_vocabulary(dataset.format)
                .map_err(|reason| failed(META_FILE)(&reason))?;
            meta.check_names_of(&dataset)
                .map_err(|reason| failed(&recipe.data)(&reason))?;
            for split in &dataset.splits {
                content(folder, &files, &split.file)?;
            }
            let files = files
                .into_iter()
                .filter(|file| file.path != META_FILE)
                .collect();
            Ok(ProjectFiles { dataset, files })
        };
        let (english, german) = (project(english)?, project(german)?);
        Ok(Self {
            meta,
            graph,
            recipe,
            english,
            german,
        })
    }

    /// The name of the template, for example `tiny-mlp`.
    pub fn id(&self) -> &str {
        &self.meta.id
    }

    /// How much the template expects.
    pub fn level(&self) -> Level {
        self.meta.level
    }

    /// The short name in `language`.
    pub fn title(&self, language: Language) -> &str {
        self.meta.title.get(language)
    }

    /// What the model learns and from what, in one sentence in `language`.
    pub fn summary(&self, language: Language) -> &str {
        self.meta.summary.get(language)
    }

    /// Whether the model can also train on any text of the person's own: its data is plain
    /// text, whose tokens are its bytes, not examples made of tokens of its own.
    pub fn takes_own_text(&self) -> bool {
        self.english.dataset.format == DatasetFormat::Text
    }

    /// What the model does and what the data is, in `language`.
    pub fn description(&self, language: Language) -> &str {
        self.meta.description.get(language)
    }

    /// What one learns from the template, in `language`.
    pub fn learn(&self, language: Language) -> Vec<&str> {
        self.meta
            .learn
            .iter()
            .map(|text| text.get(language))
            .collect()
    }

    /// What one could change next, in `language`.
    pub fn next_steps(&self, language: Language) -> Vec<&str> {
        self.meta
            .next
            .iter()
            .map(|text| text.get(language))
            .collect()
    }

    /// Where the sample data comes from, in `language`.
    pub fn data_origin(&self, language: Language) -> &str {
        self.meta.data_origin.get(language)
    }

    /// The text of every token id the model reads; empty when the data is plain text, whose
    /// tokens are its bytes.
    pub fn vocabulary(&self) -> &[String] {
        &self.meta.vocabulary
    }

    /// The names of the classes the model answers with; empty when it answers with tokens.
    pub fn classes(&self) -> &[Bilingual] {
        &self.meta.classes
    }

    /// The whole description, as `template.json` states it.
    pub fn meta(&self) -> &TemplateMeta {
        &self.meta
    }

    /// The model graph.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The recipe of a training run.
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    /// What a project in `language` gets.
    fn project(&self, language: Language) -> &ProjectFiles {
        match language {
            Language::En => &self.english,
            Language::De => &self.german,
        }
    }

    /// The description of the sample data of a project in `language`.
    pub fn dataset(&self, language: Language) -> &DatasetManifest {
        &self.project(language).dataset
    }

    /// Every file a project in `language` made from the template gets, apart from
    /// `easylabs.toml` and `README.md`, which are written for the project. The files are called
    /// the same in every language, and only sample data that is plain text differs.
    pub fn files(&self, language: Language) -> &[TemplateFile] {
        &self.project(language).files
    }

    /// The examples of the split `split` of the sample data, for example `train`. They are
    /// token ids, the same in every language. A template whose data is plain text has no
    /// examples, which is an error.
    pub fn sample_data(&self, split: &str) -> Result<SampleData, StdError> {
        let ProjectFiles { dataset, files } = &self.english;
        if dataset.format != DatasetFormat::JsonLines {
            return Err(StdError::built_in(
                &format!("{}/{}", self.id(), self.recipe.data),
                "it describes plain text, not examples",
            ));
        }
        let found = dataset
            .splits
            .iter()
            .find(|candidate| candidate.name == split)
            .ok_or_else(|| {
                StdError::built_in(
                    &format!("{}/{}", self.id(), self.recipe.data),
                    format!("it lists no split \"{split}\""),
                )
            })?;
        SampleData::from_json_lines(content(self.id(), files, &found.file)?)
    }
}

/// The content of the file `path` among `files`; `folder` names their template for messages.
fn content(folder: &str, files: &[TemplateFile], path: &str) -> Result<&'static [u8], StdError> {
    files
        .iter()
        .find(|file| file.path == path)
        .map(|file| file.bytes)
        .ok_or_else(|| StdError::built_in(&format!("{folder}/{path}"), "it is missing"))
}

impl TemplateMeta {
    /// Checks what the reader cannot: the schema version, and that no text is empty.
    fn check(&self) -> Result<(), String> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "it has the schema version {}, this build reads {SCHEMA_VERSION}",
                self.schema_version
            ));
        }
        let texts = [
            &self.title,
            &self.summary,
            &self.description,
            &self.data_origin,
        ]
        .into_iter()
        .chain(&self.learn)
        .chain(&self.next)
        .chain(&self.classes);
        for text in texts {
            if text.has_empty_part() {
                return Err(format!("a text is empty in one language: {text:?}"));
            }
        }
        if self.learn.is_empty() || self.next.is_empty() {
            return Err("\"learn\" and \"next\" need an entry each".to_owned());
        }
        Ok(())
    }

    /// Checks that `dataset`, the description a project gets, names the tokens and the classes
    /// as this description does: a project does not get this one.
    fn check_names_of(&self, dataset: &DatasetManifest) -> Result<(), String> {
        if dataset.vocabulary != self.vocabulary {
            return Err(format!(
                "its \"vocabulary\" is not the one of \"{META_FILE}\""
            ));
        }
        let classes = dataset.classes.iter().map(|class| (&class.en, &class.de));
        if !classes.eq(self.classes.iter().map(|class| (&class.en, &class.de))) {
            return Err(format!("its \"classes\" are not those of \"{META_FILE}\""));
        }
        Ok(())
    }

    /// Checks that the vocabulary fits the data: examples hold token ids, which need their
    /// texts, while the tokens of plain text are its bytes.
    fn check_vocabulary(&self, format: DatasetFormat) -> Result<(), String> {
        match (format, self.vocabulary.is_empty()) {
            (DatasetFormat::JsonLines, true) => {
                Err("\"vocabulary\" needs an entry for every token id of the data".to_owned())
            }
            (DatasetFormat::Text, false) => {
                Err("\"vocabulary\" has entries, but the data is plain text".to_owned())
            }
            _ => Ok(()),
        }
    }
}
