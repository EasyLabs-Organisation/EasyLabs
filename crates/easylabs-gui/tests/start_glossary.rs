//! The glossary of the area Start: search without regard to case or umlaut spelling, an
//! entry with its related entries, and the way back to the lesson, by pointer and by
//! keyboard alone.

mod common;
mod start_support;

use common::{WIDE, fake_core, scratch_folder, services};
use easylabs_gui::{App, AreaContext, AreaView, Areas, ShellRequest};
use easylabs_workbench::{Area, PaneKind};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rangef, Ui, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use start_support::{
    click, english, keys, pointer, press_button, shown, shown_containing, start, start_in,
    start_with, step_on, steps_done, tab_to, type_into,
};
use std::time::Duration;

/// How many entries the glossary that ships has.
fn every_entry() -> usize {
    easylabs_learn::Catalog::builtin()
        .unwrap()
        .glossary()
        .entries
        .len()
}

#[test]
fn the_search_ignores_case_and_umlaut_spelling() {
    let scratch = scratch_folder("glossary-search");
    english(&scratch, |settings| {
        settings.language = Some(easylabs_i18n::Language::De);
    });
    let mut harness = start_with(services(fake_core(Duration::ZERO), &scratch), None, WIDE);
    click(&mut harness, "Glossar öffnen");
    let all = format!("Einträge: {}", every_entry());
    assert!(shown(&harness, &all));
    type_into(&mut harness, "Im Glossar suchen", "UEBERANPASSUNG");
    assert!(!shown(&harness, &all));
    pointer(&mut harness, Role::Button, "Überanpassung");
    assert!(shown_containing(
        &harness,
        "Wenn ein Modell seine Trainingsdaten auswendig lernt"
    ));
    assert!(shown(&harness, "Verwandte Wörter"));
}

#[test]
fn there_is_an_entry_to_read_before_anybody_chooses() {
    let scratch = scratch_folder("glossary-first");
    let mut harness = start(&scratch);
    click(&mut harness, "Open the glossary");
    let catalog = easylabs_learn::Catalog::builtin().unwrap();
    let first = &catalog.glossary().entries[0];
    let first = catalog
        .term(&first.id, easylabs_i18n::Language::En)
        .unwrap();
    assert!(
        harness
            .query_by_role_and_label(Role::Article, first.term)
            .is_some()
    );
    // What fits the search best follows it without a click, and the field keeps the keyboard.
    type_into(&mut harness, "Search the glossary", "overfit");
    assert!(
        harness
            .query_by_role_and_label(Role::Article, "Overfitting")
            .is_some()
    );
    let field = harness.get_by_role_and_label(Role::TextInput, "Search the glossary");
    assert!(field.is_focused());
    type_into(&mut harness, "Search the glossary", "zzzz");
    assert!(harness.query_by_role(Role::Article).is_none());
}

#[test]
fn an_entry_leads_to_its_related_entries() {
    let scratch = scratch_folder("glossary-related");
    let mut harness = start(&scratch);
    click(&mut harness, "Open the glossary");
    type_into(&mut harness, "Search the glossary", "loss");
    pointer(&mut harness, Role::Button, "Loss");
    assert!(shown_containing(
        &harness,
        "One number that says how wrong the model is"
    ));
    click(&mut harness, "Related word: Cross-entropy");
    assert!(
        harness
            .query_by_role_and_label(Role::Article, "Cross-entropy")
            .is_some()
    );
    let nothing = "zzzz";
    type_into(&mut harness, "Search the glossary", nothing);
    assert!(shown_containing(&harness, "Nothing fits “"));
}

/// The term of the entry `id` in English.
fn term(id: &str) -> String {
    let catalog = easylabs_learn::Catalog::builtin().unwrap();
    let entry = catalog.term(id, easylabs_i18n::Language::En).unwrap();
    entry.term.to_owned()
}

/// Fails unless the title of the entry `term` can be seen: below the search and above the end of
/// the window.
#[track_caller]
fn begins_in_view(harness: &Harness<'_, App>, term: &str) {
    let title = harness.get_by_role_and_label(Role::Heading, term).rect();
    let field = harness.get_by_role_and_label(Role::TextInput, "Search the glossary");
    let place = Rangef::new(field.rect().bottom(), harness.ctx.content_rect().bottom());
    assert!(
        place.contains(title.top()) && place.contains(title.bottom()),
        "{term} at {title:?}, seen is {place:?}"
    );
}

/// In a narrow window the entry stands above the list. Whoever chooses a word far down in the
/// list sees its entry at once, and so does whoever goes on from it to a related word.
#[test]
fn in_a_narrow_window_an_entry_is_seen_as_soon_as_it_is_chosen() {
    let scratch = scratch_folder("glossary-narrow");
    english(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = start_with(services, None, vec2(480.0, 640.0));
    click(&mut harness, "Open the glossary");
    let catalog = easylabs_learn::Catalog::builtin().unwrap();
    let last = term(&catalog.glossary().entries.last().unwrap().id);
    pointer(&mut harness, Role::Button, &last);
    begins_in_view(&harness, &last);
    let gradient = term("gradient");
    pointer(
        &mut harness,
        Role::Button,
        &format!("Related word: {gradient}"),
    );
    begins_in_view(&harness, &gradient);
}

/// Beside the list too, an entry begins at its title when the one before it was read to its end.
#[test]
fn an_entry_begins_at_its_title_after_a_long_one() {
    let scratch = scratch_folder("glossary-long");
    english(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = start_with(services, None, vec2(1280.0, 480.0));
    click(&mut harness, "Open the glossary");
    let (mixture, router) = (term("mixture-of-experts"), term("router"));
    pointer(&mut harness, Role::Button, &mixture);
    begins_in_view(&harness, &mixture);
    let related = format!("Related word: {router}");
    pointer(&mut harness, Role::Button, &related);
    begins_in_view(&harness, &router);
}

/// The keyboard goes along to an entry that takes the place of what was pressed: of a related word,
/// which goes with its entry, and in a narrow window of the list below the entry. Beside the
/// entry the list keeps it.
#[test]
fn the_keyboard_goes_along_to_the_entry() {
    for (size, beside) in [(vec2(480.0, 640.0), false), (WIDE, true)] {
        let scratch = scratch_folder("glossary-goes-along");
        english(&scratch, |_| {});
        let services = services(fake_core(Duration::ZERO), &scratch);
        let mut harness = start_with(services, None, size);
        press_button(&mut harness, "Open the glossary");
        press_button(&mut harness, "Loss");
        let role = if beside { Role::Button } else { Role::Heading };
        let there = harness.get_by_role_and_label(role, "Loss");
        assert!(there.is_focused(), "{size:?}: the entry of the list");
        press_button(&mut harness, "Related word: Cross-entropy");
        let there = harness.get_by_role_and_label(Role::Heading, "Cross-entropy");
        assert!(there.is_focused(), "{size:?}: the related word");
        begins_in_view(&harness, "Cross-entropy");
    }
}

#[test]
fn a_word_of_a_lesson_opens_in_the_glossary_and_leads_back() {
    let scratch = scratch_folder("glossary-back");
    let mut harness = start(&scratch);
    click(&mut harness, "Open “Train your first model”");
    for _ in 0..7 {
        step_on(&mut harness);
    }
    assert!(shown(&harness, "Step 8 of 10"));
    assert_eq!(steps_done(&scratch), 5);
    click(&mut harness, "Open “Loss” in the glossary");
    assert!(
        harness
            .query_by_role_and_label(Role::Article, "Loss")
            .is_some()
    );
    click(&mut harness, "Back to the lesson “Train your first model”");
    assert!(shown(&harness, "Step 8 of 10"));
    assert_eq!(steps_done(&scratch), 5);
}

/// A stand-in for the area Library that shows a word with an entry in the glossary.
struct WithWord;

impl AreaView for WithWord {
    fn area(&self) -> Area {
        Area::Library
    }

    fn pane_ui(&mut self, ui: &mut Ui, _: PaneKind, ctx: &mut AreaContext<'_>) {
        if ui.button("Look up").clicked() {
            ctx.request(ShellRequest::ShowTerm("gradient".to_owned()));
        }
    }
}

/// In a narrow window the projects opened last stand behind a tab of their own, beside the page
/// with the glossary. A word of another area shows its entry, whichever of the two was in front.
#[test]
fn a_word_of_another_area_is_seen_in_a_narrow_window() {
    let scratch = scratch_folder("glossary-from-elsewhere");
    english(&scratch, |settings| {
        settings.recent_projects = vec!["mine".to_owned()];
    });
    let services = services(fake_core(Duration::ZERO), &scratch);
    let areas = Areas::standard().with(Box::new(WithWord));
    let mut harness = start_in(services, None, areas, vec2(480.0, 640.0));
    click(&mut harness, "Recent projects");
    keys(&mut harness, Modifiers::CTRL, Key::Num6);
    click(&mut harness, "Look up");
    assert_eq!(harness.state().state().area, Area::Start);
    begins_in_view(&harness, &term("gradient"));
}

#[test]
fn the_glossary_by_keyboard_alone() {
    let scratch = scratch_folder("glossary-keyboard");
    let mut harness = start(&scratch);
    press_button(&mut harness, "Open the glossary");
    // The search field has the keyboard focus as soon as the glossary opens.
    let field = harness.get_by_role_and_label(Role::TextInput, "Search the glossary");
    assert!(field.is_focused());
    field.type_text("overfit");
    harness.run();
    assert!(!shown(&harness, &format!("Entries: {}", every_entry())));
    press_button(&mut harness, "Overfitting");
    assert!(
        harness
            .query_by_role_and_label(Role::Article, "Overfitting")
            .is_some()
    );
    tab_to(&mut harness, Role::Button, "Back to Start");
    harness.key_press(Key::Enter);
    harness.run();
    assert!(shown(&harness, "Lessons · 0 of 6 done"));
}
