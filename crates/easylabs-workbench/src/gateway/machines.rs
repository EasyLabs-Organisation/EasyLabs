//! Other machines that compute runs: the machines of the settings, what goes to one for a
//! run, and what one does while it computes.

use std::path::PathBuf;

/// How a machine is reached over SSH, as the user entered it. There is no password in it: the
/// login works with a key, and only the path of its file is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineConnection {
    /// The name the user gave the machine. A run remembers it, so it stays the same for as
    /// long as the machine is in the settings.
    pub name: String,
    /// Its address or its name in the network.
    pub host: String,
    /// The port of its SSH server.
    pub port: u16,
    /// The account on the machine.
    pub user: String,
    /// The file of the key to log in with; none for the keys the SSH program finds by itself.
    pub key_file: Option<PathBuf>,
    /// The folder on the machine the runs are computed in.
    pub folder: String,
}

impl MachineConnection {
    /// The port of an SSH server unless its owner chose another one.
    pub const SSH_PORT: u16 = 22;

    /// The folder for the runs of `user` that works on most machines.
    pub fn usual_folder(user: &str) -> String {
        if user == "root" {
            "/root/easylabs".to_owned()
        } else {
            format!("/home/{user}/easylabs")
        }
    }

    /// Where the machine is, on one line: account, address, and the port if it is not the
    /// usual one.
    pub fn address(&self) -> String {
        let Self {
            host, port, user, ..
        } = self;
        if *port == Self::SSH_PORT {
            format!("{user}@{host}")
        } else {
            format!("{user}@{host}:{port}")
        }
    }
}

/// A machine of the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineInfo {
    /// A random identifier of the connection: another one once the address, the port, the
    /// account or the folder is another one. A start says with it which connection was shown.
    pub id: String,
    /// How it is reached.
    pub connection: MachineConnection,
    /// What the last check found; none for a machine that was not checked since its
    /// connection was entered. Only a machine that was checked computes runs.
    pub facts: Option<MachineFacts>,
}

/// What a check of a machine found. The texts come from the machine, one line each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineFacts {
    /// Its system, such as `Linux`.
    pub system: String,
    /// Its processor, such as `x86_64`.
    pub architecture: String,
    /// The memory a run may use there, in MiB.
    pub memory_mib: u64,
    /// Its graphics cards.
    pub cards: Vec<MachineCard>,
    /// Whether the driver of a graphics card is there but does not answer or finds no card. The
    /// machine counts as one without a card then.
    pub silent_driver: bool,
}

/// A graphics card of a machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineCard {
    /// The name its driver gives.
    pub name: String,
    /// Its memory, in MiB.
    pub memory_mib: u64,
}

/// What a file is that goes to a machine for a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SentKind {
    /// The program that computes the run there. It comes with EasyLabs.
    Worker,
    /// What the run is computed from: recipe, graph, the description of the dataset, blocks.
    Run,
    /// A part of the dataset.
    Data,
    /// Weights the run starts from.
    Weights,
    /// What a run continues from.
    Checkpoint,
}

/// A file that goes to a machine for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFile {
    /// What it is.
    pub kind: SentKind,
    /// Its path inside the project; empty for the program.
    pub file: String,
    /// Its size in bytes.
    pub bytes: u64,
}

/// What the user was shown before a start on another machine: nothing else is sent, and nowhere
/// else.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgreedStart {
    /// The name of the machine.
    pub machine: String,
    /// The identifier of its connection ([`MachineInfo::id`]).
    pub connection: String,
    /// The files, as [`Core::files_to_send`](super::Core::files_to_send) listed them.
    pub files: Vec<SentFile>,
}

/// What of a run may still be on the machine that computed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftThere {
    /// Nothing.
    Nothing,
    /// Files that nothing computes with any more.
    Files,
    /// The run itself: it may still compute.
    Run,
}

/// The other machine a run is or was on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPlace {
    /// The name of the machine; none if nobody can read which one it is. The run may then still
    /// be there.
    pub machine: Option<String>,
    /// What may still be there.
    pub left: LeftThere,
}

impl RunPlace {
    /// Whether connecting to the machine can bring something: the run may go on there, or
    /// files of it are left.
    pub fn can_reconnect(&self) -> bool {
        self.left != LeftThere::Nothing
    }
}

/// What a machine does for a run right now.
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

/// What a machine uses of what it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineUse {
    /// The load of all processors, in percent.
    pub cpu_percent: Option<u8>,
    /// Memory in use, in MiB.
    pub memory_used_mib: u64,
    /// The memory a run may use there, in MiB.
    pub memory_total_mib: u64,
    /// Graphics memory in use on all cards together, in MiB.
    pub cards_used_mib: u64,
    /// The graphics memory of all cards together, in MiB; 0 without a card.
    pub cards_total_mib: u64,
    /// The load of the busiest card, in percent.
    pub cards_percent: Option<u8>,
}

/// What the machine that computes a run reports besides events. Only the newest report of a
/// kind matters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineReport {
    /// What it does now.
    News(MachineNews),
    /// What it uses.
    Use(MachineUse),
}

#[cfg(test)]
mod tests {
    use super::MachineConnection;

    #[test]
    fn an_address_names_the_port_only_if_it_is_not_the_usual_one() {
        let mut connection = MachineConnection {
            name: "Attic".to_owned(),
            host: "lab.example".to_owned(),
            port: MachineConnection::SSH_PORT,
            user: "anna".to_owned(),
            key_file: None,
            folder: MachineConnection::usual_folder("anna"),
        };
        assert_eq!(connection.address(), "anna@lab.example");
        connection.port = 2222;
        assert_eq!(connection.address(), "anna@lab.example:2222");
        assert_eq!(connection.folder, "/home/anna/easylabs");
        assert_eq!(MachineConnection::usual_folder("root"), "/root/easylabs");
    }
}
