//! Everything that comes with EasyLabs, read once and ready for the interface to ask.

use crate::{BlockText, BlockTexts, Level, ParamText, StdError, Template, catalog};
use easylabs_ir::Language;
use std::sync::OnceLock;

/// The templates and the texts of the blocks, read from the files built into the program.
#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    templates: Vec<Template>,
    english: BlockTexts,
    german: BlockTexts,
}

impl Library {
    /// Reads every built-in template and text.
    ///
    /// Fails only if a built-in file is broken (`EL-STD-002`), which the tests of this
    /// crate rule out for every file it holds.
    pub fn load() -> Result<Self, StdError> {
        let templates = catalog::templates(Language::En)
            .into_iter()
            .zip(catalog::templates(Language::De))
            .map(|((folder, english), (_, german))| Template::read(folder, english, german))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            templates,
            english: BlockTexts::read(catalog::BLOCK_TEXTS_EN, Language::En)?,
            german: BlockTexts::read(catalog::BLOCK_TEXTS_DE, Language::De)?,
        })
    }

    /// The library, read once for the whole program: every later call gives the same one.
    ///
    /// Fails like [`Library::load`], and then with the same error every time.
    pub fn builtin() -> Result<&'static Self, StdError> {
        static BUILTIN: OnceLock<Result<Library, StdError>> = OnceLock::new();
        BUILTIN
            .get_or_init(Self::load)
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Every template, in the order a list shows them: from the first steps on.
    pub fn templates(&self) -> &[Template] {
        &self.templates
    }

    /// The templates of one level, in the same order.
    pub fn templates_at(&self, level: Level) -> Vec<&Template> {
        self.templates
            .iter()
            .filter(|template| template.level() == level)
            .collect()
    }

    /// The template called `id`.
    pub fn template(&self, id: &str) -> Result<&Template, StdError> {
        self.templates
            .iter()
            .find(|template| template.id() == id)
            .ok_or_else(|| StdError::UnknownTemplate { id: id.to_owned() })
    }

    /// The texts of every block in `language`, ordered by id.
    pub fn block_texts(&self, language: Language) -> &[BlockText] {
        &self.texts(language).blocks
    }

    /// The text of the block `id` in `language`.
    pub fn block_text(&self, id: &str, language: Language) -> Option<&BlockText> {
        self.texts(language).block(id)
    }

    /// The text of the parameter `param` of the block `id` in `language`.
    pub fn param_text(&self, id: &str, param: &str, language: Language) -> Option<&ParamText> {
        self.block_text(id, language)?.param(param)
    }

    fn texts(&self, language: Language) -> &BlockTexts {
        match language {
            Language::En => &self.english,
            Language::De => &self.german,
        }
    }
}
