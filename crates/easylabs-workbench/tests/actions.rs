//! The list of actions: every action once, with texts in both languages, its keys as data,
//! and a reason whenever it cannot be used.

use easylabs_i18n::{Language, Translator};
use easylabs_ir::{
    EffectiveProfile, Hardware, Limits, ProjectFile, ProjectTrust, RequestedProfile, SafetyProfile,
};
use easylabs_workbench::{
    ActionFacts, ActionId, ActionRegistry, ActionSpec, AppState, Area, Arrangement, Availability,
    Direction, KeyChord, ProjectInfo, ProjectSession, ShortcutScope, action_texts, find_conflicts,
};
use std::{collections::BTreeSet, path::PathBuf};

fn chord(text: &str) -> KeyChord {
    KeyChord::parse(text).unwrap()
}

fn registry() -> ActionRegistry {
    ActionRegistry::standard().unwrap()
}

fn translators() -> [Translator<'static>; 2] {
    let texts = action_texts().unwrap();
    [
        texts.translator(Language::En),
        texts.translator(Language::De),
    ]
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

fn project(graphs: &[&str], recipes: &[&str]) -> ProjectSession {
    ProjectSession::new(ProjectInfo {
        folder: PathBuf::from("tiny"),
        file: ProjectFile::new("tiny"),
        profile: profile(),
        limits: limits(),
        graphs: graphs.iter().map(|graph| (*graph).to_owned()).collect(),
        recipes: recipes.iter().map(|recipe| (*recipe).to_owned()).collect(),
    })
}

fn state_with_project(area: Area) -> AppState {
    let mut state = AppState::new(Arrangement::Simple);
    state.open_project(project(&["graphs/main.json"], &["recipes/train.json"]));
    state.go_to(area);
    state
}

fn reason_key(availability: &Availability) -> Option<String> {
    match availability {
        Availability::Enabled => None,
        Availability::Disabled(reason) => Some(reason.key().to_owned()),
    }
}

#[test]
fn every_action_is_in_the_standard_list_exactly_once() {
    let registry = registry();
    let listed: Vec<ActionId> = registry.specs().iter().map(|spec| spec.id).collect();
    let unique: BTreeSet<ActionId> = listed.iter().copied().collect();
    assert_eq!(unique.len(), listed.len(), "an action is listed twice");
    let all: BTreeSet<ActionId> = ActionId::all().into_iter().collect();
    assert_eq!(unique, all, "the list and the kinds of action differ");
    for id in ActionId::all() {
        assert!(registry.get(id).is_some(), "{id:?}");
    }
}

#[test]
fn every_action_has_a_name_that_reads_back() {
    let mut names = BTreeSet::new();
    for id in ActionId::all() {
        let name = id.name();
        assert!(names.insert(name), "the name {name} is used twice");
        assert!(
            name.bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
            "{name}"
        );
        assert_eq!(ActionId::from_name(name), Some(id));
    }
    assert_eq!(ActionId::from_name("teleport"), None);
}

#[test]
fn every_action_has_a_title_in_both_languages() {
    let registry = registry();
    for spec in registry.specs() {
        assert_eq!(spec.title, format!("action_title.{}", spec.id.name()));
        for translator in translators() {
            let title = translator
                .try_format(spec.title, &[])
                .unwrap_or_else(|error| panic!("{}: {error}", spec.title));
            assert!(!title.trim().is_empty(), "{}", spec.title);
        }
        assert_eq!(spec.id.title().key(), spec.title);
    }
}

#[test]
fn every_action_has_further_words_in_both_languages() {
    for id in ActionId::all() {
        for translator in translators() {
            let words = id.words();
            let found = translator
                .try_format(words.key(), &[])
                .unwrap_or_else(|error| panic!("{}: {error}", words.key()));
            assert!(!found.trim().is_empty(), "{}", words.key());
        }
    }
}

#[test]
fn every_title_and_every_further_word_in_the_text_files_belongs_to_an_action() {
    for section in ["action_title.", "action_words."] {
        let names: BTreeSet<String> = ActionId::all()
            .into_iter()
            .map(|id| format!("{section}{}", id.name()))
            .collect();
        for translator in translators() {
            for key in translator.keys().filter(|key| key.starts_with(section)) {
                assert!(names.contains(key), "{key} belongs to no action");
            }
        }
    }
}

#[test]
fn the_standard_keys_have_no_conflict_and_none_is_reserved() {
    let registry = registry();
    assert!(find_conflicts(&registry.bindings()).is_empty());
    for spec in registry.specs() {
        for shortcut in &spec.shortcuts {
            assert!(
                !easylabs_workbench::is_reserved(shortcut),
                "{:?} uses the reserved key {shortcut}",
                spec.id
            );
        }
    }
}

/// The key table of the graph editor, and the keys of the window, as data.
#[test]
fn the_key_table_of_the_canvas_and_the_window_is_data() {
    let registry = registry();
    let canvas = ShortcutScope::Canvas;
    let at = |text: &str, scope: ShortcutScope| registry.by_shortcut(&chord(text), scope);
    for (direction, key) in [
        (Direction::Left, "ArrowLeft"),
        (Direction::Right, "ArrowRight"),
        (Direction::Up, "ArrowUp"),
        (Direction::Down, "ArrowDown"),
    ] {
        assert_eq!(at(key, canvas), Some(ActionId::FocusMove(direction)));
        assert_eq!(
            at(&format!("Ctrl+{key}"), canvas),
            Some(ActionId::MoveSelection {
                direction,
                far: false
            })
        );
        assert_eq!(
            at(&format!("Ctrl+Shift+{key}"), canvas),
            Some(ActionId::MoveSelection {
                direction,
                far: true
            })
        );
        assert_eq!(
            at(&format!("Alt+{key}"), canvas),
            Some(ActionId::PanView(direction))
        );
    }
    let expected = [
        ("Enter", ActionId::Activate),
        ("Escape", ActionId::Back),
        ("Space", ActionId::ToggleSelection),
        ("Ctrl+A", ActionId::SelectAll),
        ("Delete", ActionId::DeleteSelection),
        ("Backspace", ActionId::DeleteSelection),
        ("Ctrl+D", ActionId::DuplicateSelection),
        ("Ctrl+C", ActionId::CopySelection),
        ("Ctrl+V", ActionId::PasteSelection),
        ("F2", ActionId::RenameNode),
        ("A", ActionId::AddNode),
        ("Ctrl+Shift+A", ActionId::AddNode),
        ("F8", ActionId::NextProblem),
        ("Shift+F8", ActionId::PreviousProblem),
        ("Ctrl+I", ActionId::OpenInspector),
        ("Shift+F10", ActionId::OpenCanvasMenu),
        ("Ctrl+Equals", ActionId::ZoomIn),
        ("Ctrl+Plus", ActionId::ZoomIn),
        ("Ctrl+Minus", ActionId::ZoomOut),
        ("Ctrl+0", ActionId::ZoomReset),
        ("Home", ActionId::FitView),
        // The keys of the window also work while the canvas has the focus.
        ("Ctrl+Z", ActionId::Undo),
        ("Ctrl+Y", ActionId::Redo),
        ("Ctrl+Shift+Z", ActionId::Redo),
        ("Ctrl+K", ActionId::OpenPalette),
        ("Ctrl+S", ActionId::SaveGraph),
        ("Ctrl+T", ActionId::OpenTryOut),
    ];
    for (key, action) in expected {
        assert_eq!(at(key, canvas), Some(action), "{key}");
    }
    for (index, area) in Area::ALL.into_iter().enumerate() {
        let key = format!("Ctrl+{}", index + 1);
        assert_eq!(
            at(&key, ShortcutScope::Area(Area::Data)),
            Some(ActionId::GoTo(area))
        );
    }
    assert_eq!(
        at("Ctrl+Enter", ShortcutScope::Area(Area::Train)),
        Some(ActionId::StartRun)
    );
}

#[test]
fn a_key_finds_its_action_only_where_it_applies() {
    let registry = registry();
    let at = |text: &str, scope: ShortcutScope| registry.by_shortcut(&chord(text), scope);
    // Keys of the canvas need the focus on the canvas.
    assert_eq!(at("ArrowLeft", ShortcutScope::Area(Area::Design)), None);
    assert_eq!(at("A", ShortcutScope::Area(Area::Design)), None);
    // Keys of an area work only in that area, and on the canvas of the area Design.
    assert_eq!(at("Ctrl+Enter", ShortcutScope::Area(Area::Design)), None);
    assert_eq!(at("Ctrl+Enter", ShortcutScope::Canvas), None);
    assert_eq!(at("Ctrl+S", ShortcutScope::Area(Area::Data)), None);
    assert_eq!(
        at("Ctrl+S", ShortcutScope::Area(Area::Train)),
        Some(ActionId::SaveRecipe)
    );
    assert_eq!(
        at("Ctrl+S", ShortcutScope::Area(Area::Design)),
        Some(ActionId::SaveGraph)
    );
    // With a dialog on top only the keys of the whole window apply.
    assert_eq!(at("Ctrl+Z", ShortcutScope::Global), Some(ActionId::Undo));
    assert_eq!(at("Ctrl+S", ShortcutScope::Global), None);
    // A key nobody uses.
    assert_eq!(at("Ctrl+Shift+F12", ShortcutScope::Canvas), None);
}

#[test]
fn a_list_with_an_action_twice_is_refused() {
    let mut specs: Vec<ActionSpec> = registry().specs().to_vec();
    let mut copy = specs[0].clone();
    copy.shortcuts.clear();
    specs.push(copy);
    let error = ActionRegistry::new(specs).unwrap_err();
    assert_eq!(error.code(), "EL-WB-054");
    assert!(error.to_string().contains("undo"), "{error}");
}

#[test]
fn a_list_whose_keys_clash_is_refused() {
    let mut specs: Vec<ActionSpec> = registry().specs().to_vec();
    let check = specs
        .iter_mut()
        .find(|spec| spec.id == ActionId::CheckGraph)
        .unwrap();
    check.shortcuts = vec![chord("Ctrl+Z")];
    let error = ActionRegistry::new(specs).unwrap_err();
    assert_eq!(error.code(), "EL-WB-028");
}

#[test]
fn a_list_with_a_reserved_key_is_refused() {
    let mut specs: Vec<ActionSpec> = registry().specs().to_vec();
    specs[0].shortcuts = vec![chord("Shift+Tab")];
    let error = ActionRegistry::new(specs).unwrap_err();
    assert_eq!(error.code(), "EL-WB-055");
}

#[test]
fn without_a_project_project_actions_say_why_they_are_off() {
    let registry = registry();
    let state = AppState::new(Arrangement::Simple);
    let facts = ActionFacts::default();
    for id in [
        ActionId::StartRun,
        ActionId::CheckGraph,
        ActionId::SaveGraph,
        ActionId::SaveRecipe,
        ActionId::ImportDataset,
        ActionId::CloseProject,
        ActionId::CreateBlock,
        ActionId::AddNode,
        ActionId::ZoomIn,
        ActionId::Arrange,
        ActionId::GroupSelection,
        ActionId::OpenTryOut,
        ActionId::ChangeLimits,
    ] {
        assert_eq!(
            reason_key(&registry.availability(id, &state, &facts)).as_deref(),
            Some("action_reason.needs_project"),
            "{id:?}"
        );
    }
    for id in [
        ActionId::OpenPalette,
        ActionId::NewProject,
        ActionId::OpenProject,
        ActionId::OpenSettings,
        ActionId::OpenAbout,
        ActionId::OpenComponents,
        ActionId::ToggleArrangement,
        ActionId::GoTo(Area::Train),
        ActionId::TakeOverProject,
    ] {
        assert_eq!(
            registry.availability(id, &state, &facts),
            Availability::Enabled,
            "{id:?}"
        );
    }
}

#[test]
fn what_the_window_knows_switches_actions_on() {
    let registry = registry();
    let mut state = state_with_project(Area::Design);
    let mut facts = ActionFacts::default();
    let reason = |state: &AppState, facts: &ActionFacts, id| {
        reason_key(&registry.availability(id, state, facts))
    };

    assert_eq!(
        reason(&state, &facts, ActionId::Undo).as_deref(),
        Some("action_reason.nothing_to_undo")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::Redo).as_deref(),
        Some("action_reason.nothing_to_redo")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::SaveGraph).as_deref(),
        Some("action_reason.nothing_to_save")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::SaveRecipe).as_deref(),
        Some("action_reason.nothing_to_save")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::DeleteSelection).as_deref(),
        Some("action_reason.nothing_selected")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::NextProblem).as_deref(),
        Some("action_reason.no_problems")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::PasteSelection).as_deref(),
        Some("action_reason.clipboard_empty")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::CancelJob).as_deref(),
        Some("action_reason.nothing_running")
    );
    assert_eq!(
        reason(&state, &facts, ActionId::CopyCommandLine).as_deref(),
        Some("action_reason.no_command_yet")
    );

    facts.can_undo = true;
    facts.can_redo = true;
    facts.nodes = 3;
    facts.selected_nodes = 1;
    facts.problems = 2;
    facts.clipboard_has_nodes = true;
    facts.running_tasks = 1;
    facts.last_command = true;
    facts.recipe_to_save = true;
    state.project.as_mut().unwrap().unsaved = true;
    for id in [
        ActionId::Undo,
        ActionId::Redo,
        ActionId::SaveGraph,
        ActionId::SaveRecipe,
        ActionId::DeleteSelection,
        ActionId::NextProblem,
        ActionId::PasteSelection,
        ActionId::CancelJob,
        ActionId::CopyCommandLine,
        ActionId::CheckGraph,
        ActionId::StartRun,
    ] {
        assert_eq!(reason(&state, &facts, id), None, "{id:?}");
    }
}

/// A run keeps the limits it started with, so nobody changes them under it.
#[test]
fn the_limits_are_changed_only_while_no_run_goes_on() {
    let registry = registry();
    let state = state_with_project(Area::Train);
    let mut facts = ActionFacts::default();
    let limits = ActionId::ChangeLimits;
    assert!(registry.availability(limits, &state, &facts).is_enabled());
    facts.limits_held = true;
    assert_eq!(
        reason_key(&registry.availability(limits, &state, &facts)).as_deref(),
        Some("action_reason.limits_held")
    );
}

#[test]
fn a_focused_wire_can_be_deleted_without_a_selection() {
    let registry = registry();
    let state = state_with_project(Area::Design);
    let facts = ActionFacts {
        nodes: 2,
        focused_item: true,
        ..ActionFacts::default()
    };
    assert_eq!(
        registry.availability(ActionId::DeleteSelection, &state, &facts),
        Availability::Enabled
    );
    assert_eq!(
        reason_key(&registry.availability(ActionId::DuplicateSelection, &state, &facts)).as_deref(),
        Some("action_reason.nothing_selected")
    );
}

/// The rarer tools for the canvas, which the area Design has in a menu.
const TOOLS: [ActionId; 5] = [
    ActionId::Arrange,
    ActionId::FlowAcross,
    ActionId::FlowDown,
    ActionId::GroupSelection,
    ActionId::ZoomReset,
];

/// Each tool for the canvas says what is in its way, whichever area is shown.
#[test]
fn the_tools_for_the_canvas_say_what_is_in_their_way() {
    let registry = registry();
    let ready = ActionFacts {
        nodes: 3,
        selected_nodes: 2,
        ..ActionFacts::default()
    };
    let in_space = ActionFacts {
        in_space: true,
        ..ready.clone()
    };
    let arranging = ActionFacts {
        arranging: true,
        ..ready.clone()
    };
    let flows_across = ActionFacts {
        flows_across: true,
        ..ready.clone()
    };
    let flows_down = ActionFacts {
        flows_down: true,
        ..ready.clone()
    };
    let one_selected = ActionFacts {
        selected_nodes: 1,
        ..ready.clone()
    };
    let empty = ActionFacts::default();
    for area in Area::ALL {
        let state = state_with_project(area);
        // What is said of the tools, in their order; nothing of those that work.
        let said = |facts: &ActionFacts| {
            TOOLS.map(|tool| {
                let reason = reason_key(&registry.availability(tool, &state, facts));
                reason.map_or_else(String::new, |key| key.replace("action_reason.", ""))
            })
        };
        assert_eq!(said(&ready), ["", "", "", "", ""], "{area:?}");
        assert_eq!(said(&in_space), ["only_flat"; 5], "{area:?}");
        let busy = "arranging";
        assert_eq!(said(&arranging), [busy, busy, busy, "", ""], "{area:?}");
        let so = "flows_so_already";
        assert_eq!(said(&flows_across), ["", so, "", "", ""], "{area:?}");
        assert_eq!(said(&flows_down), ["", "", so, "", ""], "{area:?}");
        let few = "too_few_selected";
        assert_eq!(said(&one_selected), ["", "", "", few, ""], "{area:?}");
        assert_eq!(said(&empty), ["graph_empty", "", "", few, ""], "{area:?}");
    }
    // Nothing else that moves the flat view does anything in space.
    let state = state_with_project(Area::Design);
    for id in [
        ActionId::ZoomIn,
        ActionId::ZoomOut,
        ActionId::PanView(Direction::Left),
    ] {
        assert_eq!(
            reason_key(&registry.availability(id, &state, &in_space)).as_deref(),
            Some("action_reason.only_flat"),
            "{id:?}"
        );
    }
}

#[test]
fn try_it_opens_from_every_area() {
    let registry = registry();
    let facts = ActionFacts::default();
    for area in Area::ALL {
        let state = state_with_project(area);
        assert_eq!(
            registry.availability(ActionId::OpenTryOut, &state, &facts),
            Availability::Enabled,
            "{area:?}"
        );
    }
}

/// Deleting goes by the runs chosen in the area shown: where none can be chosen it is not
/// offered, and without one that can go it says what to choose.
#[test]
fn a_run_is_deleted_where_one_is_chosen() {
    let registry = registry();
    let state = state_with_project(Area::Train);
    let reason = |removable_runs: Option<usize>| {
        let facts = ActionFacts {
            removable_runs,
            ..ActionFacts::default()
        };
        reason_key(&registry.availability(ActionId::RemoveRun, &state, &facts))
    };
    assert_eq!(
        reason(None).as_deref(),
        Some("action_reason.not_offered_here")
    );
    assert_eq!(
        reason(Some(0)).as_deref(),
        Some("action_reason.no_removable_run")
    );
    assert_eq!(reason(Some(2)), None);
}

#[test]
fn a_project_without_graph_or_recipe_says_so() {
    let registry = registry();
    let mut state = AppState::new(Arrangement::Simple);
    state.open_project(project(&[], &[]));
    let facts = ActionFacts::default();
    let others = [ActionId::CheckGraph, ActionId::AddNode, ActionId::FitView];
    for id in others.into_iter().chain(TOOLS) {
        assert_eq!(
            reason_key(&registry.availability(id, &state, &facts)).as_deref(),
            Some("action_reason.no_graph"),
            "{id:?}"
        );
    }
    assert_eq!(
        reason_key(&registry.availability(ActionId::StartRun, &state, &facts)).as_deref(),
        Some("action_reason.no_recipe")
    );
}

/// Asks every action in many situations and collects the reasons given. Each reason must be
/// a text in both languages, and every reason in the text files must be reachable.
#[test]
fn every_reason_is_a_text_in_both_languages_and_every_text_is_a_reason() {
    let registry = registry();
    let mut states = vec![AppState::new(Arrangement::Simple)];
    let mut without_graph = AppState::new(Arrangement::Simple);
    without_graph.open_project(project(&[], &[]));
    states.push(without_graph);
    for area in Area::ALL {
        states.push(state_with_project(area));
    }
    let full = ActionFacts {
        can_undo: true,
        can_redo: true,
        nodes: 3,
        selected_nodes: 2,
        flows_across: false,
        flows_down: false,
        in_space: false,
        arranging: false,
        focused_node: true,
        focused_item: true,
        clipboard_has_nodes: true,
        problems: 1,
        running_tasks: 1,
        running_runs: 1,
        resumable_runs: 1,
        block_chosen: true,
        editable_source: true,
        last_command: true,
        exportable_runs: Some(1),
        open_seed_groups: Some(1),
        evaluable_runs: Some(1),
        removable_runs: Some(1),
        unfinished_media: Some(1),
        installed_models: Some(1),
        recipe_to_save: true,
        limits_held: false,
    };
    let offered_but_none = ActionFacts {
        exportable_runs: Some(0),
        open_seed_groups: Some(0),
        evaluable_runs: Some(0),
        removable_runs: Some(0),
        unfinished_media: Some(0),
        installed_models: Some(0),
        ..ActionFacts::default()
    };
    let in_space = ActionFacts {
        in_space: true,
        ..full.clone()
    };
    let arranging = ActionFacts {
        arranging: true,
        ..full.clone()
    };
    let flows_across = ActionFacts {
        flows_across: true,
        ..full.clone()
    };
    let limits_held = ActionFacts {
        limits_held: true,
        ..full.clone()
    };
    let mut reasons = BTreeSet::new();
    for state in &states {
        for facts in [
            ActionFacts::default(),
            offered_but_none.clone(),
            full.clone(),
            in_space.clone(),
            arranging.clone(),
            flows_across.clone(),
            limits_held.clone(),
        ] {
            for id in ActionId::all() {
                if let Availability::Disabled(reason) = registry.availability(id, state, &facts) {
                    for translator in translators() {
                        translator
                            .try_format(reason.key(), &[])
                            .unwrap_or_else(|error| panic!("{}: {error}", reason.key()));
                    }
                    reasons.insert(reason.key().to_owned());
                }
            }
        }
    }
    let [english, _] = translators();
    let written: BTreeSet<String> = english
        .keys()
        .filter(|key| key.starts_with("action_reason."))
        .map(str::to_owned)
        .collect();
    assert_eq!(reasons, written);
}

#[test]
fn with_everything_in_place_every_action_can_run() {
    let registry = registry();
    let mut state = state_with_project(Area::Design);
    state.project.as_mut().unwrap().unsaved = true;
    let facts = ActionFacts {
        can_undo: true,
        can_redo: true,
        nodes: 3,
        selected_nodes: 2,
        // The data always flows one of the two ways, and that one is not offered again.
        flows_across: false,
        flows_down: false,
        in_space: false,
        arranging: false,
        focused_node: true,
        focused_item: true,
        clipboard_has_nodes: true,
        problems: 1,
        running_tasks: 1,
        running_runs: 1,
        resumable_runs: 1,
        block_chosen: true,
        editable_source: true,
        last_command: true,
        exportable_runs: Some(1),
        open_seed_groups: Some(1),
        evaluable_runs: Some(1),
        removable_runs: Some(1),
        unfinished_media: Some(1),
        installed_models: Some(1),
        recipe_to_save: true,
        limits_held: false,
    };
    for id in ActionId::all() {
        assert_eq!(
            registry.availability(id, &state, &facts),
            Availability::Enabled,
            "{id:?}"
        );
    }
}
