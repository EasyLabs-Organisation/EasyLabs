//! The form of a recipe: what is trained, on what, and how, checked as it is typed.

use crate::{
    Arg, FieldState, Msg, SnapshotHistory,
    numbers::{NumberFault, parse_count},
    param_form::DEFAULT_HISTORY_LIMIT,
};
use easylabs_api::BlockKind;
use easylabs_ir::{BlockId, BlockUse, DeviceChoice, FormatError, Limits, Recipe};

/// How many fields of one recipe `check` follows before it stops. A recipe has far fewer.
const MAX_PROBES: usize = 64;

/// A field of the recipe that is typed as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RecipeField {
    /// The path of the graph file.
    Graph,
    /// The path of the dataset description.
    Data,
    /// The number of training steps.
    Steps,
    /// The number of examples per step.
    Batch,
    /// The seed of every random number of the run.
    Seed,
    /// After how many steps a checkpoint is written.
    CheckpointEvery,
}

impl RecipeField {
    /// Every field, in the order of the form.
    pub const ALL: [Self; 6] = [
        Self::Graph,
        Self::Data,
        Self::Steps,
        Self::Batch,
        Self::Seed,
        Self::CheckpointEvery,
    ];

    /// The name of the field in the recipe file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Data => "data",
            Self::Steps => "steps",
            Self::Batch => "batch",
            Self::Seed => "seed",
            Self::CheckpointEvery => "checkpoint_every",
        }
    }

    /// The place of the field in [`Self::ALL`].
    fn index(self) -> usize {
        self as usize
    }
}

/// One of the three blocks a recipe names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlockSlot {
    /// The loss.
    Loss,
    /// The optimizer.
    Optimizer,
    /// The learning rate schedule.
    Schedule,
}

impl BlockSlot {
    /// Every slot, in the order of the form.
    pub const ALL: [Self; 3] = [Self::Loss, Self::Optimizer, Self::Schedule];

    /// The name of the slot in the recipe file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Loss => "loss",
            Self::Optimizer => "optimizer",
            Self::Schedule => "schedule",
        }
    }

    /// The kind of block that belongs in the slot.
    pub fn kind(self) -> BlockKind {
        match self {
            Self::Loss => BlockKind::Loss,
            Self::Optimizer => BlockKind::Optimizer,
            Self::Schedule => BlockKind::Schedule,
        }
    }
}

fn slot_of(recipe: &mut Recipe, slot: BlockSlot) -> &mut BlockUse {
    match slot {
        BlockSlot::Loss => &mut recipe.loss,
        BlockSlot::Optimizer => &mut recipe.optimizer,
        BlockSlot::Schedule => &mut recipe.schedule,
    }
}

/// What the fields show for `recipe`, in the order of [`RecipeField::ALL`].
fn field_texts(recipe: &Recipe) -> [String; 6] {
    [
        recipe.graph.clone(),
        recipe.data.clone(),
        recipe.steps.to_string(),
        recipe.batch.to_string(),
        recipe.seed.to_string(),
        recipe.checkpoint_every.to_string(),
    ]
}

/// The form of one recipe.
///
/// The recipe it holds always is the last one that could be read from the fields; a text
/// that cannot be used stays in its field with a message and changes nothing. What the
/// limits of the project say about the recipe is asked with [`check`](Self::check). All
/// changes can be taken back; typing in one field counts as one step until
/// [`finish_edit`](Self::finish_edit) is called.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeForm {
    recipe: Recipe,
    texts: [String; 6],
    states: [FieldState; 6],
    history: SnapshotHistory<Recipe>,
    session: u64,
}

impl From<&Recipe> for RecipeForm {
    fn from(recipe: &Recipe) -> Self {
        let mut form = Self {
            recipe: recipe.clone(),
            texts: Default::default(),
            states: std::array::from_fn(|_| FieldState::Set),
            history: SnapshotHistory::new(DEFAULT_HISTORY_LIMIT),
            session: 0,
        };
        form.show_recipe();
        form
    }
}

impl RecipeForm {
    /// The same form keeping at most `limit` steps for undo.
    #[must_use]
    pub fn with_history_limit(mut self, limit: usize) -> Self {
        self.history = SnapshotHistory::new(limit);
        self
    }

    /// The recipe as far as the fields could be read.
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    /// The text in a field: what the person typed, or the value of the recipe.
    pub fn text(&self, field: RecipeField) -> &str {
        &self.texts[field.index()]
    }

    /// What a field says about its text.
    pub fn state(&self, field: RecipeField) -> &FieldState {
        &self.states[field.index()]
    }

    /// The block in a slot, with its settings.
    pub fn block(&self, slot: BlockSlot) -> &BlockUse {
        match slot {
            BlockSlot::Loss => &self.recipe.loss,
            BlockSlot::Optimizer => &self.recipe.optimizer,
            BlockSlot::Schedule => &self.recipe.schedule,
        }
    }

    /// Takes `text` as the new entry of `field`.
    ///
    /// The counts take whole numbers only. A path is taken as typed; whether it is a path
    /// inside the project folder is a matter for [`check`](Self::check). A refused entry
    /// stays in the field and the message is returned; the recipe does not change and no
    /// step for undo is made.
    pub fn edit(&mut self, field: RecipeField, text: &str) -> Result<(), Msg> {
        let mut next = self.recipe.clone();
        let refused =
            |key: &'static str| Msg::new(key).with("text", Arg::Text(text.trim().to_owned()));
        let read = |fault: NumberFault| match fault {
            NumberFault::TooLarge => refused("form.recipe.too_large"),
            _ => refused("form.recipe.not_a_count"),
        };
        let applied = match field {
            RecipeField::Graph => {
                text.clone_into(&mut next.graph);
                Ok(())
            }
            RecipeField::Data => {
                text.clone_into(&mut next.data);
                Ok(())
            }
            RecipeField::Steps => parse_count(text).map(|count| next.steps = count),
            RecipeField::Seed => parse_count(text).map(|count| next.seed = count),
            RecipeField::CheckpointEvery => {
                parse_count(text).map(|count| next.checkpoint_every = count)
            }
            RecipeField::Batch => parse_count(text).and_then(|count| {
                u32::try_from(count)
                    .map(|count| next.batch = count)
                    .map_err(|_| NumberFault::TooLarge)
            }),
        };
        self.texts[field.index()] = text.to_owned();
        match applied {
            Ok(()) => {
                self.states[field.index()] = FieldState::Set;
                let key = self
                    .session
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .wrapping_add(field.index() as u64);
                self.change(next, Some(key));
                Ok(())
            }
            Err(fault) => {
                let msg = read(fault);
                self.states[field.index()] = FieldState::Invalid(msg.clone());
                Err(msg)
            }
        }
    }

    /// Chooses the kind of device.
    pub fn set_device(&mut self, device: DeviceChoice) {
        let mut next = self.recipe.clone();
        next.device = device;
        self.change(next, None);
    }

    /// Puts `block`, with its settings, into `slot`.
    pub fn set_block(&mut self, slot: BlockSlot, block: BlockUse) {
        let mut next = self.recipe.clone();
        *slot_of(&mut next, slot) = block;
        self.change(next, None);
    }

    /// Changes what has no field of its own, such as the start, the adapter or the
    /// preferences, as one step for undo. A field whose value changes with it shows the new
    /// value; a text refused in another field stays there.
    pub fn adjust(&mut self, change: impl FnOnce(&mut Recipe)) {
        self.finish_edit();
        self.adjust_on(change);
        self.finish_edit();
    }

    /// As [`adjust`](Self::adjust), for a control that sends many values while it is held,
    /// such as a slider: they count as one step until [`finish_edit`](Self::finish_edit).
    pub fn adjust_on(&mut self, change: impl FnOnce(&mut Recipe)) {
        let mut next = self.recipe.clone();
        change(&mut next);
        let before = field_texts(&self.recipe);
        let key = self
            .session
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .wrapping_add(RecipeField::ALL.len() as u64);
        self.change(next, Some(key));
        self.show_changed(&before);
    }

    /// Puts `recipe` in the place of this one, as one step for undo. A text that was refused goes:
    /// it was meant for the recipe before.
    pub fn replace(&mut self, recipe: Recipe) {
        self.finish_edit();
        self.change(recipe, None);
        self.show_recipe();
    }

    /// Completes what the last step left open because it was not known yet, such as targets
    /// that depend on the graph. That is no step of its own: it is taken back with the one
    /// before it. The fields show what changes with it, as with [`adjust`](Self::adjust).
    pub fn complete(&mut self, change: impl FnOnce(&mut Recipe)) {
        let before = field_texts(&self.recipe);
        change(&mut self.recipe);
        self.show_changed(&before);
    }

    /// Everything that keeps this recipe from being started: the texts that could not be
    /// read, and every field the limits of the project refuse, each with the name of its
    /// field in the recipe file (`steps`, `loss.id`, `optimizer.params.momentum`, …).
    ///
    /// The core's own check ([`Recipe::check`]) is the authority and stops at the first
    /// problem. This asks it again with each problem set right, until it has no more, so
    /// the person sees all of them at once and no rule is written down twice.
    pub fn check(&self, limits: &Limits) -> Vec<(String, Msg)> {
        let mut problems: Vec<(String, Msg)> = RecipeField::ALL
            .iter()
            .filter_map(|field| match self.state(*field) {
                FieldState::Invalid(msg) => Some((field.name().to_owned(), msg.clone())),
                _ => None,
            })
            .collect();
        let mut probe = self.recipe.clone();
        for _ in 0..MAX_PROBES {
            let Err(error) = probe.check(limits) else {
                break;
            };
            let (field, reason) = match error {
                FormatError::Invalid { field, reason, .. } => (field, reason),
                other => ("recipe".to_owned(), other.to_string()),
            };
            if !problems.iter().any(|(known, _)| *known == field) {
                let msg = self.message_for(&field, &reason, limits);
                problems.push((field.clone(), msg));
            }
            let before = probe.clone();
            neutralize(&mut probe, &field);
            if probe == before {
                break;
            }
        }
        problems
    }

    /// Whether the recipe can be started under `limits`: nothing is refused.
    pub fn is_ready(&self, limits: &Limits) -> bool {
        self.check(limits).is_empty()
    }

    /// Ends the entry in the current field: the next entry is a new step for undo.
    pub fn finish_edit(&mut self) {
        self.session = self.session.wrapping_add(1);
    }

    /// Takes back the last step. Says whether there was one.
    pub fn undo(&mut self) -> bool {
        let restored = self.history.undo();
        self.restore(restored)
    }

    /// Repeats the step taken back last. Says whether there was one.
    pub fn redo(&mut self) -> bool {
        let restored = self.history.redo();
        self.restore(restored)
    }

    /// Whether there is a step to take back.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is a step to repeat.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    fn change(&mut self, next: Recipe, merge: Option<u64>) {
        let before = std::mem::replace(&mut self.recipe, next);
        self.history.commit(before, self.recipe.clone(), merge);
    }

    fn restore(&mut self, recipe: Option<Recipe>) -> bool {
        let Some(recipe) = recipe else { return false };
        self.recipe = recipe;
        self.show_recipe();
        true
    }

    fn show_recipe(&mut self) {
        self.texts = field_texts(&self.recipe);
        self.states = std::array::from_fn(|_| FieldState::Set);
    }

    /// Shows the recipe in the fields whose value is another one than in `before`. A text
    /// refused in another field stays there.
    fn show_changed(&mut self, before: &[String; 6]) {
        for (index, text) in field_texts(&self.recipe).into_iter().enumerate() {
            if text != before[index] {
                self.texts[index] = text;
                self.states[index] = FieldState::Set;
            }
        }
    }

    /// The message for a field the core refused, in words of the form.
    fn message_for(&self, field: &str, reason: &str, limits: &Limits) -> Msg {
        let detail = Arg::Text(reason.to_owned());
        // A pair is two rows of a batch: the answer preferred and the other one.
        let rows = if self.recipe.preference.is_some() {
            2
        } else {
            1
        };
        let count = |value: u64, limit: Option<u64>| {
            if value == 0 {
                Msg::new("form.recipe.at_least_one")
            } else if let Some(limit) = limit {
                Msg::new("form.recipe.over_limit")
                    .with("value", Arg::Count(value))
                    .with("limit", Arg::Count(limit))
            } else {
                Msg::new("form.recipe.invalid").with("detail", detail.clone())
            }
        };
        match field {
            "steps" => count(self.recipe.steps, Some(limits.training.max_steps)),
            "batch" => count(
                u64::from(self.recipe.batch),
                Some(u64::from(limits.training.max_batch / rows)),
            ),
            "checkpoint_every" => count(self.recipe.checkpoint_every, None),
            "graph" | "data" => Msg::new("form.recipe.path").with("detail", detail),
            other => match other.split_once('.') {
                Some((_, "id")) => Msg::new("form.recipe.block_id").with("detail", detail),
                Some((_, rest)) if rest == "params" || rest.starts_with("params.") => {
                    Msg::new("form.recipe.block_params").with("detail", detail)
                }
                _ => Msg::new("form.recipe.invalid").with("detail", detail),
            },
        }
    }
}

/// Sets right the field of `recipe` that the core named, with a value that always passes.
/// A field that is not known is left alone.
fn neutralize(recipe: &mut Recipe, field: &str) {
    match field {
        "steps" => recipe.steps = 1,
        "batch" => recipe.batch = 1,
        "checkpoint_every" => recipe.checkpoint_every = 1,
        "graph" => "x".clone_into(&mut recipe.graph),
        "data" => "x".clone_into(&mut recipe.data),
        other => {
            let Some((name, rest)) = other.split_once('.') else {
                return;
            };
            let Some(slot) = BlockSlot::ALL.iter().find(|slot| slot.name() == name) else {
                return;
            };
            let block = slot_of(recipe, *slot);
            if rest == "id" {
                block.id = BlockId::new("x");
            } else if let Some(param) = rest.strip_prefix("params.")
                && block.params.remove(param).is_some()
            {
                // Only the setting named; the others of the block are still checked.
            } else if rest == "params" || rest.starts_with("params.") {
                block.params.clear();
            }
        }
    }
}
