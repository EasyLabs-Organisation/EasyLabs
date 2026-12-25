//! The command palette: every action can be found, by a few letters, in the language of the
//! window or in English; what cannot run says why; what was used last comes first.

use easylabs_api::{BlockKind, BlockSpec, GradientCheck};
use easylabs_i18n::{Language, Translator};
use easylabs_ir::{
    EffectiveProfile, Hardware, Limits, ProjectFile, ProjectTrust, RequestedProfile, SafetyProfile,
};
use easylabs_workbench::{
    Acceptance, ActionFacts, ActionId, ActionRegistry, AppState, Area, Arrangement, Availability,
    BlockInfo, BlockTexts, LocalizedText, MatchSource, PaletteEntry, PaletteHit, PaletteTarget,
    ProjectInfo, ProjectSession, RecentActions, ShortcutSettings, action_texts, palette_entries,
    rank,
};
use std::path::PathBuf;

struct Setup {
    registry: ActionRegistry,
    state: AppState,
    facts: ActionFacts,
    blocks: Vec<BlockInfo>,
}

impl Setup {
    fn new() -> Self {
        Self {
            registry: ActionRegistry::standard().unwrap(),
            state: AppState::new(Arrangement::Simple),
            facts: ActionFacts::default(),
            blocks: Vec::new(),
        }
    }

    fn with_project(mut self, area: Area) -> Self {
        self.state.open_project(ProjectSession::new(ProjectInfo {
            folder: PathBuf::from("tiny"),
            file: ProjectFile::new("tiny"),
            profile: profile(),
            limits: limits(),
            graphs: vec!["graphs/main.json".to_owned()],
            recipes: vec!["recipes/train.json".to_owned()],
        }));
        self.state.go_to(area);
        self
    }

    fn entries(&self, language: Language) -> Vec<PaletteEntry> {
        let keymap = self.registry.keymap(&ShortcutSettings::default());
        palette_entries(
            &self.registry,
            &keymap,
            &self.state,
            &self.facts,
            &self.blocks,
            language,
        )
    }

    fn search(&self, query: &str, language: Language, recent: &RecentActions) -> Vec<PaletteHit> {
        let [english, current] = translators(language);
        rank(query, &self.entries(language), &english, &current, recent)
    }
}

fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
}

/// The profile in effect for a project made in the window with the Learning profile.
fn profile() -> EffectiveProfile {
    EffectiveProfile::decide(
        RequestedProfile::new(SafetyProfile::Learning),
        ProjectTrust::Approved {
            up_to: SafetyProfile::Learning,
        },
    )
}

fn translators(language: Language) -> [Translator<'static>; 2] {
    let texts = action_texts().unwrap();
    [texts.translator(Language::En), texts.translator(language)]
}

fn action(id: ActionId) -> PaletteTarget {
    PaletteTarget::Action(id)
}

fn passed() -> Acceptance {
    Acceptance::Passed {
        gradient: GradientCheck::Passed { points: 4 },
        values: None,
    }
}

fn layer(id: &str, title: &str, acceptance: Acceptance) -> BlockInfo {
    BlockInfo {
        spec: BlockSpec::native(id, BlockKind::Layer, title, "A layer."),
        texts: None,
        acceptance,
        file: None,
        refuses_tokens: false,
    }
}

#[test]
fn every_action_is_in_the_palette() {
    let setup = Setup::new();
    let entries = setup.entries(Language::De);
    for id in ActionId::all() {
        assert!(
            entries.iter().any(|entry| entry.target == action(id)),
            "{id:?} cannot be reached through the palette"
        );
    }
}

#[test]
fn a_few_letters_find_start_training_first() {
    let setup = Setup::new().with_project(Area::Train);
    let hits = setup.search("trn", Language::De, &RecentActions::default());
    assert_eq!(hits[0].id, action(ActionId::StartRun));
    assert_eq!(hits[0].via, MatchSource::Title);
    // "Training starten": T, r and the first n.
    assert_eq!(hits[0].matched, [0, 1, 4]);
}

#[test]
fn the_window_in_german_finds_actions_by_their_english_names() {
    let setup = Setup::new().with_project(Area::Design);
    let hits = setup.search("undo", Language::De, &RecentActions::default());
    assert_eq!(hits[0].id, action(ActionId::Undo));
    assert_eq!(hits[0].via, MatchSource::EnglishTitle);
    assert!(
        hits[0].matched.is_empty(),
        "the positions belong to the title shown"
    );
}

#[test]
fn keywords_find_an_action_too() {
    let setup = Setup::new().with_project(Area::Design);
    let hits = setup.search("revert", Language::En, &RecentActions::default());
    assert_eq!(hits[0].id, action(ActionId::Undo));
    assert_eq!(hits[0].via, MatchSource::Keyword);
}

/// Whoever does not know the title finds the action by another word for it: in the language of the
/// window, and in English too.
#[test]
fn other_words_for_an_action_find_it_in_the_language_of_the_window() {
    let setup = Setup::new().with_project(Area::Design);
    for (query, wanted) in [
        ("weitermachen", ActionId::ResumeRun),
        ("entfernen", ActionId::DeleteSelection),
        ("chatten", ActionId::OpenTryOut),
        ("dunkel", ActionId::OpenSettings),
        ("auswerten", ActionId::EvaluateRun),
        ("eigener verlust", ActionId::CreateBlock),
        ("preferences", ActionId::OpenSettings),
        ("sicherheitsprofil", ActionId::ChangeLimits),
        ("freigabe", ActionId::ChangeLimits),
    ] {
        let hits = setup.search(query, Language::De, &RecentActions::default());
        assert_eq!(hits[0].id, action(wanted), "{query}");
        assert_eq!(hits[0].via, MatchSource::Keyword, "{query}");
    }
}

/// Whoever wants a run gone finds that by its name and by other words for it. The words that mean
/// the selection on the canvas still find that one first.
#[test]
fn deleting_a_run_is_found_by_its_name_and_by_other_words() {
    let mut setup = Setup::new().with_project(Area::Train);
    setup.facts.removable_runs = Some(1);
    let first = |query: &str, language: Language| {
        let hits = setup.search(query, language, &RecentActions::default());
        hits.first().map(|hit| hit.id.clone())
    };
    for (query, language) in [
        ("lauf löschen", Language::De),
        ("wegwerfen", Language::De),
        ("delete run", Language::De),
        ("delete run", Language::En),
        ("throw away", Language::En),
    ] {
        let wanted = Some(action(ActionId::RemoveRun));
        assert_eq!(first(query, language), wanted, "{query}");
    }
    let selection = Some(action(ActionId::DeleteSelection));
    assert_eq!(first("entfernen", Language::De), selection);
    assert_eq!(first("erase", Language::En), selection);
}

/// The rarer tools for the canvas stand in a menu of the area Design. Whoever types the name one
/// has there finds it first, in the language of the window and in English.
#[test]
fn the_tools_for_the_canvas_are_found_by_the_names_in_their_menu() {
    let setup = Setup::new().with_project(Area::Design);
    let first = |query: &str, language: Language| {
        let hits = setup.search(query, language, &RecentActions::default());
        hits.first().map(|hit| hit.id.clone())
    };
    for (tool, english, german) in [
        (ActionId::Arrange, "Arrange", "Anordnen"),
        (
            ActionId::FlowAcross,
            "Left to right",
            "Von links nach rechts",
        ),
        (ActionId::FlowDown, "Top to bottom", "Von oben nach unten"),
        (ActionId::GroupSelection, "Group", "Gruppieren"),
        (
            ActionId::ZoomReset,
            "Show at full size",
            "In Originalgröße zeigen",
        ),
    ] {
        let texts = translators(Language::De).map(|texts| tool.title().render(&texts));
        assert_eq!(texts, [english, german], "{tool:?}");
        for (query, language) in [
            (english, Language::En),
            (german, Language::De),
            (english, Language::De),
        ] {
            assert_eq!(first(query, language), Some(action(tool)), "{query}");
        }
    }
    // Another word for the same.
    assert_eq!(first("tidy", Language::En), Some(action(ActionId::Arrange)));
}

#[test]
fn the_words_of_a_query_may_come_in_any_order() {
    let setup = Setup::new().with_project(Area::Train);
    let hits = setup.search("training start", Language::En, &RecentActions::default());
    assert_eq!(hits[0].id, action(ActionId::StartRun));
    let hits = setup.search("STARTEN train", Language::De, &RecentActions::default());
    assert_eq!(hits[0].id, action(ActionId::StartRun));
}

#[test]
fn an_action_that_cannot_run_is_found_and_says_why() {
    let setup = Setup::new();
    let entries = setup.entries(Language::De);
    let hits = setup.search("training starten", Language::De, &RecentActions::default());
    assert_eq!(hits[0].id, action(ActionId::StartRun));
    let entry = entries
        .iter()
        .find(|entry| entry.target == hits[0].id)
        .unwrap();
    let Availability::Disabled(reason) = &entry.availability else {
        panic!("Start training needs a project");
    };
    assert_eq!(reason.key(), "action_reason.needs_project");
    let [_, german] = translators(Language::De);
    assert_eq!(
        reason.render(&german),
        "Öffne zuerst ein Projekt oder lege eines an."
    );
}

#[test]
fn an_entry_shows_its_keys_and_its_title() {
    let setup = Setup::new();
    let entries = setup.entries(Language::De);
    let palette = entries
        .iter()
        .find(|entry| entry.target == action(ActionId::OpenPalette))
        .unwrap();
    assert_eq!(palette.shortcuts.len(), 1);
    assert_eq!(palette.shortcuts[0].to_string(), "Ctrl+K");
    let [english, german] = translators(Language::De);
    assert_eq!(palette.title.render(&german), "Suchen");
    assert_eq!(palette.english_title.render(&english), "Search");
}

#[test]
fn nothing_found_is_an_empty_list() {
    let setup = Setup::new();
    assert!(
        setup
            .search("xqzv", Language::De, &RecentActions::default())
            .is_empty()
    );
    let long = "a".repeat(10_000);
    assert!(
        setup
            .search(&long, Language::En, &RecentActions::default())
            .is_empty()
    );
}

#[test]
fn an_empty_query_lists_everything_with_the_latest_used_first() {
    let setup = Setup::new().with_project(Area::Design);
    let mut recent = RecentActions::default();
    recent.record(action(ActionId::FitView));
    recent.record(action(ActionId::StartRun));
    let hits = setup.search("  ", Language::De, &recent);
    assert_eq!(hits.len(), setup.entries(Language::De).len());
    assert_eq!(hits[0].id, action(ActionId::StartRun));
    assert_eq!(hits[1].id, action(ActionId::FitView));
    // After them, what can run in the order of the list of actions (Undo and Redo cannot,
    // nothing was done yet), then what cannot run.
    assert_eq!(hits[2].id, action(ActionId::OpenPalette));
    let entries = setup.entries(Language::De);
    let enabled = |hit: &PaletteHit| {
        entries
            .iter()
            .find(|entry| entry.target == hit.id)
            .is_some_and(|entry| entry.availability == Availability::Enabled)
    };
    let first_disabled = hits.iter().position(|hit| !enabled(hit)).unwrap();
    assert!(hits[first_disabled..].iter().all(|hit| !enabled(hit)));
    assert_eq!(hits[first_disabled].id, action(ActionId::Undo));
}

#[test]
fn the_latest_used_wins_between_equally_good_hits() {
    let setup = Setup::new().with_project(Area::Design);
    let first = setup.search("zum bereich", Language::De, &RecentActions::default());
    assert_eq!(first[0].id, action(ActionId::GoTo(Area::Start)));
    assert_eq!(first[0].score, first[5].score);

    let mut recent = RecentActions::default();
    recent.record(action(ActionId::GoTo(Area::Compare)));
    let again = setup.search("zum bereich", Language::De, &recent);
    assert_eq!(again[0].id, action(ActionId::GoTo(Area::Compare)));
    assert_eq!(again[1].id, action(ActionId::GoTo(Area::Start)));
}

#[test]
fn a_better_hit_beats_a_recent_one() {
    let setup = Setup::new().with_project(Area::Design);
    let mut recent = RecentActions::default();
    recent.record(action(ActionId::OpenSettings));
    let hits = setup.search("undo", Language::En, &recent);
    assert_eq!(hits[0].id, action(ActionId::Undo));
}

#[test]
fn the_list_of_recent_actions_keeps_its_length_and_has_no_doubles() {
    let mut recent = RecentActions::new(2);
    recent.record(action(ActionId::Undo));
    recent.record(action(ActionId::Redo));
    recent.record(action(ActionId::Undo));
    assert_eq!(recent.position(&action(ActionId::Undo)), Some(0));
    assert_eq!(recent.position(&action(ActionId::Redo)), Some(1));
    recent.record(action(ActionId::ZoomIn));
    assert_eq!(recent.len(), 2);
    assert_eq!(recent.position(&action(ActionId::Redo)), None);
    assert_eq!(recent.limit(), 2);

    let mut none = RecentActions::new(0);
    none.record(action(ActionId::Undo));
    assert!(none.is_empty());
}

#[test]
fn blocks_that_passed_become_entries_to_add_a_node() {
    let mut setup = Setup::new().with_project(Area::Design);
    let mut translated = layer("std.linear", "Linear layer", passed());
    translated.texts = Some(BlockTexts {
        title: LocalizedText {
            en: "Linear layer".to_owned(),
            de: "Lineare Schicht".to_owned(),
        },
        ..BlockTexts::default()
    });
    setup.blocks = vec![
        translated,
        layer("std.embedding", "Embedding", passed()),
        layer(
            "std.broken",
            "Broken",
            Acceptance::Failed {
                code: "EL-API-101".to_owned(),
                message: "the block failed".to_owned(),
                place: None,
                fault: None,
            },
        ),
        layer("std.unchecked", "Unchecked", Acceptance::NotChecked),
        layer("my.underived", "Underived", Acceptance::GradientUnchecked),
        BlockInfo {
            spec: BlockSpec::native("std.mse", BlockKind::Loss, "Squared error", "A loss."),
            texts: None,
            acceptance: passed(),
            file: None,
            refuses_tokens: false,
        },
    ];
    let entries = setup.entries(Language::De);
    let blocks: Vec<&PaletteTarget> = entries
        .iter()
        .map(|entry| &entry.target)
        .filter(|target| matches!(target, PaletteTarget::AddBlock(_)))
        .collect();
    assert_eq!(
        blocks,
        [
            &PaletteTarget::AddBlock("std.linear".into()),
            &PaletteTarget::AddBlock("std.embedding".into()),
        ]
    );

    let [english, german] = translators(Language::De);
    let linear = entries
        .iter()
        .find(|entry| entry.target == PaletteTarget::AddBlock("std.linear".into()))
        .unwrap();
    assert_eq!(
        linear.title.render(&german),
        "Baustein hinzufügen: Lineare Schicht"
    );
    assert_eq!(
        linear.english_title.render(&english),
        "Add a block: Linear layer"
    );
    assert_eq!(linear.availability, Availability::Enabled);

    // "lin sch" would fit "Ansicht nach links schieben" just as well.
    let hits = setup.search("lin schicht", Language::De, &RecentActions::default());
    assert_eq!(hits[0].id, PaletteTarget::AddBlock("std.linear".into()));
    assert_eq!(hits[0].via, MatchSource::Title);
    let hits = setup.search("linear layer", Language::De, &RecentActions::default());
    assert_eq!(hits[0].id, PaletteTarget::AddBlock("std.linear".into()));
    let hits = setup.search("std.embedding", Language::De, &RecentActions::default());
    assert_eq!(hits[0].id, PaletteTarget::AddBlock("std.embedding".into()));
}

/// A variant keeps the title of the block it was made from. Where blocks share a title, the id of
/// each block of the project tells them apart.
#[test]
fn blocks_with_one_title_are_told_apart_by_their_ids() {
    let own = |id: &str, title: &str| BlockInfo {
        file: Some(PathBuf::from("blocks/own.json")),
        ..layer(id, title, passed())
    };
    let mut setup = Setup::new().with_project(Area::Design);
    setup.blocks = vec![
        layer("std.linear", "Linear", passed()),
        own("my.linear", "Linear"),
        own("my.linear_variant_1", "Linear"),
        own("my.gate", "Gate"),
    ];
    let [english, _] = translators(Language::En);
    let entries = setup.entries(Language::En);
    let titles: Vec<String> = entries
        .iter()
        .filter(|entry| matches!(entry.target, PaletteTarget::AddBlock(_)))
        .map(|entry| entry.title.render(&english))
        .collect();
    assert_eq!(
        titles,
        [
            "Add a block: Linear",
            "Add a block: Linear (my.linear)",
            "Add a block: Linear (my.linear_variant_1)",
            "Add a block: Gate",
        ]
    );
}

#[test]
fn adding_a_block_without_a_graph_says_why() {
    let mut setup = Setup::new();
    setup.blocks = vec![layer("std.linear", "Linear", passed())];
    let entries = setup.entries(Language::En);
    let linear = entries
        .iter()
        .find(|entry| entry.target == PaletteTarget::AddBlock("std.linear".into()))
        .unwrap();
    assert!(matches!(
        &linear.availability,
        Availability::Disabled(reason) if reason.key() == "action_reason.needs_project"
    ));
}

/// The first block begins the graph of a project without one, while the search for a block on the
/// canvas needs the canvas.
#[test]
fn a_block_can_be_added_to_a_project_without_a_graph() {
    let mut setup = Setup::new().with_project(Area::Start);
    setup.state.project.as_mut().unwrap().graph = None;
    setup.blocks = vec![layer("std.linear", "Linear", passed())];
    let entries = setup.entries(Language::En);
    let availability = |target: PaletteTarget| {
        let entry = entries.iter().find(|entry| entry.target == target);
        entry.unwrap().availability.clone()
    };
    let linear = availability(PaletteTarget::AddBlock("std.linear".into()));
    assert_eq!(linear, Availability::Enabled);
    let search = availability(action(ActionId::AddNode));
    let reason = search.reason().map(|reason| reason.key().to_owned());
    assert_eq!(reason.as_deref(), Some("action_reason.no_graph"));
}

#[test]
fn a_word_start_counts_more_than_letters_inside_a_word() {
    let setup = Setup::new().with_project(Area::Design);
    let hits = setup.search("zi", Language::En, &RecentActions::default());
    // "Zoom in": Z and the start of "in".
    assert_eq!(hits[0].id, action(ActionId::ZoomIn));
    assert!(hits.iter().all(|hit| hit.score <= hits[0].score));
}
