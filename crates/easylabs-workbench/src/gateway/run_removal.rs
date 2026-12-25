//! Removing runs, or the checkpoints of a finished one that nothing needs any more: what a person
//! has to know before ([`Core::run_use`](crate::Core::run_use),
//! [`Core::spare_checkpoints`](crate::Core::spare_checkpoints)), and what a removal did
//! ([`RunRemoval`]).

/// What in a project has to do with runs that somebody wants to remove
/// ([`Core::run_use`](crate::Core::run_use)). By default nothing does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunUse {
    /// The bytes the files of the runs hold.
    pub bytes: u64,
    /// The names of the other runs that are not done and need one of them to go on, and of the
    /// groups in which a run that begins with one of them is still to be made.
    pub needed_by: Vec<String>,
    /// The names of the other runs that began with the weights of one of them, also over runs in
    /// between, and need nothing of it any more. They stay, but nobody can tell afterwards what
    /// they learned from first.
    pub built_on_by: Vec<String>,
    /// The recipe files that begin with one of them, `recipes/<name>.json`.
    pub recipes: Vec<String>,
    /// The names of the groups with several seeds that one of them belongs to. Its seed then
    /// counts as one that was not computed yet.
    pub groups: Vec<String>,
    /// The names of the machines on which files of them may still lie. Those files stay there.
    pub machines: Vec<String>,
}

/// The checkpoints of a finished run that nothing needs any more
/// ([`Core::spare_checkpoints`](crate::Core::spare_checkpoints)). By default there are none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpareCheckpoints {
    /// The bytes their files hold.
    pub bytes: u64,
    /// Their files, inside the project.
    pub files: Vec<String>,
    /// How many checkpoints the run has in all.
    pub all: u64,
    /// The steps of those that stay besides the last one, rising: another run, a group with
    /// several seeds or a recipe begins with them.
    pub begun_with: Vec<u64>,
}

/// What the removal of a run ([`Core::remove_run`](crate::Core::remove_run)) or of its spare
/// checkpoints ([`Core::remove_spare_checkpoints`](crate::Core::remove_spare_checkpoints)) did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunRemoval {
    /// The bytes that are free again.
    pub bytes: u64,
    /// What stays for now, inside the project: files another program took hold of at that moment.
    /// Those of a run that is gone go the next time the project is opened, and checkpoints with
    /// the next removal of the spare ones.
    pub left: Vec<String>,
}
