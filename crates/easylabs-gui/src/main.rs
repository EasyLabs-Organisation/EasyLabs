//! Starts EasyLabs.
//!
//! The window runs against the real core (`easylabs-live`), which starts the worker
//! program `easylabs-worker` next to this program for every computation. Its settings
//! folder is the one of the command line; decisions an earlier command line kept elsewhere
//! are taken over once, without replacing or removing anything.
//!
//! A release build has no console. If the window does not open, or a fault ends the program, a
//! message window of the system says why; otherwise a double click would seem to do nothing.
//!
//! In a folder a package of EasyLabs was unpacked to, the program first makes sure that the
//! folder holds one whole version. When the person agreed to an update, the files are exchanged
//! last, once the window is closed. With `--version` alone the program only says its version.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "local-releases-for-tests")]
mod clicks;
#[cfg(feature = "local-releases-for-tests")]
mod local_releases;

use easylabs_gui::{
    App, AppOptions, Areas, BundledFonts, CompareArea, CoreDatasets, CoreGraphStore, CoreRunGraphs,
    CoreTemplates, DataArea, DesignArea, LastMessage, LibraryNetwork, LicenceFile, MenuEntry,
    PROGRAM_NAME, SelfUpdate, Services, StartArea, SystemFileDialogs, UpdateNetwork,
    WindowGraphics, language_without_window, mac, standard_projects_folder, system_language,
    watch_faults, window_graphics, window_symbol,
};
use easylabs_i18n::Language;
use easylabs_live::{LiveCore, program_config};
use easylabs_update::{CURRENT_VERSION, Installation, Open, ThisMachine, Version};
use easylabs_workbench::{Core, EasyLabsHome};
use std::ffi::OsString;
use std::io::Write as _;
use std::process::ExitCode;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

/// How long the window waits before it opens for an update another program is making.
const PATIENCE: Duration = Duration::from_secs(10);

/// The connection of the window to the graphics chip.
static GRAPHICS: WindowGraphics = WindowGraphics::new();

fn main() -> ExitCode {
    // The window starts this program once more to look for graphics cards. Before anything else:
    // where a driver crashes then, there is nothing to tell the person and no window to close.
    if let Some(answered) = easylabs_devices::probes::answer_as_helper() {
        return answered;
    }
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    if arguments == ["--version"] {
        // An update asks before it uses this version. If nobody listens any more, that is all.
        let _ = writeln!(std::io::stdout(), "easylabs-gui {CURRENT_VERSION}");
        return ExitCode::SUCCESS;
    }
    // Whether the program that made an update waits for this window.
    let awaited = Arc::new(AtomicBool::new(false));
    let faults = {
        let awaited = Arc::clone(&awaited);
        watch_faults(move |fault| tell(&GRAPHICS.message_of(fault), &awaited))
    };
    match std::panic::catch_unwind(|| run(&arguments, &awaited)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(message)) => {
            tell(&message, &awaited);
            ExitCode::FAILURE
        }
        Err(_) => {
            // The message has been on the screen since the fault happened.
            faults.wait();
            ExitCode::FAILURE
        }
    }
}

/// Tells the person `message`, why the window did not open or had to close. Where there is another
/// way to draw it, the program starts once more instead, and there is nothing to tell.
///
/// The program that made an update may wait for this window (`awaited`). It takes this program for
/// the window, so this one stays until the next start of it is open. And no message window holds up
/// its end: the program that waits opens its own window again and says why.
fn tell(message: &LastMessage, awaited: &AtomicBool) {
    let awaited = awaited.load(Ordering::SeqCst);
    match GRAPHICS.start_again() {
        Some(mut next) => {
            if awaited && let Some(installation) = Installation::here() {
                installation.stay_for(&mut next);
            }
        }
        None if awaited => eprintln!("{}", message.text(language())),
        None => message.tell(language()),
    }
}

/// The language of a message that is shown without the window.
fn language() -> Language {
    language_without_window(EasyLabsHome::resolve().ok().as_ref())
}

/// Runs the program with the window, from making sure that its folder holds one whole version to
/// the exchange for a newer one after the window is closed.
fn run(arguments: &[OsString], awaited: &Arc<AtomicBool>) -> Result<(), LastMessage> {
    let Some(installation) = Installation::here() else {
        return open_window(None, awaited);
    };
    let current = Version::current();
    let update = match installation.before_window(&current, arguments, &ThisMachine, PATIENCE)? {
        Open::Now { in_use, note } => {
            if let Some(note) = &note {
                GRAPHICS.tell_next(note.arguments());
            }
            SelfUpdate::new(installation, in_use, note)
        }
        Open::Awaited => SelfUpdate::awaited(installation, Arc::clone(awaited)),
        Open::Elsewhere => return Ok(()),
    };
    #[cfg(feature = "local-releases-for-tests")]
    let update = local_releases::signed(update);
    let update = Arc::new(update);
    open_window(Some(Arc::clone(&update)), awaited)?;
    update.finish().map_err(LastMessage::from)
}

/// Opens the window and returns when the person closed it, or with the reason why it did not
/// open. `update` is what EasyLabs needs to replace itself, where it can; `awaited` says whether
/// the program that made an update waits for this window.
fn open_window(update: Option<Arc<SelfUpdate>>, awaited: &AtomicBool) -> Result<(), LastMessage> {
    mac::before_the_window();
    let home = EasyLabsHome::resolve()?;
    let config = program_config(home.root().to_path_buf())?;
    // Said before the window opens: somebody who started it from inside the ZIP file would make a
    // project first and learn only at its first run that nothing can compute.
    if WindowGraphics::first_start()
        && let Some(message) = LastMessage::of_missing_worker(&config.worker.program)
    {
        tell(&message, awaited);
    }
    let core: Arc<dyn Core> = Arc::new(LiveCore::new(config));
    // The area Start makes projects from the templates of the core, the area Data shows and
    // imports the datasets of the core. The area Design reads and saves the graphs of the
    // project through the core, and the area Compare gets from it the graph of each run.
    let templates = Arc::new(CoreTemplates::new(Arc::clone(&core)));
    let datasets = Arc::new(CoreDatasets::new(Arc::clone(&core)));
    let graphs = Arc::new(CoreGraphStore::new(Arc::clone(&core)));
    let run_graphs = Arc::new(CoreRunGraphs::new(Arc::clone(&core)));
    let areas = Areas::standard()
        .with(Box::new(StartArea::with_templates(templates)))
        .with(Box::new(DataArea::with_source(datasets)))
        .with(Box::new(DesignArea::with_store(graphs)))
        .with(Box::new(CompareArea::with_graphs(run_graphs)));
    // The library reaches the network only when the person loads an entry or asks its
    // source; the check for updates only after a click, or at start when the person switched
    // that on. Opening the window sends nothing otherwise.
    let files = Arc::new(SystemFileDialogs::default());
    let projects = standard_projects_folder(&home);
    let mut services = Services::new(core, home)
        .with_standard_projects(projects)
        .with_files(files.clone())
        .with_system_language(system_language())
        .with_time_zone(easylabs_caps::local_offset_seconds)
        .with_library_network(LibraryNetwork::internet())
        .with_update_network(UpdateNetwork::internet());
    #[cfg(feature = "local-releases-for-tests")]
    {
        services = local_releases::listed(services);
    }
    if let Some(update) = update {
        services = services.with_self_update(update);
    }
    if let Some(fonts) = BundledFonts::beside_program() {
        services = services.with_fonts(Arc::new(fonts));
    }
    if let Some(licences) = LicenceFile::beside_program() {
        services = services.with_licences(Arc::new(licences));
    }
    if let Some(entry) = MenuEntry::of_system() {
        services = services.with_menu_entry(entry);
    }
    if let Some(folder) = std::env::var_os("LOCALAPPDATA") {
        services = services.with_legacy_folder(folder);
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("EasyLabs")
        .with_app_id(PROGRAM_NAME)
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([480.0, 360.0]);
    // On a Mac the symbol belongs to the program and not to its window: an empty one here leaves it
    // as it is.
    let symbol = if cfg!(target_os = "macos") {
        Some(egui::IconData::default())
    } else {
        window_symbol()
    };
    if let Some(symbol) = symbol {
        viewport = viewport.with_icon(symbol);
    }
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    options.wgpu_options = window_graphics(options.wgpu_options, &GRAPHICS);
    GRAPHICS.connecting();
    eframe::run_native(
        "EasyLabs",
        options,
        Box::new(move |cc| {
            GRAPHICS.connected(&cc.egui_ctx);
            if let Some(drawing) = &cc.wgpu_render_state {
                GRAPHICS.watch(&drawing.device);
            }
            // What became of the settings of an earlier command line is said once, in the window. So
            // a start without a window leaves them to the next.
            if let Some(earlier) =
                easylabs_core::earlier_settings_folder_with(&|name| std::env::var_os(name))
            {
                let outcome = easylabs_core::take_over_settings(services.home.root(), &earlier);
                services = services.with_settings_take_over(outcome);
            }
            files.set_window(cc);
            mac::window_opened();
            #[cfg(feature = "local-releases-for-tests")]
            local_releases::by_itself(&cc.egui_ctx);
            let options = AppOptions {
                mac: cfg!(target_os = "macos"),
                ..AppOptions::default()
            };
            Ok(Box::new(App::with_areas(cc, services, areas, options)?))
        }),
    )
    .map_err(|error| LastMessage::of_window(&error))
}
