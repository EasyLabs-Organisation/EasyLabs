//! The machines the user entered, in `machines.json` in the settings folder of the user.
//!
//! Every change is a read, change and write under the lock file `machines.lock`, so two
//! programs that change the list at the same moment do not lose each other's change. Reading
//! needs no lock: the file is always replaced as a whole. A file that cannot be read is never
//! overwritten; the error says so.
//!
//! Every connection has a random identifier, which a run on the machine notes. Another address,
//! port, account or folder is another connection with another identifier. Who enters the old one
//! again gets its identifier back, so that its runs are found again: the list keeps the
//! identifiers of the connections it held before, each with a checksum over the identifier and
//! the connection, which does not say what the connection was. Two machines of the list with the
//! same connection have the same identifier.

use super::MachineError;
use crate::{RemotePath, SshTarget, limits::MAX_REMOTE_NAME_BYTES, random, remote_text};
use easylabs_ir::{
    Hardware, MAX_JSON_BYTES, SCHEMA_VERSION, WriteOptions, fingerprint, is_missing, read_bounded,
    write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    fs::{self, File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// The name of the list in the settings folder.
const LIST_FILE: &str = "machines.json";
/// The name of the lock file beside it.
const LOCK_FILE: &str = "machines.lock";
/// How long a change waits for the lock.
const LOCK_WAIT: Duration = Duration::from_secs(10);
/// How often the lock is tried while it waits.
const LOCK_POLL: Duration = Duration::from_millis(20);
/// The longest name of a machine, in characters.
const MAX_NAME_CHARACTERS: usize = 64;
/// The most machines the list holds.
const MAX_MACHINES: usize = 256;
/// The most connections of before the list remembers; the oldest goes first.
const MAX_FORMER: usize = 1_024;
/// The longest identifier of a connection, in bytes.
const MAX_ID_BYTES: usize = 64;

/// A machine of the list. Its debug output leaves out everything that says where it is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedMachine {
    /// The name the user gave it, unlike any other of the list also without regard to upper
    /// and lower case.
    pub name: String,
    /// The random identifier of the connection. The list gives it: what a caller that adds or
    /// changes a machine puts here does not count.
    pub id: String,
    /// [`SshTarget::host`].
    pub host: String,
    /// [`SshTarget::port`].
    pub port: u16,
    /// [`SshTarget::user`].
    pub user: String,
    /// [`SshTarget::key_file`].
    #[serde(default)]
    pub key_file: Option<PathBuf>,
    /// [`SshTarget::work_dir`].
    pub work_dir: String,
    /// What the last check found; none before the first, and once the connection was changed.
    #[serde(default)]
    pub check: Option<MachineCheck>,
}

/// What a check of a machine found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineCheck {
    /// When it was, in seconds since 1970-01-01 UTC.
    pub at_unix: i64,
    /// The system, as `uname -s` names it.
    pub system: String,
    /// The processor, as `uname -m` names it.
    pub architecture: String,
    /// The memory a program may use there, in MiB.
    pub memory_mib: u64,
    /// The graphics cards.
    pub cards: Vec<SavedCard>,
    /// Whether the driver of a graphics card is there but does not answer or finds no card. The
    /// machine counts as one without a card then.
    #[serde(default, skip_serializing_if = "is_false")]
    pub silent_driver: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl MachineCheck {
    /// The machine as the limits of a run see it.
    pub fn hardware(&self) -> Hardware {
        Hardware {
            memory_mib: self.memory_mib,
        }
    }
}

/// A graphics card of a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedCard {
    /// The name its driver gives: one line of text of the machine.
    pub name: String,
    /// Its memory, in MiB.
    pub memory_mib: u64,
}

/// The content of the file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListFile {
    schema_version: u32,
    machines: Vec<SavedMachine>,
    /// The connections of before, the newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    former: Vec<Former>,
}

/// A connection the list held before.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Former {
    /// Its identifier.
    id: String,
    /// [`mark_of`] it.
    mark: String,
}

/// The checksum over the identifier `id` and where `machine` is.
fn mark_of(id: &str, machine: &SavedMachine) -> String {
    let SavedMachine {
        host,
        port,
        user,
        work_dir,
        ..
    } = machine;
    // No part can hold a line break, so no two connections give the same text.
    fingerprint(format!("{id}\n{host}\n{port}\n{user}\n{work_dir}").as_bytes())
}

impl ListFile {
    /// Remembers the connection of `machine`, which leaves the list or is changed.
    fn keep(&mut self, machine: &SavedMachine) {
        self.former.retain(|former| former.id != machine.id);
        self.former.push(Former {
            id: machine.id.clone(),
            mark: mark_of(&machine.id, machine),
        });
        let too_many = self.former.len().saturating_sub(MAX_FORMER);
        self.former.drain(..too_many);
    }

    /// The identifier for the connection of `machine`: the one it has in the list under another
    /// name, the one it had before, or a new one.
    fn id_for(&self, machine: &SavedMachine) -> Result<String, MachineError> {
        let there = self
            .machines
            .iter()
            .find(|there| there.same_place(machine))
            .map(|there| &there.id);
        let before = || {
            let mut former = self.former.iter().rev();
            former
                .find(|former| former.mark == mark_of(&former.id, machine))
                .map(|former| &former.id)
        };
        match there.or_else(before) {
            Some(id) => Ok(id.clone()),
            None => random::uuid4().map_err(|_| MachineError::List {
                detail: "the system gave no random numbers".to_owned(),
            }),
        }
    }
}

impl fmt::Debug for SavedMachine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SavedMachine")
            .field("name", &self.name)
            .field("check", &self.check)
            .finish_non_exhaustive()
    }
}

impl SavedMachine {
    /// Checks every value without touching the machine or the disk, and returns where to
    /// connect.
    ///
    /// # Errors
    ///
    /// [`MachineError::Name`] for the name, and [`MachineError::Remote`] for the rest.
    pub fn target(&self) -> Result<SshTarget, MachineError> {
        check_name(&self.name)?;
        let target = SshTarget {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            key_file: self.key_file.clone(),
            work_dir: RemotePath::new(&self.work_dir)?,
        };
        target.check()?;
        // Every run gets a folder of its own below it, and removes that folder again.
        if target.work_dir.parent().is_none() {
            return Err(crate::RemoteError::InvalidRemotePath {
                reason: "the working folder has to lie at least two levels below /",
            }
            .into());
        }
        Ok(target)
    }

    /// Whether the two lead to the same folder of the same account.
    fn same_place(&self, other: &Self) -> bool {
        self.host == other.host
            && self.port == other.port
            && self.user == other.user
            && self.work_dir == other.work_dir
    }

    /// Whether the two lead to the same place in the same way.
    fn same_way(&self, other: &Self) -> bool {
        self.same_place(other) && self.key_file == other.key_file
    }

    fn is_named(&self, name: &str) -> bool {
        self.name.to_lowercase() == name.to_lowercase()
    }
}

/// Whether `name` can be the name of a machine: one short line of visible text.
fn check_name(name: &str) -> Result<(), MachineError> {
    let refused = |reason| Err(MachineError::Name { reason });
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARACTERS {
        return refused("it has to be 1 to 64 characters long");
    }
    if name.trim() != name {
        return refused("it may not begin or end with a space");
    }
    if name.chars().any(remote_text::is_unsafe) {
        return refused("it may not hold control characters or ones that turn text around");
    }
    Ok(())
}

/// The machines in the settings folder of the user.
#[derive(Debug, Clone)]
pub struct MachineList {
    folder: PathBuf,
}

impl MachineList {
    /// The list in the settings folder `folder`. Nothing is read or made yet.
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
        }
    }

    /// Every machine, in the order they were entered.
    pub fn all(&self) -> Result<Vec<SavedMachine>, MachineError> {
        self.read().map(|file| file.machines)
    }

    fn read(&self) -> Result<ListFile, MachineError> {
        let unusable = |detail: String| MachineError::List { detail };
        let path = self.folder.join(LIST_FILE);
        let limit = u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX);
        let bytes = match read_bounded(&path, limit) {
            Ok(bytes) => bytes,
            Err(_) if is_missing(&path) => {
                return Ok(ListFile {
                    schema_version: SCHEMA_VERSION,
                    machines: Vec::new(),
                    former: Vec::new(),
                });
            }
            Err(error) => return Err(unusable(error.to_string())),
        };
        let value = easylabs_ir::parse(&bytes).map_err(|error| unusable(error.to_string()))?;
        if !value.is_object() {
            return Err(unusable("expected an object with named fields".to_owned()));
        }
        let file = ListFile::deserialize(&value).map_err(|error| unusable(error.to_string()))?;
        if file.schema_version != SCHEMA_VERSION {
            return Err(unusable(format!(
                "it states version {}, this program reads version {SCHEMA_VERSION}",
                file.schema_version
            )));
        }
        for (index, machine) in file.machines.iter().enumerate() {
            machine
                .target()
                .map_err(|error| unusable(format!("a machine in it cannot be used: {error}")))?;
            if file.machines[..index]
                .iter()
                .any(|earlier| earlier.is_named(&machine.name))
            {
                return Err(unusable(
                    "it holds two machines of the same name".to_owned(),
                ));
            }
            // A run could not tell a connection without an identifier from any other.
            if machine.id.is_empty() || machine.id.len() > MAX_ID_BYTES {
                return Err(unusable(
                    "a machine in it has no usable identifier".to_owned(),
                ));
            }
            let texts_are_plain = machine.check.as_ref().is_none_or(|check| {
                [&check.system, &check.architecture]
                    .into_iter()
                    .chain(check.cards.iter().map(|card| &card.name))
                    .all(|text| remote_text::check_line(text, MAX_REMOTE_NAME_BYTES).is_ok())
            });
            if !texts_are_plain {
                return Err(unusable("a check holds text of several lines".to_owned()));
            }
        }
        Ok(file)
    }

    /// The machine named `name`, without regard to upper and lower case.
    pub fn get(&self, name: &str) -> Result<SavedMachine, MachineError> {
        self.all()?
            .into_iter()
            .find(|machine| machine.is_named(name))
            .ok_or(MachineError::Unknown)
    }

    /// Adds `machine`, which counts as not checked.
    pub fn add(&self, machine: &SavedMachine) -> Result<(), MachineError> {
        machine.target()?;
        self.change(|file| {
            let id = file.id_for(machine)?;
            let machines = &mut file.machines;
            if machines.iter().any(|there| there.is_named(&machine.name)) {
                return Err(MachineError::Exists);
            }
            if machines.len() >= MAX_MACHINES {
                return Err(MachineError::List {
                    detail: format!("it holds {MAX_MACHINES} machines already, the most it can"),
                });
            }
            machines.push(SavedMachine {
                id,
                check: None,
                ..machine.clone()
            });
            Ok(())
        })
    }

    /// Replaces the connection of the machine that has the name of `machine`. What the last
    /// check found stays only if the connection is the same, and so does its identifier, for
    /// which the key file does not count.
    pub fn replace(&self, machine: &SavedMachine) -> Result<(), MachineError> {
        machine.target()?;
        self.change(|file| {
            let before = named(&mut file.machines, &machine.name)?.clone();
            let id = if before.same_place(machine) {
                before.id.clone()
            } else {
                file.keep(&before);
                file.id_for(machine)?
            };
            *named(&mut file.machines, &machine.name)? = SavedMachine {
                id,
                check: before.check.clone().filter(|_| before.same_way(machine)),
                ..machine.clone()
            };
            Ok(())
        })
    }

    /// Removes the machine named `name`. Nothing on the machine changes.
    pub fn remove(&self, name: &str) -> Result<(), MachineError> {
        self.change(|file| {
            let gone = named(&mut file.machines, name)?.clone();
            file.keep(&gone);
            file.machines.retain(|machine| !machine.is_named(name));
            Ok(())
        })
    }

    /// Notes what a check of `machine` found; none if it failed. If its connection was changed
    /// or it was removed while the check went on, nothing is noted: it says nothing about what
    /// is entered now.
    pub fn note_check(
        &self,
        machine: &SavedMachine,
        check: Option<MachineCheck>,
    ) -> Result<(), MachineError> {
        self.change(|file| {
            if let Ok(there) = named(&mut file.machines, &machine.name)
                && there.same_way(machine)
            {
                there.check = check;
            }
            Ok(())
        })
    }

    /// Reads the list, has `change` change it and writes it, all under the lock.
    fn change(
        &self,
        change: impl FnOnce(&mut ListFile) -> Result<(), MachineError>,
    ) -> Result<(), MachineError> {
        let _lock = self.lock()?;
        let mut file = self.read()?;
        change(&mut file)?;
        let unusable = |detail: String| MachineError::List { detail };
        let mut bytes =
            serde_json::to_vec_pretty(&file).map_err(|error| unusable(error.to_string()))?;
        bytes.push(b'\n');
        if bytes.len() > MAX_JSON_BYTES {
            return Err(unusable(format!(
                "with this change it would be larger than the {MAX_JSON_BYTES} bytes it may hold"
            )));
        }
        // The list is replaced as a whole on purpose; the lock keeps other writers out.
        let overwrite = WriteOptions { overwrite: true };
        write_atomic(&self.folder.join(LIST_FILE), &bytes, overwrite)
            .map(drop)
            .map_err(|error| unusable(format!("it could not be written ({})", error.code())))
    }

    fn lock(&self) -> Result<File, MachineError> {
        let failed = |what: &str, error: &std::io::Error| MachineError::List {
            detail: format!("{what} failed ({})", error.kind()),
        };
        fs::create_dir_all(&self.folder)
            .map_err(|error| failed("making the settings folder", &error))?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.folder.join(LOCK_FILE))
            .map_err(|error| failed("opening its lock", &error))?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::Error(error)) => return Err(failed("locking it", &error)),
                Err(TryLockError::WouldBlock) if started.elapsed() < LOCK_WAIT => {
                    thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(MachineError::List {
                        detail: format!(
                            "another program has kept it in use for more than {} seconds",
                            LOCK_WAIT.as_secs()
                        ),
                    });
                }
            }
        }
    }
}

/// The machine of `machines` named `name`.
fn named<'a>(
    machines: &'a mut [SavedMachine],
    name: &str,
) -> Result<&'a mut SavedMachine, MachineError> {
    machines
        .iter_mut()
        .find(|machine| machine.is_named(name))
        .ok_or(MachineError::Unknown)
}

#[cfg(test)]
mod tests {
    use super::{LIST_FILE, MachineCheck, MachineList, SavedCard, SavedMachine};
    use crate::machines::MachineError;
    use std::path::PathBuf;

    /// A settings folder of its own for one test, removed at its end.
    struct Settings(PathBuf);

    impl Settings {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir()
                .join(format!("easylabs-machines-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn list(&self) -> MachineList {
            MachineList::new(&self.0)
        }
    }

    impl Drop for Settings {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn machine(name: &str) -> SavedMachine {
        SavedMachine {
            name: name.to_owned(),
            id: String::new(),
            host: "lab.example".to_owned(),
            port: 22,
            user: "anna".to_owned(),
            key_file: None,
            work_dir: "/home/anna/easylabs".to_owned(),
            check: None,
        }
    }

    fn check() -> MachineCheck {
        MachineCheck {
            at_unix: 1_766_400_000,
            system: "Linux".to_owned(),
            architecture: "x86_64".to_owned(),
            memory_mib: 32_000,
            cards: vec![SavedCard {
                name: "Card 1".to_owned(),
                memory_mib: 16_000,
            }],
            silent_driver: false,
        }
    }

    fn names(list: &MachineList) -> Vec<String> {
        let all = list.all().expect("list");
        all.into_iter().map(|machine| machine.name).collect()
    }

    #[test]
    fn a_settings_folder_that_is_a_file_holds_no_machines() {
        let settings = Settings::new("file");
        std::fs::write(&settings.0, b"mine").expect("file");
        let read = settings.list().all();
        let kept = std::fs::read(&settings.0);
        let _ = std::fs::remove_file(&settings.0);
        assert!(read.expect("no list").is_empty());
        assert_eq!(kept.expect("file"), b"mine");
    }

    #[test]
    fn machines_are_added_found_changed_and_removed() {
        let settings = Settings::new("change");
        let list = settings.list();
        assert!(names(&list).is_empty(), "no file is an empty list");
        assert!(!settings.0.exists(), "reading makes nothing");
        list.add(&machine("Attic")).expect("add");
        list.add(&machine("Cellar")).expect("add");
        assert_eq!(names(&list), ["Attic", "Cellar"]);
        assert_eq!(list.add(&machine("attic")), Err(MachineError::Exists));
        list.note_check(&machine("Attic"), Some(check()))
            .expect("note");
        assert_eq!(list.get("ATTIC").expect("get").check, Some(check()));
        // The same connection keeps what the check found, another one does not.
        list.replace(&machine("Attic")).expect("replace");
        assert!(list.get("Attic").expect("get").check.is_some());
        let moved = SavedMachine {
            port: 2222,
            ..machine("Attic")
        };
        list.replace(&moved).expect("replace");
        let entered = list.get("Attic").expect("get");
        assert!(entered.same_way(&moved));
        assert_eq!(entered.check, None);
        // A check of the connection before says nothing about this one.
        list.note_check(&machine("Attic"), Some(check()))
            .expect("note");
        assert_eq!(list.get("Attic").expect("get").check, None);
        list.remove("Attic").expect("remove");
        assert_eq!(names(&list), ["Cellar"]);
        assert_eq!(list.remove("Attic"), Err(MachineError::Unknown));
        assert_eq!(list.replace(&machine("Attic")), Err(MachineError::Unknown));
        list.note_check(&machine("Attic"), Some(check()))
            .expect("a check of a machine that is gone is dropped");
        assert_eq!(names(&list), ["Cellar"]);
    }

    #[test]
    fn a_connection_has_an_identifier_that_changes_with_it_and_comes_back_with_it() {
        let settings = Settings::new("identifier");
        let list = settings.list();
        let id = |name: &str| list.get(name).expect("get").id;
        list.add(&machine("Attic")).expect("add");
        let first = id("Attic");
        assert!(!first.is_empty());
        // The key says how to log in, not where.
        let other_key = SavedMachine {
            key_file: Some(settings.0.join("other-key")),
            ..machine("Attic")
        };
        list.replace(&other_key).expect("replace");
        assert_eq!(id("Attic"), first);
        let base = || machine("Attic");
        let mut seen = vec![first.clone()];
        for moved in [
            SavedMachine {
                host: "other.example".to_owned(),
                ..base()
            },
            SavedMachine {
                port: 2222,
                ..base()
            },
            SavedMachine {
                user: "berta".to_owned(),
                ..base()
            },
            SavedMachine {
                work_dir: "/home/anna/other".to_owned(),
                ..base()
            },
        ] {
            list.replace(&moved).expect("replace");
            let now = id("Attic");
            assert!(!seen.contains(&now), "{seen:?} {now}");
            seen.push(now);
        }
        // The old connection entered again is the old one, also after the machine was removed.
        list.replace(&machine("Attic")).expect("replace");
        assert_eq!(id("Attic"), first);
        list.remove("Attic").expect("remove");
        let text = std::fs::read_to_string(settings.0.join(LIST_FILE)).expect("list");
        assert!(!text.contains("lab.example"), "{text}");
        list.add(&machine("Attic")).expect("add");
        assert_eq!(id("Attic"), first);
    }

    #[test]
    fn a_silent_driver_is_kept_and_a_list_that_says_nothing_of_one_can_be_read() {
        let settings = Settings::new("driver");
        let list = settings.list();
        let text = || std::fs::read_to_string(settings.0.join(LIST_FILE)).expect("list");
        let noted = |check: MachineCheck| {
            list.note_check(&machine("Attic"), Some(check.clone()))
                .expect("note");
            assert_eq!(list.get("Attic").expect("get").check, Some(check));
        };
        list.add(&machine("Attic")).expect("add");
        noted(check());
        assert!(!text().contains("silent_driver"), "{}", text());
        noted(MachineCheck {
            cards: Vec::new(),
            silent_driver: true,
            ..check()
        });
        assert!(text().contains("silent_driver"), "{}", text());
    }

    #[test]
    fn two_names_for_one_connection_share_its_identifier() {
        let settings = Settings::new("shared");
        let list = settings.list();
        let id = |name: &str| list.get(name).expect("get").id;
        list.add(&machine("Attic")).expect("add");
        let first = id("Attic");
        // As somebody does who wants to give the machine another name.
        list.add(&machine("Cellar")).expect("add");
        assert_eq!(id("Cellar"), first);
        list.remove("Attic").expect("remove");
        list.remove("Cellar").expect("remove");
        list.add(&machine("Attic")).expect("add");
        assert_eq!(id("Attic"), first, "the runs sent before are found again");
    }

    #[test]
    fn values_that_cannot_work_are_refused_before_anything_is_written() {
        let settings = Settings::new("refused");
        let list = settings.list();
        let refused = |machine: SavedMachine, code: &str| {
            let error = list.add(&machine).expect_err("refused");
            assert_eq!(error.code(), code, "{error}");
        };
        for name in ["", " a", "a\nb", "a\u{202e}b", "x".repeat(65).as_str()] {
            refused(machine(name), "EL-REMOTE-112");
        }
        let base = machine("Attic");
        let host = "-oProxyCommand=x".to_owned();
        refused(
            SavedMachine {
                host,
                ..base.clone()
            },
            "EL-REMOTE-101",
        );
        refused(
            SavedMachine {
                port: 0,
                ..base.clone()
            },
            "EL-REMOTE-101",
        );
        for work_dir in ["", "easylabs", "~/easylabs", "/a b/c", "/easylabs"] {
            let work_dir = work_dir.to_owned();
            refused(
                SavedMachine {
                    work_dir,
                    ..base.clone()
                },
                "EL-REMOTE-034",
            );
        }
        assert!(!settings.0.exists());
    }

    #[test]
    fn a_list_that_cannot_be_read_is_never_overwritten() {
        let settings = Settings::new("damaged");
        let list = settings.list();
        list.add(&machine("Attic")).expect("add");
        let path = settings.0.join(LIST_FILE);
        let good = std::fs::read_to_string(&path).expect("list");
        for damaged in [
            "not json".to_owned(),
            "[1, []]".to_owned(),
            good.replace("\"schema_version\": 1", "\"schema_version\": 99"),
            good.replace("lab.example", "-oProxyCommand=x"),
        ] {
            assert_ne!(damaged, good);
            std::fs::write(&path, &damaged).expect("damage");
            assert!(list.all().is_err(), "{damaged}");
            assert!(list.add(&machine("Cellar")).is_err(), "{damaged}");
            let kept = std::fs::read_to_string(&path).expect("list");
            assert_eq!(kept, damaged);
        }
    }

    #[test]
    fn the_debug_output_does_not_say_where_a_machine_is() {
        let shown = format!("{:?}", machine("Attic"));
        for private in ["lab.example", "anna"] {
            assert!(!shown.contains(private), "{shown}");
        }
    }
}
