//! Everything the window reaches outside itself, behind interfaces that tests replace: the
//! core, file dialogs, an external editor, the clock, the EasyLabs folder, the source of
//! components, the network of the library and of the check for updates, the fonts and the
//! language of the computer.

use crate::{
    FontStore, GuiError, LicenceStore, NoFonts, NoLicenceFile, SelfUpdate, TimeZone, world_time,
};
use easylabs_components::{
    Download, Entry, FileSpec, FreeSpace, Source, SourceError,
    library::{
        HttpRequest, HttpResponse, HttpsSettings, HttpsTransport, SystemFreeSpace, Transport,
        TransportError,
    },
};
use easylabs_i18n::Language;
use easylabs_update::{ReleaseSource, UpdateError, Version};
use easylabs_workbench::{Clock, Core, EasyLabsHome, ExportInfo, SystemClock, Waker};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

/// The file dialogs of the computer.
///
/// Both methods may wait for the user and are only called from a background task, never
/// while a frame is drawn.
pub trait FileDialogs: Send + Sync {
    /// Lets the user choose a folder; `None` if they did not.
    fn pick_folder(&self, title: &str) -> Option<PathBuf>;

    /// Lets the user choose a file; `filters` are names with the file endings they allow.
    fn pick_file(&self, title: &str, filters: &[(&str, &[&str])]) -> Option<PathBuf>;

    /// As [`pick_file`](Self::pick_file), and a dialog that shows folders begins in `folder`, for
    /// a file that lies where nobody looks by themselves.
    fn pick_file_in(
        &self,
        title: &str,
        filters: &[(&str, &[&str])],
        _folder: &Path,
    ) -> Option<PathBuf> {
        self.pick_file(title, filters)
    }

    /// As [`pick_folder`](Self::pick_folder), but gives up with `None` once `cancelled`
    /// says so, so that a cancelled task does not wait for an answer nobody gives. Dialogs
    /// that cannot be withdrawn wait as [`pick_folder`](Self::pick_folder) does, and an
    /// answer that comes after the cancel is none.
    fn pick_folder_until(&self, title: &str, cancelled: &dyn Fn() -> bool) -> Option<PathBuf> {
        self.pick_folder(title).filter(|_| !cancelled())
    }

    /// The questions the window has to show itself, for dialogs drawn in the window
    /// ([`PromptFileDialogs`]); `None` for dialogs of the system.
    fn prompts(&self) -> Option<Arc<PromptQueue>> {
        None
    }

    /// How many dialogs did not open since the start, as far as that can be told. Whoever asked
    /// got `None`, as if the person had cancelled; the window says what happened. Never waits.
    fn not_opened(&self) -> u64 {
        0
    }
}

/// The endings of the files that may be opened in an editor: text and source files only,
/// never a program or a link.
pub const EDITABLE_ENDINGS: [&str; 7] = ["formula", "rhai", "rs", "toml", "json", "md", "txt"];

/// Opens a file of the project in a text editor, and is asked to open a web page or show a
/// folder.
pub trait ExternalOpener: Send + Sync {
    /// Opens `path`, a file inside the project folder `project` (relative to it, or
    /// absolute), in a text editor. Implementations check it with [`editable_file`] first.
    /// May take a moment; only called from a background task.
    fn open_in_editor(&self, project: &Path, path: &Path) -> Result<(), GuiError>;

    /// Opens the web page at `address` in the browser of the system. Implementations decide
    /// themselves which pages they open ([`crate::openable_page`]), whoever asks. May take a
    /// moment; only called from a background task.
    ///
    /// Refused unless an implementation provides it: handing an address to the program the
    /// system has for it can start another program.
    fn open_web_page(&self, address: &str) -> Result<(), GuiError> {
        Err(GuiError::PageNotOpened {
            address: address.to_owned(),
            reason: "this window has no way to open web pages".to_owned(),
        })
    }

    /// Shows the folder `folder` in the file manager of the system. Implementations decide
    /// themselves which folders they show ([`crate::openable_folder`]), whoever asks. May
    /// take a moment; only called from a background task.
    ///
    /// Refused unless an implementation provides it, for the same reason as
    /// [`ExternalOpener::open_web_page`].
    fn show_folder(&self, folder: &Path) -> Result<(), GuiError> {
        Err(GuiError::FolderNotShown {
            folder: folder.to_owned(),
            reason: "this window has no way to show folders".to_owned(),
        })
    }

    /// Hears that `export` was just written, so that [`show_folder`](Self::show_folder) may
    /// show its folder: the folder of the last export only, until the program ends. May take
    /// a moment; only called from the background task that made the export.
    fn export_made(&self, _export: &ExportInfo) {}
}

/// Checks that `folder` may be shown in the file manager and returns it as the file manager
/// gets it.
///
/// It must be a full path to a folder on a local disk (no network share, no device) that is
/// not a link or a junction, and it must not lead to a network share or a device. Anything
/// else is refused with `EL-GUI-013`; nothing is started for a refused folder.
pub fn shown_folder(folder: &Path) -> Result<PathBuf, GuiError> {
    let refused = |reason: &str| GuiError::FolderNotShown {
        folder: folder.to_owned(),
        reason: reason.to_owned(),
    };
    // Checked before anything touches the file system: looking at a share already
    // connects to it.
    if !folder.is_absolute() {
        return Err(refused("it is not a full path"));
    }
    if is_remote_or_device(folder) {
        return Err(refused("it is on a network share or names a device"));
    }
    let metadata = std::fs::symlink_metadata(folder)
        .map_err(|_| refused("the folder does not exist or cannot be reached"))?;
    if metadata.file_type().is_symlink() {
        return Err(refused("it is a link or a junction"));
    }
    if !metadata.is_dir() {
        return Err(refused("it is not a folder"));
    }
    let real = std::fs::canonicalize(folder)
        .map_err(|_| refused("the folder does not exist or cannot be reached"))?;
    if is_remote_or_device(&real) {
        return Err(refused("it leads to a network share or a device"));
    }
    Ok(without_verbatim_prefix(real))
}

/// Checks that `address` has the form of a page that may be opened in the browser: an
/// `https` address with a host, without a user name, hidden characters or spaces. Anything
/// else is refused with `EL-GUI-014`. Which of these pages the program opens is decided by
/// [`crate::openable_page`].
pub fn web_address(address: &str) -> Result<&str, GuiError> {
    use crate::areas::library::shown::Address;
    let parsed = Address::parse(address);
    if Address::may_open(address)
        && parsed.scheme == "https"
        && !parsed.has_user
        && !parsed.host_is_not_ascii()
    {
        Ok(address)
    } else {
        Err(GuiError::PageNotOpened {
            address: address.to_owned(),
            reason: "only https addresses with a host and without a user name, hidden \
                     characters or spaces are opened"
                .to_owned(),
        })
    }
}

/// The longest path inside a project that is opened in an editor, in bytes.
const MAX_EDITABLE_PATH_BYTES: usize = 4096;

/// How many links in a row a check follows above the project before it gives up.
const MAX_LINK_HOPS: usize = 16;

/// Checks that `path` may be opened in an editor and returns it as the editor gets it.
///
/// It must be a regular file inside the project folder `project`, on a local disk (no
/// network share, no device), with one of the [`EDITABLE_ENDINGS`]. The part inside the
/// project follows the path rules of the project files ([`easylabs_ir::resolve_in_project`]):
/// no drive, data stream (`evil.exe:notes.txt`), device name, short 8.3 name, `.` or `..`
/// part, and no link anywhere inside the project. An absolute path counts as inside when
/// its first parts are the project folder as the file system compares names (on Windows
/// and macOS in any case). Above the project, every link is looked at without following
/// it, and so is every link its target leads through: one that leads to a network share or
/// a device is refused before anything behind it is looked at. On Unix, a file that has
/// further names (hard links) is refused, so that the editor never changes a file outside
/// the project; on Windows the opener gives it a name of its own first
/// ([`separate_from_other_names`]). Anything else is refused with `EL-GUI-011`; nothing is
/// opened or started for a refused path.
pub fn editable_file(project: &Path, path: &Path) -> Result<PathBuf, GuiError> {
    let refused = |reason: &str| GuiError::OpenerRefused {
        path: path.to_owned(),
        reason: reason.to_owned(),
    };
    // Checked before anything touches the file system: looking at a share already
    // connects to it.
    if is_remote_or_device(project) || is_remote_or_device(path) {
        return Err(refused("it is on a network share or names a device"));
    }
    let relative = relative_text(project, path).map_err(refused)?;
    if !has_editable_ending(Path::new(&relative)) {
        return Err(refused(
            "only text and source files are opened in an editor",
        ));
    }
    // The way to the project, looked at without following links first.
    check_links(project, project, &look_without_following).map_err(refused)?;
    let file = easylabs_ir::resolve_in_project(project, &relative, MAX_EDITABLE_PATH_BYTES)
        .map_err(|error| {
            refused(match error {
                easylabs_ir::PathError::Link { .. } => {
                    "a link inside the project folder is not followed"
                }
                easylabs_ir::PathError::Outside { .. } => "it lies outside the project folder",
                easylabs_ir::PathError::Root { .. } => "the project folder cannot be found",
                easylabs_ir::PathError::Invalid { .. } => {
                    "it is not a plain path inside the project (a drive, a data stream, a \
                     device, a short name or a part that leaves the folder)"
                }
                _ => "the file does not exist or cannot be reached",
            })
        })?;
    if is_remote_or_device(&file) {
        return Err(refused("it leads to a network share or a device"));
    }
    let meta = std::fs::symlink_metadata(&file)
        .map_err(|_| refused("the file does not exist or cannot be reached"))?;
    if !meta.is_file() {
        return Err(refused("it is not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if meta.nlink() > 1 {
            return Err(refused(
                "the file has further names, which an editor would change as well",
            ));
        }
    }
    Ok(without_verbatim_prefix(file))
}

/// `path` as a path inside `project`, written with `/`: a relative path as it is, an
/// absolute one without its first parts, which have to be the project folder as the file
/// system compares names. Only plain names are taken; anything else (a drive, a root, a `.`
/// or `..` part, a name that is not text) is refused.
pub(crate) fn relative_text(project: &Path, path: &Path) -> Result<String, &'static str> {
    use std::path::Component;
    let rest: Vec<Component<'_>> = if path.is_absolute() {
        let mut theirs = path.components();
        for ours in project.components() {
            match theirs.next() {
                Some(part) if same_name(part.as_os_str(), ours.as_os_str()) => {}
                _ => return Err("it lies outside the project folder"),
            }
        }
        theirs.collect()
    } else {
        path.components().collect()
    };
    let mut parts = Vec::new();
    for part in rest {
        match part {
            Component::Normal(name) => match name.to_str() {
                Some(name) => parts.push(name),
                None => return Err("its name is not text"),
            },
            Component::CurDir => {}
            Component::ParentDir => return Err("it leaves the project folder"),
            Component::Prefix(_) | Component::RootDir => {
                return Err("it names a drive or a root, not a file inside the project");
            }
        }
    }
    if parts.is_empty() {
        return Err("it names no file");
    }
    Ok(parts.join("/"))
}

/// Whether two names of the same place are one name for the file system: on Windows and
/// macOS whatever their case (compared as [`easylabs_ir::file_name_key`] does), elsewhere
/// exactly.
fn same_name(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        match (a.to_str(), b.to_str()) {
            (Some(a), Some(b)) => easylabs_ir::file_name_key(a) == easylabs_ir::file_name_key(b),
            _ => a == b,
        }
    } else {
        a == b
    }
}

/// Whether `part` lies in `project` (or is it), as the file system compares names.
fn lies_in(part: &Path, project: &Path) -> bool {
    let mut theirs = part.components();
    project.components().all(|ours| {
        theirs
            .next()
            .is_some_and(|part| same_name(part.as_os_str(), ours.as_os_str()))
    })
}

/// What a look at one path found, without following a link.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Looked {
    /// Nothing is there (or it cannot be looked at).
    Missing,
    /// A file or a folder.
    Plain,
    /// A link (on Windows also a junction) with the target it names.
    Link(PathBuf),
}

fn look_without_following(path: &Path) -> Looked {
    match std::fs::symlink_metadata(path) {
        Err(_) => Looked::Missing,
        Ok(meta) if meta.file_type().is_symlink() => {
            Looked::Link(std::fs::read_link(path).unwrap_or_default())
        }
        Ok(_) => Looked::Plain,
    }
}

/// Walks `joined` from its first part to its end with `look`, which never follows a link.
/// Refuses a link inside `project`, and a link anywhere whose target is a network share or
/// a device, before the part behind it is looked at. Where a link outside the project
/// leads is walked the same way, so that a chain of links never reaches a share either.
fn check_links(
    project: &Path,
    joined: &Path,
    look: &dyn Fn(&Path) -> Looked,
) -> Result<(), &'static str> {
    walk_links(project, joined, look, 0)
}

fn walk_links(
    project: &Path,
    joined: &Path,
    look: &dyn Fn(&Path) -> Looked,
    hops: usize,
) -> Result<(), &'static str> {
    let mut parts: Vec<&Path> = joined.ancestors().collect();
    parts.reverse();
    for part in parts {
        // The bare start of a path ("C:\", "/") is no link.
        if part.parent().is_none() {
            continue;
        }
        match look(part) {
            Looked::Missing => return Err("the file does not exist or cannot be reached"),
            Looked::Plain => {}
            Looked::Link(target) => {
                if is_remote_or_device(&target) || target.as_os_str().is_empty() {
                    return Err("a link on the way leads to a network share or a device");
                }
                if lies_in(part, project) && !lies_in(project, part) {
                    return Err("a link inside the project folder is not followed");
                }
                if hops >= MAX_LINK_HOPS {
                    return Err("too many links lead from one to the next");
                }
                // A relative target counts from the folder the link lies in.
                let target = match part.parent() {
                    Some(parent) => parent.join(&target),
                    None => target,
                };
                walk_links(project, &target, look, hops + 1)?;
            }
        }
    }
    Ok(())
}

/// Gives `file` a name of its own: when it has further names (hard links), the editor would
/// change the file behind all of them. Its content is written again through the shared write
/// path of `easylabs-ir` ([`easylabs_ir::write_atomic_from`] with `overwrite`): into a new
/// temporary file next to it, flushed, which then takes the place of `file`; the other names
/// keep the old file. The time of the last change and the permissions stay. A file nobody
/// may write is left as it is: the editor cannot change it through any name. On failure the
/// write removes its temporary file and `file` is as it was. Done by the opener on Windows
/// before the editor starts, where the number of names cannot be read.
pub fn separate_from_other_names(file: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(file)?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "it is not a regular file",
        ));
    }
    if meta.permissions().readonly() {
        return Ok(());
    }
    let mut source = std::fs::File::open(file)?;
    easylabs_ir::write_atomic_from(
        file,
        &mut source,
        easylabs_ir::WriteOptions { overwrite: true },
        &easylabs_ir::WriteLimits::new(u64::MAX),
    )
    .map_err(|error| std::io::Error::new(error_kind(&error), error.to_string()))?;
    drop(source);
    // Only the file that now has the name is touched, and nothing is created.
    std::fs::File::options()
        .write(true)
        .open(file)?
        .set_modified(meta.modified()?)?;
    std::fs::set_permissions(file, meta.permissions())
}

/// The kind of error the operating system reported for `error`, if it did.
fn error_kind(error: &easylabs_ir::WriteError) -> std::io::ErrorKind {
    match error {
        easylabs_ir::WriteError::Io { kind, .. } => *kind,
        _ => std::io::ErrorKind::Other,
    }
}

fn has_editable_ending(path: &Path) -> bool {
    path.extension()
        .and_then(|ending| ending.to_str())
        .is_some_and(|ending| {
            EDITABLE_ENDINGS
                .iter()
                .any(|allowed| ending.eq_ignore_ascii_case(allowed))
        })
}

/// Whether `path` names a network share, a device or another place that is not a folder
/// on a local disk.
#[cfg(windows)]
pub(crate) fn is_remote_or_device(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => false,
    }
}

#[cfg(not(windows))]
pub(crate) fn is_remote_or_device(_path: &Path) -> bool {
    false
}

/// `\\?\C:\folder\file` as `C:\folder\file`, which every editor understands.
#[cfg(windows)]
pub(crate) fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    use std::path::{Component, Prefix};
    let verbatim_disk = matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_))
    );
    match path.to_str() {
        Some(text) if verbatim_disk => text
            .strip_prefix(r"\\?\")
            .map_or_else(|| path.clone(), PathBuf::from),
        _ => path,
    }
}

#[cfg(not(windows))]
pub(crate) fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    path
}

/// The opener of the program.
///
/// Files open in the text editor of the system: Notepad from the system folder of Windows,
/// `open -t` on macOS, a known text editor from `/usr/bin` elsewhere; never a program found
/// through `PATH` or the working folder. Web pages open in the browser only if the program
/// itself names them ([`crate::openable_pages`]), and only folders of loaded entries of the
/// library ([`crate::openable_folder`]) and the folder of the last export
/// ([`crate::openable_export`]) are shown; see the module `show` for the way.
#[derive(Debug, Clone)]
pub struct SystemOpener {
    /// The EasyLabs folder, in which the folders lie that may be shown.
    home: EasyLabsHome,
    /// The folder the last export of this session made, with every link resolved.
    export: Arc<Mutex<Option<PathBuf>>>,
}

impl SystemOpener {
    /// The opener for the EasyLabs folder `home`.
    pub fn new(home: EasyLabsHome) -> Self {
        Self {
            home,
            export: Arc::default(),
        }
    }

    fn noted_export(&self) -> std::sync::MutexGuard<'_, Option<PathBuf>> {
        self.export.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ExternalOpener for SystemOpener {
    fn open_web_page(&self, address: &str) -> Result<(), GuiError> {
        crate::show::open_page_with(address, crate::show::start_page)
    }

    fn show_folder(&self, folder: &Path) -> Result<(), GuiError> {
        let export = self.noted_export().clone();
        crate::show::show_folder_with(
            &self.home,
            export.as_deref(),
            folder,
            crate::show::start_folder,
        )
    }

    fn export_made(&self, export: &ExportInfo) {
        *self.noted_export() = std::fs::canonicalize(&export.folder)
            .ok()
            .map(without_verbatim_prefix);
    }

    fn open_in_editor(&self, project: &Path, path: &Path) -> Result<(), GuiError> {
        let file = editable_file(project, path)?;
        let failed = |reason: String| GuiError::OpenerFailed {
            path: file.clone(),
            reason,
        };
        // Windows cannot say how many names a file has (without code the workspace does not
        // allow): the file gets a name of its own, so that the editor changes nothing else.
        #[cfg(windows)]
        separate_from_other_names(&file).map_err(|error| failed(error.to_string()))?;
        let command = editor_command(&file).map_err(failed)?;
        start_and_wait(command).map_err(failed)
    }
}

/// Starts `command` and waits for it in a thread of its own, so that the ended program
/// leaves nothing behind.
pub(crate) fn start_and_wait(mut command: std::process::Command) -> Result<(), String> {
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    std::thread::Builder::new()
        .name("easylabs-opener-wait".to_owned())
        .spawn(move || {
            let _ = child.wait();
        })
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// A program in the system folder of Windows (`%SystemRoot%\System32`).
#[cfg(windows)]
pub(crate) fn system_program(name: &str) -> Option<PathBuf> {
    Some(windows_folder()?.join("System32").join(name))
}

/// The folder of Windows (`%SystemRoot%`), if it is a full path on a local disk.
#[cfg(windows)]
fn windows_folder() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("SystemRoot")?);
    if !root.is_absolute() || is_remote_or_device(&root) {
        return None;
    }
    Some(root)
}

#[cfg(windows)]
fn editor_command(file: &Path) -> Result<std::process::Command, String> {
    let notepad = system_program("notepad.exe")
        .ok_or_else(|| "the system folder of Windows is not known".to_owned())?;
    let mut command = std::process::Command::new(notepad);
    command.arg(file);
    Ok(command)
}

#[cfg(target_os = "macos")]
fn editor_command(file: &Path) -> Result<std::process::Command, String> {
    let mut command = std::process::Command::new("/usr/bin/open");
    command.arg("-t").arg(file);
    Ok(command)
}

/// Text editors looked for in the system folder, the first found is used. `xdg-open` is not
/// among them: it hands the choice of the program to the settings of the desktop, which may
/// name something other than a text editor.
#[cfg(all(not(windows), not(target_os = "macos")))]
const TEXT_EDITORS: [&str; 9] = [
    "/usr/bin/gnome-text-editor",
    "/usr/bin/gedit",
    "/usr/bin/kate",
    "/usr/bin/kwrite",
    "/usr/bin/xed",
    "/usr/bin/pluma",
    "/usr/bin/mousepad",
    "/usr/bin/featherpad",
    "/usr/bin/leafpad",
];

#[cfg(all(not(windows), not(target_os = "macos")))]
fn editor_command(file: &Path) -> Result<std::process::Command, String> {
    let program = TEXT_EDITORS
        .into_iter()
        .map(Path::new)
        .find(|program| program.is_file())
        .ok_or_else(|| "no text editor was found in /usr/bin".to_owned())?;
    let mut command = std::process::Command::new(program);
    command.arg(file);
    Ok(command)
}

/// A source of components that has nothing: there is no place of publication yet,
/// and the window opens no connection by itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoNetwork;

impl Source for NoNetwork {
    fn open_catalog(&self) -> Result<Download, SourceError> {
        Err(SourceError::NotFound {
            what: "a catalog: no source of components is set".to_owned(),
        })
    }

    fn open_file(&self, entry: &Entry, file: &FileSpec) -> Result<Download, SourceError> {
        Err(SourceError::NotFound {
            what: format!(
                "{} of {}: no source of components is set",
                file.path, entry.id
            ),
        })
    }
}

/// A transport that sends nothing: every request fails at once. The window starts with
/// it, so that nothing reaches the network unless the program sets a real transport.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTransport;

impl Transport for NoTransport {
    fn get(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Err(TransportError {
            detail: "this window has no connection to the network".to_owned(),
        })
    }
}

/// What the library of models and datasets reaches outside the window: the network, only
/// after a click, and the free space of the disk.
#[derive(Clone)]
pub struct LibraryNetwork {
    /// Sends the requests of a load or of a check of the source.
    pub transport: Arc<dyn Transport>,
    /// Tells how much room is left on a disk.
    pub space: Arc<dyn FreeSpace>,
}

impl LibraryNetwork {
    /// No network, and the free space as the operating system tells it.
    pub fn offline() -> Self {
        Self {
            transport: Arc::new(NoTransport),
            space: Arc::new(SystemFreeSpace),
        }
    }

    /// HTTPS with the certificates of the system, and the free space as the operating
    /// system tells it. Nothing is sent until the person loads an entry or asks its source.
    pub fn internet() -> Self {
        let settings = HttpsSettings {
            connect_timeout: Duration::from_secs(20),
            answer_timeout: Duration::from_secs(60),
            stall_timeout: Duration::from_secs(60),
            // The largest entry the library accepts; its own bounds are checked as well.
            max_body_bytes: 8 * 1024 * 1024 * 1024,
        };
        Self {
            transport: Arc::new(HttpsTransport::new(settings)),
            space: Arc::new(SystemFreeSpace),
        }
    }
}

impl std::fmt::Debug for LibraryNetwork {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LibraryNetwork")
            .finish_non_exhaustive()
    }
}

/// What the check for a newer version of EasyLabs reaches outside the window: the list of
/// releases, only after a click or at start when the person switched that on.
#[derive(Clone)]
pub struct UpdateNetwork {
    /// Sends the one request of a check (and the redirects it follows on the same host).
    pub transport: Arc<dyn Transport>,
    /// Where the list of releases is; [`UpdateError::NotSetUp`] while the address of the
    /// program is still its placeholder, and then nothing is sent.
    pub source: Result<ReleaseSource, UpdateError>,
}

impl UpdateNetwork {
    /// No network; the list of releases of the program.
    pub fn offline() -> Self {
        Self {
            transport: Arc::new(NoTransport),
            source: ReleaseSource::project(),
        }
    }

    /// HTTPS with the certificates of the system and the bounds of a check; the list of
    /// releases of the program. Nothing is sent until the person asks, or the start does
    /// because the person switched that on.
    pub fn internet() -> Self {
        Self {
            transport: Arc::new(easylabs_update::https_transport()),
            source: ReleaseSource::project(),
        }
    }
}

impl std::fmt::Debug for UpdateNetwork {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UpdateNetwork")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

/// A question for a path that the window shows, waiting for the user's answer.
#[derive(Debug)]
pub struct PathPrompt {
    /// What the path is for, already in the language of the window.
    pub title: String,
    /// Whether a folder is asked for (else a file).
    pub folder: bool,
    answer: mpsc::Sender<Option<PathBuf>>,
    withdrawn: Arc<AtomicBool>,
}

impl PathPrompt {
    /// Whether the task that asked gave up waiting (it was cancelled); the window then
    /// takes the question away.
    pub fn is_withdrawn(&self) -> bool {
        self.withdrawn.load(Ordering::SeqCst)
    }

    /// Gives the answer to the waiting task; `None` means the user cancelled.
    pub fn answer(self, path: Option<PathBuf>) {
        // The task may have gone; then nobody waits for the answer.
        let _ = self.answer.send(path);
    }
}

/// How often a task waiting for a path looks whether it was cancelled.
const CANCEL_LOOK_INTERVAL: Duration = Duration::from_millis(50);

/// The questions for paths that wait for the window.
#[derive(Default)]
pub struct PromptQueue {
    pending: Mutex<VecDeque<PathPrompt>>,
    waker: Mutex<Option<Waker>>,
}

impl std::fmt::Debug for PromptQueue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PromptQueue")
            .field("pending", &lock(&self.pending).len())
            .finish_non_exhaustive()
    }
}

impl PromptQueue {
    /// Asks the window for a path and waits for the answer. Called from a background task.
    pub fn ask(&self, title: &str, folder: bool) -> Option<PathBuf> {
        self.ask_until(title, folder, &|| false)
    }

    /// As [`ask`](Self::ask), but gives up with `None` once `cancelled` says so: the
    /// question leaves the queue, or the window takes it away if it shows it already.
    pub fn ask_until(
        &self,
        title: &str,
        folder: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<PathBuf> {
        let (answer, wait) = mpsc::channel();
        let withdrawn = Arc::new(AtomicBool::new(false));
        {
            // The queue stays locked until the window is woken: a question the window has
            // taken never has its wake still to come.
            let mut pending = lock(&self.pending);
            pending.push_back(PathPrompt {
                title: title.to_owned(),
                folder,
                answer,
                withdrawn: Arc::clone(&withdrawn),
            });
            self.wake();
        }
        loop {
            match wait.recv_timeout(CANCEL_LOOK_INTERVAL) {
                Ok(path) => return path,
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(mpsc::RecvTimeoutError::Timeout) if cancelled() => {
                    withdrawn.store(true, Ordering::SeqCst);
                    let mut pending = lock(&self.pending);
                    pending.retain(|prompt| !Arc::ptr_eq(&prompt.withdrawn, &withdrawn));
                    // Woken under the lock as above.
                    self.wake();
                    return None;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn wake(&self) {
        if let Some(waker) = lock(&self.waker).as_ref() {
            waker();
        }
    }

    /// The oldest question, taken out of the queue. Never waits.
    pub fn take(&self) -> Option<PathPrompt> {
        lock(&self.pending).pop_front()
    }

    /// How the window is woken when a question arrives.
    pub fn set_waker(&self, waker: Waker) {
        *lock(&self.waker) = Some(waker);
    }
}

/// File dialogs drawn in the window: a field for the path. The program asks with them where it
/// does not show the dialogs of the system ([`crate::SystemFileDialogs`]).
#[derive(Debug, Clone, Default)]
pub struct PromptFileDialogs {
    queue: Arc<PromptQueue>,
}

impl FileDialogs for PromptFileDialogs {
    fn pick_folder(&self, title: &str) -> Option<PathBuf> {
        self.queue.ask(title, true)
    }

    fn pick_file(&self, title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        self.queue.ask(title, false)
    }

    fn pick_folder_until(&self, title: &str, cancelled: &dyn Fn() -> bool) -> Option<PathBuf> {
        self.queue.ask_until(title, true, cancelled)
    }

    fn prompts(&self) -> Option<Arc<PromptQueue>> {
        Some(Arc::clone(&self.queue))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Everything the window reaches outside itself.
#[derive(Clone)]
pub struct Services {
    /// The version of EasyLabs the window names and compares with the newest release: that of
    /// the program. A comparison picture states another one, so that it outlives a release.
    pub version: Version,
    /// The gateway to the core. Only called from background tasks.
    pub core: Arc<dyn Core>,
    /// File dialogs.
    pub files: Arc<dyn FileDialogs>,
    /// Opens a file in an external editor.
    pub opener: Arc<dyn ExternalOpener>,
    /// The clock.
    pub clock: Arc<dyn Clock>,
    /// The EasyLabs folder: settings and components.
    pub home: EasyLabsHome,
    /// Where components come from. The window frame never calls it; only the area
    /// "Components" does, after a click.
    pub components: Arc<dyn Source + Send + Sync>,
    /// Whether a place to load newer lists of components from is set. Until there is
    /// one, the area does not offer to load them.
    pub components_published: bool,
    /// The network and the disk of the library of models and datasets. The window frame
    /// never calls it; only the area Library does, after a click.
    pub library: LibraryNetwork,
    /// The network of the check for a newer version of EasyLabs. The window asks it only
    /// after a click, or once at start when the person switched that on.
    pub updates: UpdateNetwork,
    /// What EasyLabs needs to put a newer version in its own place; `None` on a system where
    /// it cannot.
    pub self_update: Option<Arc<SelfUpdate>>,
    /// The fonts the window draws with.
    pub fonts: Arc<dyn FontStore>,
    /// The licence file of the work of others, shown in "About EasyLabs".
    pub licences: Arc<dyn LicenceStore>,
    /// The language of the computer, as far as EasyLabs speaks it; the first start
    /// proposes it.
    pub system_language: Language,
    /// The folder in which the earlier application had its own (`%LOCALAPPDATA%`), if it should
    /// be looked at: the first start takes the settings there over, and Start shows the way to
    /// take over a project of that application only where it was.
    pub legacy_folder: Option<PathBuf>,
    /// What became of the decisions an earlier command line kept elsewhere, if they were
    /// looked at; the window tells the user once.
    pub settings_take_over: Option<easylabs_core::TakeOver>,
    /// The entry of this program in the menu of the desktop, where the person can have
    /// EasyLabs make one: on Linux.
    pub menu_entry: Option<crate::MenuEntry>,
    /// The folder new projects go to while the settings name no other one.
    pub projects: PathBuf,
    /// The folder the first start proposes to somebody who chooses German, in place of
    /// `projects`; `None` where the language does not decide.
    pub projects_in_german: Option<PathBuf>,
    /// The zone times are shown in: world time unless the program names that of the computer.
    pub time_zone: TimeZone,
}

impl Services {
    /// `core` and `home`, with file dialogs in the window, the system's opener and clock,
    /// no source of components, no network for the library or the check for updates, the
    /// built-in fonts, no licence file, English, no earlier application and no entry in a menu.
    /// New projects go to `projects` in `home`.
    pub fn new(core: Arc<dyn Core>, home: EasyLabsHome) -> Self {
        Self {
            projects: home.root().join("projects"),
            projects_in_german: None,
            version: Version::current(),
            core,
            files: Arc::new(PromptFileDialogs::default()),
            opener: Arc::new(SystemOpener::new(home.clone())),
            clock: Arc::new(SystemClock::new()),
            home,
            components: Arc::new(NoNetwork),
            components_published: false,
            library: LibraryNetwork::offline(),
            updates: UpdateNetwork::offline(),
            self_update: None,
            fonts: Arc::new(NoFonts),
            licences: Arc::new(NoLicenceFile),
            system_language: Language::En,
            legacy_folder: None,
            settings_take_over: None,
            menu_entry: None,
            time_zone: world_time,
        }
    }

    /// The same, showing times in `zone` instead of world time.
    #[must_use]
    pub fn with_time_zone(mut self, zone: TimeZone) -> Self {
        self.time_zone = zone;
        self
    }

    /// The same naming another version of EasyLabs.
    #[must_use]
    pub fn with_version(mut self, version: Version) -> Self {
        self.version = version;
        self
    }

    /// The same with other file dialogs.
    #[must_use]
    pub fn with_files(mut self, files: Arc<dyn FileDialogs>) -> Self {
        self.files = files;
        self
    }

    /// The same with another opener.
    #[must_use]
    pub fn with_opener(mut self, opener: Arc<dyn ExternalOpener>) -> Self {
        self.opener = opener;
        self
    }

    /// The same with another clock.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The same with another source of components.
    #[must_use]
    pub fn with_components(mut self, components: Arc<dyn Source + Send + Sync>) -> Self {
        self.components = components;
        self.components_published = true;
        self
    }

    /// The same with another network and disk for the library of models and datasets.
    #[must_use]
    pub fn with_library_network(mut self, library: LibraryNetwork) -> Self {
        self.library = library;
        self
    }

    /// The same with another network for the check for updates.
    #[must_use]
    pub fn with_update_network(mut self, updates: UpdateNetwork) -> Self {
        self.updates = updates;
        self
    }

    /// The same with what EasyLabs needs to put a newer version in its own place.
    #[must_use]
    pub fn with_self_update(mut self, update: Arc<SelfUpdate>) -> Self {
        self.self_update = Some(update);
        self
    }

    /// The same with other fonts.
    #[must_use]
    pub fn with_fonts(mut self, fonts: Arc<dyn FontStore>) -> Self {
        self.fonts = fonts;
        self
    }

    /// The same with another licence file.
    #[must_use]
    pub fn with_licences(mut self, licences: Arc<dyn LicenceStore>) -> Self {
        self.licences = licences;
        self
    }

    /// The same with the language of the computer.
    #[must_use]
    pub fn with_system_language(mut self, language: Language) -> Self {
        self.system_language = language;
        self
    }

    /// The same, looking for the folder of the earlier application in `folder`.
    #[must_use]
    pub fn with_legacy_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.legacy_folder = Some(folder.into());
        self
    }

    /// The same, with new projects going to `folder`.
    #[must_use]
    pub fn with_projects_folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.projects = folder.into();
        self.projects_in_german = None;
        self
    }

    /// The same, with new projects going to `standard` until the person sets another folder.
    #[must_use]
    pub fn with_standard_projects(mut self, standard: crate::StandardProjects) -> Self {
        self.projects = standard.folder;
        self.projects_in_german = standard.german;
        self
    }

    /// The folder new projects go to for somebody who chose `language` and no folder.
    pub fn projects_for(&self, language: Language) -> &Path {
        match (&self.projects_in_german, language) {
            (Some(german), Language::De) => german,
            _ => &self.projects,
        }
    }

    /// The same, telling the user what became of the decisions of an earlier command line.
    #[must_use]
    pub fn with_settings_take_over(mut self, outcome: easylabs_core::TakeOver) -> Self {
        self.settings_take_over = Some(outcome);
        self
    }

    /// The same, offering to make `entry` in the menu of the desktop.
    #[must_use]
    pub fn with_menu_entry(mut self, entry: crate::MenuEntry) -> Self {
        self.menu_entry = Some(entry);
        self
    }
}

impl std::fmt::Debug for Services {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Services")
            .field("home", &self.home)
            .field("system_language", &self.system_language)
            .field("legacy_folder", &self.legacy_folder)
            .field("projects", &self.projects)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{Looked, check_links};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    /// A file system made of `links` (path → target); every other path is a plain file or
    /// folder. Records every path looked at.
    fn walk(
        project: &str,
        path: &str,
        links: &[(&str, &str)],
    ) -> (Result<(), &'static str>, Vec<PathBuf>) {
        let links: BTreeMap<PathBuf, PathBuf> = links
            .iter()
            .map(|(link, target)| (PathBuf::from(link), PathBuf::from(target)))
            .collect();
        let seen = RefCell::new(Vec::new());
        let look = |part: &Path| {
            seen.borrow_mut().push(part.to_owned());
            match links.get(part) {
                Some(target) => Looked::Link(target.clone()),
                None => Looked::Plain,
            }
        };
        let project = Path::new(project);
        let result = check_links(project, &project.join(path), &look);
        (result, seen.into_inner())
    }

    fn root() -> &'static str {
        if cfg!(windows) {
            r"C:\work\project"
        } else {
            "/work/project"
        }
    }

    fn inside(name: &str) -> String {
        Path::new(root()).join(name).to_string_lossy().into_owned()
    }

    #[test]
    fn a_link_inside_the_project_is_refused_before_anything_behind_it_is_looked_at() {
        let link = inside("blocks");
        let elsewhere = if cfg!(windows) {
            r"D:\elsewhere"
        } else {
            "/elsewhere"
        };
        let (result, seen) = walk(root(), "blocks/mixer.formula", &[(&link, elsewhere)]);
        assert_eq!(
            result,
            Err("a link inside the project folder is not followed")
        );
        assert_eq!(seen.last().map(PathBuf::as_path), Some(Path::new(&link)));
    }

    #[test]
    fn a_link_to_another_place_inside_the_project_is_refused_too() {
        let link = inside("alias.txt");
        let target = inside("notes.txt");
        let (result, _) = walk(root(), "alias.txt", &[(&link, &target)]);
        assert!(result.is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_link_anywhere_that_leads_to_a_share_or_a_device_is_refused_unfollowed() {
        for target in [
            r"\\server.invalid\share",
            r"\\?\UNC\server.invalid\share",
            r"\\.\pipe\x",
        ] {
            // Above the project: the folder the project lies in is a link to a share.
            let (result, seen) = walk(r"C:\work\project", "notes.txt", &[(r"C:\work", target)]);
            assert_eq!(
                result,
                Err("a link on the way leads to a network share or a device"),
                "{target}"
            );
            assert_eq!(
                seen,
                [PathBuf::from(r"C:\work")],
                "nothing behind it is looked at"
            );
        }
    }

    #[test]
    fn a_link_above_the_project_to_a_local_folder_is_followed() {
        let above = if cfg!(windows) { r"C:\work" } else { "/work" };
        let target = if cfg!(windows) { r"D:\real" } else { "/real" };
        let (result, seen) = walk(root(), "notes.txt", &[(above, target)]);
        assert_eq!(result, Ok(()));
        assert_eq!(
            seen.last().map(PathBuf::as_path),
            Some(Path::new(&inside("notes.txt")))
        );
    }

    #[test]
    fn a_link_whose_target_cannot_be_read_is_refused() {
        let link = if cfg!(windows) { r"C:\work" } else { "/work" };
        let (result, _) = walk(root(), "notes.txt", &[(link, "")]);
        assert!(result.is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_chain_of_links_above_the_project_never_reaches_a_share() {
        let (result, seen) = walk(
            r"C:\work\project",
            "notes.txt",
            &[
                (r"C:\work", r"D:\middle"),
                (r"D:\middle", r"\\server.invalid\share"),
            ],
        );
        assert_eq!(
            result,
            Err("a link on the way leads to a network share or a device")
        );
        assert_eq!(
            seen,
            [PathBuf::from(r"C:\work"), PathBuf::from(r"D:\middle")],
            "nothing behind the share is looked at"
        );
    }

    #[test]
    fn a_ring_of_links_ends() {
        let a = if cfg!(windows) { r"C:\a" } else { "/a" };
        let b = if cfg!(windows) { r"C:\b" } else { "/b" };
        let project = if cfg!(windows) {
            r"C:\a\project"
        } else {
            "/a/project"
        };
        let (result, _) = walk(project, "notes.txt", &[(a, b), (b, a)]);
        assert!(result.is_err());
    }

    #[cfg(windows)]
    #[test]
    fn a_link_inside_the_project_is_found_whatever_the_case_of_the_path() {
        let (result, _) = walk(
            r"C:\Work\Project",
            r"c:\work\project\j\a.txt",
            &[(r"c:\work\project\j", r"C:\Work\Project\sub")],
        );
        assert_eq!(
            result,
            Err("a link inside the project folder is not followed")
        );
    }

    #[cfg(windows)]
    #[test]
    fn an_absolute_path_is_made_relative_as_windows_compares_names() {
        let project = Path::new(r"C:\Work\Project");
        assert_eq!(
            super::relative_text(project, Path::new(r"c:\WORK\project\blocks\a.formula")),
            Ok("blocks/a.formula".to_owned())
        );
        assert!(super::relative_text(project, Path::new(r"C:\Work\Other\a.txt")).is_err());
        assert!(super::relative_text(project, Path::new(r"blocks\..\..\a.txt")).is_err());
        assert!(super::relative_text(project, Path::new(r"\a.txt")).is_err());
    }
}
