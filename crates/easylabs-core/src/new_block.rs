//! A new block of a project: a short source that works, under an id made of the name the person
//! gave it. What it starts as comes with EasyLabs ([`starting_block`]).

use crate::{
    Core, CoreError, Project, own_blocks::block_limits, project_blocks::BLOCKS_FOLDER,
    variants::under_free_id,
};
use easylabs_api::{BlockKind, Registry, Source};
use easylabs_blocks::{ExampleFile, InputFile, NewBlock, OutputFile, ParamFile, SourceLanguage};
use easylabs_ir::{BlockId, Language, LeftOver, check_file_identifier};
use easylabs_std::{STARTING_KINDS, StartingBlock, starting_block};

/// The most bytes of the id made of a name. The files of a variant of a variant of it still fit
/// into the names the strictest profile allows, also with a number behind the id:
/// `<id>_2_variant_1_variant_1.formula.origin` then has 64 bytes.
const MOST_ID_BYTES: usize = 27;

/// The most numbers tried for one name.
const MOST_NUMBERS: u64 = 4_096;

/// What a person asks for when making a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRequest {
    /// What the block is called; its title.
    pub name: String,
    /// What it does: one of [`STARTING_KINDS`].
    pub kind: BlockKind,
    /// The language of its texts and of the comments in its source.
    pub language: Language,
}

/// A block that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockMade {
    /// Its id.
    pub block: BlockId,
    /// The file that holds its source, inside the project: `blocks/<id>.formula` or `.rhai`.
    pub file: String,
    /// The temporary files of the writes that could not be removed, named by their path
    /// inside the project. The block is complete; [`easylabs_ir::remove_left_over`] removes
    /// them later. Usually empty.
    pub left_over: Vec<LeftOver>,
}

impl Core {
    /// Makes a new block in `project`, called as `request` says: a short example of its kind,
    /// which passes its acceptance check and can be used at once, in a source file to change.
    ///
    /// Its id is made of the letters of the name, with the smallest free number behind them
    /// where that id is taken. No existing file is replaced, and a folder open for reading
    /// only is not changed.
    pub fn create_block(
        &self,
        project: &Project,
        request: &BlockRequest,
    ) -> Result<BlockMade, CoreError> {
        self.create_block_in(project, request)
            .map_err(self.within(project))
    }

    fn create_block_in(
        &self,
        project: &Project,
        request: &BlockRequest,
    ) -> Result<BlockMade, CoreError> {
        let (project, limits) = self.writable(project)?;
        let name = request.name.trim();
        if name.is_empty() {
            return Err(CoreError::Invalid {
                what: "the name of the new block".to_owned(),
                reason: "it is empty".to_owned(),
            });
        }
        let Some(start) = starting_block(request.kind, request.language) else {
            let kinds = STARTING_KINDS.map(|kind| kind.to_string()).join(", ");
            return Err(CoreError::Invalid {
                what: format!("the kind \"{}\" of the new block", request.kind),
                reason: format!("a new block is one of these: {kinds}"),
            });
        };
        let root = &project.folder;
        let bounds = block_limits(&limits);
        let own = id_of(name, request.kind);
        let ids = (1..=MOST_NUMBERS).map(|number| match number {
            1 => BlockId::new(own.as_str()),
            _ => BlockId::new(format!("{own}_{number}")),
        });
        let mut block = described(start, name);
        // No id made here is that of a block of the engine: those hold a dot.
        let created = under_free_id(root, &limits, ids, |id| {
            block.id = id.clone();
            easylabs_blocks::create_block(root, &block, &bounds, &Registry::new())
        })?
        .ok_or_else(|| CoreError::Invalid {
            what: format!("the name \"{}\"", easylabs_ir::printable(name)),
            reason: "no free id was found for it".to_owned(),
        })?;
        Ok(BlockMade {
            file: format!("{BLOCKS_FOLDER}/{}", created.manifest.source.file),
            block: created.manifest.id,
            left_over: created.left_over.into_iter().collect(),
        })
    }
}

/// `start` as it is written into a project, called `name`; its id comes later.
fn described(start: StartingBlock, name: &str) -> NewBlock {
    let (language, source) = match start.source {
        Source::Script(text) => (SourceLanguage::Script, text),
        Source::Formula(text) => (SourceLanguage::Formula, text),
        // Compiled code has no source to write; nothing starts as that.
        Source::Native => (SourceLanguage::Formula, String::new()),
    };
    NewBlock {
        id: BlockId::new(""),
        kind: start.kind,
        title: name.to_owned(),
        summary: start.summary,
        language,
        source,
        params: start.params.iter().map(ParamFile::from).collect(),
        inputs: start
            .inputs
            .into_iter()
            .map(|input| InputFile {
                name: input.name,
                summary: input.summary,
                from: input.source,
            })
            .collect(),
        outputs: start
            .outputs
            .into_iter()
            .map(|output| OutputFile {
                name: output.name,
                summary: output.summary,
            })
            .collect(),
        example: start.example.as_ref().map(ExampleFile::from),
    }
}

/// The id a block of `kind` called `name` gets: the letters and digits of the name, small, and
/// `_` for everything between them, so that it can be the name of a file on every system. The
/// name of the kind stands in where nothing is left, and before what cannot begin an id.
fn id_of(name: &str, kind: BlockKind) -> String {
    let mut id = String::new();
    for letter in name.chars().flat_map(char::to_lowercase) {
        match letter {
            'a'..='z' | '0'..='9' => id.push(letter),
            'ä' => id.push_str("ae"),
            'ö' => id.push_str("oe"),
            'ü' => id.push_str("ue"),
            'ß' => id.push_str("ss"),
            _ if id.is_empty() || id.ends_with('_') => {}
            _ => id.push('_'),
        }
    }
    let id = shortened(id, MOST_ID_BYTES);
    if id.is_empty() {
        kind.to_string()
    } else if check_file_identifier(&id, MOST_ID_BYTES).is_ok() {
        id
    } else {
        let before = format!("{kind}_");
        let left = MOST_ID_BYTES.saturating_sub(before.len());
        before + shortened(id, left).as_str()
    }
}

/// `id` with at most `most` bytes: only whole words of it, unless the first one alone is too long.
fn shortened(mut id: String, most: usize) -> String {
    while id.len() > most {
        id.truncate(id.rfind('_').unwrap_or(most));
    }
    id.truncate(id.trim_end_matches('_').len());
    id
}

#[cfg(test)]
mod tests {
    use super::{MOST_ID_BYTES, id_of};
    use easylabs_api::BlockKind;

    #[test]
    fn an_id_is_made_of_the_letters_of_the_name() {
        for (name, id) in [
            ("Loss", "loss"),
            ("Focal loss", "focal_loss"),
            ("  L1 + L2  ", "l1_l2"),
            ("Größe für Übermut", "groesse_fuer_uebermut"),
            ("Straße", "strasse"),
            ("cross-entropy (v2)", "cross_entropy_v2"),
            // No dot, so it is never called like a block of EasyLabs.
            ("std.linear", "std_linear"),
            // Nothing an id can hold.
            ("損失", "loss"),
            ("___", "loss"),
            // What cannot begin an id, and what Windows takes for a device.
            ("2. Versuch", "loss_2_versuch"),
            ("con", "loss_con"),
            ("NUL", "loss_nul"),
        ] {
            assert_eq!(id_of(name, BlockKind::Loss), id, "{name}");
        }
    }

    #[test]
    fn a_long_name_gives_an_id_of_whole_words() {
        let name = "Cross entropy with label smoothing and a temperature";
        let id = id_of(name, BlockKind::Loss);
        assert_eq!(id, "cross_entropy_with_label");
        let one_word = "x".repeat(80);
        let id = id_of(&one_word, BlockKind::Loss);
        assert_eq!(id, "x".repeat(MOST_ID_BYTES));
        // The name of the kind before it counts as well.
        let id = id_of(&format!("2{one_word}"), BlockKind::Optimizer);
        assert!(id.starts_with("optimizer_2x"), "{id}");
        assert_eq!(id.len(), MOST_ID_BYTES);
    }
}
