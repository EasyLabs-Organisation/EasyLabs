//! The message card: what happened, what to do, the ways to fix it, and behind them why it
//! happened and the technical details, for those who want them.

use crate::display::one_line;
use crate::page::fold_header;
use crate::sign::{Sign, paint_sign_before};
use crate::{KitTexts, KitTheme, a11y, edge_stripe, primary_button, small_button, texts, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{Align, Frame, InnerResponse, Label, Layout, RichText, Stroke, TextEdit, TextStyle, Ui};
use std::borrow::Cow;

/// How serious a message is. It decides the colour of the stripe and the sign; the text
/// says the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Severity {
    /// Something failed.
    Error,
    /// Something needs attention.
    Warning,
    /// A hint.
    Info,
}

impl Severity {
    /// The colour role of the stripe and the sign.
    const fn role(self) -> Role {
        match self {
            Self::Error => Role::Danger,
            Self::Warning => Role::Warning,
            Self::Info => Role::Info,
        }
    }

    /// The sign before the title: its form tells the kinds apart without their colour.
    pub const fn sign(self) -> Sign {
        match self {
            Self::Error => Sign::Problem,
            Self::Warning => Sign::Attention,
            Self::Info => Sign::Hint,
        }
    }
}

/// The content of a message card, already translated, so that the kit needs no knowledge of
/// where messages come from. An empty part is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardContent {
    /// How serious it is.
    pub severity: Severity,
    /// A short headline; the accessible name of the card.
    pub title: String,
    /// What happened; with `fix`, the accessible description of the card.
    pub what: String,
    /// Why it happened. Shown in the fold with the technical details, or in view where `what` or
    /// `fix` is empty.
    pub why: String,
    /// What the person can do.
    pub fix: String,
    /// The stable error code, such as `EL-API-232`.
    pub code: String,
    /// Technical text for experts and reports, untranslated.
    pub technical: String,
    /// Labels of the buttons that fix the problem; the first is the main one.
    pub actions: Vec<String>,
}

/// Shows the card, as wide as `ui`, and returns the index of the action chosen this frame, if
/// any.
///
/// Why it happened and the technical details (code and technical text) are folded away under a
/// disclosure that opens and closes by pointer, Enter or Space; opened, code and technical text
/// stand in a read-only field that the keyboard reaches, to select and copy the code, and a
/// button below copies them with the title and the version for a report. Two cards with the same
/// code and title in one `Ui` share that disclosure; give each its own `ui.push_id` then.
///
/// The first action stands out. In a view where another button may be the main one, use
/// [`message_card_with`].
pub fn message_card(ui: &mut Ui, content: &CardContent) -> Option<usize> {
    message_card_with(ui, content, true)
}

/// [`message_card`] whose first action stands out only if it is the `main` one of its view.
pub fn message_card_with(ui: &mut Ui, content: &CardContent, main: bool) -> Option<usize> {
    card(ui, content, main).inner
}

/// The card with the response of its region.
pub(crate) fn card(ui: &mut Ui, content: &CardContent, main: bool) -> InnerResponse<Option<usize>> {
    let theme = theme(ui);
    let metrics = *theme.metrics();
    let said = [content.what.as_str(), content.fix.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let description = (!said.is_empty()).then_some(said.as_str());
    a11y::named_scope(ui, A11yRole::Group, &content.title, description, |ui| {
        let frame = Frame::new()
            .fill(theme.color(Role::RaisedBg))
            .stroke(Stroke::new(
                metrics.hairline,
                theme.color(Role::BorderStrong),
            ))
            .corner_radius(theme.corner(metrics.radius_m))
            .inner_margin(theme.margin_xy(metrics.gap_m + metrics.stripe_width, metrics.gap_m));
        let shown = frame.show(ui, |ui| {
            // As wide as its place, like a section of a page, however short its lines are.
            ui.set_width(ui.available_width());
            body(ui, &theme, content, main)
        });
        edge_stripe(
            ui.painter(),
            shown.response.rect,
            theme.corner(metrics.radius_m),
            metrics.stripe_width,
            theme.color(content.severity.role()),
        );
        shown.inner
    })
}

/// Everything inside the frame of the card: what happened and what to do stand there, why it
/// happened and the technical part are folded away.
fn body(ui: &mut Ui, theme: &KitTheme, content: &CardContent, main: bool) -> Option<usize> {
    let texts = texts(ui.ctx());
    let metrics = theme.metrics();
    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
        let (role, sign) = (content.severity.role(), content.severity.sign());
        paint_sign_before(ui, theme, role, sign, &TextStyle::Heading);
        ui.add(Label::new(RichText::new(one_line(&content.title)).heading()).wrap());
    });
    if !content.what.is_empty() {
        ui.add_space(metrics.gap_xs);
        ui.add(Label::new(one_line(&content.what)).wrap());
    }
    // Without what happened or what to do, why is the only hint the card has: it stays in view.
    let why_in_view = content.what.is_empty() || content.fix.is_empty();
    if why_in_view && !content.why.is_empty() {
        ui.add_space(metrics.gap_xs);
        let muted = theme.color(Role::TextMuted);
        ui.add(Label::new(RichText::new(one_line(&content.why)).color(muted)).wrap());
    }
    if !content.fix.is_empty() {
        ui.add_space(metrics.gap_xs);
        ui.add(Label::new(one_line(&content.fix)).wrap());
    }

    let mut chosen = None;
    if !content.actions.is_empty() {
        ui.add_space(metrics.gap_s);
        ui.horizontal_wrapped(|ui| {
            for (index, action) in content.actions.iter().enumerate() {
                let response = if main && index == 0 {
                    primary_button(ui, action)
                } else {
                    ui.button(one_line(action))
                };
                if response.clicked() {
                    chosen = Some(index);
                }
            }
        });
    }

    ui.add_space(metrics.gap_s);
    fold_header(ui, texts.technical_details.as_str())
        .id_salt(("easylabs_card_details", &content.code, &content.title))
        .default_open(false)
        .show(ui, |ui| {
            if !why_in_view && !content.why.is_empty() {
                let heading = RichText::new(texts.why.as_str()).small().weak();
                ui.add(Label::new(heading).selectable(false));
                ui.add(Label::new(one_line(&content.why)).wrap());
                ui.add_space(metrics.gap_xs);
            }
            details(ui, content, &texts);
        });
    chosen
}

/// The code and the technical text in a read-only field, and below it the button that copies
/// them for a report.
fn details(ui: &mut Ui, content: &CardContent, texts: &KitTexts) {
    // The lines stay apart; each goes in without hidden characters.
    let joined = lines_of(&[content.code.as_str(), content.technical.as_str()]).join("\n");
    let mut shown: &str = &joined;
    let rows = joined.lines().count().max(1);
    let response = ui.add(
        TextEdit::multiline(&mut shown)
            .id_salt(("easylabs_card_code", &content.code, &content.title))
            .font(TextStyle::Monospace)
            // Tab must leave the field: a code editor would keep it, and trap the keyboard.
            .lock_focus(false)
            .desired_rows(rows)
            .desired_width(f32::INFINITY),
    );
    a11y::name(ui.ctx(), response.id, &texts.technical_details, None);
    if small_button(ui, &texts.copy_report).clicked() {
        ui.ctx().copy_text(report(content));
        a11y::announce(ui.ctx(), texts.copied.as_str());
    }
}

/// The lines of `parts` in turn, each without hidden characters. An empty part has none.
fn lines_of<'a>(parts: &[&'a str]) -> Vec<Cow<'a, str>> {
    parts
        .iter()
        .flat_map(|part| part.lines())
        .map(one_line)
        .collect()
}

/// What the person copies for a report: the title, the code, the technical text and the version
/// of EasyLabs, each on lines of its own.
fn report(content: &CardContent) -> String {
    let title = one_line(&content.title);
    let lines = lines_of(&[
        &*title,
        content.code.as_str(),
        content.technical.as_str(),
        concat!("EasyLabs ", env!("CARGO_PKG_VERSION")),
    ]);
    lines.join("\n")
}
