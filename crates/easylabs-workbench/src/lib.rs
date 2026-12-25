//! The state and logic behind the EasyLabs interface, without a window.
//!
//! The drawing crates show what this crate holds and pass on what the user does; they
//! compute nothing themselves and never wait. This crate has no dependency on a window or
//! drawing library.
//!
//! # The parts
//!
//! - **Gateway to the core** ([`Core`]): everything the interface asks of the core, with the
//!   data that crosses ([`ProjectInfo`], [`GraphCheck`], [`JobTicket`], …) and the failure
//!   it answers with ([`CoreFailure`]). With the feature `fake`, [`FakeCore`] stands in for
//!   the core in memory, for every test of the interface.
//! - **Background tasks** ([`TaskRunner`]): every call of the core and every file operation
//!   runs on a working thread. [`TaskHandle::poll`] never waits; a [`Waker`] tells the
//!   window when to draw again. Tasks report progress and can be cancelled.
//! - **Settings** ([`AppSettings`]): appearance, graph canvas, way of working, arrangements,
//!   keys, overrides per project; read strictly, never overwritten without a copy.
//!   [`import_legacy_settings`] takes over those of the earlier application.
//! - **Window state** ([`AppState`], [`Area`], [`DockLayout`]) and undo for forms
//!   ([`SnapshotHistory`]).
//! - **Time and place**: [`Clock`] (with [`ManualClock`] for tests) and [`EasyLabsHome`].
//! - **Texts**: [`Msg`] holds a key of the translation files and its values until it is
//!   drawn.
//! - **Actions** ([`ActionRegistry`]): every action as data, with its keys ([`Keymap`]),
//!   whether it can run and why not ([`Availability`]), the command palette ([`rank`]) and
//!   the command line that does the same ([`cli_line`]). Their texts are
//!   [`action_texts`].
//! - **Forms and runs**: [`ParamForm`] turns the description of a block into the fields of
//!   the inspector, [`RecipeForm`] does the same for a recipe, with checked input and undo.
//!   [`starting_recipe()`] is the recipe without a file, and [`learning_rate`] finds the rate
//!   where a recipe keeps it: at its schedule. [`data_misfit`] says why a dataset does not
//!   suit a model, before a start would be refused.
//!   [`RunView`] is one run as the window shows it, [`RunTable`] the table of runs,
//!   [`decimate`] thins a curve for the screen, and [`recipe_diff`] and [`graph_diff`] say
//!   what differs between two runs.
//! - **Diagnosis** ([`present`], [`place_of`], [`Diagnosis`], [`DiagnosisScheduler`]): turns
//!   the failures of the core into messages in three parts (what, why, what to do) that sit
//!   at their node, input, parameter or file, and decides when the graph is checked.
//!
//! # Error codes
//!
//! [`WbError`] has stable codes `EL-WB-001` to `031` for the workbench and `101` to `107`
//! for answers the gateway gives itself.
//! Codes `050` to `055` belong to actions, keys and the command line.

mod adapter_choice;
mod app_state;
mod clock;
mod data_fit;
mod decimate;
mod diag_texts;
mod diagnosis;
mod diff;
mod disclosure;
mod dock;
mod error;
#[cfg(feature = "fake")]
mod fake;
mod gateway;
mod history;
mod home;
mod legacy_settings;
mod milestone;
mod msg;
mod numbers;
mod param_form;
mod place;
mod present;
mod recipe_form;
mod run_table;
mod runs;
mod settings;
mod starting_recipe;
mod tasks;
mod text_safety;

// Actions, keys, command palette and command line.
mod actions;
mod cli_line;
mod palette;
mod shortcuts;

pub use adapter_choice::{AdapterChoice, USUAL_ADAPTER_RANK, usual_adapter, usual_alpha};
pub use app_state::{AppState, Area, AreaContent, Arrangement, Dialog, ProjectSession};
pub use clock::{Clock, ManualClock, SystemClock};
pub use data_fit::{
    ExampleFacts, Misfit, TRAINING_PART, TokenInput, data_misfit, pairs_misfit,
    training_part_misfit,
};
pub use decimate::{
    ThinnedCurve, ValueAxis, decimate, decimate_on, decimate_segments, decimate_segments_on,
};
pub use diag_texts::{
    DIAGNOSTICS_DE, DIAGNOSTICS_EN, FORMS_DE, FORMS_EN, diagnostic_texts, workbench_texts,
};
pub use diagnosis::{DEFAULT_QUIET_MS, Diagnosis, DiagnosisScheduler, Problem};
pub use diff::{FieldDiff, InputChange, NodeDiff, graph_diff, recipe_diff};
pub use disclosure::{Disclosure, Disclosures};
pub use dock::{DockLayout, PaneKind, SplitDir};
pub use error::WbError;
#[cfg(feature = "fake")]
pub use fake::{
    FakeCore, FakeCoreBuilder, FakeEvaluate, FakeExport, FakeHoldOut, FakeLora, FakeMachines,
    FakeMedia, FakeOldProject, FakePreference, FakeRunRemoval, FakeSeedGroup, FakeSeedGroups,
    FakeStart, FakeTryOut,
};
pub use gateway::{
    Acceptance, ActiveJob, BlockInfo, BlockTexts, ChangedInput, Core, CoreFailure, CoreMethod,
    DatasetInfo, DatasetPreview, Difficulty, FEED_BATCH, FailureDetail, GraphBase, GraphCheck,
    GraphFile, GraphSaved, JOB_FEED_EVENT_RESERVE, JobEnd, JobFeed, JobId, JobKind, JobMessage,
    JobSender, JobSource, JobTicket, LayoutFile, LeftBehind, LocalizedText, NewProject,
    ProjectInfo, RunDetail, RunId, RunLog, RunState, RunSummary, SplitIntegrity, TemplateInfo,
    VariantInfo,
};
pub use gateway::{
    AdapterMatrix, DetailsCount, EvaluationChoice, EvaluationInfo, ExportChoice, ExportInfo,
    ExportNaming, ExportedAdapter, ExportedFile, ExtensionMismatch, LearnedIds, LengthSummary,
    MediaBounds, MediaCheckInfo, MediaChoice, MediaDatasetInfo, MediaDatasets, MediaDescription,
    MediaFolder, MediaFormat, MediaImportInfo, MediaKind, MediaLabels, MediaSkip, MediaStage,
    ModelInfo, ModelOffer, PairsInfo, PreferenceDescription, PreferenceInfo, RecipeCheck,
    SeedGroupId, SeedGroupInfo, SeedGroupRun, SeedMember, SkippedFile, StartChoice, StartOrigin,
    chosen_longer_share,
};
pub use gateway::{
    AgentCall, AgentChange, AgentFileState, AgentProposal, AgentRelease, AgentSender, AgentsInfo,
    BrokenOffChange,
};
pub use gateway::{
    AgreedStart, LeftThere, MachineCard, MachineConnection, MachineFacts, MachineInfo, MachineNews,
    MachineReport, MachineUse, RunPlace, SentFile, SentKind,
};
pub use gateway::{
    BlockMade, ComparedWith, NewBlock, SourceChange, SourceLine, SourcePlace, VariantDifference,
};
pub use gateway::{
    CopyPlan, FileOutcome, FileProblem, Handling, ImportReport, Migration, NewFolder, NoProject,
    OldProject, OldProjectStage, OldProjectTaken, REPORT_FILE, ReportItem, SkippedEntry, Survey,
    SurveyEntry,
};
pub use gateway::{DamagedDataset, UnusableDatasets, dataset_name};
pub use gateway::{
    DatasetAdded, FEW_HELD_OUT_PAIRS, HeldOut, HeldParts, HoldOut, PartReport, SplitUnit,
};
pub use gateway::{DatasetUse, RunRemoval, RunUse, SpareCheckpoints};
pub use gateway::{
    TryOutChance, TryOutCheckpoint, TryOutExample, TryOutInput, TryOutModel, TryOutOutput,
    TryOutReason, TryOutRequest, TryOutSettings,
};
pub use history::SnapshotHistory;
pub use home::{EasyLabsHome, HOME_VARIABLE};
pub use legacy_settings::{
    LEGACY_FILE, LEGACY_FOLDER, LEGACY_MAX_BYTES, LegacyResult, LegacySettings,
    import_legacy_settings,
};
pub use milestone::Milestone;
pub use msg::{Arg, Msg, format_float};
pub use numbers::{NumberFault, parse_decimal, parse_whole, value_text};
pub use param_form::{
    DEFAULT_HISTORY_LIMIT, FieldEdit, FieldState, ParamField, ParamForm, SourceView, VariantOffer,
};
pub use place::{Place, place_of, places_of};
pub use present::{FixAction, Presentation, SettingsPage, present, present_edit_error};
pub use recipe_form::{BlockSlot, RecipeField, RecipeForm};
pub use run_table::{RunColumn, RunFilter, RunRow, RunTable, RunVariant, SortDirection};
pub use runs::{
    CheckpointRef, RunFailure, RunView, STALL_MIN_MS, STALL_STEPS, TREND_TOLERANCE, TREND_WINDOW,
    Trend, loss_trend, loss_trend_at_end, run_summary_text,
};
pub use settings::{
    Accent, Animation, AppSettings, Appearance, AppearancePatch, Binding, CanvasPatch,
    CanvasSettings, Corners, Density, DesignView, EffectiveSettings, FlowDirection, FontChoice,
    GridStyle, KEY_NAMES, KeyChord, LegacyImport, NamedLayout, Navigation, ProjectOverrides,
    SETTINGS_SCHEMA_VERSION, SPACE_PITCH_RANGE, SPACE_YAW_RANGE, SaveReport, SavedLayouts,
    SettingFault, SettingsLoad, SettingsSection, ShapeLabels, ShortcutConflict, ShortcutScope,
    ShortcutSettings, ThemeChoice, UpdateSettings, ViewMemory, WireStyle, WorkspacePatch,
    WorkspaceSettings, find_conflicts, project_key,
};
pub use starting_recipe::{LearningRate, learning_rate, starting_recipe, with_learning_rate};
pub use tasks::{
    MAX_COVER_THREADS, MAX_TASK_THREADS, MAX_TASKS, MAX_WAITING_TASKS, Progress, TaskContext,
    TaskHandle, TaskId, TaskOptions, TaskPoll, TaskRunner, TaskSummary, Waker,
};

pub use actions::{
    ActionFacts, ActionId, ActionRegistry, ActionSpec, Availability, CliRef, Direction,
    action_texts,
};
pub use cli_line::{CommandHint, PROGRAM, Shell, cli_line, quote_argument};
pub use palette::{
    MatchSource, PaletteEntry, PaletteHit, PaletteTarget, RecentActions, palette_entries, rank,
};
pub use shortcuts::{ActionConflict, Keymap, is_reserved, is_reserved_in, shortcut_label};
