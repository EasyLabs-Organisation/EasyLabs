//! What the areas Train and Compare call the blocks of a recipe and of a graph: their title, as
//! in the area Design. The id, which is what a file says, is shown where a name is pointed at.

use super::design::block_title;
use super::visible_line;
use easylabs_i18n::Language;
use easylabs_ir::BlockId;
use easylabs_workbench::BlockInfo;
use egui::{Response, Ui};

/// The names of the blocks of one list.
pub(super) struct BlockNames<'a> {
    names: Vec<(&'a BlockId, String)>,
}

impl<'a> BlockNames<'a> {
    /// The names of the blocks `ids` in `language`: the title each has among `blocks`, with the
    /// id behind it where another one of the list has the same title. A block that is not among
    /// `blocks` is called by its id.
    pub(super) fn new(
        ids: impl IntoIterator<Item = &'a BlockId>,
        blocks: &[BlockInfo],
        language: Language,
    ) -> Self {
        let mut titled: Vec<(&BlockId, Option<String>)> = Vec::new();
        for id in ids {
            if titled.iter().any(|(listed, _)| *listed == id) {
                continue;
            }
            let block = blocks.iter().find(|block| block.spec.id == *id);
            titled.push((id, block.map(|block| block_title(block, language))));
        }
        let names = titled
            .iter()
            .map(|(id, title)| {
                let same = titled.iter().filter(|(_, other)| other == title).count();
                let name = match title {
                    Some(title) if same > 1 => format!("{title} ({})", shown_id(id)),
                    Some(title) => title.clone(),
                    None => shown_id(id),
                };
                (*id, name)
            })
            .collect();
        Self { names }
    }

    /// What the block `id` is called.
    pub(super) fn of(&self, id: &BlockId) -> String {
        self.names
            .iter()
            .find(|(listed, _)| *listed == id)
            .map_or_else(|| shown_id(id), |(_, name)| name.clone())
    }
}

/// The id of a block as it may be shown.
pub(super) fn shown_id(id: &BlockId) -> String {
    visible_line(id.as_str())
}

/// The block `id` as an entry called `name` of an open choice box, `chosen` if it is the one in
/// use. Pointed at, it shows its id, which assistive technology reads after the name.
pub(super) fn entry(ui: &mut Ui, chosen: bool, name: &str, id: &BlockId) -> Response {
    ui.selectable_label(chosen, name)
        .on_hover_text(shown_id(id))
}
