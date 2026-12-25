//! What uses a dataset of text: what a person has to know before it is removed
//! ([`Core::remove_dataset`](crate::Core::remove_dataset)).

/// What in a project uses a dataset of text ([`Core::dataset_use`](crate::Core::dataset_use)).
/// By default nothing does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DatasetUse {
    /// The names of the runs, and of the groups of runs, that compute with it now: here, in
    /// another program or on another machine. As long as there is one, the dataset is not
    /// removed.
    pub running: Vec<String>,
    /// The names of the runs that are not done, and of the groups in which a run is still to be
    /// made. Without the dataset they cannot go on.
    pub unfinished: Vec<String>,
    /// The names of the runs that are done. They stay with their results; only measuring them on
    /// these data needs the dataset.
    pub finished: Vec<String>,
    /// The recipe files that name it, `recipes/<name>.json`.
    pub recipes: Vec<String>,
    /// The files its description names outside of its own folder. They stay.
    pub kept: Vec<String>,
}
