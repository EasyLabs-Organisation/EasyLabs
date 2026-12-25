//! The blocks of a project that change on disk, in [`FakeCore`].

use super::{
    FakeCore,
    state::{not_found, trust_failure},
};
use crate::{
    Acceptance, BlockInfo, BlockMade, ComparedWith, CoreFailure, CoreMethod, NewBlock, ProjectInfo,
    SourceChange, SourceLine, SourcePlace, TaskContext, VariantDifference, WbError,
};
use easylabs_api::{BlockKind, BlockSpec, GradientCheck, Source, SourceFault, ValueCheck};
use easylabs_ir::{BlockId, TrustError};
use std::path::Path;

/// A source an editor saved, which nobody took over yet.
#[derive(Debug, Clone)]
pub(super) struct EditedSource {
    block: BlockId,
    text: String,
}

/// The text of the source of a formula or a script.
fn text_of(source: &Source) -> Option<&str> {
    match source {
        Source::Formula(text) | Source::Script(text) => Some(text),
        Source::Native => None,
    }
}

/// The code of the core for a source that changed since its description was written.
const SOURCE_CHANGED: &str = "EL-BLOCKS-007";

impl FakeCore {
    /// Lets an editor save `text` as the source of the block `block` of the project in
    /// `folder`: until it is taken over, the block counts as rejected. Taking it over
    /// accepts any text but one that starts with `!`, which stands for a source with a fault
    /// in its first line. False if the project has no such block of its own.
    pub fn edit_source(&self, folder: &Path, block: &BlockId, text: &str) -> bool {
        let mut state = self.lock();
        let Ok(project) = state.project_mut(folder) else {
            return false;
        };
        let Some(known) = project
            .variants
            .iter_mut()
            .find(|info| info.spec.id == *block)
        else {
            return false;
        };
        known.acceptance = Acceptance::Failed {
            code: SOURCE_CHANGED.to_owned(),
            message: format!("the source of the block \"{block}\" was changed outside EasyLabs"),
            place: None,
            fault: None,
        };
        project.edited.retain(|edited| edited.block != *block);
        project.edited.push(EditedSource {
            block: block.clone(),
            text: text.to_owned(),
        });
        project.blocks_mark += 1;
        true
    }

    /// Puts the block `info` into the project in `folder`, as another program that writes
    /// its files would. False if there is no such project.
    pub fn add_own_block(&self, folder: &Path, info: BlockInfo) -> bool {
        let mut state = self.lock();
        let Ok(project) = state.project_mut(folder) else {
            return false;
        };
        project
            .variants
            .retain(|known| known.spec.id != info.spec.id);
        project.variants.push(info);
        project.blocks_mark += 1;
        true
    }

    /// A block that passed its check, under an id made as the core makes it.
    pub(super) fn answer_create_block(
        &self,
        project: &ProjectInfo,
        block: &NewBlock,
    ) -> Result<BlockMade, CoreFailure> {
        self.enter(CoreMethod::CreateBlock, None)?;
        self.refuse_when_read_only(project)?;
        let name = block.name.trim();
        if name.is_empty() {
            let refusal = "the name of the new block is not usable: it is empty";
            return Err(CoreFailure::other("EL-CORE-022", refusal));
        }
        let small = name.to_lowercase();
        let words: Vec<&str> = small
            .split(|letter: char| !letter.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        let own = if words.is_empty() {
            block.kind.to_string()
        } else {
            words.join("_")
        };
        let mut state = self.lock();
        let known = state.project_mut(&project.folder)?;
        let mut number = 1_u64;
        let id = loop {
            let id = match number {
                1 => BlockId::new(own.as_str()),
                _ => BlockId::new(format!("{own}_{number}")),
            };
            if known.variants.iter().all(|info| info.spec.id != id) {
                break id;
            }
            number += 1;
        };
        let (ending, source) = match block.kind {
            BlockKind::Loss => {
                let source = "-mean(pick(log_softmax(pred), target))";
                ("formula", Source::Formula(source.to_owned()))
            }
            BlockKind::Schedule => ("formula", Source::Formula("lr * 1".to_owned())),
            BlockKind::Optimizer => {
                let source = "fn step(param, grad, lr) { param - grad * lr }";
                ("rhai", Source::Script(source.to_owned()))
            }
            _ => ("formula", Source::Formula("relu(x)".to_owned())),
        };
        let derived = matches!(block.kind, BlockKind::Loss | BlockKind::Layer);
        let file = Path::new("blocks").join(format!("{id}.{ending}"));
        known.variants.push(BlockInfo {
            spec: BlockSpec {
                source,
                ..BlockSpec::native(id.as_str(), block.kind, name, "A block of the project.")
            },
            texts: None,
            acceptance: Acceptance::Passed {
                gradient: if derived {
                    GradientCheck::Passed { points: 3 }
                } else {
                    GradientCheck::NotApplicable
                },
                values: Some(ValueCheck::Recomputed),
            },
            file: Some(file.clone()),
            refuses_tokens: false,
        });
        known.blocks_mark += 1;
        Ok(BlockMade { block: id, file })
    }

    pub(super) fn answer_blocks_mark(&self, project: &ProjectInfo) -> Result<String, CoreFailure> {
        self.enter(CoreMethod::BlocksMark, None)?;
        let state = self.lock();
        Ok(state.project(&project.folder)?.blocks_mark.to_string())
    }

    pub(super) fn answer_accept_edited_blocks(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<BlockId>, CoreFailure> {
        self.enter(CoreMethod::AcceptEditedBlocks, Some(task))?;
        let mut state = self.lock();
        let known = state.project_mut(&project.folder)?;
        if known.profile.profile().is_none() {
            return Err(trust_failure(TrustError::ReadOnly));
        }
        let mut accepted = Vec::new();
        for EditedSource { block, text } in std::mem::take(&mut known.edited) {
            let Some(info) = known.variants.iter_mut().find(|info| info.spec.id == block) else {
                continue;
            };
            info.acceptance = if text.starts_with('!') {
                Acceptance::Failed {
                    code: "EL-BLOCKS-008".to_owned(),
                    message: format!("the formula of the block \"{block}\" is refused"),
                    place: info.file.as_ref().map(|file| SourcePlace {
                        file: file.to_string_lossy().replace('\\', "/"),
                        line: Some(1),
                        column: Some(1),
                    }),
                    fault: Some(SourceFault::new("EL-FORMULA-004").with("character", '!')),
                }
            } else {
                Acceptance::Passed {
                    gradient: GradientCheck::Passed { points: 4 },
                    values: Some(ValueCheck::Recomputed),
                }
            };
            info.spec.source = match info.spec.source {
                Source::Script(_) => Source::Script(text),
                _ => Source::Formula(text),
            };
            accepted.push(block);
        }
        if !accepted.is_empty() {
            known.blocks_mark += 1;
        }
        Ok(accepted)
    }

    /// The difference as its removed and then its added lines: the fake core looks for no
    /// line that both have, unless the sources are the same.
    pub(super) fn answer_variant_changes(
        &self,
        project: &ProjectInfo,
        block: &BlockId,
    ) -> Result<VariantDifference, CoreFailure> {
        self.enter(CoreMethod::VariantChanges, None)?;
        let state = self.lock();
        let own = &state.project(&project.folder)?.variants;
        let find = |id: &BlockId| {
            self.setup
                .blocks
                .iter()
                .chain(own)
                .find(|info| info.spec.id == *id)
        };
        let variant = find(block).ok_or_else(|| not_found("block", block))?;
        let origin = variant
            .spec
            .origin
            .clone()
            .ok_or_else(|| WbError::NotAVariant {
                block: block.to_string(),
            })?;
        let after = text_of(&variant.spec.source).unwrap_or_default();
        let original = find(&origin).and_then(|info| text_of(&info.spec.source));
        let before = original.unwrap_or_default();
        let line = |change, number: usize, text: &str| SourceLine {
            change,
            before: (change != SourceChange::Added).then_some(number + 1),
            after: (change != SourceChange::Removed).then_some(number + 1),
            text: text.to_owned(),
        };
        let same = before == after;
        let numbered = |text: &str, change| -> Vec<SourceLine> {
            text.lines()
                .enumerate()
                .map(|(number, text)| line(change, number, text))
                .collect()
        };
        let lines = if same {
            numbered(after, SourceChange::Same)
        } else {
            let mut lines = numbered(before, SourceChange::Removed);
            lines.extend(numbered(after, SourceChange::Added));
            lines
        };
        Ok(VariantDifference {
            origin,
            with: if original.is_some() {
                ComparedWith::Original
            } else {
                ComparedWith::KeptCopyAlone
            },
            lines,
            same,
        })
    }
}
