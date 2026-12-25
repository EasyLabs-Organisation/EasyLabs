//! What the pane of the run shows as long as the project has no run: the start, where a person
//! looks for it, or what is still missing for one, with the button that helps.

use super::chart::{NextStep, next_step};
use super::kind::train_plainly;
use super::known::Offered;
use super::limits::form_way;
use super::source::RunEntry;
use super::spot::Spot;
use super::state::{Setup, TrainState};
use crate::{AreaContext, ShellRequest};
use easylabs_egui_kit::{ViewState, state_view};
use easylabs_ir::Limits;
use easylabs_workbench::{
    BlockInfo, BlockSlot, LearningRate, PaneKind, RecipeField, learning_rate,
};
use egui::Ui;

/// What the button of the offer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Help {
    /// Start a run of the recipe.
    Start,
    /// Take a text of the person in to learn from.
    AddText,
    /// Train as usual, without an adapter and without preference pairs.
    TrainPlainly,
    /// Show this place of the recipe.
    Show(Spot),
}

/// What stands where the run will be.
pub(super) struct Offer {
    /// Whether it is the start or what is missing for it.
    pub(super) has: Offered,
    /// What comes of the start, or what is missing for it.
    line: String,
    /// The button with what it does; none while something goes on that ends by itself, and where
    /// what helps stands outside the area.
    button: Option<(String, Help)>,
    /// What the button says when it is pointed at: the key that starts a run too.
    hint: Option<String>,
}

impl Setup {
    /// The first place of the form that keeps a run of the recipe off, as far as a field does.
    fn refused_spot(&self, limits: &Limits, blocks: &[BlockInfo]) -> Spot {
        let schedule = &self.form.recipe().schedule;
        if self.lr_refused || learning_rate(schedule, blocks) == LearningRate::Missing {
            return Spot::LearningRate;
        }
        let problems = self.form.check(limits);
        let Some((field, _)) = problems.first() else {
            return Spot::Field(RecipeField::Steps);
        };
        let mut fields = RecipeField::ALL.into_iter();
        let mut slots = BlockSlot::ALL.into_iter();
        fields
            .find(|known| known.name() == field)
            .map(Spot::Field)
            .or_else(|| {
                let slot = slots.find(|slot| field.starts_with(slot.name()));
                slot.map(Spot::Block)
            })
            // The adapter and the preferences stand below the kind of training.
            .unwrap_or(Spot::Kind)
    }
}

impl TrainState {
    /// Whether nobody knows yet at `now_ms` in which pane the start belongs: the runs are read
    /// for the first time, and the person came a moment ago. After that moment the start stands
    /// in the recipe, however long the list of the runs takes.
    pub(super) fn start_has_no_place_yet(&self, now_ms: u64) -> bool {
        let unknown = self.listed().is_none() && self.runs.is_loading();
        unknown && self.parts.data.began_just_now(now_ms)
    }

    /// What stands in the pane of the run; none if the project has a run, if that is not known
    /// yet, or if a card above it says what comes next.
    pub(super) fn offer(&self, ctx: &AreaContext<'_>) -> Option<Offer> {
        let has_no_run = self.listed().is_some_and(<[RunEntry]>::is_empty);
        let rests = self.starting.is_none() && self.run_on_screen().is_none();
        let can_start = self.setup.is_some() || self.start_waits();
        if !(has_no_run && rests && can_start) || next_step(self, ctx) != NextStep::Start {
            return None;
        }
        let texts = ctx.texts;
        let blocked = self.start_blocked(ctx);
        if blocked.is_none() && self.parts.data.is_first_read(ctx.services.clock.now_ms()) {
            // The start is a moment away, as far as is known.
            return Some(Offer {
                has: Offered::Start,
                line: texts.text("train.run.empty_hint"),
                button: None,
                hint: None,
            });
        }
        // The recipe may name a file that is not there: without any dataset adding one comes first.
        let blocked = blocked.or_else(|| {
            let has_no_data = self.parts.data.has_none();
            has_no_data.then_some("train_data.blocked_none")
        });
        let Some(reason) = blocked else {
            let (line, button) = self.save_first(ctx).unwrap_or_else(|| {
                // What goes to another machine stands beside each button that sends it.
                let sends = self.parts.place.sends_line(texts);
                let line = sends.unwrap_or_else(|| texts.text("train.run.empty_hint"));
                (line, "train.recipe.start")
            });
            return Some(Offer {
                has: Offered::Start,
                line,
                button: Some((texts.text(button), Help::Start)),
                hint: self.start_key(texts),
            });
        };
        let mut line = texts.text(match reason {
            // There is none to choose yet.
            "start_weights.blocked_missing" => "start_weights.blocked_no_run",
            _ => reason,
        });
        if let Some(way) = self.way_out(reason, ctx) {
            line = format!("{line} {way}");
        }
        let button = self.help(reason, ctx);
        Some(Offer {
            has: Offered::Missing,
            line,
            button: button.map(|(label, help)| (texts.text(label), help)),
            hint: None,
        })
    }

    /// What helps against `reason`, for which no run can start: the key of the button, and what
    /// it does.
    fn help(&self, reason: &str, ctx: &AreaContext<'_>) -> Option<(&'static str, Help)> {
        match reason {
            "train_data.blocked_none" if self.parts.data.has_none() => {
                Some(("train_data.add", Help::AddText))
            }
            // Without a run there is nothing the other kinds could change.
            "start_weights.blocked_missing" => Some(("train_kind.plain", Help::TrainPlainly)),
            _ => {
                let spot = self.spot_of(reason, ctx)?;
                Some(("train.run.show_spot", Help::Show(spot)))
            }
        }
    }

    /// The place of the recipe that keeps a run off for `reason`; none if that is no matter of the
    /// recipe, or ends by itself.
    pub(super) fn spot_of(&self, reason: &str, ctx: &AreaContext<'_>) -> Option<Spot> {
        let setup = self.setup.as_ref()?;
        Some(match reason {
            "train_data.blocked_none" | "train_data.blocked_misfit" => Spot::Data,
            "start_weights.blocked" | "start_weights.blocked_missing" => Spot::Start,
            "lora.blocked" | "dpo.blocked" => Spot::Kind,
            "seed_group.window.blocked" => Spot::Seeds,
            "train_loss.blocked" => Spot::Block(BlockSlot::Loss),
            "train_params.blocked" => {
                Spot::Block(setup.refused_slot(ctx.blocks, ctx.texts.language())?)
            }
            "train.blocked.fields" => {
                let limits = &ctx.state.project.as_ref()?.info.limits;
                setup.refused_spot(limits, ctx.blocks)
            }
            "train_place.blocked.seeds"
            | "train_place.blocked.machine"
            | "train_place.blocked.files" => Spot::Place,
            _ => return None,
        })
    }

    /// The way out of `reason` in a sentence of its own, where there is one to name: of a value
    /// over a limit of the profile.
    pub(super) fn way_out(&self, reason: &str, ctx: &AreaContext<'_>) -> Option<String> {
        let (setup, open) = (self.setup.as_ref()?, ctx.state.project.as_ref()?);
        (reason == "train.blocked.fields")
            .then(|| form_way(&setup.form, &open.info, ctx))
            .flatten()
    }

    /// Does what the button of the offer says.
    pub(super) fn take_offer(&mut self, help: Help, ctx: &mut AreaContext<'_>) {
        match help {
            Help::Start => self.ask_start(ctx),
            Help::AddText => ctx.request(ShellRequest::AddTextToTrain { file: None }),
            Help::TrainPlainly => {
                if let Some(setup) = &mut self.setup {
                    setup.form.adjust(train_plainly);
                }
            }
            Help::Show(spot) => {
                self.show.ask(spot);
                ctx.request(ShellRequest::ShowPane(PaneKind::RecipeForm));
            }
        }
    }
}

/// Draws the offer under `title`. Returns what is to be done, and whether its button is in view:
/// a low pane scrolls.
pub(super) fn offer_ui(ui: &mut Ui, title: &str, offer: &Offer) -> (Option<Help>, bool) {
    let button = offer.button.as_ref();
    let shown = state_view(
        ui,
        ViewState::Empty {
            title,
            hint: &offer.line,
            action: button.map(|(label, _)| label.as_str()),
        },
    );
    let help = button.filter(|_| shown.action).map(|(_, help)| *help);
    let Some(drawn) = shown.action_button else {
        return (help, true);
    };
    let in_view = ui.clip_rect().contains(drawn.rect.center());
    if let Some(hint) = &offer.hint {
        drawn.on_hover_text(hint);
    }
    (help, in_view)
}
