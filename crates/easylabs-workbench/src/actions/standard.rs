//! The standard list of actions: title, keys, where the keys apply, and the command of the
//! command line that does the same.
//!
//! The keys of the canvas are the key table of the graph editor. Every key here can be
//! changed by the user ([`ActionRegistry::rebind`](super::ActionRegistry::rebind)).

use super::{ActionId, ActionSpec, CliRef, Direction};
use crate::{Area, KeyChord, ShortcutScope, WbError};

const GLOBAL: ShortcutScope = ShortcutScope::Global;
const CANVAS: ShortcutScope = ShortcutScope::Canvas;
const DESIGN: ShortcutScope = ShortcutScope::Area(Area::Design);
const TRAIN: ShortcutScope = ShortcutScope::Area(Area::Train);
const DATA: ShortcutScope = ShortcutScope::Area(Area::Data);
const COMPARE: ShortcutScope = ShortcutScope::Area(Area::Compare);
const LIBRARY: ShortcutScope = ShortcutScope::Area(Area::Library);

/// One line of the list, with the keys written as in the settings file.
struct Row {
    id: ActionId,
    title: &'static str,
    scope: ShortcutScope,
    keys: &'static [&'static str],
    cli: Option<&'static str>,
}

const fn row(
    id: ActionId,
    title: &'static str,
    scope: ShortcutScope,
    keys: &'static [&'static str],
) -> Row {
    Row {
        id,
        title,
        scope,
        keys,
        cli: None,
    }
}

const fn with_cli(row: Row, command: &'static str) -> Row {
    Row {
        cli: Some(command),
        ..row
    }
}

use ActionId as A;
use Direction::{Down, Left, Right, Up};

const ROWS: &[Row] = &[
    row(A::Undo, "action_title.undo", GLOBAL, &["Ctrl+Z"]),
    row(
        A::Redo,
        "action_title.redo",
        GLOBAL,
        &["Ctrl+Y", "Ctrl+Shift+Z"],
    ),
    row(
        A::OpenPalette,
        "action_title.open_palette",
        GLOBAL,
        &["Ctrl+K"],
    ),
    with_cli(
        row(
            A::NewProject,
            "action_title.new_project",
            GLOBAL,
            &["Ctrl+N"],
        ),
        "new",
    ),
    row(
        A::OpenProject,
        "action_title.open_project",
        GLOBAL,
        &["Ctrl+O"],
    ),
    row(A::CloseProject, "action_title.close_project", GLOBAL, &[]),
    row(A::SaveGraph, "action_title.save_graph", DESIGN, &["Ctrl+S"]),
    with_cli(
        row(A::CheckGraph, "action_title.check_graph", DESIGN, &["F7"]),
        "check",
    ),
    with_cli(
        row(
            A::StartRun,
            "action_title.start_run",
            TRAIN,
            &["Ctrl+Enter"],
        ),
        "run",
    ),
    row(A::PauseRun, "action_title.pause_run", TRAIN, &[]),
    with_cli(
        row(A::ResumeRun, "action_title.resume_run", TRAIN, &[]),
        "resume",
    ),
    row(A::CancelJob, "action_title.cancel_job", GLOBAL, &[]),
    with_cli(
        row(A::ImportDataset, "action_title.import_dataset", DATA, &[]),
        "data-import",
    ),
    row(
        A::AddNode,
        "action_title.add_node",
        CANVAS,
        &["A", "Ctrl+Shift+A"],
    ),
    row(
        A::DeleteSelection,
        "action_title.delete_selection",
        CANVAS,
        &["Delete", "Backspace"],
    ),
    row(
        A::DuplicateSelection,
        "action_title.duplicate_selection",
        CANVAS,
        &["Ctrl+D"],
    ),
    row(
        A::CopySelection,
        "action_title.copy_selection",
        CANVAS,
        &["Ctrl+C"],
    ),
    row(
        A::PasteSelection,
        "action_title.paste_selection",
        CANVAS,
        &["Ctrl+V"],
    ),
    row(A::SelectAll, "action_title.select_all", CANVAS, &["Ctrl+A"]),
    row(
        A::ToggleSelection,
        "action_title.toggle_selection",
        CANVAS,
        &["Space"],
    ),
    row(
        A::FocusMove(Left),
        "action_title.focus_left",
        CANVAS,
        &["ArrowLeft"],
    ),
    row(
        A::FocusMove(Right),
        "action_title.focus_right",
        CANVAS,
        &["ArrowRight"],
    ),
    row(
        A::FocusMove(Up),
        "action_title.focus_up",
        CANVAS,
        &["ArrowUp"],
    ),
    row(
        A::FocusMove(Down),
        "action_title.focus_down",
        CANVAS,
        &["ArrowDown"],
    ),
    row(A::Activate, "action_title.activate", CANVAS, &["Enter"]),
    row(A::Back, "action_title.back", CANVAS, &["Escape"]),
    row(
        A::MoveSelection {
            direction: Left,
            far: false,
        },
        "action_title.move_left",
        CANVAS,
        &["Ctrl+ArrowLeft"],
    ),
    row(
        A::MoveSelection {
            direction: Right,
            far: false,
        },
        "action_title.move_right",
        CANVAS,
        &["Ctrl+ArrowRight"],
    ),
    row(
        A::MoveSelection {
            direction: Up,
            far: false,
        },
        "action_title.move_up",
        CANVAS,
        &["Ctrl+ArrowUp"],
    ),
    row(
        A::MoveSelection {
            direction: Down,
            far: false,
        },
        "action_title.move_down",
        CANVAS,
        &["Ctrl+ArrowDown"],
    ),
    row(
        A::MoveSelection {
            direction: Left,
            far: true,
        },
        "action_title.move_far_left",
        CANVAS,
        &["Ctrl+Shift+ArrowLeft"],
    ),
    row(
        A::MoveSelection {
            direction: Right,
            far: true,
        },
        "action_title.move_far_right",
        CANVAS,
        &["Ctrl+Shift+ArrowRight"],
    ),
    row(
        A::MoveSelection {
            direction: Up,
            far: true,
        },
        "action_title.move_far_up",
        CANVAS,
        &["Ctrl+Shift+ArrowUp"],
    ),
    row(
        A::MoveSelection {
            direction: Down,
            far: true,
        },
        "action_title.move_far_down",
        CANVAS,
        &["Ctrl+Shift+ArrowDown"],
    ),
    row(
        A::PanView(Left),
        "action_title.pan_left",
        CANVAS,
        &["Alt+ArrowLeft"],
    ),
    row(
        A::PanView(Right),
        "action_title.pan_right",
        CANVAS,
        &["Alt+ArrowRight"],
    ),
    row(
        A::PanView(Up),
        "action_title.pan_up",
        CANVAS,
        &["Alt+ArrowUp"],
    ),
    row(
        A::PanView(Down),
        "action_title.pan_down",
        CANVAS,
        &["Alt+ArrowDown"],
    ),
    row(A::RenameNode, "action_title.rename_node", CANVAS, &["F2"]),
    row(
        A::OpenInspector,
        "action_title.open_inspector",
        CANVAS,
        &["Ctrl+I"],
    ),
    row(
        A::OpenCanvasMenu,
        "action_title.open_canvas_menu",
        CANVAS,
        &["Shift+F10"],
    ),
    row(
        A::ZoomIn,
        "action_title.zoom_in",
        CANVAS,
        &["Ctrl+Equals", "Ctrl+Plus"],
    ),
    row(A::ZoomOut, "action_title.zoom_out", CANVAS, &["Ctrl+Minus"]),
    row(A::ZoomReset, "action_title.zoom_reset", CANVAS, &["Ctrl+0"]),
    row(A::FitView, "action_title.fit_view", CANVAS, &["Home"]),
    // The rarer tools for the canvas. They belong to the area, so a key given to one of them
    // works wherever in it the focus is.
    row(A::Arrange, "action_title.arrange", DESIGN, &[]),
    row(A::FlowAcross, "action_title.flow_across", DESIGN, &[]),
    row(A::FlowDown, "action_title.flow_down", DESIGN, &[]),
    row(
        A::GroupSelection,
        "action_title.group_selection",
        DESIGN,
        &[],
    ),
    row(A::NextProblem, "action_title.next_problem", DESIGN, &["F8"]),
    row(
        A::PreviousProblem,
        "action_title.previous_problem",
        DESIGN,
        &["Shift+F8"],
    ),
    row(
        A::GoTo(Area::Start),
        "action_title.go_to_start",
        GLOBAL,
        &["Ctrl+1"],
    ),
    row(
        A::GoTo(Area::Design),
        "action_title.go_to_design",
        GLOBAL,
        &["Ctrl+2"],
    ),
    row(
        A::GoTo(Area::Data),
        "action_title.go_to_data",
        GLOBAL,
        &["Ctrl+3"],
    ),
    row(
        A::GoTo(Area::Train),
        "action_title.go_to_train",
        GLOBAL,
        &["Ctrl+4"],
    ),
    with_cli(
        row(
            A::GoTo(Area::Compare),
            "action_title.go_to_compare",
            GLOBAL,
            &["Ctrl+5"],
        ),
        "runs",
    ),
    // The library holds models, datasets and components; no command of the command line
    // lists them yet, so the action names none.
    row(
        A::GoTo(Area::Library),
        "action_title.go_to_library",
        GLOBAL,
        &["Ctrl+6"],
    ),
    row(
        A::ToggleArrangement,
        "action_title.toggle_arrangement",
        GLOBAL,
        &[],
    ),
    row(
        A::OpenTryOut,
        "action_title.open_try_out",
        GLOBAL,
        &["Ctrl+T"],
    ),
    row(
        A::OpenSettings,
        "action_title.open_settings",
        GLOBAL,
        &["Ctrl+Comma"],
    ),
    row(A::OpenAbout, "action_title.open_about", GLOBAL, &[]),
    row(A::ChangeLimits, "action_title.change_limits", GLOBAL, &[]),
    row(
        A::OpenComponents,
        "action_title.open_components",
        GLOBAL,
        &[],
    ),
    with_cli(
        row(A::CreateBlock, "action_title.create_block", LIBRARY, &[]),
        "make-block",
    ),
    with_cli(
        row(A::CreateVariant, "action_title.create_variant", GLOBAL, &[]),
        "make-variant",
    ),
    row(
        A::OpenInExternalEditor,
        "action_title.open_in_external_editor",
        DESIGN,
        &[],
    ),
    row(
        A::CopyCommandLine,
        "action_title.copy_command_line",
        GLOBAL,
        &["Ctrl+Shift+C"],
    ),
    with_cli(
        row(A::ExportRun, "action_title.export_run", TRAIN, &[]),
        "export",
    ),
    with_cli(
        row(
            A::StartSeedGroup,
            "action_title.start_seed_group",
            TRAIN,
            &[],
        ),
        "run",
    ),
    with_cli(
        row(
            A::ResumeSeedGroup,
            "action_title.resume_seed_group",
            TRAIN,
            &[],
        ),
        "resume-group",
    ),
    with_cli(
        row(A::EvaluateRun, "action_title.evaluate_run", COMPARE, &[]),
        "evaluate",
    ),
    with_cli(
        row(A::ImportMedia, "action_title.import_media", DATA, &[]),
        "media-import",
    ),
    with_cli(
        row(
            A::RemoveMediaLeftovers,
            "action_title.remove_media_leftovers",
            DATA,
            &[],
        ),
        "media-clean",
    ),
    with_cli(
        row(A::TakeModel, "action_title.take_model", LIBRARY, &[]),
        "take-model",
    ),
    with_cli(
        row(
            A::TakeOverProject,
            "action_title.take_over_project",
            GLOBAL,
            &[],
        ),
        "import-legacy",
    ),
    row(
        A::SaveRecipe,
        "action_title.save_recipe",
        TRAIN,
        &["Ctrl+S"],
    ),
    // Runs are chosen in two areas: this one is about those of the area shown.
    with_cli(
        row(A::RemoveRun, "action_title.remove_run", GLOBAL, &[]),
        "remove-run",
    ),
];

/// The standard actions, with their keys read. A key that cannot be read is a mistake in
/// this list; a test reads every one.
pub(super) fn standard_specs() -> Result<Vec<ActionSpec>, WbError> {
    ROWS.iter()
        .map(|row| {
            let shortcuts = row
                .keys
                .iter()
                .map(|text| KeyChord::parse(text))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ActionSpec {
                id: row.id,
                title: row.title,

                shortcuts,
                scope: row.scope,
                cli: row.cli.map(|command| CliRef { command }),
            })
        })
        .collect()
}
