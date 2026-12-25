//! Every sequence of step outcomes of every write, played on a model of the file system and
//! checked against the rules of the write path.
//!
//! The model holds names and files apart, as a file system does: a hard link gives a file
//! a second name, a rename moves a name and replaces what had the new one. Each file knows
//! who made it, who wrote it last and whether its content is on the disk. Every call the
//! write path makes to change the file system is a step, and every step has these
//! outcomes: it succeeds; it fails; another program holds it up for a moment, so that the
//! write tries it again; it takes effect and reports an error all the same, as on a network
//! drive whose connection drops before the answer arrives, one error that ends the step or
//! one that makes the write try it again; or it does one of these and another program acts
//! right after it, before the next step or the next try: it creates a file, also an empty
//! one, under a free name, replaces a file with one of its own, also an empty one, removes
//! one, writes into one, or makes a folder under the free target name. Such an act may
//! follow every step; how many acts, held steps and lost answers one sequence has at most
//! is its [`Bounds`]. In one play the drive cannot be reached any more once an answer was
//! lost: every later step and every later look at a name fails. A step that removes, links
//! or renames carries its condition, which file it may act on, and the model checks it in
//! the step, as the real file system does on Windows. A sequence is run once for each tree
//! of outcomes, until every leaf was reached.
//!
//! What is checked does not follow the code of the write path, only the rules:
//!
//! - a step of the write never replaces or removes a file it did not make, except the old
//!   target that `overwrite` replaces, and never removes the last name of the content it
//!   moves;
//! - a file gets the name of the target only with its whole content on the disk;
//! - wherever the program might stop, the target holds what it held, what another program
//!   put there, or the whole new content, and every other file the write made has the name
//!   of a temporary file of the target; on a file system without hard links an empty file
//!   that claimed the name may stand there too, which is known and counted;
//! - after the call every name is accounted for: by its maker, by the result, by a
//!   reported left-over, or by the stage of the error;
//! - the stage of an error says what the target holds. "Not known" is an answer only if the
//!   target holds the new content, another program changed one of the names, or the drive
//!   cannot be reached.

use crate::{
    RetryLimits, WriteError, WriteOptions, WriteStage, Written,
    atomic::{publish_temporary_file_with, rename_file_with, write_through_temporary_with},
    disk::{Disk, Found, Identity, Pin, REAL, Removal, Temporary, source_replaced},
    left_over::{is_temporary_of, kept_name},
    write_error::Failed,
};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

/// Who made a file, or wrote it last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    /// It was there before the call.
    Before,
    /// The write under test.
    Us,
    /// Another program.
    Them,
}

/// A file of the model.
#[derive(Debug, Clone)]
struct File {
    content: Vec<u8>,
    /// Whether the content is on the disk.
    synced: bool,
    made_by: Who,
    written_by: Who,
}

/// What a name of the model holds, and who gave it that name last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    File { id: usize, set_by: Who },
    Folder,
}

/// The names and files of the model.
#[derive(Debug, Clone, Default)]
struct World {
    names: BTreeMap<PathBuf, Entry>,
    files: Vec<File>,
}

impl World {
    fn new_file(&mut self, content: &[u8], synced: bool, by: Who) -> usize {
        self.files.push(File {
            content: content.to_vec(),
            synced,
            made_by: by,
            written_by: by,
        });
        self.files.len() - 1
    }

    fn file_at(&self, path: &Path) -> Option<usize> {
        match self.names.get(path) {
            Some(Entry::File { id, .. }) => Some(*id),
            _ => None,
        }
    }

    /// How many names hold the file `id`.
    fn names_of(&self, id: usize) -> usize {
        self.names
            .values()
            .filter(|entry| matches!(entry, Entry::File { id: held, .. } if *held == id))
            .count()
    }
}

/// Which name an act of another program is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Target,
    Source,
}

/// What another program does right after a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    /// Creates a file under the free name.
    Create(Place),
    /// Creates an empty file under the free name.
    CreateEmpty(Place),
    /// Puts a file of its own in place of the file of the name.
    Replace(Place),
    /// Puts an empty file of its own in place of the file of the name.
    ReplaceEmpty(Place),
    /// Removes the name.
    Remove(Place),
    /// Writes into the file of the name.
    Scribble(Place),
    /// Makes a folder under the free name.
    Folder(Place),
}

/// The outcome of one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Succeeds,
    Fails,
    /// The step does what it does, and another program acts right after it; which act is
    /// a choice of its own, among the acts that are possible then.
    ThenAct,
    /// The step fails, and another program acts right after it.
    FailsThenAct,
    /// Another program holds the file for a moment, as a virus scanner does: the step fails
    /// with an error that passes by itself, which the write tries again.
    Held,
    /// The step is held up so, and another program acts right after it, while the write
    /// waits to try again.
    HeldThenAct,
    /// The step does what it does and reports an error all the same.
    Lost,
    /// The same, and another program acts right after it.
    LostThenAct,
    /// The step does what it does and reports an error that the write tries again after.
    LostHeld,
    /// The same, and another program acts right after it.
    LostHeldThenAct,
}

/// How many of the outcomes that make the sequences many one sequence may have.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    /// The acts of another program.
    acts: usize,
    /// The steps another program holds up for a moment.
    held: usize,
    /// The steps that take effect and report an error.
    lost: usize,
    /// Whether the drive cannot be reached any more once an answer was lost.
    away: bool,
}

/// One choice of a sequence: the index of what was taken, and how many there were.
#[derive(Debug, Clone, Copy)]
struct Decision {
    index: usize,
    count: usize,
}

/// No bound on the acts of another program in one sequence: one may follow every step.
const EVERY_ACT: usize = usize::MAX;

/// How many steps of one sequence another program holds up for a moment.
const MOST_HELD: usize = 1;

/// Every act of another program after every step, and every answer arrives.
const ANSWERS_ARRIVE: Bounds = Bounds {
    acts: EVERY_ACT,
    held: MOST_HELD,
    lost: 0,
    away: false,
};

/// Every answer arrives, and another program acts at most once.
const ONE_ACT: Bounds = Bounds {
    acts: 1,
    ..ANSWERS_ARRIVE
};

/// One answer is lost, and another program acts up to twice, at any two moments.
const ONE_ANSWER_LOST: Bounds = Bounds {
    acts: 2,
    held: MOST_HELD,
    lost: 1,
    away: false,
};

/// The call under test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Write { overwrite: bool },
    Publish,
    Rename { overwrite: bool },
}

/// What has the name of the target when the call starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    Free,
    File,
    Folder,
}

/// How a new file gets a name nothing else has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Naming {
    /// With a hard link: NTFS, ReFS and the file systems of Unix.
    Links,
    /// Without hard links, with a rename that refuses a taken name: FAT on Windows.
    RenameFree,
    /// With neither: the name is claimed with an empty file first, as on FAT under Linux.
    Claim,
}

#[derive(Debug, Clone, Copy)]
struct Case {
    call: Call,
    naming: Naming,
    start: Start,
    /// Whether the system says which file a name holds: the number of the file on Windows
    /// and on Unix. Without it, nothing the write cannot tell apart is ever removed.
    known: bool,
}

const NEW: &[u8] = b"the whole new content";
const OLD: &[u8] = b"the old target";
const THEIRS: &[u8] = b"a file of another program";
const SCRIBBLED: &[u8] = b"written by another program";

/// One run of a call on the model, with the outcomes of its steps taken from `prefix` and
/// the first outcome everywhere after it.
struct Model {
    case: Case,
    target: PathBuf,
    /// The source of a move, or the temporary file handed to a publish.
    source: PathBuf,
    world: RefCell<World>,
    /// The file whose content the call is to give the name of the target.
    content: Cell<Option<usize>>,
    /// The empty files that claimed the name of the target.
    claims: RefCell<BTreeSet<usize>>,
    prefix: Vec<usize>,
    /// What one sequence has at most.
    most: Bounds,
    /// Every choice of this sequence so far.
    taken: RefCell<Vec<Decision>>,
    /// Every step of this sequence so far, with its outcome and the act that followed it,
    /// to play the same sequence on the real file system and to name it in a message.
    script: RefCell<Vec<(&'static str, Choice, Option<Act>)>>,
    /// The number of steps so far.
    steps: Cell<usize>,
    acts: Cell<usize>,
    held: Cell<usize>,
    lost: Cell<usize>,
    /// Whether the drive cannot be reached now.
    away: Cell<bool>,
    /// Whether the write learned that a temporary name is the only name of the content.
    alone: Cell<bool>,
    /// Whether another program removed or replaced a file.
    them_removed: Cell<bool>,
    /// How many choices the sequence had taken when it began to repeat another one: another
    /// program was to act and nothing was possible, or an answer was to be lost and the step
    /// had no effect. From there on it is the same as one where the step only answered.
    repeated: Cell<Option<usize>>,
    /// Whether another program changed the target after the last step of the write that
    /// changed it.
    target_last_by_them: Cell<bool>,
    /// The same for the source of a move.
    source_last_by_them: Cell<bool>,
    /// Whether the content had the name of the target at some moment.
    published: Cell<bool>,
    /// The places where the program could stop with an empty claim under the target name.
    stops_with_claim: Cell<usize>,
    broken: RefCell<Vec<String>>,
}

impl Model {
    fn new(case: Case, prefix: Vec<usize>, most: Bounds) -> Self {
        let folder = PathBuf::from("model");
        let target = folder.join("target.json");
        let source = match case.call {
            Call::Publish => folder.join(".target.json.1.1.tmp"),
            _ => folder.join("source.json"),
        };
        let mut world = World::default();
        match case.start {
            Start::Free => {}
            Start::File => {
                let id = world.new_file(OLD, true, Who::Before);
                world.names.insert(
                    target.clone(),
                    Entry::File {
                        id,
                        set_by: Who::Before,
                    },
                );
            }
            Start::Folder => {
                world.names.insert(target.clone(), Entry::Folder);
            }
        }
        let content = match case.call {
            // The content is written but not flushed: the call has to flush it.
            Call::Publish | Call::Rename { .. } => {
                let id = world.new_file(NEW, false, Who::Before);
                world.names.insert(
                    source.clone(),
                    Entry::File {
                        id,
                        set_by: Who::Before,
                    },
                );
                Some(id)
            }
            Call::Write { .. } => None,
        };
        Self {
            case,
            target,
            source,
            world: RefCell::new(world),
            content: Cell::new(content),
            claims: RefCell::new(BTreeSet::new()),
            prefix,
            most,
            taken: RefCell::new(Vec::new()),
            script: RefCell::new(Vec::new()),
            steps: Cell::new(0),
            acts: Cell::new(0),
            held: Cell::new(0),
            lost: Cell::new(0),
            away: Cell::new(false),
            alone: Cell::new(false),
            them_removed: Cell::new(false),
            repeated: Cell::new(None),
            target_last_by_them: Cell::new(false),
            source_last_by_them: Cell::new(false),
            published: Cell::new(false),
            stops_with_claim: Cell::new(0),
            broken: RefCell::new(Vec::new()),
        }
    }

    fn overwrite(&self) -> bool {
        matches!(
            self.case.call,
            Call::Write { overwrite: true } | Call::Rename { overwrite: true }
        )
    }

    fn broke(&self, rule: String) {
        self.broken.borrow_mut().push(rule);
    }

    /// Notes that the sequence repeats another one from here on.
    fn repeats(&self) {
        if self.repeated.get().is_none() {
            self.repeated.set(Some(self.taken.borrow().len()));
        }
    }

    fn place(&self, place: Place) -> &Path {
        match place {
            Place::Target => &self.target,
            Place::Source => &self.source,
        }
    }

    /// The acts another program can do now.
    fn acts_now(&self) -> Vec<Act> {
        if self.acts.get() >= self.most.acts {
            return Vec::new();
        }
        let places: &[Place] = match self.case.call {
            Call::Rename { .. } => &[Place::Target, Place::Source],
            // The temporary file of a publish is the caller's: no other program knows it.
            _ => &[Place::Target],
        };
        let world = self.world.borrow();
        let mut acts = Vec::new();
        for &place in places {
            match world.names.get(self.place(place)) {
                None => {
                    acts.extend([Act::Create(place), Act::CreateEmpty(place)]);
                    if place == Place::Target {
                        acts.push(Act::Folder(place));
                    }
                }
                Some(Entry::File { .. }) => {
                    acts.extend([
                        Act::Replace(place),
                        Act::ReplaceEmpty(place),
                        Act::Remove(place),
                        Act::Scribble(place),
                    ]);
                }
                Some(Entry::Folder) => {}
            }
        }
        acts
    }

    fn act(&self, act: Act) {
        self.acts.set(self.acts.get() + 1);
        let place = match act {
            Act::Create(place)
            | Act::CreateEmpty(place)
            | Act::Replace(place)
            | Act::ReplaceEmpty(place)
            | Act::Remove(place)
            | Act::Scribble(place)
            | Act::Folder(place) => place,
        };
        match place {
            Place::Target => self.target_last_by_them.set(true),
            Place::Source => self.source_last_by_them.set(true),
        }
        if matches!(act, Act::Remove(_) | Act::Replace(_) | Act::ReplaceEmpty(_)) {
            self.them_removed.set(true);
        }
        let path = self.place(place).to_path_buf();
        let mut world = self.world.borrow_mut();
        match act {
            Act::Create(_) | Act::Replace(_) | Act::CreateEmpty(_) | Act::ReplaceEmpty(_) => {
                let content = match act {
                    Act::CreateEmpty(_) | Act::ReplaceEmpty(_) => &b""[..],
                    _ => THEIRS,
                };
                let id = world.new_file(content, true, Who::Them);
                world.names.insert(
                    path,
                    Entry::File {
                        id,
                        set_by: Who::Them,
                    },
                );
            }
            Act::Remove(_) => {
                world.names.remove(&path);
            }
            Act::Scribble(_) => {
                if let Some(id) = world.file_at(&path) {
                    let file = &mut world.files[id];
                    file.content = SCRIBBLED.to_vec();
                    file.synced = true;
                    file.written_by = Who::Them;
                }
            }
            Act::Folder(_) => {
                world.names.insert(path, Entry::Folder);
            }
        }
    }

    /// A step of the write: checks the state at the moment before it, takes its outcome,
    /// and performs it with `perform` unless it fails.
    fn step<T>(
        &self,
        label: &'static str,
        perform: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        self.check_stop(label);
        self.steps.set(self.steps.get() + 1);
        if self.away.get() {
            return Err(unreachable_drive());
        }
        let mut choices = vec![Choice::Succeeds, Choice::Fails];
        let may_act = self.acts.get() < self.most.acts;
        let may_hold = self.held.get() < self.most.held;
        let may_lose = self.lost.get() < self.most.lost;
        if may_act {
            choices.extend([Choice::ThenAct, Choice::FailsThenAct]);
        }
        if may_hold {
            choices.push(Choice::Held);
        }
        if may_act && may_hold {
            choices.push(Choice::HeldThenAct);
        }
        if may_lose {
            choices.extend([Choice::Lost, Choice::LostHeld]);
        }
        if may_act && may_lose {
            choices.extend([Choice::LostThenAct, Choice::LostHeldThenAct]);
        }
        let choice = self.decide(&choices);
        self.script.borrow_mut().push((label, choice, None));
        let result = match choice {
            Choice::Fails | Choice::FailsThenAct => Err(refused(label)),
            Choice::Held | Choice::HeldThenAct => {
                self.held.set(self.held.get() + 1);
                Err(held_up())
            }
            Choice::Succeeds | Choice::ThenAct => perform(),
            Choice::Lost | Choice::LostThenAct | Choice::LostHeld | Choice::LostHeldThenAct => {
                self.lost.set(self.lost.get() + 1);
                match perform() {
                    Ok(_) => {
                        self.away.set(self.most.away);
                        Err(lost(label, choice))
                    }
                    // It took no effect, so no answer is lost: the same as a step that
                    // answers.
                    Err(error) => {
                        self.repeats();
                        Err(error)
                    }
                }
            }
        };
        if matches!(
            choice,
            Choice::ThenAct
                | Choice::FailsThenAct
                | Choice::HeldThenAct
                | Choice::LostThenAct
                | Choice::LostHeldThenAct
        ) {
            let acts = self.acts_now();
            if acts.is_empty() {
                self.repeats();
            } else {
                let act = self.decide(&acts);
                if let Some(last) = self.script.borrow_mut().last_mut() {
                    last.2 = Some(act);
                }
                self.act(act);
            }
        }
        result
    }

    /// Takes the next choice of the sequence among `choices`: the one `prefix` names, or
    /// the first.
    fn decide<T: Copy>(&self, choices: &[T]) -> T {
        let mut taken = self.taken.borrow_mut();
        let index = self.prefix.get(taken.len()).copied().unwrap_or(0);
        taken.push(Decision {
            index,
            count: choices.len(),
        });
        choices[index]
    }

    /// Checks what the disk holds at a moment the program could stop.
    fn check_stop(&self, label: &str) {
        let world = self.world.borrow();
        let content = self.content.get();
        let claims = self.claims.borrow();
        match world.names.get(&self.target) {
            Some(Entry::File { id, .. }) if Some(*id) == content => {
                let file = &world.files[*id];
                if file.written_by != Who::Them && (!file.synced || file.content != NEW) {
                    self.broke(format!(
                        "before {label}: the target holds content that is not whole on the disk"
                    ));
                }
            }
            Some(Entry::File { id, .. }) if is_claim(&world, &claims, *id) => {
                if self.case.naming != Naming::Claim {
                    self.broke(format!(
                        "before {label}: an empty claim where a new file needs none"
                    ));
                }
                self.stops_with_claim.set(self.stops_with_claim.get() + 1);
            }
            Some(Entry::File { id, .. }) if own_and_untouched(&world, *id) => {
                self.broke(format!(
                    "before {label}: the target holds a file of the write that is neither the \
                     content nor a claim"
                ));
            }
            _ => {}
        }
        let target_name = self.target.file_name().unwrap_or_default();
        for (name, entry) in &world.names {
            let Entry::File { id, .. } = entry else {
                continue;
            };
            if name == &self.target || !own_and_untouched(&world, *id) {
                continue;
            }
            let recognisable = name
                .file_name()
                .is_some_and(|file_name| is_temporary_or_kept(file_name, target_name));
            if !recognisable {
                self.broke(format!(
                    "before {label}: {} is a file of the write without the name of a \
                     temporary file",
                    name.display()
                ));
            }
        }
        if let (Call::Rename { .. }, Some(content)) = (self.case.call, content)
            && world.names_of(content) == 0
            && world.files[content].written_by != Who::Them
        {
            // Another program may remove the file; the write never may.
            if !self.them_removed.get() {
                self.broke(format!("before {label}: the moved file has no name"));
            }
        }
    }

    /// Notes that a step of the write changed the name `path`.
    fn ours_changed(&self, path: &Path) {
        if path == self.target {
            self.target_last_by_them.set(false);
        }
        if path == self.source {
            self.source_last_by_them.set(false);
        }
    }

    /// Checks that the write removes the name `path`, whose file is `id`, by the rules.
    fn check_removal(&self, world: &World, path: &Path, id: usize, set_by: Who) {
        let file = &world.files[id];
        let other_names = world.names_of(id) > 1;
        let own_and_untouched = file.made_by == Who::Us && file.written_by == Who::Us;
        // The temporary file of a publish is the caller's, made for this; once its content
        // had the name of the target, its name goes, also when another program replaced
        // the target since: the last writer wins.
        let published_temporary = self.case.call == Call::Publish
            && path == self.source
            && self.published.get()
            && file.written_by != Who::Them;
        if published_temporary {
            return;
        }
        if set_by == Who::Them {
            self.broke(format!(
                "removed {}, a name another program gave",
                path.display()
            ));
        } else if !other_names && !own_and_untouched {
            self.broke(format!(
                "removed {}, the last name of a file the write did not make",
                path.display()
            ));
        }
    }

    /// Checks that the write gives the file `id` the name `to`, replacing what had it.
    fn check_naming(&self, world: &World, id: usize, to: &Path, replaced: Option<Entry>) {
        if to == self.target {
            if Some(id) == self.content.get() {
                if !world.files[id].synced {
                    self.broke("named the target before its content was on the disk".to_owned());
                }
                self.published.set(true);
            } else if !self.claims.borrow().contains(&id) {
                self.broke("named the target with a file that is not the content".to_owned());
            }
        }
        if let Some(Entry::File {
            id: replaced,
            set_by,
        }) = replaced
        {
            let file = &world.files[replaced];
            let own_claim = self.claims.borrow().contains(&replaced)
                && file.written_by == Who::Us
                && file.content.is_empty()
                && set_by == Who::Us;
            let allowed = own_claim || (self.overwrite() && to == self.target);
            if !allowed {
                self.broke(format!(
                    "replaced {}, which the write may not replace",
                    to.display()
                ));
            }
        }
    }
}

/// The temporary file of a write in the model.
struct Handle<'a> {
    model: &'a Model,
    id: usize,
}

impl Write for Handle<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut world = self.model.world.borrow_mut();
        let file = &mut world.files[self.id];
        file.content.extend_from_slice(bytes);
        file.synced = false;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Temporary for Handle<'_> {
    fn sync(&mut self) -> io::Result<()> {
        let id = self.id;
        self.model.step("flushing the temporary file", || {
            self.model.world.borrow_mut().files[id].synced = true;
            Ok(())
        })
    }

    fn identity(&self) -> Option<Identity> {
        self.model.known(self.id)
    }
}

/// The error of a step that fails.
fn refused(label: &str) -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, format!("{label} was refused"))
}

/// The error of a step another program holds up for a moment: a sharing violation on
/// Windows, a busy resource elsewhere. The write path tries such a step again.
fn held_up() -> io::Error {
    #[cfg(windows)]
    let error = io::Error::from_raw_os_error(32);
    #[cfg(not(windows))]
    let error = io::Error::from(ErrorKind::ResourceBusy);
    error
}

/// The error of every call to a drive that cannot be reached: on Windows
/// `ERROR_BAD_NETPATH`, which the standard library reports with the kind of a missing file.
fn unreachable_drive() -> io::Error {
    #[cfg(windows)]
    let error = io::Error::from_raw_os_error(53);
    #[cfg(not(windows))]
    let error = io::Error::from(ErrorKind::HostUnreachable);
    error
}

/// The error of a step that took effect: one that ends it, or for the outcomes with `Held`
/// one that makes the write try it again.
fn lost(label: &str, choice: Choice) -> io::Error {
    if matches!(choice, Choice::LostHeld | Choice::LostHeldThenAct) {
        held_up()
    } else {
        io::Error::other(format!("the answer to {label} was lost"))
    }
}

/// How the model and its play on the disk try a step again: as long as it is held up, with
/// no pause, so that the sequence alone decides how often.
const TRY_AGAIN: RetryLimits = RetryLimits {
    total: std::time::Duration::from_secs(3600),
    first_pause: std::time::Duration::ZERO,
    longest_pause: std::time::Duration::ZERO,
};

fn not_found() -> io::Error {
    io::Error::from(ErrorKind::NotFound)
}

impl Disk for Model {
    fn create_temporary(&self, path: &Path) -> io::Result<Box<dyn Temporary + '_>> {
        let id = self.step("creating the temporary file", || {
            let mut world = self.world.borrow_mut();
            if world.names.contains_key(path) {
                return Err(ErrorKind::AlreadyExists.into());
            }
            let id = world.new_file(b"", true, Who::Us);
            world.names.insert(
                path.to_path_buf(),
                Entry::File {
                    id,
                    set_by: Who::Us,
                },
            );
            // Also when the answer is lost, this is the file of the write.
            self.content.set(Some(id));
            Ok(id)
        })?;
        Ok(Box::new(Handle { model: self, id }))
    }

    fn claim(&self, path: &Path) -> io::Result<Option<Identity>> {
        self.step("claiming the name", || {
            let mut world = self.world.borrow_mut();
            match world.names.get(path) {
                // A folder answers "access denied", as on Windows.
                Some(Entry::Folder) => return Err(ErrorKind::PermissionDenied.into()),
                Some(Entry::File { .. }) => return Err(ErrorKind::AlreadyExists.into()),
                None => {}
            }
            let id = world.new_file(b"", true, Who::Us);
            world.names.insert(
                path.to_path_buf(),
                Entry::File {
                    id,
                    set_by: Who::Us,
                },
            );
            self.claims.borrow_mut().insert(id);
            self.ours_changed(path);
            Ok(self.known(id))
        })
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.step("flushing a file", || {
            let mut world = self.world.borrow_mut();
            match world.names.get(path) {
                Some(Entry::File { id, .. }) => {
                    let id = *id;
                    world.files[id].synced = true;
                    Ok(())
                }
                Some(Entry::Folder) => Err(ErrorKind::PermissionDenied.into()),
                None => Err(not_found()),
            }
        })
    }

    fn link(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        self.step("linking", || {
            if self.case.naming != Naming::Links {
                return Err(ErrorKind::Unsupported.into());
            }
            let mut world = self.world.borrow_mut();
            let id = self.source_at(&world, from, source)?;
            if world.names.contains_key(to) {
                return Err(ErrorKind::AlreadyExists.into());
            }
            world.names.insert(
                to.to_path_buf(),
                Entry::File {
                    id,
                    set_by: Who::Us,
                },
            );
            self.ours_changed(to);
            self.check_naming(&world, id, to, None);
            Ok(())
        })
    }

    fn rename_free(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        // Where the system has no such rename, it answers at once, without a step.
        if self.case.naming != Naming::RenameFree {
            return Err(ErrorKind::Unsupported.into());
        }
        self.step("renaming without replacing", || {
            let mut world = self.world.borrow_mut();
            let id = self.source_at(&world, from, source)?;
            if world.names.contains_key(to) {
                return Err(ErrorKind::AlreadyExists.into());
            }
            world.names.remove(from);
            world.names.insert(
                to.to_path_buf(),
                Entry::File {
                    id,
                    set_by: Who::Us,
                },
            );
            self.ours_changed(from);
            self.ours_changed(to);
            self.check_naming(&world, id, to, None);
            Ok(())
        })
    }

    fn rename(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        self.step("renaming", || {
            let mut world = self.world.borrow_mut();
            let id = self.source_at(&world, from, source)?;
            let replaced = match world.names.get(to) {
                Some(Entry::Folder) => return Err(ErrorKind::PermissionDenied.into()),
                other => other.copied(),
            };
            world.names.remove(from);
            world.names.insert(
                to.to_path_buf(),
                Entry::File {
                    id,
                    set_by: Who::Us,
                },
            );
            self.ours_changed(from);
            self.ours_changed(to);
            self.check_naming(&world, id, to, replaced);
            Ok(())
        })
    }

    fn remove(&self, path: &Path, file: Identity, keep: Option<&Path>) -> io::Result<Removal> {
        let removal = self.step("removing", || {
            let mut world = self.world.borrow_mut();
            match world.names.get(path).copied() {
                Some(Entry::File { id, set_by }) => {
                    if self.known(id) != Some(file) {
                        return Ok(Removal::Other);
                    }
                    if let Some(keep) = keep
                        && world.file_at(keep).and_then(|kept| self.known(kept)) != Some(file)
                    {
                        return Ok(Removal::Alone);
                    }
                    self.check_removal(&world, path, id, set_by);
                    world.names.remove(path);
                    self.ours_changed(path);
                    Ok(Removal::Removed)
                }
                Some(Entry::Folder) => Err(ErrorKind::PermissionDenied.into()),
                None => Err(not_found()),
            }
        });
        if matches!(removal, Ok(Removal::Alone)) {
            self.alone.set(true);
        }
        removal
    }

    fn look(&self, path: &Path) -> io::Result<Found> {
        if self.away.get() {
            return Err(unreachable_drive());
        }
        let world = self.world.borrow();
        match world.names.get(path) {
            Some(Entry::File { id, .. }) => Ok(Found::File {
                length: u64::try_from(world.files[*id].content.len()).unwrap_or(u64::MAX),
            }),
            Some(Entry::Folder) => Ok(Found::Folder),
            None => Err(not_found()),
        }
    }

    fn is_folder(&self, path: &Path) -> bool {
        !self.away.get() && matches!(self.world.borrow().names.get(path), Some(Entry::Folder))
    }

    fn identity(&self, path: &Path) -> io::Result<Identity> {
        if self.away.get() {
            return Err(unreachable_drive());
        }
        let world = self.world.borrow();
        let id = world.file_at(path).ok_or_else(not_found)?;
        self.known(id)
            .ok_or_else(|| io::Error::from(ErrorKind::Unsupported))
    }

    fn pin(&self, _path: &Path, _file: Identity) -> Pin {
        // No file of the model ever gets the number of another one.
        Pin::default()
    }

    fn sync_folder(&self, _path: &Path) -> io::Result<()> {
        self.step("flushing the folder", || Ok(()))
    }
}

/// Whether `name` is the name of a temporary file of `target`, or the name such a file gets
/// when it is the only name of what was written.
fn is_temporary_or_kept(name: &std::ffi::OsStr, target: &std::ffi::OsStr) -> bool {
    is_temporary_of(name, target) || is_kept_of(name, target)
}

/// Whether `name` is the name a temporary file of `target` gets when it is the only name of
/// what was written.
fn is_kept_of(name: &std::ffi::OsStr, target: &std::ffi::OsStr) -> bool {
    let temporary = Path::new(name).with_extension("");
    temporary.file_name().is_some_and(|temporary| {
        is_temporary_of(temporary, target) && kept_name(Path::new(temporary)) == Path::new(name)
    })
}

/// Whether the file `id` is an empty file the write made to claim the target, and nobody
/// else wrote into it: a claim another program wrote into holds its data and is its.
fn is_claim(world: &World, claims: &BTreeSet<usize>, id: usize) -> bool {
    claims.contains(&id) && world.files[id].written_by == Who::Us
}

/// Whether the file `id` was made by the write and written by nobody else.
fn own_and_untouched(world: &World, id: usize) -> bool {
    let file = &world.files[id];
    file.made_by == Who::Us && file.written_by == Who::Us
}

impl Model {
    /// What tells the file `id` apart, as the system says it: its number, which no other
    /// file has and writing does not change; nothing where the system says nothing.
    fn known(&self, id: usize) -> Option<Identity> {
        self.case
            .known
            .then(|| Identity::from_parts([u64::try_from(id).unwrap_or(u64::MAX), 0, 0, 0]))
    }

    /// The file named `from`, if it is the file `source`: the check every step that moves
    /// or names a file makes together with the step.
    fn source_at(&self, world: &World, from: &Path, source: Option<Identity>) -> io::Result<usize> {
        let id = world.file_at(from).ok_or_else(not_found)?;
        match source {
            Some(source) if self.known(id) != Some(source) => Err(source_replaced()),
            _ => Ok(id),
        }
    }
}

/// What a call returned, in one form for all three calls.
enum Outcome {
    Done(Option<Written>),
    Refused(WriteError),
}

/// Runs the call of `model` on it.
fn run(model: &Model) -> Outcome {
    let filling =
        |file: &mut dyn Write| model.step("filling the temporary file", || file.write_all(NEW));
    run_call(
        model.case.call,
        model,
        &model.target,
        &model.source,
        &filling,
    )
}

/// Runs `call` on `disk`, with `target` and `source`; `filling` is the step that writes the
/// new content into the temporary file of a write.
fn run_call(
    call: Call,
    disk: &dyn Disk,
    target: &Path,
    source: &Path,
    filling: &dyn Fn(&mut dyn Write) -> io::Result<()>,
) -> Outcome {
    let limits = TRY_AGAIN;
    match call {
        Call::Write { overwrite } => {
            let fill = |file: &mut dyn Write| -> Result<u64, Failed> {
                let half = NEW.len() / 2;
                filling(&mut *file)
                    .map(|()| u64::try_from(NEW.len()).unwrap_or(0))
                    .map_err(|error| {
                        // A fill that fails has written a part.
                        let _ = file.write_all(&NEW[..half]);
                        Failed::new("writing the temporary file", error)
                    })
            };
            let options = WriteOptions { overwrite };
            match write_through_temporary_with(target, options, &limits, disk, fill) {
                Ok(written) => Outcome::Done(Some(written)),
                Err(error) => Outcome::Refused(error),
            }
        }
        Call::Publish => match publish_temporary_file_with(source, target, &limits, disk) {
            Ok(written) => Outcome::Done(Some(written)),
            Err(error) => Outcome::Refused(error),
        },
        Call::Rename { overwrite } => {
            let options = WriteOptions { overwrite };
            match rename_file_with(source, target, options, &limits, disk) {
                Ok(()) => Outcome::Done(None),
                Err(error) => Outcome::Refused(error),
            }
        }
    }
}

/// What a call returned, in a form that both file systems give alike.
fn summary(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Done(written) => format!(
            "done, left over: {}",
            written
                .as_ref()
                .is_some_and(|written| written.left_over.is_some())
        ),
        Outcome::Refused(error) => format!(
            "{} {:?}, left over: {}",
            error.code(),
            error.stage(),
            error.left_over().is_some()
        ),
    }
}

/// Checks the state after the call against what it returned.
fn check_end(model: &Model, outcome: &Outcome) {
    model.check_stop("the end");
    let world = model.world.borrow();
    let content = model.content.get();
    let claims = model.claims.borrow();
    let at_target = match world.names.get(&model.target) {
        Some(Entry::File { id, .. }) => Some(*id),
        _ => None,
    };
    let target_is_content = content.is_some() && at_target == content;
    let touched = model.target_last_by_them.get();
    let source_touched =
        matches!(model.case.call, Call::Rename { .. }) && model.source_last_by_them.get();
    let reported: Vec<PathBuf> = match outcome {
        Outcome::Done(Some(written)) => written
            .left_over
            .iter()
            .map(|left| PathBuf::from(&left.path))
            .collect(),
        Outcome::Done(None) => Vec::new(),
        Outcome::Refused(error) => error
            .left_over()
            .iter()
            .map(|left| PathBuf::from(&left.path))
            .collect(),
    };
    for path in &reported {
        let held = world.file_at(path);
        // On a drive that cannot be reached a file that may stay is named.
        if (held.is_none() || held != content) && !model.away.get() {
            model.broke(format!(
                "reported {} as left over, which it is not",
                path.display()
            ));
        }
    }
    let stage = match outcome {
        Outcome::Done(_) => None,
        Outcome::Refused(error) => Some(error.stage()),
    };
    // The only name of the content is never reported as something to clear away.
    if model.alone.get() {
        let left_over = match outcome {
            Outcome::Done(written) => written
                .as_ref()
                .and_then(|written| written.left_over.as_ref()),
            Outcome::Refused(error) => error.left_over(),
        };
        if left_over.is_some_and(|left| !left.is_only_name()) {
            model.broke("reported the only name of the content as a left-over".to_owned());
        }
    }
    // What the target holds.
    match stage {
        None | Some(WriteStage::Unclear) => {
            let certain = stage.is_none() || !(source_touched || model.away.get());
            if !target_is_content && !touched && certain {
                model.broke(format!(
                    "{stage:?}: the target does not hold the new content"
                ));
            }
            if target_is_content
                && let Some(id) = content
                && world.files[id].written_by != Who::Them
                && world.files[id].content != NEW
            {
                model.broke("the target holds a part of the new content".to_owned());
            }
        }
        Some(WriteStage::NothingWritten | WriteStage::TargetUnchanged) => {
            if target_is_content {
                model.broke(format!("{stage:?}: the target holds the new content"));
            }
            if at_target.is_some_and(|id| is_claim(&world, &claims, id)) {
                model.broke(format!("{stage:?}: the target holds an empty claim"));
            }
        }
        Some(WriteStage::EmptyTarget) => {
            let certain = !touched && !model.away.get();
            if certain && !at_target.is_some_and(|id| is_claim(&world, &claims, id)) {
                model.broke("EmptyTarget: the target holds no empty claim".to_owned());
            }
        }
        Some(WriteStage::BothNames) => {
            let source_is_content = content.is_some() && world.file_at(&model.source) == content;
            let changed_since = touched || source_touched;
            if !matches!(model.case.call, Call::Rename { .. })
                || (!changed_since && (!target_is_content || !source_is_content))
            {
                model.broke("BothNames: the file does not have both names".to_owned());
            }
        }
    }
    if stage == Some(WriteStage::NothingWritten)
        && world
            .files
            .iter()
            .enumerate()
            .any(|(id, file)| file.made_by == Who::Us && world.names_of(id) > 0)
    {
        model.broke("NothingWritten: a file of the write is there".to_owned());
    }
    // Every name is accounted for.
    for (name, entry) in &world.names {
        let Entry::File { id, .. } = entry else {
            continue;
        };
        let is_content = Some(*id) == content;
        let is_claim = is_claim(&world, &claims, *id);
        if !is_content && !is_claim {
            if own_and_untouched(&world, *id) {
                model.broke(format!(
                    "{} is a file of the write nobody was told of",
                    name.display()
                ));
            }
            continue;
        }
        let accounted = if name == &model.target {
            if is_claim {
                stage == Some(WriteStage::EmptyTarget)
            } else {
                matches!(
                    stage,
                    None | Some(WriteStage::Unclear | WriteStage::BothNames)
                )
            }
        } else if name == &model.source {
            match model.case.call {
                // The temporary file of a publish is left to the caller after a failure, and
                // goes or is reported after success.
                Call::Publish => stage.is_some() || reported.contains(name),
                // While the drive can be reached, the write knows which name the file has.
                Call::Rename { .. } => {
                    stage.is_some() && (stage != Some(WriteStage::Unclear) || model.away.get())
                }
                Call::Write { .. } => false,
            }
        } else {
            reported.contains(name)
        };
        if !accounted {
            model.broke(format!(
                "{} holds {} after {stage:?}, and nobody was told",
                name.display(),
                if is_claim {
                    "an empty claim"
                } else {
                    "the content"
                }
            ));
        }
    }
}

/// The trace of a run, for a message.
fn trace(model: &Model) -> String {
    let mut parts = Vec::new();
    for (label, choice, act) in model.script.borrow().iter() {
        parts.push(format!("{label}: {choice:?}"));
        if let Some(act) = act {
            parts.push(format!("then another program: {act:?}"));
        }
    }
    parts.join(" -> ")
}

/// What a call returned, in full, for a message.
fn returned(outcome: &Outcome) -> String {
    match outcome {
        Outcome::Done(written) => format!("Ok({written:?})"),
        Outcome::Refused(error) => format!("Err({:?}: {error})", error.stage()),
    }
}

/// What enumerating every sequence of one case found.
#[derive(Debug, Default)]
struct Tally {
    sequences: usize,
    longest: usize,
    refused: usize,
    stops_with_claim: usize,
}

/// Runs every sequence of step outcomes of `case` within the bounds `most`, hands every run
/// to `visit`, and returns how many sequences there were and every broken rule, each with
/// its sequence.
fn enumerate(
    case: Case,
    most: Bounds,
    mut visit: impl FnMut(&Model, &Outcome),
) -> (Tally, Vec<String>) {
    let mut tally = Tally::default();
    let mut broken = Vec::new();
    let mut prefix: Vec<usize> = Vec::new();
    loop {
        let model = Model::new(case, prefix.clone(), most);
        let outcome = run(&model);
        check_end(&model, &outcome);
        if model.repeated.get().is_none() {
            tally.sequences += 1;
            tally.longest = tally.longest.max(model.steps.get());
            tally.refused += usize::from(matches!(outcome, Outcome::Refused(_)));
            tally.stops_with_claim += model.stops_with_claim.get();
            visit(&model, &outcome);
        }
        for rule in model.broken.borrow().iter() {
            broken.push(format!(
                "{case:?}: {rule}\n    {}\n    {}",
                trace(&model),
                returned(&outcome)
            ));
        }
        // The next sequence: the last choice that has an option left takes the next one. The
        // choices after a sequence began to repeat another one are choices of that one.
        let taken = model.taken.borrow();
        let own = model.repeated.get().unwrap_or(taken.len());
        match (0..own)
            .rev()
            .find(|&choice| taken[choice].index + 1 < taken[choice].count)
        {
            Some(choice) => {
                prefix = taken[..choice]
                    .iter()
                    .map(|decision| decision.index)
                    .collect();
                prefix.push(taken[choice].index + 1);
            }
            None => break,
        }
    }
    (tally, broken)
}

/// Every case: each call, each way of naming a new file, each start, and with and without
/// a system that tells files apart.
fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for known in [true, false] {
        for naming in [Naming::Links, Naming::RenameFree, Naming::Claim] {
            for start in [Start::Free, Start::File, Start::Folder] {
                for call in [
                    Call::Write { overwrite: false },
                    Call::Write { overwrite: true },
                    Call::Publish,
                    Call::Rename { overwrite: false },
                    Call::Rename { overwrite: true },
                ] {
                    cases.push(Case {
                        call,
                        naming,
                        start,
                        known,
                    });
                }
            }
        }
    }
    cases
}

#[test]
fn every_sequence_of_step_outcomes_keeps_the_rules_part_1_of_4() {
    keeps_the_rules(ANSWERS_ARRIVE, 0, 4);
}

#[test]
fn every_sequence_of_step_outcomes_keeps_the_rules_part_2_of_4() {
    keeps_the_rules(ANSWERS_ARRIVE, 1, 4);
}

#[test]
fn every_sequence_of_step_outcomes_keeps_the_rules_part_3_of_4() {
    keeps_the_rules(ANSWERS_ARRIVE, 2, 4);
}

#[test]
fn every_sequence_of_step_outcomes_keeps_the_rules_part_4_of_4() {
    keeps_the_rules(ANSWERS_ARRIVE, 3, 4);
}

/// A step that takes effect and reports an error, alone and together with another program
/// that acts at any two moments: the stage of the error is still true, nothing of another
/// program is replaced or removed, and nothing stays unnamed.
#[test]
fn every_sequence_with_a_lost_answer_keeps_the_rules() {
    keeps_the_rules(ONE_ANSWER_LOST, 0, 1);
}

/// The connection to the drive drops while a step is under way and does not come back: the
/// write cannot look at the names any more, and must not say that nothing changed.
#[test]
fn every_sequence_whose_drive_goes_away_keeps_the_rules() {
    let drive_goes_away = Bounds {
        acts: 1,
        away: true,
        ..ONE_ANSWER_LOST
    };
    keeps_the_rules(drive_goes_away, 0, 1);
}

/// Plays every sequence within the bounds `most` of every case whose number is `part` modulo
/// `parts`: the parts of a long test are tests of their own, which run beside each other.
fn keeps_the_rules(most: Bounds, part: usize, parts: usize) {
    let mut total = 0;
    let mut broken = Vec::new();
    for case in cases().into_iter().skip(part).step_by(parts) {
        let (tally, found) = enumerate(case, most, |_, _| {});
        eprintln!(
            "{case:?}: {} sequences, up to {} steps, {} refused, {} stops with an empty claim",
            tally.sequences, tally.longest, tally.refused, tally.stops_with_claim
        );
        // A folder under the target name is refused before the first step, and so is a
        // move on a system that cannot say which file a name holds.
        let refused_at_once = case.start == Start::Folder
            || (!case.known && matches!(case.call, Call::Rename { .. }));
        assert!(tally.sequences > 1 || refused_at_once, "{case:?}");
        total += tally.sequences;
        broken.extend(found);
    }
    eprintln!("{total} sequences in all");
    assert!(
        broken.is_empty(),
        "{} broken rules, the first ones:\n{}",
        broken.len(),
        broken
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// The same sequence of step outcomes, played on the real file system in a folder of its
/// own, to show that the model behaves as the file system does.
struct RealRun {
    case: Case,
    folder: PathBuf,
    target: PathBuf,
    source: PathBuf,
    script: Vec<(&'static str, Choice, Option<Act>)>,
    next: Cell<usize>,
    differs: RefCell<Vec<String>>,
}

impl RealRun {
    fn new(case: Case, script: Vec<(&'static str, Choice, Option<Act>)>, number: usize) -> Self {
        let folder =
            std::env::temp_dir().join(format!("easylabs-ir-model-{}-{number}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let target = folder.join("target.json");
        let source = match case.call {
            Call::Publish => folder.join(".target.json.1.1.tmp"),
            _ => folder.join("source.json"),
        };
        match case.start {
            Start::Free => {}
            Start::File => std::fs::write(&target, OLD).unwrap(),
            Start::Folder => std::fs::create_dir(&target).unwrap(),
        }
        if !matches!(case.call, Call::Write { .. }) {
            std::fs::write(&source, NEW).unwrap();
        }
        Self {
            case,
            folder,
            target,
            source,
            script,
            next: Cell::new(0),
            differs: RefCell::new(Vec::new()),
        }
    }

    /// Takes the next step of the script, which has to be `label`.
    fn step<T>(
        &self,
        label: &'static str,
        perform: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let index = self.next.get();
        self.next.set(index + 1);
        let Some(&(expected, choice, act)) = self.script.get(index) else {
            self.differs
                .borrow_mut()
                .push(format!("step {index} ({label}) is not in the model"));
            return perform();
        };
        if expected != label {
            self.differs
                .borrow_mut()
                .push(format!("step {index} is {label}, in the model {expected}"));
        }
        let result = match choice {
            Choice::Fails | Choice::FailsThenAct => Err(refused(label)),
            Choice::Held | Choice::HeldThenAct => Err(held_up()),
            Choice::Succeeds | Choice::ThenAct => perform(),
            Choice::Lost | Choice::LostThenAct | Choice::LostHeld | Choice::LostHeldThenAct => {
                perform().and_then(|_| Err(lost(label, choice)))
            }
        };
        if let Some(act) = act {
            self.act(act);
        }
        result
    }

    fn act(&self, act: Act) {
        let place = |place: Place| match place {
            Place::Target => &self.target,
            Place::Source => &self.source,
        };
        let theirs = self.folder.join("theirs.part");
        let content = match act {
            Act::CreateEmpty(_) | Act::ReplaceEmpty(_) => &b""[..],
            _ => THEIRS,
        };
        let done = match act {
            Act::Create(at) | Act::CreateEmpty(at) => patient(|| {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(place(at))
            })
            .and_then(|mut file| file.write_all(content)),
            Act::Replace(at) | Act::ReplaceEmpty(at) => std::fs::write(&theirs, content)
                .and_then(|()| patient(|| std::fs::rename(&theirs, place(at)))),
            Act::Remove(at) => patient(|| std::fs::remove_file(place(at))),
            Act::Scribble(at) => patient(|| {
                std::fs::OpenOptions::new()
                    .write(true)
                    .truncate(true)
                    .open(place(at))
            })
            .and_then(|mut file| file.write_all(SCRIBBLED)),
            Act::Folder(at) => patient(|| std::fs::create_dir(place(at))),
        };
        if let Err(error) = done {
            self.differs
                .borrow_mut()
                .push(format!("the act {act:?} failed: {error}"));
        }
    }

    /// The names of the folder with what they hold, temporary names without their numbers.
    fn state(&self) -> BTreeMap<String, String> {
        let mut state = BTreeMap::new();
        for entry in std::fs::read_dir(&self.folder).unwrap() {
            let entry = entry.unwrap();
            let name = shown_entry(&entry.file_name().to_string_lossy());
            let held = if entry.file_type().unwrap().is_dir() {
                "a folder".to_owned()
            } else {
                String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()).into_owned()
            };
            state.insert(name, held);
        }
        state
    }
}

impl Drop for RealRun {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Runs `step` again while another program, such as a virus scanner, holds a file for a
/// moment (access denied, a sharing or a lock violation on Windows), for at most two
/// seconds.
fn patient<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let started = std::time::Instant::now();
    loop {
        match step() {
            Err(error)
                if matches!(error.raw_os_error(), Some(5 | 32 | 33))
                    && started.elapsed() < std::time::Duration::from_secs(2) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// `name` with the numbers of a temporary name left out.
fn shown_entry(name: &str) -> String {
    let (entry, target) = (
        std::ffi::OsStr::new(name),
        std::ffi::OsStr::new("target.json"),
    );
    if is_temporary_of(entry, target) {
        ".target.json.N.N.tmp".to_owned()
    } else if is_kept_of(entry, target) {
        ".target.json.N.N.tmp.kept".to_owned()
    } else {
        name.to_owned()
    }
}

/// The temporary file of a write on the real file system, whose flush is a step.
struct RealHandle<'a> {
    run: &'a RealRun,
    file: Box<dyn Temporary + 'static>,
}

impl Write for RealHandle<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Temporary for RealHandle<'_> {
    fn sync(&mut self) -> io::Result<()> {
        let file = &mut self.file;
        self.run.step("flushing the temporary file", || file.sync())
    }

    fn identity(&self) -> Option<Identity> {
        self.file.identity().filter(|_| self.run.case.known)
    }
}

impl Disk for RealRun {
    fn create_temporary(&self, path: &Path) -> io::Result<Box<dyn Temporary + '_>> {
        let file = self.step("creating the temporary file", || {
            crate::disk::create_locked(path)
        })?;
        Ok(Box::new(RealHandle {
            run: self,
            file: Box::new(file),
        }))
    }

    fn claim(&self, path: &Path) -> io::Result<Option<Identity>> {
        self.step("claiming the name", || REAL.claim(path))
            .map(|claim| claim.filter(|_| self.case.known))
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        self.step("flushing a file", || patient(|| REAL.sync_file(path)))
    }

    fn link(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        self.step("linking", || {
            if self.case.naming == Naming::Links {
                patient(|| REAL.link(from, source, to))
            } else {
                Err(ErrorKind::Unsupported.into())
            }
        })
    }

    fn rename_free(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        if self.case.naming != Naming::RenameFree {
            return Err(ErrorKind::Unsupported.into());
        }
        self.step("renaming without replacing", || {
            patient(|| REAL.rename_free(from, source, to))
        })
    }

    fn rename(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        self.step("renaming", || patient(|| REAL.rename(from, source, to)))
    }

    fn remove(&self, path: &Path, file: Identity, keep: Option<&Path>) -> io::Result<Removal> {
        self.step("removing", || patient(|| REAL.remove(path, file, keep)))
    }

    fn look(&self, path: &Path) -> io::Result<Found> {
        REAL.look(path)
    }

    fn is_folder(&self, path: &Path) -> bool {
        REAL.is_folder(path)
    }

    fn identity(&self, path: &Path) -> io::Result<Identity> {
        if self.case.known {
            REAL.identity(path)
        } else {
            Err(ErrorKind::Unsupported.into())
        }
    }

    fn pin(&self, path: &Path, file: Identity) -> Pin {
        REAL.pin(path, file)
    }

    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        self.step("flushing the folder", || REAL.sync_folder(path))
    }
}

/// The names of the model with what they hold, as [`RealRun::state`] gives them.
fn model_state(model: &Model) -> BTreeMap<String, String> {
    let world = model.world.borrow();
    world
        .names
        .iter()
        .map(|(name, entry)| {
            let shown = shown_entry(&name.file_name().unwrap_or_default().to_string_lossy());
            let held = match entry {
                Entry::File { id, .. } => {
                    String::from_utf8_lossy(&world.files[*id].content).into_owned()
                }
                Entry::Folder => "a folder".to_owned(),
            };
            (shown, held)
        })
        .collect()
}

#[test]
fn the_model_behaves_as_the_real_file_system_part_1_of_4() {
    behaves_as_the_disk(ONE_ACT, 0, 4);
}

#[test]
fn the_model_behaves_as_the_real_file_system_part_2_of_4() {
    behaves_as_the_disk(ONE_ACT, 1, 4);
}

#[test]
fn the_model_behaves_as_the_real_file_system_part_3_of_4() {
    behaves_as_the_disk(ONE_ACT, 2, 4);
}

#[test]
fn the_model_behaves_as_the_real_file_system_part_4_of_4() {
    behaves_as_the_disk(ONE_ACT, 3, 4);
}

#[test]
fn the_model_behaves_as_the_real_file_system_when_an_answer_is_lost() {
    let nobody_acts = Bounds {
        acts: 0,
        ..ONE_ANSWER_LOST
    };
    behaves_as_the_disk(nobody_acts, 0, 1);
}

/// Plays every sequence within the bounds `most` on the model and on the disk, and compares
/// what the call returned and what the names hold: for every case whose number is `part`
/// modulo `parts`, as in [`keeps_the_rules`].
///
/// A virus scanner or a search index may hold a file of the test for a moment, which no sequence
/// foresees. So a sequence that differs is played again. A difference between the model and the
/// disk is there every time.
fn behaves_as_the_disk(most: Bounds, part: usize, parts: usize) {
    /// How often a sequence is played before what differs counts.
    const PLAYS: usize = 3;
    /// Several tests play at the same time in one program: every folder has its own number.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let mut played = 0;
    let mut differs = Vec::new();
    // Every way of naming this system has; a system that cannot tell files apart only with
    // hard links, the way where it matters most.
    let here = cases().into_iter().filter(|case| {
        (cfg!(windows) || case.naming != Naming::RenameFree)
            && (case.known || case.naming == Naming::Links)
    });
    for case in here.skip(part).step_by(parts) {
        let (_, broken) = enumerate(case, most, |model, outcome| {
            played += 1;
            let play = || {
                let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let real = RealRun::new(case, model.script.borrow().clone(), number);
                let filling = |file: &mut dyn Write| {
                    real.step("filling the temporary file", || file.write_all(NEW))
                };
                let real_outcome = run_call(case.call, &real, &real.target, &real.source, &filling);
                let mut found = real.differs.borrow().clone();
                if real.next.get() != model.script.borrow().len() {
                    found.push(format!(
                        "{} steps on the disk, {} in the model",
                        real.next.get(),
                        model.script.borrow().len()
                    ));
                }
                if summary(outcome) != summary(&real_outcome) {
                    found.push(format!(
                        "the model returned {}, the disk {}",
                        summary(outcome),
                        summary(&real_outcome)
                    ));
                }
                let (expected, got) = (model_state(model), real.state());
                if expected != got {
                    found.push(format!("the model holds {expected:?}, the disk {got:?}"));
                }
                found
            };
            let mut found = play();
            for _ in 1..PLAYS {
                if found.is_empty() {
                    break;
                }
                found = play();
            }
            for difference in found {
                differs.push(format!("{case:?}: {difference}\n    {}", trace(model)));
            }
        });
        assert!(broken.is_empty(), "{case:?}: {broken:?}");
    }
    eprintln!("{played} sequences played on the disk");
    assert!(played > 100, "{played}");
    assert!(
        differs.is_empty(),
        "{} differences, the first ones:\n{}",
        differs.len(),
        differs
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
