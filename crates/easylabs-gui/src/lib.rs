//! The EasyLabs program: one window with six areas.
//!
//! # The parts
//!
//! - **The application** ([`App`]): made once with the [`Services`] it reaches outside
//!   itself, then drawn by `eframe`. It never waits in a frame; every call of the core and
//!   every file operation runs as a background task of the workbench.
//! - **The window frame** ([`shell`]): header or rail (as the settings say), the panes of
//!   the area shown docked with `egui_tiles` (Simple, Expert, saved arrangements), the
//!   status bar with the running tasks and the command line of the last action, the
//!   command palette, the keys and where "Undo" goes.
//! - **The areas** ([`areas`]): Start, Design, Data, Train, Compare and Library, each a
//!   module behind [`AreaView`]. The frame knows none of them from the inside, so an area
//!   can change as a whole while the frame stays as it is.
//! - **The windows** ([`windows`]): settings, "Try it", components, "Updates", which
//!   asks the public list of releases for a newer version after a click and puts it in the
//!   place of this one after another click ([`SelfUpdate`]), and "About EasyLabs" with the
//!   licences of the work of others.
//! - **The dialogs** ([`dialogs`]): first start, unsaved changes, a path.
//! - **The look** ([`theme_settings`], [`Preset`]) and **the fonts** ([`FontStore`]).
//! - **The texts** ([`UiTexts`]): those of EasyLabs, of the actions and of the frame. It also
//!   names runs and moments as people do, in the time of the computer ([`TimeZone`]).
//!
//! # Error codes
//!
//! [`GuiError`] has the stable codes `EL-GUI-001` to `EL-GUI-020`; [`DataAreaError`], the
//! files the area Data refuses before the core sees them, `EL-GUI-101` to `EL-GUI-103`; the
//! errors of the area Library, for its own settings, a look at the files of an entry and an
//! address, `EL-GUI-301` to `EL-GUI-304`; a licence file that is not shown
//! ([`LicenceError`]), `EL-GUI-401` to `EL-GUI-403`.

#![warn(missing_docs)]

mod app;
pub mod areas;
pub mod dialogs;
mod error;
mod fonts;
mod graphics;
mod last_message;
mod locale;
mod look;
pub mod mac;
mod mac_keys;
mod menu_entry;
#[cfg(any(target_os = "linux", test))]
mod message_window;
mod names;
mod projects_folder;
pub mod saving;
mod self_update;
mod services;
pub mod shell;
mod show;
mod symbol;
mod system_dialogs;
mod texts;
pub mod windows;

pub use app::{App, AppOptions};
pub use areas::{
    AreaContext, AreaView, Areas, BuiltPlaces, CompareArea, CoreDatasets, CoreGraphStore,
    CoreRunGraphs, CoreTemplates, DataArea, DataAreaError, DataViewLimits, DatasetSource,
    DesignArea, DesignEvent, DesignFacts, DesignSignals, GraphStore, GraphTarget, LoadedGraph,
    MemoryGraphStore, NoDatasets, NoGraphStore, NoTemplates, RunBadge, RunInProject, SaveOver,
    SaveRequest, SaveState, SavedGraph, ShellRequest, StartArea, StoreCall, StoredGraph,
    TemplateSource, UndoTarget, not_built_yet, pane_title,
};
pub use error::GuiError;
pub use fonts::{
    BundledFonts, FontFile, FontStore, FontUse, HEADING_FAMILY, MAX_FONT_BYTES, NoFonts,
    STRONG_FAMILY, font_definitions,
};
pub use graphics::{WindowGraphics, window_graphics};
pub use last_message::{FaultWatch, LastMessage, language_without_window, watch_faults};
pub use locale::{language_from_tag, system_language, tag_from_reg_output};
pub use look::{Preset, theme_settings};
pub use menu_entry::{MenuEntry, MenuState, PROGRAM_NAME};
pub use names::{NamedRun, TimeZone, world_time};
pub use projects_folder::{StandardProjects, standard_projects_folder};
pub use self_update::SelfUpdate;
pub use services::{
    EDITABLE_ENDINGS, ExternalOpener, FileDialogs, LibraryNetwork, NoNetwork, NoTransport,
    PathPrompt, PromptFileDialogs, PromptQueue, Services, SystemOpener, UpdateNetwork,
    editable_file, separate_from_other_names, shown_folder, web_address,
};
pub use show::{openable_export, openable_folder, openable_page, openable_pages};
pub use symbol::window_symbol;
pub use system_dialogs::SystemFileDialogs;
pub use texts::{UiTexts, shell_texts};
pub use windows::WindowView;
pub use windows::about::{LicenceError, LicenceFile, LicenceStore, NoLicenceFile};
