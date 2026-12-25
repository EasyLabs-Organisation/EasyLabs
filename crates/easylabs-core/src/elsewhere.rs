//! Runs whose segments are computed on another machine.
//!
//! The core treats another machine as one more place for its worker. It prepares a run as
//! always, and the machine ([`Elsewhere`]) gets the files a segment needs, computes it and
//! reports the events. They go the same way as those of a worker on this computer: the core
//! checks each against the rules of a run, checks every file and names it, and is the only
//! writer of the log and the manifest. How a machine is reached is not the business of the
//! core.
//!
//! A run on another machine goes on when the connection breaks, when EasyLabs is closed and when
//! this computer fails, for example because its disk is full. What the core has to know to find
//! it again is in the file `remote.json` of the run folder: the name the user gave the machine,
//! the random identifier of the connection the run was sent over, the folder of the segment
//! there, and what may still be there ([`Left`]); never an address, an account or the path of a
//! key. As long as the run may still compute there, or files of it may lie there that are missing
//! here, it is not continued anywhere else: somebody connects to it first, or gives it up there.
//! The file is a note, not a proof: like everything in a project folder it may have been written
//! by anyone, so nothing connects to a machine because of it, only because the user asks for it.
//!
//! Only a run without this file was never on a machine. One whose note is there and cannot be
//! read, because it is damaged, held by another program or of another version, may be on a
//! machine nobody can name: it is not continued before the note can be read again or somebody
//! gives the run up.
//!
//! A machine can be given another address, port, account or folder under the same name. What is
//! found there then says nothing about the run, so a connection with another identifier than the
//! one in the note is refused before anything is asked of it. It can still be the same machine,
//! which only the user knows. Who says so has the folder of the run looked for before anything
//! else ([`Elsewhere::find`]): if it is there, the note gets the new identifier; if not, nothing
//! changes, here or there.

use crate::{
    CoreError, Failure, Project,
    protocol::{TrainJob, WorkerMessage, encode_line},
    run_folder::{STAGING_FOLDER, run_folder},
    text::shown,
    worker_process::Input,
};
use easylabs_ir::{
    DatasetManifest, EngineInfo, Event, Hardware, JsonFile, Limits, RetryLimits, RunManifest,
    SCHEMA_VERSION, WriteError, WriteOptions, check_file_identifier, look_patiently, migrate,
    read_in_project, rename_file, resolve_in_project, stated_version, write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc::SyncSender},
};

/// The note about the machine in the folder of a run.
pub(crate) const NOTE_FILE: &str = "remote.json";
/// The folder of a run for what goes to a machine and comes from it beside the files of the
/// run: the orders, and the copies of the event files.
pub(crate) const EXCHANGE_FOLDER: &str = "remote";
/// How the name of the folder of a segment on a machine begins.
const PLACE_PREFIX: &str = "easylabs-";
/// The longest name of a machine, and the longest identifier of a connection, a note may hold,
/// in bytes.
const MAX_NAME_BYTES: usize = 256;

/// Why something about a run on another machine did not work.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AwayError {
    /// The run may still compute on the machine, so nothing else computes it.
    #[error(
        "the run \"{run}\" may still compute on \"{machine}\"; connect to it there before it is \
         continued"
    )]
    StillThere {
        /// The name of the run.
        run: String,
        /// The name of the machine.
        machine: String,
    },
    /// The connection to the machine is gone; the run may go on there.
    #[error(
        "there is no connection to the run on \"{machine}\", which may still compute there: \
         {reason}"
    )]
    GoesOn {
        /// The name of the machine.
        machine: String,
        /// What happened to the connection.
        reason: String,
    },
    /// The run ended on the machine without a last word.
    #[error("the run ended on \"{machine}\" without saying how")]
    Gone {
        /// The name of the machine.
        machine: String,
    },
    /// Nothing of the run is on another machine.
    #[error("nothing of the run \"{run}\" is on another machine")]
    NotAway {
        /// The name of the run.
        run: String,
    },
    /// The run is on a machine of another name than the one given.
    #[error("the run \"{run}\" is on \"{machine}\", not on the machine that was asked")]
    OtherMachine {
        /// The name of the run.
        run: String,
        /// The name of the machine the run is on.
        machine: String,
    },
    /// The machine has another address, account or folder now than when the run was sent there.
    #[error(
        "the run \"{run}\" was sent to \"{machine}\" over another connection than the one that is \
         entered now; enter the old connection again, or say that it is the same machine, or give \
         the run up there"
    )]
    OtherConnection {
        /// The name of the run.
        run: String,
        /// The name of the machine.
        machine: String,
    },
    /// The machine does not report the last event the log holds: what comes after it is not
    /// known.
    #[error(
        "\"{machine}\" does not report the last event the log of the run \"{run}\" holds, so \
         nothing it reported was taken; nothing was removed, here or there"
    )]
    EventsUnknown {
        /// The name of the run.
        run: String,
        /// The name of the machine.
        machine: String,
    },
    /// Files of the last segment may lie on a machine, also ones that are missing here. If the
    /// run went on, here or on a machine, they could not be added to it any more.
    #[error(
        "files of the run \"{run}\" may still lie on \"{machine}\"; connect to the run, which \
         fetches and removes them, or give it up there before it goes on"
    )]
    FilesThere {
        /// The name of the run.
        run: String,
        /// The name of the machine.
        machine: String,
    },
    /// What would be sent, or the way it would take, is not what the user was shown.
    #[error(
        "what would go to \"{machine}\", or the connection to it, is not what was shown before \
         the start; nothing was sent"
    )]
    NotAsShown {
        /// The name of the machine.
        machine: String,
    },
    /// The note about the machine of the run is there and cannot be read, so nobody knows
    /// whether the run still computes there.
    #[error(
        "the note about the machine of the run \"{run}\" cannot be read, so the run may still \
         compute there; make the file remote.json in the folder of the run readable again, or \
         give the run up: {reason}"
    )]
    NoteUnreadable {
        /// The name of the run.
        run: String,
        /// Why the note cannot be read.
        reason: String,
    },
}

impl AwayError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::StillThere { .. } => "EL-CORE-180",
            Self::GoesOn { .. } => "EL-CORE-181",
            Self::Gone { .. } => "EL-CORE-182",
            Self::NotAway { .. } => "EL-CORE-183",
            Self::OtherMachine { .. } => "EL-CORE-184",
            Self::OtherConnection { .. } => "EL-CORE-185",
            Self::EventsUnknown { .. } => "EL-CORE-186",
            Self::FilesThere { .. } => "EL-CORE-187",
            Self::NotAsShown { .. } => "EL-CORE-188",
            Self::NoteUnreadable { .. } => "EL-CORE-189",
        }
    }

    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::StillThere { run, machine }
            | Self::OtherMachine { run, machine }
            | Self::OtherConnection { run, machine }
            | Self::EventsUnknown { run, machine }
            | Self::FilesThere { run, machine } => vec![run, machine],
            Self::GoesOn { machine, reason } => vec![machine, reason],
            Self::NoteUnreadable { run, reason } => vec![run, reason],
            Self::Gone { machine } | Self::NotAsShown { machine } => vec![machine],
            Self::NotAway { run } => vec![run],
        }
    }
}

/// What of a segment may still be on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Left {
    /// Nothing: it was never there, or it was removed.
    Nothing,
    /// Files that nothing computes with any more.
    Files,
    /// The run itself: it may still compute.
    Run,
}

/// Where the last segment of a run was computed, if it was not this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePlace {
    /// The name the user gave the machine; none if the note about it cannot be read.
    pub machine: Option<String>,
    /// What may still be there. If the note cannot be read, that may be the run itself.
    pub left: Left,
}

impl RemotePlace {
    /// The place of a run whose note cannot be read.
    pub(crate) fn unknown() -> Self {
        Self {
            machine: None,
            left: Left::Run,
        }
    }
}

/// What a file is that a machine needs for a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartKind {
    /// What the run is computed from: the copies of the recipe, the graph, the description of
    /// the dataset and the blocks of the project.
    Run,
    /// A part of the dataset.
    Data,
    /// Weights the run starts from.
    Weights,
    /// What the run continues from: its last checkpoint, and the reference of a run on
    /// preference pairs.
    Checkpoint,
}

/// A file a machine needs for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartToSend {
    /// What it is.
    pub kind: PartKind,
    /// Its path inside the project, written with `/`; it lies at the same place below the
    /// folder of the project on the machine.
    pub file: String,
    /// The file on this computer.
    pub local: PathBuf,
    /// Its size.
    pub bytes: u64,
}

/// A segment of a run for a machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwaySegment {
    /// The name of the run.
    pub run_id: String,
    /// The name of the folder of this segment on the machine: lower-case letters, digits and
    /// `-`. No other segment has it.
    pub place: String,
    /// The folder of the run inside the project, written with `/`.
    pub run_folder: String,
    /// The folder of the run on this computer. A file an event names goes to that path in it.
    pub run_path: PathBuf,
    /// The folder below the folder of the run that the segment saves its files in. A file an
    /// event names has to lie directly in it; one that does not must not be fetched.
    pub staging_folder: String,
    /// The file with the order for the machine ([`SegmentOrder`](crate::SegmentOrder)).
    pub order: PathBuf,
    /// The files the machine needs, without the order and the worker. Empty for a segment that
    /// was sent before.
    pub files: Vec<PartToSend>,
    /// The copy of the event file of the machine. It says how far the events were read, and
    /// belongs to the segment for as long as the run is there. An event is added to it only once
    /// the file it names is here. If that file goes away before the log has the event, the core
    /// cuts the copy there, and the event is to be read, and its file fetched, once more.
    pub events_copy: PathBuf,
    /// The most bytes that may be fetched for this segment: the machine decides how many
    /// checkpoints it names, and they must not fill the disk.
    pub max_bytes: u64,
}

/// How a machine is done with a segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwayEnd {
    /// What went wrong; none if the run there is over and every event was reported.
    pub failure: Option<Failure>,
    /// What may still be there.
    pub left: Left,
}

/// What a machine does for a run right now, for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineNews {
    /// It is being connected to.
    Connecting,
    /// Files are being sent.
    Sending {
        /// The bytes sent.
        done: u64,
        /// The bytes to send.
        total: u64,
    },
    /// The run is being started.
    Starting,
    /// It is connected, and the run computes.
    Computing,
    /// The connection broke and is made again; the run goes on.
    Reconnecting {
        /// The how-manieth time in a row.
        attempt: u32,
    },
    /// A file of the run is being fetched.
    Fetching {
        /// The bytes that arrived.
        done: u64,
        /// The size of the file, if it is known.
        total: Option<u64>,
    },
    /// The run was asked to stop.
    Stopping,
    /// What the run left there is being removed.
    Clearing,
}

impl MachineNews {
    /// Whether the machine was reached and its run is being followed there.
    pub fn is_connected(&self) -> bool {
        matches!(
            self,
            Self::Computing | Self::Reconnecting { .. } | Self::Fetching { .. }
        )
    }
}

/// What a machine uses of what it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineUse {
    /// The load of all processors, in percent.
    pub cpu_percent: Option<u8>,
    /// Memory in use, in MiB.
    pub memory_used_mib: u64,
    /// The memory there is, in MiB: that of the machine, or what a container may use.
    pub memory_total_mib: u64,
    /// Graphics memory in use on all cards together, in MiB.
    pub cards_used_mib: u64,
    /// The graphics memory of all cards together, in MiB; 0 without a card.
    pub cards_total_mib: u64,
    /// The load of the busiest card, in percent.
    pub cards_percent: Option<u8>,
}

/// What the user wants of a segment that is computed elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wish {
    /// That it goes on.
    GoOn,
    /// That the run stops, also on the machine.
    Stop,
    /// That this computer lets go of it: the run goes on without a connection. While the files
    /// are still being sent there is no run yet, and nothing is started.
    Leave,
}

/// A machine that computes segments of runs for the core.
///
/// Every method works until it is done and returns only then; it has limits of its own for a
/// machine that does not answer. It follows the wishes of the [`AwayLink`] at once.
pub trait Elsewhere: fmt::Debug + Send {
    /// The name the user gave the machine.
    fn name(&self) -> &str;

    /// The random identifier of the connection. It is another one once the address, the port,
    /// the account or the folder on the machine is another one, and says nothing about them.
    fn connection(&self) -> &str;

    /// What the machine has, as it was found when it was checked last. The limits of a run
    /// there follow from it.
    fn hardware(&self) -> Hardware;

    /// Sends the files of `segment`, starts it and reports it on `link` until it is over. In
    /// the end nothing of it is left on the machine, unless the answer says so. Removes its
    /// files only after [`AwayLink::all_taken`].
    fn compute(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd;

    /// Goes on with a segment that was sent before: reports its events from the first one on,
    /// also those in the local copy, and then as [`Elsewhere::compute`] does.
    fn rejoin(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd;

    /// Looks for the folder of `segment` on the machine and changes nothing, there or here. This
    /// comes before anything else if only the user says that `segment` was sent to this machine.
    /// No other segment has a folder of that name, so one that is there proves it.
    ///
    /// # Errors
    ///
    /// That the folder is not there, or why nobody can say.
    fn find(&mut self, segment: &AwaySegment, link: &AwayLink) -> Result<(), Failure>;

    /// Makes sure that `segment` does not run on the machine, and removes its files there. A
    /// folder that is not found was not removed: it can lie on a disk that is missing just now.
    fn clear(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd;
}

/// Something to call when a wish changes.
type OnWish = Box<dyn Fn(Wish) + Send>;

/// The wish about a segment, shared between the core and the machine.
#[derive(Clone)]
pub(crate) struct WishCell(Arc<Shared>);

struct Shared {
    state: Mutex<WishState>,
    /// Woken once `taken` is known.
    settled: Condvar,
}

struct WishState {
    wish: Wish,
    call: Option<OnWish>,
    /// Whether the core took everything the machine reported, once that is known.
    taken: Option<bool>,
}

impl WishCell {
    pub(crate) fn new() -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new(WishState {
                wish: Wish::GoOn,
                call: None,
                taken: None,
            }),
            settled: Condvar::new(),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, WishState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Says whether the core took everything the machine reported; the first answer counts.
    pub(crate) fn settle(&self, taken: bool) {
        self.lock().taken.get_or_insert(taken);
        self.0.settled.notify_all();
    }

    /// Waits until [`WishCell::settle`] was called and returns its answer.
    fn taken(&self) -> bool {
        let mut state = self.lock();
        loop {
            if let Some(taken) = state.taken {
                return taken;
            }
            state = self
                .0
                .settled
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Changes the wish. A segment that is let go of is not stopped any more, and one that is
    /// to stop can still be let go of: then nobody waits for its end.
    pub(crate) fn set(&self, wish: Wish) {
        let mut state = self.lock();
        if state.wish == wish || state.wish == Wish::Leave {
            return;
        }
        state.wish = wish;
        if let Some(call) = &state.call {
            call(wish);
        }
    }

    pub(crate) fn now(&self) -> Wish {
        self.lock().wish
    }
}

impl fmt::Debug for WishCell {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("WishCell")
            .field(&self.now())
            .finish()
    }
}

/// The line that says that a machine reported everything. No message is encoded as this.
pub(crate) const ALL_REPORTED: &[u8] = b"";

/// The news of a machine on their way to the caller of the job.
type Tell = Box<dyn Fn(MachineReport) + Send + Sync>;

/// What a machine reports besides events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineReport {
    /// What it does now.
    News(MachineNews),
    /// What it uses.
    Use(MachineUse),
}

/// The connection between the core and the machine that computes a segment.
pub struct AwayLink {
    lines: SyncSender<Input>,
    tell: Tell,
    wish: WishCell,
}

impl fmt::Debug for AwayLink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AwayLink")
            .field("wish", &self.wish)
            .finish_non_exhaustive()
    }
}

impl AwayLink {
    pub(crate) fn new(lines: SyncSender<Input>, tell: Tell, wish: WishCell) -> Self {
        Self { lines, tell, wish }
    }

    /// Says which engine computes the segment: before its first event, and as often as the
    /// machine says it. Returns whether the core still listens.
    pub fn engine(&self, engine: &EngineInfo) -> bool {
        self.pass(&WorkerMessage::Hello {
            schema_version: SCHEMA_VERSION,
            engine: engine.clone(),
        })
    }

    /// Reports the next event of the segment. The file it names, if it names one, is there
    /// already. Waits while the core is busy with those before, and returns whether it still
    /// listens. If not, the job is over, and [`AwayLink::wish`] says whether the run has to stop;
    /// without such a wish it goes on.
    pub fn event(&self, event: &Event) -> bool {
        self.pass(&match event {
            // A worker reports a failure as such, and the core writes the event itself.
            Event::Failed { code, message, .. } => WorkerMessage::Failure {
                failure: Failure::new(code.clone(), message.clone()),
            },
            other => WorkerMessage::Event {
                event: other.clone(),
            },
        })
    }

    fn pass(&self, message: &WorkerMessage) -> bool {
        // A message of a worker that is too long for a line does not come from a worker.
        encode_line(message).is_ok_and(|line| {
            let line = line.trim_end().as_bytes().to_vec();
            self.lines.send(Input::Line(line)).is_ok()
        })
    }

    /// Whether the core took everything that was reported: every event is in the log of the
    /// run, and every file has its name there. Waits until that is known. Only then may the
    /// files on the machine go; otherwise they stay for whoever connects again. Asked once,
    /// after the last event.
    pub fn all_taken(&self) -> bool {
        // If the job has ended already, it has said so.
        let _ = self.lines.send(Input::Line(ALL_REPORTED.to_vec()));
        self.wish.taken()
    }

    /// Tells the user what the machine does.
    pub fn news(&self, news: MachineNews) {
        (self.tell)(MachineReport::News(news));
    }

    /// Tells the user what the machine uses.
    pub fn uses(&self, uses: MachineUse) {
        (self.tell)(MachineReport::Use(uses));
    }

    /// What the user wants now.
    pub fn wish(&self) -> Wish {
        self.wish.now()
    }

    /// Calls `call` with every wish that is not to go on, from the thread that has it; at once
    /// if there is one already. It replaces what was to be called before.
    pub fn when_wished(&self, call: impl Fn(Wish) + Send + 'static) {
        let mut state = self.wish.lock();
        if state.wish != Wish::GoOn {
            call(state.wish);
        }
        state.call = Some(Box::new(call));
    }
}

/// The note about the machine in the folder of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Note {
    schema_version: u32,
    /// The name the user gave the machine.
    pub(crate) machine: String,
    /// The identifier of the connection the segment was sent over ([`Elsewhere::connection`]).
    pub(crate) connection: String,
    /// The folder of the segment there.
    pub(crate) place: String,
    /// The number of the segment, counted from 1.
    pub(crate) segment: u64,
    /// What may still be there.
    pub(crate) left: Left,
    /// The manifest of a new run without engine and device, until the run began and has a
    /// manifest of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) draft: Option<Box<RunManifest>>,
}

impl Note {
    /// The note about segment `segment` of the run `run_id` for the machine `machine`.
    pub(crate) fn new(
        machine: &dyn Elsewhere,
        run_id: &str,
        segment: u64,
        draft: Option<&RunManifest>,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            machine: machine.name().to_owned(),
            connection: machine.connection().to_owned(),
            place: place_of(run_id, segment),
            segment,
            left: Left::Run,
            draft: draft.cloned().map(Box::new),
        }
    }

    /// The note of the run `run_id` of `project`; none if there is no such file, because the
    /// run was never on another machine.
    ///
    /// # Errors
    ///
    /// [`AwayError::NoteUnreadable`] if there is a note and it cannot be used, or nobody can say
    /// whether there is one. The run may then still compute on a machine.
    pub(crate) fn read(
        project: &Path,
        run_id: &str,
        limits: &Limits,
    ) -> Result<Option<Self>, AwayError> {
        Self::read_after(look_patiently, project, run_id, limits)
    }

    /// As [`Note::read`], but without a second look for a note that is being replaced at this
    /// moment: for a list of many runs. Whatever goes on with a run asks [`Note::read`].
    pub(crate) fn glance(
        project: &Path,
        run_id: &str,
        limits: &Limits,
    ) -> Result<Option<Self>, AwayError> {
        Self::read_after(look_once, project, run_id, limits)
    }

    /// Reads the note unless `look` finds nothing under its name.
    fn read_after(
        look: fn(&Path) -> io::Result<fs::Metadata>,
        project: &Path,
        run_id: &str,
        limits: &Limits,
    ) -> Result<Option<Self>, AwayError> {
        if check_file_identifier(run_id, limits.graph.max_identifier_bytes).is_err() {
            // No run has this name.
            return Ok(None);
        }
        let unreadable = |reason: String| AwayError::NoteUnreadable {
            run: run_id.to_owned(),
            reason,
        };
        let file = format!("{}/{NOTE_FILE}", run_folder(run_id));
        let max_path = limits.graph.max_text_bytes;
        let path = resolve_in_project(project, &file, max_path)
            .map_err(|error| unreadable(error.to_string()))?;
        if look(&path).is_err_and(|error| easylabs_ir::nothing_at(&path, &error)) {
            return Ok(None);
        }
        let max_bytes = crate::project_write::json_bytes(limits);
        let bytes = read_in_project(project, &file, max_path, max_bytes)
            .map_err(|error| unreadable(error.to_string()))?;
        Self::from_bytes(&bytes, run_id)
            .map(Some)
            .map_err(unreadable)
    }

    /// The note of the run `run_id` in the bytes of its file, or why they hold none that can be
    /// used.
    fn from_bytes(bytes: &[u8], run_id: &str) -> Result<Self, String> {
        let value = easylabs_ir::parse(bytes).map_err(|error| error.to_string())?;
        // Asked first: a note of another version can have other fields as well.
        let value = stated_version(&value)
            .and_then(|version| migrate(value, version))
            .map_err(|error| error.to_string())?;
        let note = Self::deserialize(&value).map_err(|error| error.to_string())?;
        let usable = !note.machine.is_empty()
            && note.machine.len() <= MAX_NAME_BYTES
            && note.connection.len() <= MAX_NAME_BYTES
            && is_place(&note.place)
            && note.segment > 0
            && note
                .draft
                .as_ref()
                .is_none_or(|draft| draft.run_id == run_id);
        if usable {
            Ok(note)
        } else {
            Err("it holds something this program does not write there".to_owned())
        }
    }

    /// Writes the note into the folder `run_path` of its run.
    pub(crate) fn write(&self, run_path: &Path) -> Result<(), CoreError> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|error| CoreError::Invalid {
            what: "the note about the machine".to_owned(),
            reason: error.to_string(),
        })?;
        let overwrite = WriteOptions { overwrite: true };
        write_atomic(&run_path.join(NOTE_FILE), &bytes, overwrite)
            .map(drop)
            .map_err(CoreError::from)
    }

    /// Refuses to reach for the run `run_id` through the machine `machine` over the connection
    /// `connection` if it was not sent there that way. Upper and lower case do not make another
    /// name, as in the list of the machines.
    pub(crate) fn refuse_other_way(
        &self,
        run_id: &str,
        machine: &str,
        connection: &str,
    ) -> Result<(), AwayError> {
        let (run, noted) = (run_id.to_owned(), shown(&self.machine));
        if self.machine.to_lowercase() != machine.to_lowercase() {
            Err(AwayError::OtherMachine {
                run,
                machine: noted,
            })
        } else if self.connection != connection {
            Err(AwayError::OtherConnection {
                run,
                machine: noted,
            })
        } else {
            Ok(())
        }
    }

    /// Where the run of `segments` segments is or was, for a list: only the last segment
    /// counts, and one that is still there.
    pub(crate) fn place(&self, segments: u64) -> Option<RemotePlace> {
        (self.segment == segments || self.left != Left::Nothing).then(|| RemotePlace {
            machine: Some(shown(&self.machine)),
            left: self.left,
        })
    }
}

/// What has the name `path`, after one look.
fn look_once(path: &Path) -> io::Result<fs::Metadata> {
    fs::symlink_metadata(path)
}

/// Gives the note in the folder `run_path` of a run, which nobody can read, a name that is free
/// there. From then on the run has no note.
pub(crate) fn set_note_aside(run_path: &Path) -> Result<(), CoreError> {
    let aside = |number: u32| run_path.join(format!("remote.unreadable-{number}.json"));
    set_aside(&run_path.join(NOTE_FILE), aside).map(drop)
}

/// Gives the file `from` the first name that is free, of those `name` gives for 1, 2 and so on,
/// and returns it. Nothing is replaced or removed; a file that cannot be renamed stays what it is.
pub(crate) fn set_aside(from: &Path, name: impl Fn(u32) -> PathBuf) -> Result<PathBuf, CoreError> {
    let keep = WriteOptions { overwrite: false };
    let mut number: u32 = 1;
    loop {
        let to = name(number);
        match rename_file(from, &to, keep, &RetryLimits::default()) {
            Err(WriteError::Exists { .. }) if number < u32::MAX => number += 1,
            result => return result.map(|()| to).map_err(CoreError::from),
        }
    }
}

/// What the names of all folders of the run `run_id` on machines begin with.
pub(crate) fn places_of(run_id: &str) -> String {
    let plain: String = run_id
        .chars()
        .map(|character| match character {
            'a'..='z' | '0'..='9' | '-' => character,
            'A'..='Z' => character.to_ascii_lowercase(),
            _ => '-',
        })
        .take(64)
        .collect();
    format!("{PLACE_PREFIX}{plain}-part")
}

/// The name of the folder of segment `segment` of the run `run_id` on a machine. Two projects
/// can have runs of the same name, so it ends in what no other has: the time.
fn place_of(run_id: &str, segment: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_micros());
    format!("{}{segment}-{now:x}", places_of(run_id))
}

/// Whether `text` can be the name of a folder a segment has on a machine, as [`place_of`]
/// makes them. A note can come with a project of somebody else, and the folder it names is
/// removed on the machine, so it may name no folder that is not one of a segment.
fn is_place(text: &str) -> bool {
    let made_here = || {
        let (_, end) = text.strip_prefix(PLACE_PREFIX)?.rsplit_once("-part")?;
        let (part, time) = end.split_once('-')?;
        let digits = |text: &str, radix| {
            !text.is_empty() && text.chars().all(|character| character.is_digit(radix))
        };
        (digits(part, 10) && digits(time, 16)).then_some(())
    };
    text.len() <= 160
        && text
            .chars()
            .all(|character| matches!(character, 'a'..='z' | '0'..='9' | '-'))
        && made_here().is_some()
}

/// The copy of the events of the segment of `note` in the folder `run_path` of its run.
pub(crate) fn copy_of(note: &Note, run_path: &Path) -> PathBuf {
    run_path
        .join(EXCHANGE_FOLDER)
        .join(format!("part{}.jsonl", note.segment))
}

/// The segment of `job` for a machine, as the note `note` names its place there.
pub(crate) fn segment_of(
    note: &Note,
    project: &Path,
    run_id: &str,
    run_path: &Path,
    files: Vec<PartToSend>,
    limits: &Limits,
) -> Result<AwaySegment, CoreError> {
    let folder = format!("{}/{EXCHANGE_FOLDER}", run_folder(run_id));
    let exchange = resolve_in_project(project, &folder, limits.graph.max_text_bytes)?;
    fs::create_dir_all(&exchange)
        .map_err(|error| CoreError::io("creating the folder", &exchange, &error))?;
    let part = note.segment;
    Ok(AwaySegment {
        run_id: run_id.to_owned(),
        place: note.place.clone(),
        run_folder: run_folder(run_id),
        run_path: run_path.to_path_buf(),
        staging_folder: STAGING_FOLDER.to_owned(),
        order: exchange.join(format!("part{part}.order.json")),
        files,
        events_copy: exchange.join(format!("part{part}.jsonl")),
        // The rest is for the log and for everything else on the disk.
        max_bytes: easylabs_caps::free_disk_bytes(run_path)
            .map_or(limits.files.max_streamed_bytes, |free| free / 10 * 9),
    })
}

/// The files a machine needs for `job`, which the core prepared in `project`.
pub(crate) fn files_of(
    project: &Path,
    job: &TrainJob,
    blocks: &[String],
) -> Result<Vec<PartToSend>, CoreError> {
    let in_run = |name: &str| format!("{}/{name}", job.run_folder);
    let mut wanted: Vec<(PartKind, String)> = ["recipe.json", "graph.json", "dataset.json"]
        .iter()
        .map(|name| (PartKind::Run, in_run(name)))
        .collect();
    wanted.extend(blocks.iter().map(|file| (PartKind::Run, in_run(file))));
    let dataset = DatasetManifest::from_json(&read_in_project(
        project,
        &in_run("dataset.json"),
        job.limits.graph.max_text_bytes,
        crate::project_write::json_bytes(&job.limits),
    )?)?;
    wanted.extend(data_of(&dataset));
    wanted.extend(job.start.iter().flat_map(weights_of));
    if let Some(resume) = &job.resume {
        wanted.push((PartKind::Checkpoint, in_run(&resume.file)));
        let reference = resume.reference.as_ref();
        wanted.extend(reference.map(|record| (PartKind::Checkpoint, in_run(&record.file))));
    }
    sized(project, wanted, &job.limits)
}

/// The files of `dataset`.
pub(crate) fn data_of(dataset: &DatasetManifest) -> impl Iterator<Item = (PartKind, String)> {
    dataset
        .splits
        .iter()
        .map(|split| (PartKind::Data, split.file.clone()))
}

/// The files of the weights a run starts from.
pub(crate) fn weights_of(start: &crate::protocol::StartJob) -> Vec<(PartKind, String)> {
    let mut files = vec![(PartKind::Weights, start.file.clone())];
    if let crate::protocol::StartKind::LlamaModel { config, .. } = &start.kind {
        files.push((PartKind::Weights, config.clone()));
    }
    files
}

/// `wanted` with where each file is and its size, each file once.
pub(crate) fn sized(
    project: &Path,
    wanted: Vec<(PartKind, String)>,
    limits: &Limits,
) -> Result<Vec<PartToSend>, CoreError> {
    let mut parts: Vec<PartToSend> = Vec::with_capacity(wanted.len());
    for (kind, file) in wanted {
        if parts.iter().any(|part| part.file == file) {
            continue;
        }
        let local = resolve_in_project(project, &file, limits.graph.max_text_bytes)?;
        let bytes = fs::metadata(&local)
            .map_err(|error| CoreError::io("reading the size of", &local, &error))?
            .len();
        parts.push(PartToSend {
            kind,
            file,
            local,
            bytes,
        });
    }
    Ok(parts)
}

/// Refuses to go on with the run `run_id` of `project`, here or on a machine, while it may still
/// compute on another machine or files of it may lie there, and while nobody can read whether
/// that is so.
pub(crate) fn refuse_while_there(project: &Project, run_id: &str) -> Result<(), CoreError> {
    let note = Note::read(&project.folder, run_id, &project.limits)?;
    refuse_if_there(run_id, note)
}

/// The same after one look, for a call that asks [`refuse_while_there`] before it changes
/// anything.
pub(crate) fn refuse_if_seen_there(project: &Project, run_id: &str) -> Result<(), CoreError> {
    let note = Note::glance(&project.folder, run_id, &project.limits)?;
    refuse_if_there(run_id, note)
}

fn refuse_if_there(run_id: &str, note: Option<Note>) -> Result<(), CoreError> {
    let Some(note) = note else {
        return Ok(());
    };
    let (run, machine) = (run_id.to_owned(), shown(&note.machine));
    match note.left {
        Left::Nothing => Ok(()),
        Left::Files => Err(AwayError::FilesThere { run, machine }.into()),
        Left::Run => Err(AwayError::StillThere { run, machine }.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{AwayLink, MachineNews, Wish, WishCell, is_place, place_of};
    use std::sync::{Arc, Mutex, mpsc};

    #[test]
    fn the_place_of_a_segment_is_a_plain_name() {
        for run in [
            "run-20261222-101112",
            "Mein.Lauf_7",
            "-\u{e4}\u{df}",
            "a-part2-b",
            "x".repeat(300).as_str(),
        ] {
            let place = place_of(run, 3);
            assert!(is_place(&place), "{place}");
            assert!(place.contains("-part3-"), "{place}");
        }
        let long = format!("easylabs-{}-part1-1f", "x".repeat(161));
        for other in [
            "",
            "-rf",
            "..",
            "data",
            "easylabs-",
            "easylabs-run-1",
            "run-1-part1-1f",
            "easylabs-a/b-part1-1f",
            "easylabs-A-part1-1f",
            "easylabs-a-part-1f",
            "easylabs-a-part1-",
            "easylabs-a-part1-xyz",
            long.as_str(),
        ] {
            assert!(!is_place(other), "{other}");
        }
    }

    #[test]
    fn a_wish_reaches_the_machine_also_if_it_came_first() {
        let heard = |link: &AwayLink| {
            let calls = Arc::new(Mutex::new(Vec::new()));
            let kept = Arc::clone(&calls);
            link.when_wished(move |wish| kept.lock().unwrap().push(wish));
            calls
        };
        let wish = WishCell::new();
        let (lines, _inputs) = mpsc::sync_channel(1);
        let link = AwayLink::new(lines, Box::new(|_| {}), wish.clone());
        let calls = heard(&link);
        assert!(calls.lock().unwrap().is_empty());
        wish.set(Wish::Stop);
        wish.set(Wish::Stop);
        assert_eq!(*calls.lock().unwrap(), [Wish::Stop]);
        assert_eq!(link.wish(), Wish::Stop);
        // A run that is let go of stays so.
        wish.set(Wish::Leave);
        wish.set(Wish::Stop);
        assert_eq!(*calls.lock().unwrap(), [Wish::Stop, Wish::Leave]);
        assert_eq!(*heard(&link).lock().unwrap(), [Wish::Leave]);
    }

    #[test]
    fn a_machine_counts_as_connected_while_its_run_is_followed() {
        for news in [
            MachineNews::Connecting,
            MachineNews::Sending { done: 1, total: 2 },
            MachineNews::Starting,
            MachineNews::Stopping,
            MachineNews::Clearing,
        ] {
            assert!(!news.is_connected(), "{news:?}");
        }
        for news in [
            MachineNews::Computing,
            MachineNews::Reconnecting { attempt: 1 },
            MachineNews::Fetching {
                done: 0,
                total: None,
            },
        ] {
            assert!(news.is_connected(), "{news:?}");
        }
    }
}
