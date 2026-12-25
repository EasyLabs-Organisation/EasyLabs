//! Removing runs: what a person has to know before
//! ([`Core::run_use`](crate::Core::run_use)), and what a removal did
//! ([`Core::remove_run`](crate::Core::remove_run)).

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

/// What the removal of a run did ([`Core::remove_run`](crate::Core::remove_run)).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunRemoval {
    /// The bytes that are free again.
    pub bytes: u64,
    /// What stays for now although the run is gone, inside the project: files another program
    /// took hold of at that moment. They go the next time the project is opened.
    pub left: Vec<String>,
}
