//! The glossary: search without regard to case or umlaut spelling, an entry in the language
//! of the window with its related entries, and the way back to the lesson one came from.

use super::lessons::title_of;
use super::store::Ready;
use super::text::{lesson_text, strong};
use super::view::{note, section_heading};
use super::{Act, LessonPlace};
use crate::AreaContext;
use easylabs_egui_kit::{Icon, a11y, line_field, page, quiet_button, theme};
use easylabs_learn::TermView;
use egui::accesskit::Role as A11yRole;
use egui::{Align, Frame, Id, Label, Layout, RichText, ScrollArea, Ui};

/// Below this width of the pane the list and the entry stand one above the other.
const SIDE_BY_SIDE_FROM: f32 = 560.0;

/// What the glossary shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GlossaryPlace {
    /// The search typed.
    pub query: String,
    /// The entry shown.
    pub entry: Option<String>,
    /// The lesson and step the person came from.
    pub back: Option<LessonPlace>,
    /// Set when the search field should take the keyboard focus.
    pub focus_search: bool,
    /// Set when the entry was just chosen: it begins at its title then, however far what stood in
    /// its place was scrolled.
    pub just_chosen: bool,
}

/// The id of the title of the entry. The keyboard goes on there where the entry takes the place of
/// what was pressed.
fn title_id() -> Id {
    Id::unique("easylabs.start.glossary.entry")
}

/// A part of the page that scrolls by itself; with `from_top` it shows its first line.
fn scrolled(id: &'static str, from_top: bool) -> ScrollArea {
    let area = ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false]);
    if from_top {
        area.vertical_scroll_offset(0.0)
    } else {
        area
    }
}

/// Draws the glossary.
pub fn glossary_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    ready: &Ready,
    place: &mut GlossaryPlace,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    let language = texts.language();
    ui.horizontal_wrapped(|ui| {
        if let Some(back) = &place.back
            && let Some(lesson) = ready.catalog.lesson(&back.lesson)
        {
            let title = title_of(lesson, language);
            let label = texts.format("glossary.back_to_lesson", &[("title", title.as_str())]);
            if quiet_button(ui, Icon::Back, &label).clicked() {
                acts.push(Act::BackToLesson(back.clone()));
            }
        }
        if quiet_button(ui, Icon::Back, &texts.text("start.back_to_overview")).clicked() {
            acts.push(Act::ShowOverview);
        }
    });
    section_heading(ui, &texts.text("glossary.title"));
    let search = texts.text("glossary.search");
    let field = ui.add(
        line_field(&mut place.query)
            .id_salt("start.glossary.search")
            .hint_text(texts.text("glossary.search_hint"))
            .desired_width(f32::INFINITY),
    );
    a11y::name(ui.ctx(), field.id, &search, None);
    if std::mem::take(&mut place.focus_search) {
        field.request_focus();
    }
    let searched = field.changed();
    if searched {
        // A new search shows what fits it best, not what was chosen before.
        place.entry = None;
    }
    let new_entry = std::mem::take(&mut place.just_chosen) || searched;
    let hits: Vec<TermView<'_>> = if place.query.trim().is_empty() {
        ready
            .catalog
            .glossary()
            .entries
            .iter()
            .filter_map(|entry| ready.catalog.term(&entry.id, language))
            .collect()
    } else {
        ready.catalog.search_glossary(&place.query, language)
    };
    let found = texts.format(
        "glossary.found",
        &[("count", hits.len().to_string().as_str())],
    );
    a11y::named_scope(ui, A11yRole::Status, &found, None, |ui| {
        ui.add(Label::new(RichText::new(&found).weak()).wrap());
    });
    let chosen = place
        .entry
        .as_deref()
        .and_then(|id| ready.catalog.term(id, language));
    let wide = ui.available_width() >= SIDE_BY_SIDE_FROM;
    if wide {
        // Beside the list there is something to read from the start: what fits best.
        let entry = chosen.as_ref().or(hits.first());
        let shown = entry.map(|entry| entry.id);
        // The columns of egui stretch their text to both edges; text here starts at the left.
        let plain = Layout::top_down(Align::Min);
        ui.columns(2, |columns| {
            if let [left, right] = columns {
                left.with_layout(plain, |ui| {
                    scrolled("start.glossary.list", searched).show(ui, |ui| {
                        list_ui(ui, ctx, &hits, shown, &place.query, true, acts);
                    });
                });
                // Where nothing fits, the list says so.
                if let Some(entry) = entry {
                    right.with_layout(plain, |ui| {
                        scrolled("start.glossary.entry", new_entry)
                            .show(ui, |ui| entry_ui(ui, ctx, entry, acts));
                    });
                }
            }
        });
    } else {
        scrolled("start.glossary.narrow", new_entry).show(ui, |ui| {
            // Above the list an entry that nobody chose would push it down.
            match &chosen {
                Some(entry) => entry_ui(ui, ctx, entry, acts),
                None => note(ui, &texts.text("glossary.choose"), ""),
            }
            ui.separator();
            let shown = chosen.as_ref().map(|entry| entry.id);
            list_ui(ui, ctx, &hits, shown, &place.query, false, acts);
        });
    }
}

/// The entries found for `query`, each a button that shows it; `shown` is the one in view. It
/// stands `beside` the list, or above it.
fn list_ui(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    hits: &[TermView<'_>],
    shown: Option<&str>,
    query: &str,
    beside: bool,
    acts: &mut Vec<Act>,
) {
    let texts = ctx.texts;
    if hits.is_empty() {
        let text = texts.format("glossary.nothing", &[("query", query.trim())]);
        note(ui, &text, &texts.text("glossary.nothing_hint"));
        return;
    }
    let kit = theme(ui);
    let metrics = *kit.metrics();
    for hit in hits {
        let selected = shown == Some(hit.id);
        ui.push_id(("hit", hit.id), |ui| {
            // The summary belongs to the term above it: closer to it than to the next one, and in
            // line with its words, which stand in from the edge of the button.
            ui.spacing_mut().item_spacing.y = metrics.gap_xs * 0.5;
            let response = ui.selectable_label(selected, strong(hit.term));
            a11y::name(ui.ctx(), response.id, hit.term, Some(hit.summary));
            if response.clicked() {
                if !beside && response.has_focus() {
                    ui.memory_mut(|memory| memory.request_focus(title_id()));
                }
                acts.push(Act::GlossaryEntry(hit.id.to_owned()));
            }
            Frame::new()
                .inner_margin(kit.margin_xy(metrics.gap_m, 0.0))
                .show(ui, |ui| {
                    ui.add(Label::new(RichText::new(hit.summary).weak().small()).wrap());
                });
        });
    }
}

/// The entry shown: term, group, summary, explanation and related entries.
fn entry_ui(ui: &mut Ui, ctx: &AreaContext<'_>, entry: &TermView<'_>, acts: &mut Vec<Act>) {
    let texts = ctx.texts;
    let gap = theme(ui).metrics().gap_s;
    a11y::named_scope(
        ui,
        A11yRole::Article,
        entry.term,
        Some(entry.summary),
        |ui| {
            page::details_title(ui, title_id(), entry.term);
            ui.add_space(gap);
            if !entry.group.is_empty() {
                let group = texts.format("glossary.group", &[("group", entry.group)]);
                ui.add(Label::new(RichText::new(group).weak()).wrap());
            }
            ui.add(Label::new(strong(entry.summary)).wrap());
            ui.add_space(gap);
            lesson_text(ui, entry.detail, false);
            if !entry.see_also.is_empty() {
                ui.add_space(gap);
                ui.add(Label::new(strong(texts.text("glossary.related"))).wrap());
                ui.horizontal_wrapped(|ui| {
                    for (id, term) in &entry.see_also {
                        let response = ui.button(*term);
                        let name = texts.format("glossary.related_entry", &[("term", term)]);
                        a11y::name(ui.ctx(), response.id, &name, None);
                        if response.clicked() {
                            // The button goes with the entry it stands in.
                            if response.has_focus() {
                                ui.memory_mut(|memory| memory.request_focus(title_id()));
                            }
                            acts.push(Act::GlossaryEntry((*id).to_owned()));
                        }
                    }
                });
            }
        },
    );
}
