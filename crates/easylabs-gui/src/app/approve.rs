//! Approving the open project: a folder from elsewhere is open for reading only until the
//! user approves it here, and an approval can be changed here later. The question is one of
//! the window like any other; the approval is written down in the background, and the project
//! then goes on under its new profile without being opened again. Until then a card in every
//! area leads to the question.

use super::App;
use crate::dialogs::{
    ApproveAnswer, ApproveQuestion, ApproveState, approve_dialog_id, approve_ui, bring_forward,
    profile_key, read_only_card,
};
use crate::shell::Intent;
use crate::shell::dock::LOW_BREAKPOINT;
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::fit;
use easylabs_i18n::Language;
use easylabs_workbench::{Area, CoreFailure, Dialog, ProjectInfo};
use egui::{TextStyle, Ui, Vec2};

/// Below this height of the room for an area, the card is short from the start.
const LOW_ROOM: f32 = 420.0;

/// How the card of a project that may only be read is shown. Each form leaves the panes of
/// the area more room than the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CardForm {
    /// Above the panes, with its explanation.
    Full,
    /// Above the panes; the explanation is for the pointer and for screen readers.
    Short,
    /// Short, in the pane shown, where the card scrolls along with the content.
    InPane,
}

/// What the height of the card above the panes rests on. While it stays the same, the card
/// keeps the form it found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct CardRoom {
    size: Vec2,
    line_height: f32,
    language: Language,
}

/// The question on screen and where its answer stands.
#[derive(Debug)]
pub(super) struct Approval {
    question: ApproveQuestion,
    /// Whether the user agreed and the core is writing it down.
    working: bool,
    /// Why the last try failed.
    failure: Option<CoreFailure>,
}

impl Approval {
    /// The number of the question.
    pub(super) fn question_id(&self) -> u64 {
        self.question.id()
    }
}

impl App {
    /// Whether a project is open that may only be read.
    pub(super) fn may_only_read(&self) -> bool {
        self.state
            .project
            .as_ref()
            .is_some_and(|project| project.info.profile.profile().is_none())
    }

    /// The name of the profile in effect for the open project, which the core decided with the
    /// user's approval; the file of the project only asks for one.
    pub(super) fn profile_name(&self) -> Option<String> {
        let project = self.state.project.as_ref()?;
        let profile = project.info.profile.profile();
        Some(
            self.texts
                .text(profile.map_or("shell.read_only", profile_key)),
        )
    }

    /// Draws the card that says the open project may only be read above the panes of the area;
    /// `true` if it would leave them less than [`LOW_BREAKPOINT`] there and belongs into the
    /// pane shown instead.
    pub(super) fn card_above(&mut self, ui: &mut Ui, intents: &mut Vec<Intent>) -> bool {
        let room = CardRoom {
            size: ui.available_size(),
            line_height: ui.text_style_height(&TextStyle::Body),
            language: self.texts.language(),
        };
        let form = match self.ui.card {
            Some((known, form)) if known == room => form,
            _ if room.size.y < LOW_BREAKPOINT => CardForm::InPane,
            _ if room.size.y < LOW_ROOM => CardForm::Short,
            _ => CardForm::Full,
        };
        if form == CardForm::InPane {
            return true;
        }
        if read_only_card(ui, &self.texts, form == CardForm::Short) {
            intents.push(Intent::ApproveProject);
        }
        if ui.available_height() < LOW_BREAKPOINT {
            let next = match form {
                CardForm::Full => CardForm::Short,
                CardForm::Short | CardForm::InPane => CardForm::InPane,
            };
            self.ui.card = Some((room, next));
            fit::settle(ui.ctx(), "the card of a project for reading only gave way");
        }
        false
    }

    /// Whether a run of the open project goes on or is being started. It keeps the limits it
    /// started with, so the approval is not changed under it.
    pub(super) fn run_goes_on(&self) -> bool {
        let train = self.areas.get(Area::Train);
        self.runs_go_on() || train.is_some_and(|view| view.holds_close())
    }

    /// Asks up to which profile the open project is approved, for the first time or anew,
    /// unless another question waits or a run goes on.
    pub(super) fn ask_to_approve(&mut self) {
        if self.question_open() || self.run_goes_on() {
            return;
        }
        let Some(project) = &self.state.project else {
            return;
        };
        let question = ApproveQuestion::new(&project.info);
        self.ui.approval = Some(Approval {
            question,
            working: false,
            failure: None,
        });
        // A question is not answered behind the palette.
        self.state.close_dialog(&Dialog::Palette);
        self.ctx.request_repaint();
    }

    /// Draws the question, if it is on screen, and does what the user answered.
    pub(super) fn approve_dialog(&mut self) {
        let Some(approval) = &mut self.ui.approval else {
            return;
        };
        let state = match &approval.failure {
            _ if approval.working => ApproveState::Working,
            Some(failure) => ApproveState::Failed(failure),
            None => ApproveState::Asking,
        };
        match approve_ui(&self.ctx, &self.texts, &mut approval.question, state) {
            ApproveAnswer::Open => {}
            ApproveAnswer::Decline => self.ui.approval = None,
            ApproveAnswer::Approve => {
                approval.working = true;
                approval.failure = None;
                let folder = approval.question.folder().to_path_buf();
                let up_to = approval.question.chosen();
                self.work
                    .approve_project(&self.tasks, &self.services, folder, up_to);
            }
        }
    }

    /// The project is approved: the profile now in effect holds for the open project, which
    /// keeps everything it shows. What it may use changed, so its blocks are read and its
    /// runs are looked at again.
    pub(super) fn project_approved(&mut self, info: ProjectInfo) {
        self.ui.approval = None;
        let Some(open) = self
            .state
            .project
            .as_mut()
            .filter(|open| open.info.folder == info.folder)
        else {
            return;
        };
        open.info = info.clone();
        // Where a limit is still in the way, the area says so again.
        self.ui.limits_met = None;
        let name = one_line(&info.file.name).into_owned();
        let profile = self.profile_name().unwrap_or_default();
        self.work.load_blocks(&self.tasks, &self.services, info);
        self.count_runs_again();
        self.ui.agents.look_again();
        self.ui.agents_watch.ask_again();
        for area in Area::ALL {
            self.with_area(area, |view, ctx| view.project_approved(ctx));
        }
        let text = self.texts.format(
            "approve.done",
            &[("name", name.as_str()), ("profile", profile.as_str())],
        );
        self.announce(text);
    }

    /// The approval could not be written down: the question says so and can be answered
    /// again.
    pub(super) fn approve_failed(&mut self, failure: CoreFailure) {
        if let Some(approval) = &mut self.ui.approval {
            approval.working = false;
            approval.failure = Some(failure);
            bring_forward(&self.ctx, approve_dialog_id(approval.question.id()));
        }
    }
}
