//! Approving a project from elsewhere: the card every area shows while the open project may
//! only be read ([`read_only_card`]), and the question its button opens ([`approve_ui`]).
//!
//! The question names the folder, says what the approval allows and which safety profile
//! then holds. It starts with the strictest profile and with the focus on "Only look at
//! it", so that Enter alone never approves anything; where the project asks for more than
//! that, the choice is folded away under the profile chosen. The same question changes an
//! approval later: it then starts with the profile in effect, with the choices open.

use crate::UiTexts;
use easylabs_egui_kit::display::one_line;
use easylabs_egui_kit::fit::{dialog_width, fitted};
use easylabs_egui_kit::{
    CardContent, Severity, Sign, a11y, dialog_frame, message_card, page, primary_button,
    status_line, theme,
};
use easylabs_ir::SafetyProfile;
use easylabs_theme::Role;
use easylabs_workbench::{CoreFailure, ProjectInfo};
use egui::accesskit::Role as A11yRole;
use egui::{
    Align, Button, Context, Frame, Id, Label, Layout, RichText, Stroke, TextStyle, TextWrapMode,
    Ui, UiBuilder, Vec2, WidgetText,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// The words stand beside the button only if they get at least this many times its width.
const WORDS_TO_BUTTON: f32 = 2.0;

/// The profiles a project whose file asks for `wish` can be approved up to, the strictest
/// first: none freer than `wish`, because the stricter of both holds and a freer choice
/// would change nothing.
pub(crate) fn profiles_up_to(wish: SafetyProfile) -> &'static [SafetyProfile] {
    match wish {
        SafetyProfile::Learning => &[SafetyProfile::Learning],
        SafetyProfile::Standard => &[SafetyProfile::Learning, SafetyProfile::Standard],
        SafetyProfile::Free => &[
            SafetyProfile::Learning,
            SafetyProfile::Standard,
            SafetyProfile::Free,
        ],
    }
}

/// The question whether a project may be changed and run on this computer, and up to which
/// profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApproveQuestion {
    id: u64,
    name: String,
    folder: PathBuf,
    wish: SafetyProfile,
    /// The profile in effect if the project is approved already.
    current: Option<SafetyProfile>,
    chosen: SafetyProfile,
}

impl ApproveQuestion {
    /// The question for `project`. The profile chosen at first is the one in effect or, for a
    /// project not approved yet, "Learning", whatever the project asks for.
    pub fn new(project: &ProjectInfo) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let current = project.profile.profile();
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            name: project.file.name.clone(),
            folder: project.folder.clone(),
            wish: project.file.safety_profile.wish(),
            current,
            chosen: current.unwrap_or(SafetyProfile::Learning),
        }
    }

    /// The number of the question; no two share one.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The project folder it is about.
    pub fn folder(&self) -> &std::path::Path {
        &self.folder
    }

    /// The profile chosen in it.
    pub fn chosen(&self) -> SafetyProfile {
        self.chosen
    }

    /// The key of a text of the question: `first` while the project is not approved yet,
    /// `later` when its approval is changed.
    fn key(&self, first: &'static str, later: &'static str) -> &'static str {
        if self.current.is_none() { first } else { later }
    }
}

/// Where the approval stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ApproveState<'a> {
    /// The user is asked.
    Asking,
    /// The user agreed; the core is writing it down.
    Working,
    /// The core could not write it down; the user may try again.
    Failed(&'a CoreFailure),
}

/// What the user answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApproveAnswer {
    /// No answer yet.
    Open,
    /// Approve the project up to the profile chosen.
    Approve,
    /// Leave it as it is; closing the question without an answer means the same.
    Decline,
}

/// The key of the name of `profile`.
pub(crate) fn profile_key(profile: SafetyProfile) -> &'static str {
    match profile {
        SafetyProfile::Learning => "profile.learning",
        SafetyProfile::Standard => "profile.standard",
        SafetyProfile::Free => "profile.free",
    }
}

fn profile_hint_key(profile: SafetyProfile) -> &'static str {
    match profile {
        SafetyProfile::Learning => "profile_hint.learning",
        SafetyProfile::Standard => "profile_hint.standard",
        SafetyProfile::Free => "profile_hint.free",
    }
}

/// The card that says the open project may only be read; `true` when its button was pressed.
/// `short` keeps its explanation for the pointer and for screen readers, so that an area
/// keeps the room.
pub fn read_only_card(ui: &mut Ui, texts: &UiTexts, short: bool) -> bool {
    // The same ids wherever the card stands: its button keeps the keyboard focus as it moves.
    let builder = UiBuilder::new().scope_id(Id::unique("easylabs.read_only_card"));
    ui.scope_builder(builder, |ui| card_ui(ui, texts, short))
        .inner
}

fn card_ui(ui: &mut Ui, texts: &UiTexts, short: bool) -> bool {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let title = texts.text("approve.card_title");
    let hint = texts.text("approve.card_hint");
    let button = texts.text("approve.card_button");
    let words = |ui: &mut Ui| {
        let line = status_line(ui, Sign::Attention, &title);
        if short {
            line.on_hover_text(&hint);
        } else {
            page::hint(ui, &hint);
        }
    };
    // Its id does not depend on what stands before it, so that the button keeps the keyboard
    // when the explanation goes and when the words move from beside it to above it.
    let approve = |ui: &mut Ui| {
        let own_id = UiBuilder::new().scope_id(Id::unique("easylabs.read_only_card.button"));
        ui.scope_builder(own_id, |ui| primary_button(ui, &button))
            .inner
            .clicked()
    };
    a11y::named_scope(ui, A11yRole::Group, &title, Some(&hint), |ui| {
        Frame::new()
            .fill(kit.color(Role::RaisedBg))
            .stroke(Stroke::new(metrics.hairline, kit.color(Role::Border)))
            .corner_radius(kit.corner(metrics.radius_m))
            .outer_margin(kit.margin(metrics.gap_xs))
            .inner_margin(kit.margin_xy(metrics.gap_m, metrics.gap_s))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let button_width = WidgetText::from(button.as_str())
                    .into_galley(
                        ui,
                        Some(TextWrapMode::Extend),
                        f32::INFINITY,
                        TextStyle::Button,
                    )
                    .size()
                    .x
                    + 2.0 * ui.spacing().button_padding.x;
                let words_width = ui.available_width() - button_width - metrics.gap_m;
                if words_width < button_width * WORDS_TO_BUTTON {
                    words(ui);
                    return approve(ui);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = metrics.gap_m;
                    ui.allocate_ui_with_layout(
                        Vec2::new(words_width, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(words_width);
                            words(ui);
                        },
                    );
                    approve(ui)
                })
                .inner
            })
            .inner
    })
    .inner
}

/// Draws the question. The profile chosen changes in `question`; while the core works,
/// nothing can be chosen and the question stays.
pub fn approve_ui(
    ctx: &Context,
    texts: &UiTexts,
    question: &mut ApproveQuestion,
    state: ApproveState<'_>,
) -> ApproveAnswer {
    let mut answer = ApproveAnswer::Open;
    let id = super::approve_dialog_id(question.id);
    let forward = super::take_forward(ctx, id);
    let working = state == ApproveState::Working;
    let window = egui::Modal::new(id).frame(dialog_frame(ctx));
    let modal = window.show(ctx, |ui| {
        if forward {
            ui.ctx().move_to_top(ui.layer_id());
        }
        ui.set_width(dialog_width(ctx, 480.0));
        // Read before the body borrows the question; the choice of this frame counts in the
        // next one.
        let confirms = question.current != Some(question.chosen);
        let first = question.current.is_none();
        let [doing, decline_text, confirm_text] = [
            question.key("approve.working", "approve.change_working"),
            question.key("approve.decline", "approve.change_decline"),
            question.key("approve.confirm", "approve.change_confirm"),
        ];
        let title = texts.text(question.key("approve.title", "approve.change_title"));
        a11y::named_scope(ui, A11yRole::Dialog, &title, None, |ui| {
            fitted(
                ui,
                "approve",
                |ui| {
                    ui.heading(&title);
                    if let ApproveState::Failed(failure) = state {
                        failure_ui(ui, texts, question, failure);
                    }
                    about_ui(ui, texts, question);
                    ui.add_enabled_ui(!working, |ui| {
                        if first {
                            first_profile_ui(ui, texts, question);
                        } else {
                            profile_ui(ui, texts, question);
                        }
                    });
                    if !first {
                        page::hint(ui, &texts.text("approve.here_only"));
                    }
                },
                |ui| {
                    ui.separator();
                    if working {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.add(Label::new(texts.text(doing)).wrap());
                        });
                        return;
                    }
                    // In a narrow window the answers go on in a new row.
                    ui.horizontal_wrapped(|ui| {
                        let decline = ui.button(texts.text(decline_text));
                        if decline.clicked() {
                            answer = ApproveAnswer::Decline;
                        }
                        if super::unsaved::first_frame(ui.ctx(), id) || forward {
                            decline.request_focus();
                        }
                        let text = texts.text(confirm_text);
                        let confirm = if first {
                            // Where the approval holds says the button when pointed at.
                            ui.add_enabled_ui(confirms, |ui| primary_button(ui, &text))
                                .inner
                                .on_hover_text(texts.text("approve.here_only"))
                        } else {
                            ui.add_enabled(confirms, Button::new(text))
                        };
                        if confirm.clicked() {
                            answer = ApproveAnswer::Approve;
                        }
                    });
                },
            );
        });
    });
    if answer == ApproveAnswer::Open && !working && modal.should_close() {
        answer = ApproveAnswer::Decline;
    }
    answer
}

/// Which project it is, and what the approval allows or, once it is given, what holds now.
fn about_ui(ui: &mut Ui, texts: &UiTexts, question: &ApproveQuestion) {
    let name = one_line(&question.name);
    let about = match question.current {
        None => texts.format("approve.about", &[("name", &name)]),
        Some(current) => {
            let profile = texts.text(profile_key(current));
            texts.format(
                "approve.change_about",
                &[("name", &name), ("profile", &profile)],
            )
        }
    };
    ui.add(Label::new(about).wrap());
    let folder = question.folder.display().to_string();
    page::fact(ui, &texts.text("approve.folder"), &one_line(&folder), true);
    ui.add_space(theme(ui).metrics().gap_s);
}

/// The profile of a first approval. A project that asks for no more than "Learning" gets one
/// line; else the choice is folded away under a title that says what is chosen.
fn first_profile_ui(ui: &mut Ui, texts: &UiTexts, question: &mut ApproveQuestion) {
    if let [only] = profiles_up_to(question.wish) {
        let name = texts.text(profile_key(*only));
        let line = texts.format("approve.profile_only", &[("profile", name.as_str())]);
        page::hint(ui, &line);
        return;
    }
    let chosen = texts.text(profile_key(question.chosen));
    let title = texts.format("approve.profile_fold", &[("profile", chosen.as_str())]);
    page::fold(ui, "approve_profile", &title, false, |ui| {
        choices_ui(ui, texts, question);
    });
}

/// The profile of an approval that is changed: the choices, each with what it means. With only
/// one there is nothing to choose: it is named as the one that will hold.
fn profile_ui(ui: &mut Ui, texts: &UiTexts, question: &mut ApproveQuestion) {
    page::subheading(ui, &texts.text("approve.profile"));
    if let [only] = profiles_up_to(question.wish) {
        page::hint(ui, &texts.text("approve.profile_hint"));
        let name = texts.text(profile_key(*only));
        let line = texts.format("approve.profile_only", &[("profile", name.as_str())]);
        ui.add(Label::new(line).wrap());
        page::hint(ui, &texts.text(profile_hint_key(*only)));
        ui.add(Label::new(texts.text("approve.ask_for_more")).wrap());
        return;
    }
    choices_ui(ui, texts, question);
}

/// The profiles to choose from, each with what it means, and what the project asks for.
fn choices_ui(ui: &mut Ui, texts: &UiTexts, question: &mut ApproveQuestion) {
    let title = texts.text("approve.profile");
    page::hint(ui, &texts.text("approve.profile_hint"));
    a11y::named_scope(ui, A11yRole::RadioGroup, &title, None, |ui| {
        for profile in profiles_up_to(question.wish) {
            let name = texts.text(profile_key(*profile));
            ui.radio_value(&mut question.chosen, *profile, RichText::new(name).strong());
            page::hint(ui, &texts.text(profile_hint_key(*profile)));
        }
    });
    let wish = texts.text(profile_key(question.wish));
    let line = texts.format("approve.wish", &[("profile", wish.as_str())]);
    ui.add(Label::new(line).wrap());
}

fn failure_ui(ui: &mut Ui, texts: &UiTexts, question: &ApproveQuestion, failure: &CoreFailure) {
    // A failure that brings what helps says it itself; every other one can only be tried again.
    let values = failure.values();
    let (why, fix) = if values.is_empty() {
        (String::new(), texts.text("approve.failed_fix"))
    } else {
        let explained = texts.explained_with(&failure.code, &values);
        (explained.why, explained.fix)
    };
    let content = CardContent {
        severity: Severity::Error,
        title: texts.text(question.key("approve.failed_title", "approve.change_failed_title")),
        what: texts.text(question.key("approve.failed_what", "approve.change_failed_what")),
        why,
        fix,
        code: failure.code.clone(),
        technical: failure.message.clone(),
        actions: Vec::new(),
    };
    ui.push_id("approve_failed", |ui| message_card(ui, &content));
}
