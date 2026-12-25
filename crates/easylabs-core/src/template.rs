//! The templates a new project starts from. They come with EasyLabs, in `easylabs-std`; the
//! core turns one into the files of a project.

use crate::CoreError;
use easylabs_ir::Language;
use easylabs_std::{Bilingual, Level, Library, README_FILE, StdError};

/// A template, as a list shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemplateInfo {
    /// The name, for example `tiny-bytes`.
    pub id: &'static str,
    /// How much the template expects of the person who opens it.
    pub level: Level,
    /// A short name for people.
    pub title: &'static Bilingual,
    /// What the model learns and from what, in one sentence.
    pub summary: &'static Bilingual,
    /// What the model does and what the data is, in a few sentences.
    pub description: &'static Bilingual,
    /// Whether it can also train on any text of the person's own.
    pub own_text: bool,
}

/// One file a template writes, relative to the project folder.
pub(crate) struct TemplateFile {
    pub(crate) path: &'static str,
    pub(crate) bytes: Vec<u8>,
}

/// Every template there is, in the order a list shows them.
///
/// Fails only if a file built into the program is broken, which the tests of
/// `easylabs-std` rule out.
pub fn templates() -> Result<Vec<TemplateInfo>, CoreError> {
    Ok(Library::builtin()?
        .templates()
        .iter()
        .map(|template| {
            let meta = template.meta();
            TemplateInfo {
                id: &meta.id,
                level: meta.level,
                title: &meta.title,
                summary: &meta.summary,
                description: &meta.description,
                own_text: template.takes_own_text(),
            }
        })
        .collect())
}

/// The names of every template, as a text lists them; empty only if the templates cannot be
/// read.
pub(crate) fn template_names() -> String {
    templates()
        .unwrap_or_default()
        .iter()
        .map(|template| template.id)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The files of the template `id`, ready to be written into an empty project folder: a
/// `README.md` in `language`, the graph, the recipe, and the data a project in `language` gets,
/// with its manifest.
pub(crate) fn template_files(id: &str, language: Language) -> Result<Vec<TemplateFile>, CoreError> {
    let template = Library::builtin()?
        .template(id)
        .map_err(|error| match error {
            StdError::UnknownTemplate { id } => CoreError::UnknownTemplate {
                template: id,
                known: template_names(),
            },
            other => CoreError::BuiltIn(other),
        })?;
    let readme = TemplateFile {
        path: README_FILE,
        bytes: template.readme(language).into_bytes(),
    };
    let files = template.files(language).iter().map(|file| TemplateFile {
        path: file.path,
        bytes: file.bytes.to_vec(),
    });
    Ok(std::iter::once(readme).chain(files).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_data::{TRAIN_SPLIT, VALIDATION_SPLIT};

    #[test]
    fn every_template_names_its_splits_as_the_data_tools_do() {
        for template in Library::builtin().unwrap().templates() {
            for language in [Language::En, Language::De] {
                let splits: Vec<&str> = template
                    .dataset(language)
                    .splits
                    .iter()
                    .map(|split| split.name.as_str())
                    .collect();
                assert_eq!(splits, [TRAIN_SPLIT, VALIDATION_SPLIT], "{}", template.id());
            }
        }
    }

    #[test]
    fn an_unknown_template_is_refused_with_the_names_of_all() {
        let error = template_files("giant", Language::En).err().unwrap();
        assert_eq!(error.code(), "EL-CORE-004");
        let message = error.to_string();
        assert!(message.contains("giant"), "{message}");
        for template in templates().unwrap() {
            assert!(message.contains(template.id), "{message}");
        }
    }
}
