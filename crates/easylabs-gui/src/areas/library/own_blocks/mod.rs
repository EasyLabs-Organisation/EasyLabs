//! The section "Blocks": the blocks the open project describes itself, each with its state,
//! its source and, for a variant, what differs from the original; beside them the blocks
//! that are built into EasyLabs.
//!
//! The blocks are those the window frame holds for every area; this section only shows them
//! and asks for changes: a new block or a variant made, a variant discarded, a source opened in
//! an editor, a changed source taken over. A block that passed its check leads to where it is
//! used. While the section is shown, the frame looks every few seconds whether an editor changed
//! a file, and has the block checked again.

mod create;
mod detail;
mod list;

pub(crate) use detail::show as show_detail;
pub(crate) use list::{show as show_list, status};

use super::words::Words;
use crate::areas::{AreaContext, ShellRequest};
use easylabs_api::Source;
use easylabs_ir::BlockId;
use easylabs_workbench::{
    Acceptance, ActionId, BlockInfo, BlockMade, CoreFailure, Msg, NewBlock, PaneKind, TaskHandle,
    TaskPoll, VariantDifference, VariantInfo,
};
use egui::Key;
use std::{path::PathBuf, sync::Arc};

/// How often the details look whether the keyboard is free. A control that is gone keeps it until
/// the end of the first pass without it, so it is free in the second one.
const LOOKS: u8 = 2;

/// The code of the core for a source that was changed since its description was written.
const SOURCE_CHANGED: &str = "EL-BLOCKS-007";

/// What the section asks for while it draws; done after the frame's drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Ask what a new block is to be.
    AskNew,
    /// Show the details of a block.
    Select(BlockId),
    /// Put a loss, an optimizer or a schedule into the next run.
    UseInTraining(BlockId),
    /// Put a layer into the graph on screen in the area Design.
    PutIntoGraph(BlockId),
    /// Make a variant of a block.
    MakeVariant(BlockId),
    /// Ask whether a variant really is to go.
    AskDiscard(BlockId),
    /// Keep the variant that was asked about.
    Keep,
    /// Remove a variant.
    Discard(BlockId),
    /// Open the file of a block, relative to the project folder, in an editor.
    OpenEditor(PathBuf),
    /// Take over what editors changed and check it.
    TakeOver,
    /// Read the blocks again.
    ReadAgain,
}

/// What a difference was worked out from: it is worked out again when one of them changes.
#[derive(Debug, Clone, PartialEq)]
struct Compared {
    variant: BlockId,
    /// The sources of the variant and of the original, as the window holds them.
    sources: (Source, Option<Source>),
}

/// Whether the block chosen is among those the window holds.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Arrival {
    /// It is, or none is chosen.
    #[default]
    Settled,
    /// It is being made, or it was, and the blocks are being read.
    Awaited,
    /// It was made, but the blocks could not be read.
    Missed,
}

/// Something that went wrong, with the key of its headline.
#[derive(Debug, Clone)]
struct Problem {
    title: &'static str,
    failure: CoreFailure,
}

/// Everything the section holds between frames.
#[derive(Debug, Default)]
pub(crate) struct OwnBlocks {
    query: String,
    /// The question about a new block, while it is on screen.
    asking: Option<create::Question>,
    selected: Option<BlockId>,
    arrival: Arrival,
    /// Whether the list and the details are tabs, as in a narrow window: only one of them is seen.
    pub(crate) in_tabs: bool,
    /// How often the details still look whether the keyboard is free for their title, once the
    /// block is there: a key made it, and the button the keyboard came from is behind the details;
    /// or a problem in another area named it.
    keys_go_on: u8,
    /// The block whose details were drawn last.
    details_of: Option<BlockId>,
    /// The variant whose removal waits for a second click.
    asked_discard: Option<BlockId>,
    problem: Option<Problem>,
    creating: Option<(NewBlock, TaskHandle<BlockMade>)>,
    making: Option<TaskHandle<VariantInfo>>,
    discarding: Option<(BlockId, TaskHandle<()>)>,
    opening: Option<TaskHandle<()>>,
    comparing: Option<(Compared, TaskHandle<VariantDifference>)>,
    difference: Option<(Compared, Result<VariantDifference, CoreFailure>)>,
}

/// The result of `slot` once its task ended; the slot is empty then. A cancelled task gives
/// nothing.
fn ended<T>(slot: &mut Option<TaskHandle<T>>) -> Option<Result<T, CoreFailure>> {
    let result = match slot.as_ref()?.poll() {
        TaskPoll::Running(_) => return None,
        TaskPoll::Done(result) => Some(result),
        TaskPoll::Cancelled | TaskPoll::Collected => None,
    };
    *slot = None;
    result
}

/// Whether `block` is one the project describes itself.
fn is_own(block: &BlockInfo) -> bool {
    block.is_own()
}

/// Whether a graph or a run can use `block`: it passed its check, and as a loss it takes the right
/// answers that every dataset gives.
fn is_usable(block: &BlockInfo) -> bool {
    matches!(block.acceptance, Acceptance::Passed { .. }) && !block.refuses_tokens
}

/// Whether an editor changed the source of `block` and nobody took it over yet.
fn is_edited(block: &BlockInfo) -> bool {
    matches!(&block.acceptance, Acceptance::Failed { code, .. } if code == SOURCE_CHANGED)
}

/// The state of `block` in a few words.
fn state_word(words: &Words<'_>, block: &BlockInfo) -> String {
    words.t(match &block.acceptance {
        Acceptance::Passed { .. } if block.refuses_tokens => "blocks.state.unsuited",
        Acceptance::Passed { .. } if is_own(block) => "blocks.state.accepted",
        Acceptance::Passed { .. } => "blocks.state.built_in",
        Acceptance::GradientUnchecked => "blocks.state.gradient_unchecked",
        Acceptance::Failed { .. } if is_edited(block) => "blocks.state.edited",
        Acceptance::Failed { .. } => "blocks.state.rejected",
        Acceptance::NotChecked => "blocks.state.draft",
    })
}

/// Whether the open project may be changed and what it describes may run.
fn is_approved(ctx: &AreaContext<'_>) -> bool {
    let project = ctx.state.project.as_ref();
    project.is_some_and(|open| open.info.profile.profile().is_some())
}

/// The block `id` among `blocks`.
fn find<'b>(blocks: &'b [BlockInfo], id: &BlockId) -> Option<&'b BlockInfo> {
    blocks.iter().find(|block| block.spec.id == *id)
}

impl OwnBlocks {
    /// Forgets everything of the project before.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }

    /// Whether something is written into the project that closing would break off.
    pub(crate) fn writes(&self) -> bool {
        self.creating.is_some() || self.making.is_some() || self.discarding.is_some()
    }

    /// Puts the question what a new block is to be on screen, unless the last one is still being
    /// written. A project open for reading only gets none before it is approved.
    pub(crate) fn ask_new(&mut self, ctx: &mut AreaContext<'_>) {
        if !is_approved(ctx) {
            if let Ok(words) = Words::new(ctx.texts) {
                ctx.request(ShellRequest::Announce(words.t("new_block.read_only")));
            }
        } else if self.creating.is_none() {
            self.asking = Some(create::Question::default());
        }
    }

    /// Whether that question is on screen.
    pub(crate) fn asks(&self) -> bool {
        self.asking.is_some()
    }

    /// Takes that question off the screen; no block is made.
    pub(crate) fn drop_question(&mut self) {
        self.asking = None;
    }

    /// Shows `block`, whatever was searched for before: a problem in another area named it.
    pub(crate) fn show_block(&mut self, block: &BlockId, ctx: &mut AreaContext<'_>) {
        self.query.clear();
        self.run_one(Action::Select(block.clone()), ctx);
        self.keys_go_on = LOOKS;
    }

    /// Whether the details start at their top in this frame, because another block is shown now.
    pub(crate) fn starts_at_top(&mut self) -> bool {
        let other = self.details_of != self.selected;
        self.details_of.clone_from(&self.selected);
        other
    }

    /// Draws that question, if it is on screen, and does what the person decides.
    pub(crate) fn question_ui(&mut self, window: &egui::Context, ctx: &mut AreaContext<'_>) {
        let Some(question) = &mut self.asking else {
            return;
        };
        let decision = match Words::new(ctx.texts) {
            Ok(words) => question.ui(window, &words, ctx.blocks),
            Err(_) => Some(create::Decision::Cancel),
        };
        let Some(decision) = decision else {
            return;
        };
        self.asking = None;
        window.request_repaint();
        if let create::Decision::Make(block) = decision {
            let by_key = window
                .input(|input| input.key_pressed(Key::Enter) || input.key_pressed(Key::Space));
            self.keys_go_on = if self.in_tabs && by_key { LOOKS } else { 0 };
            self.create(block, ctx);
        }
    }

    /// Makes `block`. Its place among the details shows that until the window holds it, and what
    /// went wrong if it cannot be made.
    fn create(&mut self, block: NewBlock, ctx: &mut AreaContext<'_>) {
        let Some(info) = ctx.state.project.as_ref().map(|open| open.info.clone()) else {
            return;
        };
        self.problem = None;
        self.asked_discard = None;
        self.selected = None;
        self.arrival = Arrival::Awaited;
        ctx.request(ShellRequest::ShowPane(PaneKind::BlockDetail));
        // The list shows the new block, whatever was searched for before.
        self.query.clear();
        let core = Arc::clone(&ctx.services.core);
        let wanted = block.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("task.new_block"), false, move |_| {
                core.create_block(&info, &wanted)
            });
        self.creating = Some((block, task));
    }

    /// The files of `block` were written: it is chosen, and the window reads the blocks again.
    fn arrives(&mut self, block: BlockId, ctx: &mut AreaContext<'_>) {
        self.selected = Some(block);
        self.arrival = Arrival::Awaited;
        ctx.request(ShellRequest::ReadBlocksAgain);
    }

    /// The window could not read the blocks.
    pub(crate) fn not_read(&mut self) {
        if self.arrival == Arrival::Awaited {
            self.arrival = Arrival::Missed;
        }
    }

    /// Shows the command line that does what `action` did, with `args` and the project.
    fn show_command(ctx: &mut AreaContext<'_>, action: ActionId, args: &[(&str, String)]) {
        let mut args: Vec<(String, String)> = args
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        if let Some(project) = &ctx.state.project {
            let folder = project.info.folder.display().to_string();
            args.push(("project".to_owned(), folder));
        }
        ctx.request(ShellRequest::ShowCommand { action, args });
    }

    /// Collects what ended, and starts comparing the variant shown if it changed.
    pub(crate) fn poll(&mut self, ctx: &mut AreaContext<'_>) {
        if let Some((block, task)) = self.creating.take() {
            let mut slot = Some(task);
            match ended(&mut slot) {
                Some(Ok(made)) => {
                    self.announce(ctx, "new_block.made", &block.name);
                    let args = [("name", block.name), ("kind", block.kind.to_string())];
                    Self::show_command(ctx, ActionId::CreateBlock, &args);
                    self.arrives(made.block, ctx);
                }
                Some(Err(failure)) => {
                    self.arrival = Arrival::Settled;
                    self.keys_go_on = 0;
                    self.fail("new_block.failed", failure);
                }
                None => self.creating = slot.map(|task| (block, task)),
            }
        }
        if let Some(result) = ended(&mut self.making) {
            match result {
                Ok(variant) => {
                    self.announce(ctx, "blocks.made", variant.block.as_str());
                    let args = [("block", variant.origin.to_string())];
                    Self::show_command(ctx, ActionId::CreateVariant, &args);
                    self.arrives(variant.block, ctx);
                }
                Err(failure) => self.fail("blocks.make_failed", failure),
            }
        }
        let chosen = self.selected.as_ref();
        if chosen.is_some_and(|id| find(ctx.blocks, id).is_some()) {
            self.arrival = Arrival::Settled;
        }
        if let Some((block, task)) = self.discarding.take() {
            let mut slot = Some(task);
            match ended(&mut slot) {
                Some(Ok(())) => {
                    self.announce(ctx, "blocks.discarded", block.as_str());
                    ctx.request(ShellRequest::ReadBlocksAgain);
                    if self.selected.as_ref() == Some(&block) {
                        self.selected = None;
                        // In a narrow window the list is behind the details, which are gone.
                        ctx.request(ShellRequest::ShowPane(PaneKind::BlockList));
                    }
                }
                Some(Err(failure)) => self.fail("blocks.discard_failed", failure),
                None => self.discarding = slot.map(|task| (block, task)),
            }
        }
        if let Some(Err(failure)) = ended(&mut self.opening) {
            self.fail("blocks.open_failed", failure);
        }
        if let Some((what, task)) = self.comparing.take() {
            let mut slot = Some(task);
            match ended(&mut slot) {
                Some(result) => self.difference = Some((what, result)),
                None => self.comparing = slot.map(|task| (what, task)),
            }
        }
        self.compare(ctx);
    }

    /// Compares the chosen block with its original, unless that is done or under way for
    /// the sources the window holds.
    fn compare(&mut self, ctx: &AreaContext<'_>) {
        let Some(project) = &ctx.state.project else {
            return;
        };
        let wanted = self
            .selected
            .as_ref()
            .and_then(|id| find(ctx.blocks, id))
            .and_then(|block| {
                // A difference to a source nobody took over yet comes once it is.
                let origin = block.spec.origin.as_ref().filter(|_| !is_edited(block))?;
                Some(Compared {
                    variant: block.spec.id.clone(),
                    sources: (
                        block.spec.source.clone(),
                        find(ctx.blocks, origin).map(|origin| origin.spec.source.clone()),
                    ),
                })
            });
        let Some(wanted) = wanted else {
            return;
        };
        let known = self
            .difference
            .as_ref()
            .is_some_and(|(of, _)| *of == wanted);
        let under_way = self.comparing.as_ref().is_some_and(|(of, _)| *of == wanted);
        if known || under_way {
            return;
        }
        let core = Arc::clone(&ctx.services.core);
        let info = project.info.clone();
        let variant = wanted.variant.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("task.compare_variant"), false, move |_| {
                core.variant_changes(&info, &variant)
            });
        self.comparing = Some((wanted, task));
    }

    fn announce(&self, ctx: &mut AreaContext<'_>, key: &str, block: &str) {
        if let Ok(words) = Words::new(ctx.texts) {
            let name = super::shown::visible(block, false);
            ctx.request(ShellRequest::Announce(words.f(key, &[("block", &name)])));
        }
    }

    fn fail(&mut self, title: &'static str, failure: CoreFailure) {
        self.problem = Some(Problem { title, failure });
    }

    /// Does what was asked for while drawing.
    pub(crate) fn run(&mut self, actions: Vec<Action>, ctx: &mut AreaContext<'_>) {
        for action in actions {
            self.run_one(action, ctx);
        }
    }

    fn run_one(&mut self, action: Action, ctx: &mut AreaContext<'_>) {
        let Some(info) = ctx.state.project.as_ref().map(|open| open.info.clone()) else {
            return;
        };
        self.problem = None;
        self.asked_discard = None;
        match action {
            Action::AskNew => self.ask_new(ctx),
            Action::Select(block) => {
                self.selected = Some(block);
                self.arrival = Arrival::Settled;
                self.keys_go_on = 0;
                ctx.request(ShellRequest::ShowPane(PaneKind::BlockDetail));
            }
            Action::UseInTraining(block) => ctx.request(ShellRequest::UseInTraining { block }),
            Action::PutIntoGraph(block) => ctx.request(ShellRequest::PutIntoGraph { block }),
            Action::MakeVariant(block) => {
                let core = Arc::clone(&ctx.services.core);
                self.making = Some(ctx.tasks.spawn(
                    Msg::new("task.design_variant"),
                    false,
                    move |_| core.create_variant(&info, &block),
                ));
            }
            Action::AskDiscard(block) => self.asked_discard = Some(block),
            Action::Keep => {}
            Action::Discard(block) => {
                let core = Arc::clone(&ctx.services.core);
                let wanted = block.clone();
                let task = ctx
                    .tasks
                    .spawn(Msg::new("task.design_discard"), false, move |_| {
                        core.discard_variant(&info, &wanted)
                    });
                self.discarding = Some((block, task));
            }
            Action::OpenEditor(file) => {
                let opener = Arc::clone(&ctx.services.opener);
                self.opening = Some(ctx.tasks.spawn(
                    Msg::new("task.design_editor"),
                    false,
                    move |_| {
                        opener
                            .open_in_editor(&info.folder, &file)
                            .map_err(|error| CoreFailure::other(error.code(), error.to_string()))
                    },
                ));
            }
            Action::TakeOver => ctx.request(ShellRequest::TakeEditedBlocks),
            Action::ReadAgain => {
                if self.arrival == Arrival::Missed {
                    self.arrival = Arrival::Awaited;
                }
                ctx.request(ShellRequest::ReadBlocksAgain);
            }
        }
    }
}
