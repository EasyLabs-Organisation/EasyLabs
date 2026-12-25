//! Repeating a recipe with several seeds: a group of ordinary runs that differ only in their
//! seed.
//!
//! The seed decides the starting weights of a model and the order of its batches; in a recipe
//! that starts from the weights of a run or a model only the order of the batches. One run
//! cannot tell whether its result belongs to the recipe or to the luck of its seed; several
//! runs with different seeds show both (see `easylabs_compare::summarize_seeds`).
//!
//! A group is the file `groups/<group_id>.json` of the project. It holds the recipe once,
//! the fingerprints of the graph and the dataset the group was made with, the versions of the
//! blocks of the project its runs compute with, and per seed the run made for it, once there is
//! one. Every run of a group is an ordinary run: it has its own folder, can be shown, continued
//! and evaluated on its own, and it is bit for bit the run that [`Core::start_run`] makes from
//! the same recipe with that seed.
//!
//! The rules:
//!
//! - The runs of a group are computed one after another, never at once; each gets the limits
//!   of the safety profile on its own. A new group has at most the seeds its profile allows,
//!   never more than [`MAX_SEEDS_PER_GROUP`], and none twice.
//!   [`GroupRunOptions::time_limit`] bounds the time of one call: once it has passed, no
//!   further run starts (the one that runs is not cut short).
//! - Every run of a group starts from the same weights. A recipe that starts from the last
//!   checkpoint of another run means the one that is the last when the group is made: the
//!   group states its step from then on, also in the recipes of its runs.
//! - A run is recorded in the group file before its worker starts, under the lock of the
//!   group, so no seed gets two runs. A run that never got as far as its record (its
//!   folder holds no manifest, at most the start in the log and no checkpoint) counts as
//!   not started and is made again.
//! - A group is continued from where it stands: finished runs are kept as they are, a
//!   stopped run is continued from its last checkpoint, and the seeds without a run get one.
//! - The seed of a run that was removed counts as one without a run. A group none of whose runs
//!   is there any more goes with the last of them ([`Core::remove_run`]).
//! - Every run of a group is checked against the group before anything is computed: the
//!   same graph, the same data, the same versions of the blocks of the project, the same
//!   weights to start from, the same recipe but for the seed, and the seed of its member. A run
//!   that differs, or a graph, a dataset, a block or weights of the project that changed since
//!   the group was made, are refused with a clear error. A stopped run goes on with the copies
//!   of the blocks in its own folder, whatever became of those of the project.
//! - The blocks of the graph, the loss, the optimizer and the schedule all count, since the
//!   losses of the runs are compared. A group that does not state the version of a block its
//!   runs use, as one made before groups stated them, is refused: nothing shows that its runs
//!   are repeats of each other.
//! - In a project that asks for the free profile, a call that starts or continues a run of
//!   the group needs the user's confirmation ([`RunOptions::confirm_free`]). One
//!   confirmation counts for the runs of that one call and that one group, not for a later
//!   call and not for another group.

use crate::{
    CoreError, JobEnd, JobHandle, JobMessage, Project, RunOptions, RunState, RunSummary,
    clock::Moment,
    crash_points,
    own_blocks::{UsedBlock, used_blocks},
    protocol::decode_line,
    publish::{publish_new, remove_file},
    run_folder,
    run_start::prepare_new,
    runs::{self, SaidStart, Unread},
    service::{Core, never},
    start,
    text::clean_text,
};
use easylabs_ir::{
    BlockId, BlockSource, DatasetManifest, Event, Graph, Hardware, HeldLock, JsonFile, LeftOver,
    Limits, Recipe, RetryLimits, SCHEMA_VERSION, StartRecord, StartWeights, TrustError,
    WriteOptions, check_file_identifier, check_identifier, read_in_project, resolve_in_project,
    write_atomic,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions, TryLockError},
    time::{Duration, Instant},
};

/// The most seeds one group may have in any profile, since the runs of a group are computed one
/// after another and each takes its time. A new group may have fewer in a strict profile, see
/// [`easylabs_ir::BeginnerBounds::max_seeds`].
pub const MAX_SEEDS_PER_GROUP: usize = 32;
/// The folder of a project that holds its groups.
pub const GROUPS_FOLDER: &str = "groups";
/// The end of the name of a group file.
const GROUP_SUFFIX: &str = ".json";
/// The end of the name of the lock file of a group.
const LOCK_SUFFIX: &str = ".lock";
/// How many names beyond the first a new group tries.
const NAME_TRIES: usize = 1000;

/// One seed of a group file and the run made for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupMember {
    seed: u64,
    run_id: Option<String>,
}

/// The file of a group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupFile {
    schema_version: u32,
    group_id: String,
    created_utc: String,
    /// The recipe file inside the project the group was made from.
    recipe_file: String,
    /// The recipe of every run of the group, with the seed of the first member and the step
    /// of the checkpoint it starts from, if it starts from a run.
    recipe: Recipe,
    /// The fingerprint of the recipe with the seed 0: the same for every run of the group.
    recipe_sha256_without_seed: String,
    graph_sha256: String,
    dataset_sha256: String,
    /// The blocks of the project the runs of the group compute with, as a run records them:
    /// those of the graph, the loss, the optimizer and the schedule. Left out if there are
    /// none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blocks: Vec<BlockSource>,
    /// The weights every run of the group starts from; none if they are random.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<StartRecord>,
    members: Vec<GroupMember>,
}

/// A seed of a group and its run.
#[derive(Debug, Clone, PartialEq)]
pub struct SeedGroupMember {
    /// The seed.
    pub seed: u64,
    /// The run made for it; none while it has not been started.
    pub run: Option<RunSummary>,
}

/// A group of runs that differ only in their seed.
#[derive(Debug, Clone, PartialEq)]
pub struct SeedGroup {
    /// The name of the group.
    pub group_id: String,
    /// The recipe file inside the project the group was made from.
    pub recipe_file: String,
    /// The graph file inside the project the recipe of the group trains.
    pub graph: String,
    /// The steps of each run.
    pub steps: u64,
    /// The seeds and their runs, in the order the group was made with.
    pub members: Vec<SeedGroupMember>,
    /// The temporary file that stayed when [`Core::create_seed_group`] made the group file,
    /// named inside the project. The group file is complete;
    /// [`easylabs_ir::remove_left_over`] removes it later. Always `None` for a group that
    /// was read, and usually `None`.
    pub left_over: Option<LeftOver>,
}

impl SeedGroup {
    /// The seeds, in the order the group was made with.
    pub fn seeds(&self) -> Vec<u64> {
        self.members.iter().map(|member| member.seed).collect()
    }

    /// Whether every run of the group is finished.
    pub fn is_finished(&self) -> bool {
        self.members.iter().all(|member| {
            member
                .run
                .as_ref()
                .is_some_and(|run| run.state == RunState::Finished)
        })
    }
}

/// How the runs of a group are computed in one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GroupRunOptions {
    /// How each run is started or continued. `stop_after` stops each run of the call after
    /// that many steps, which ends the call.
    pub run: RunOptions,
    /// The longest time of the call: once it has passed, no further run starts. None for no
    /// limit beyond that of each run.
    pub time_limit: Option<Duration>,
}

/// How a call that computes a group ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupEnd {
    /// Every run of the group is finished.
    Finished,
    /// A run was stopped on request; it and the group can be continued.
    Stopped {
        /// The run.
        run_id: String,
    },
    /// A run failed; it and the group can be continued once the cause is removed.
    Failed {
        /// The run.
        run_id: String,
        /// Why.
        failure: crate::Failure,
    },
    /// The time of the call passed before every run was finished; the group can be
    /// continued.
    TimeLimit {
        /// The runs the call started or continued.
        runs: usize,
    },
}

/// What a call that computes a group reports while it works.
#[derive(Debug, Clone, PartialEq)]
pub enum GroupProgress {
    /// The run of `seed` starts or continues.
    Run {
        /// The seed.
        seed: u64,
        /// Its run.
        run_id: String,
        /// The steps of the run.
        steps: u64,
    },
    /// An event of the run of `seed`.
    Event {
        /// The seed.
        seed: u64,
        /// The event.
        event: Event,
    },
    /// A temporary file the run of `seed` could not remove, named inside the project. The
    /// file it belongs to is complete; [`easylabs_ir::remove_left_over`] removes it later.
    LeftOver {
        /// The seed.
        seed: u64,
        /// The temporary file.
        left: LeftOver,
    },
}

/// Why a group was refused. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SeedGroupError {
    /// No seed was given.
    #[error("a group needs at least one seed")]
    NoSeeds,
    /// More seeds were given than a group may have.
    #[error("{found} seeds were given; a group has at most {maximum}")]
    TooManySeeds {
        /// The seeds given.
        found: usize,
        /// The most a group may have.
        maximum: usize,
    },
    /// A seed was given twice.
    #[error("the seed {seed} was given twice; two runs with one seed compute the same thing")]
    DuplicateSeed {
        /// The seed.
        seed: u64,
    },
    /// The list of seeds is not a list of whole numbers.
    #[error("the seeds \"{text}\" are not usable: {reason}")]
    SeedText {
        /// The text, shortened.
        text: String,
        /// What is wrong.
        reason: String,
    },
    /// The project has no group of that name.
    #[error("the project has no group \"{group}\"")]
    UnknownGroup {
        /// The name asked for.
        group: String,
    },
    /// The file of a group cannot be read or contradicts itself.
    #[error("the file of the group \"{group}\" is not usable: {detail}")]
    GroupFile {
        /// The group.
        group: String,
        /// What is wrong.
        detail: String,
    },
    /// A run of the group differs from the group in more than its seed.
    #[error("the run \"{run}\" does not belong to the group \"{group}\": {detail}")]
    MemberMismatch {
        /// The group.
        group: String,
        /// The run.
        run: String,
        /// What differs.
        detail: String,
    },
    /// The graph, the dataset or the start weights of the project changed since the group was
    /// made, so a new run would differ from the runs before it.
    #[error(
        "the {what} of the project changed since the group \"{group}\" was made, so a new run \
         would not be a repeat of the others"
    )]
    ProjectChanged {
        /// The group.
        group: String,
        /// `graph`, `dataset` or `start weights`.
        what: String,
    },
    /// A run of the group computes, or a new one would compute, with another version of a
    /// block of the project than the group was made with, or the group states no version of it.
    #[error("{}", other_block(group, run.as_deref(), block, *stated))]
    OtherBlock {
        /// The group.
        group: String,
        /// The run; none for one that would be started.
        run: Option<String>,
        /// The first block that differs.
        block: BlockId,
        /// Whether the group states a version of the block.
        stated: bool,
    },
    /// The project asks for the free profile and the call carries no confirmation.
    #[error(
        "the project asks for the free profile, which sets no limits; the runs of the group \
         \"{group}\" start or continue only with the confirmation of this call"
    )]
    NeedsConfirmation {
        /// The group.
        group: String,
    },
    /// A run of the group is damaged, so the group cannot go on.
    #[error("the run \"{run}\" of the group \"{group}\" is damaged: {detail}")]
    MemberDamaged {
        /// The group.
        group: String,
        /// The run.
        run: String,
        /// The problem of the run.
        detail: String,
    },
    /// Another call works on the group now.
    #[error("another program or window works on the group \"{group}\" now")]
    GroupBusy {
        /// The group.
        group: String,
    },
}

impl SeedGroupError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoSeeds => "EL-CORE-101",
            Self::TooManySeeds { .. } => "EL-CORE-102",
            Self::DuplicateSeed { .. } => "EL-CORE-103",
            Self::SeedText { .. } => "EL-CORE-104",
            Self::UnknownGroup { .. } => "EL-CORE-105",
            Self::GroupFile { .. } => "EL-CORE-106",
            Self::MemberMismatch { .. } => "EL-CORE-107",
            Self::ProjectChanged { .. } => "EL-CORE-108",
            Self::NeedsConfirmation { .. } => "EL-CORE-109",
            Self::MemberDamaged { .. } => "EL-CORE-110",
            Self::GroupBusy { .. } => "EL-CORE-111",
            Self::OtherBlock { .. } => "EL-CORE-112",
        }
    }

    /// Every text of the error that may hold a path.
    pub(crate) fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::NoSeeds
            | Self::TooManySeeds { .. }
            | Self::DuplicateSeed { .. }
            | Self::NeedsConfirmation { .. }
            | Self::UnknownGroup { .. }
            | Self::GroupBusy { .. } => Vec::new(),
            Self::SeedText { text, reason } => vec![text, reason],
            Self::GroupFile { group, detail } => vec![group, detail],
            Self::MemberMismatch { run, detail, .. } | Self::MemberDamaged { run, detail, .. } => {
                vec![run, detail]
            }
            Self::ProjectChanged { what, .. } => vec![what],
            Self::OtherBlock { run, .. } => run.iter_mut().collect(),
        }
    }
}

/// The message of [`SeedGroupError::OtherBlock`].
fn other_block(group: &str, run: Option<&str>, block: &BlockId, stated: bool) -> String {
    if !stated {
        return format!(
            "the group \"{group}\" does not state with which version of the block \"{block}\" it \
             was made, so nothing shows that its runs repeat each other; make a new group"
        );
    }
    match run {
        Some(run) => format!(
            "the run \"{run}\" was not computed with the version of the block \"{block}\" the \
             group \"{group}\" was made with, so it is not a repeat of the others"
        ),
        None => format!(
            "the block \"{block}\" of the project changed since the group \"{group}\" was made, so \
             a new run would not be a repeat of the others; undo the change, or make a new group"
        ),
    }
}

/// Reads a list of seeds as a person writes it: whole numbers separated by commas, such as
/// `1,2,3` (spaces are allowed), or a range `1-5` for the seeds 1 to 5. The order is kept.
pub fn parse_seeds(text: &str) -> Result<Vec<u64>, SeedGroupError> {
    let refused = |reason: String| SeedGroupError::SeedText {
        text: clean_text(text, false, 120),
        reason,
    };
    let mut seeds = Vec::new();
    for part in text.split(',') {
        let part = part.trim();
        if part.is_empty() {
            if text.trim().is_empty() {
                return Err(SeedGroupError::NoSeeds);
            }
            return Err(refused("a place between two commas is empty".to_owned()));
        }
        let number = |piece: &str| {
            piece.trim().parse::<u64>().map_err(|_| {
                refused(format!(
                    "\"{}\" is not a whole number from 0 to {}",
                    clean_text(piece.trim(), false, 40),
                    u64::MAX
                ))
            })
        };
        match part.split_once('-') {
            Some((first, last)) => {
                let (first, last) = (number(first)?, number(last)?);
                if first > last {
                    return Err(refused(format!("the range {first}-{last} runs backwards")));
                }
                // A range longer than a group may be is refused before it is written out.
                let count = last - first;
                if count >= MAX_SEEDS_PER_GROUP as u64 {
                    return Err(SeedGroupError::TooManySeeds {
                        found: usize::try_from(count.saturating_add(1)).unwrap_or(usize::MAX),
                        maximum: MAX_SEEDS_PER_GROUP,
                    });
                }
                seeds.extend(first..=last);
            }
            None => seeds.push(number(part)?),
        }
        if seeds.len() > MAX_SEEDS_PER_GROUP {
            return Err(SeedGroupError::TooManySeeds {
                found: seeds.len(),
                maximum: MAX_SEEDS_PER_GROUP,
            });
        }
    }
    check_seeds(&seeds)?;
    Ok(seeds)
}

/// Checks the seeds of a group: at least one, at most [`MAX_SEEDS_PER_GROUP`], none twice.
fn check_seeds(seeds: &[u64]) -> Result<(), SeedGroupError> {
    if seeds.is_empty() {
        return Err(SeedGroupError::NoSeeds);
    }
    if seeds.len() > MAX_SEEDS_PER_GROUP {
        return Err(SeedGroupError::TooManySeeds {
            found: seeds.len(),
            maximum: MAX_SEEDS_PER_GROUP,
        });
    }
    let mut seen = BTreeSet::new();
    for seed in seeds {
        if !seen.insert(*seed) {
            return Err(SeedGroupError::DuplicateSeed { seed: *seed });
        }
    }
    Ok(())
}

/// `recipe` with the seed `seed`.
fn with_seed(recipe: &Recipe, seed: u64) -> Recipe {
    Recipe {
        seed,
        ..recipe.clone()
    }
}

/// The fingerprint of `recipe` without its seed.
fn without_seed(recipe: &Recipe) -> Result<String, CoreError> {
    Ok(with_seed(recipe, 0).fingerprint()?)
}

/// The path of the group file `group_id` inside the project, written with `/`.
fn group_path(group_id: &str) -> String {
    format!("{GROUPS_FOLDER}/{group_id}{GROUP_SUFFIX}")
}

/// Checks a group name the way a run name is checked.
fn check_group_id(group_id: &str, limits: &Limits) -> Result<(), SeedGroupError> {
    check_file_identifier(group_id, limits.graph.max_identifier_bytes).map_err(|_| {
        SeedGroupError::UnknownGroup {
            group: clean_text(group_id, false, 120),
        }
    })
}

/// The graph `recipe` names and the fingerprint of its dataset, as the project holds them now.
fn project_files(
    project: &Project,
    recipe: &Recipe,
    limits: &Limits,
) -> Result<(Graph, String), CoreError> {
    let read = |relative: &str| {
        read_in_project(
            &project.folder,
            relative,
            limits.graph.max_text_bytes,
            limits.files.max_file_bytes,
        )
    };
    let graph = Graph::from_json(&read(&recipe.graph)?)?;
    crate::media::refuse_media_data(&project.folder, &recipe.data, limits)?;
    let dataset = DatasetManifest::from_json(&read(&recipe.data)?)?;
    crate::training_kind::check_data(project, recipe, &dataset)?;
    Ok((graph, dataset.fingerprint()?))
}

/// Reads and checks the group file `group_id` of `project`.
fn read_group(project: &Project, group_id: &str) -> Result<GroupFile, CoreError> {
    let limits = &project.limits;
    check_group_id(group_id, limits)?;
    let relative = group_path(group_id);
    let path = resolve_in_project(&project.folder, &relative, limits.graph.max_text_bytes)?;
    if !path.is_file() {
        return Err(SeedGroupError::UnknownGroup {
            group: group_id.to_owned(),
        }
        .into());
    }
    let bytes = read_in_project(
        &project.folder,
        &relative,
        limits.graph.max_text_bytes,
        limits.files.max_file_bytes,
    )?;
    let unusable = |detail: String| SeedGroupError::GroupFile {
        group: group_id.to_owned(),
        detail,
    };
    let file: GroupFile = decode_line(&bytes).map_err(unusable)?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(unusable(format!(
            "it states schema version {}, this build reads version {SCHEMA_VERSION}",
            file.schema_version
        ))
        .into());
    }
    if file.group_id != group_id {
        return Err(unusable(format!("it names the group \"{}\"", file.group_id)).into());
    }
    let seeds: Vec<u64> = file.members.iter().map(|member| member.seed).collect();
    check_seeds(&seeds).map_err(|error| unusable(error.to_string()))?;
    file.recipe
        .check(limits)
        .map_err(|error| unusable(error.to_string()))?;
    if without_seed(&file.recipe)? != file.recipe_sha256_without_seed {
        return Err(
            unusable("its recipe does not have the fingerprint it records".to_owned()).into(),
        );
    }
    if file.recipe.start.as_ref() != file.start.as_ref().map(|start| &start.source) {
        return Err(
            unusable("it does not record the weights its recipe starts from".to_owned()).into(),
        );
    }
    for block in &file.blocks {
        check_identifier(block.id.as_str(), limits.graph.max_identifier_bytes).map_err(
            |fault| unusable(format!("the id of a block is not an identifier: {fault}")),
        )?;
    }
    let mut names = BTreeSet::new();
    for run_id in file
        .members
        .iter()
        .filter_map(|member| member.run_id.as_ref())
    {
        check_file_identifier(run_id, limits.graph.max_identifier_bytes)
            .map_err(|fault| unusable(format!("the run name \"{run_id}\" {fault}")))?;
        if !names.insert(run_id.as_str()) {
            return Err(unusable(format!("it names the run \"{run_id}\" twice")).into());
        }
    }
    Ok(file)
}

/// Writes `file` as the group file of `project`, in one step: as a new file that never
/// replaces anything, or replacing the group file that is there (`replace`). Returns the
/// temporary file a new file left behind, named inside the project; replacing never leaves
/// one.
fn write_group(
    project: &Project,
    file: &GroupFile,
    replace: bool,
) -> Result<Option<LeftOver>, CoreError> {
    let limits = &project.limits;
    let relative = group_path(&file.group_id);
    let path = resolve_in_project(&project.folder, &relative, limits.graph.max_text_bytes)?;
    let mut bytes = serde_json::to_vec_pretty(file).map_err(|error| CoreError::Invalid {
        what: format!("the group \"{}\"", file.group_id),
        reason: error.to_string(),
    })?;
    bytes.push(b'\n');
    let left_over = if replace {
        write_atomic(&path, &bytes, WriteOptions { overwrite: true })?.left_over
    } else {
        publish_new(&path, &bytes)?
    };
    Ok(left_over.map(|left| left.beside(&relative)))
}

/// Locks the group `group_id` of `project` for one call. The lock ends when the returned value
/// is dropped.
fn lock_group(project: &Project, group_id: &str) -> Result<HeldLock, CoreError> {
    let limits = &project.limits;
    let relative = format!("{GROUPS_FOLDER}/{group_id}{LOCK_SUFFIX}");
    let path = resolve_in_project(&project.folder, &relative, limits.graph.max_text_bytes)?;
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| CoreError::io("opening the lock", &path, &error))?;
    match file.try_lock() {
        Ok(()) => Ok(HeldLock::of(file)),
        Err(TryLockError::WouldBlock) => Err(SeedGroupError::GroupBusy {
            group: group_id.to_owned(),
        }
        .into()),
        Err(TryLockError::Error(error)) => Err(CoreError::io("locking", &path, &error)),
    }
}

/// The state of the members of `file`, each run checked against the group. A member whose
/// folder holds no run, because its job ended before it made the record, has none.
fn members(
    project: &Project,
    file: &GroupFile,
    hardware: &Hardware,
) -> Result<Vec<SeedGroupMember>, CoreError> {
    let mut found = Vec::new();
    for member in &file.members {
        let run = match &member.run_id {
            None => None,
            Some(run_id) => {
                let summary = runs::summary(project, run_id, hardware);
                // A run that is damaged, or still being made, is shown with its state; every
                // other run is checked against the group.
                if let Ok(detail) = runs::detail(project, run_id, hardware) {
                    check_member(file, member.seed, run_id, &detail)?;
                }
                summary
            }
        };
        found.push(SeedGroupMember {
            seed: member.seed,
            run,
        });
    }
    Ok(found)
}

/// The names of the groups of `project`, oldest first.
fn group_names(project: &Project) -> Result<Vec<String>, CoreError> {
    let limits = &project.limits;
    let folder = resolve_in_project(&project.folder, GROUPS_FOLDER, limits.graph.max_text_bytes)?;
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(CoreError::io("reading the folder", &folder, &error)),
    };
    let mut names = BTreeSet::new();
    for entry in entries {
        let entry = entry.map_err(|error| CoreError::io("reading the folder", &folder, &error))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(group_id) = name.strip_suffix(GROUP_SUFFIX) else {
            continue;
        };
        if check_group_id(group_id, limits).is_ok() && !group_id.starts_with('.') {
            names.insert(group_id.to_owned());
        }
    }
    Ok(names.into_iter().collect())
}

/// A group as whoever wants to change what it uses looks at it, or one of its runs.
pub(crate) struct GroupAtAGlance {
    /// The name of the group.
    pub(crate) group_id: String,
    /// The description of the dataset its recipe names.
    pub(crate) data: String,
    /// The weights each of its runs begins with; none if they are random.
    pub(crate) start: Option<StartWeights>,
    /// How many seeds it has.
    pub(crate) seeds: usize,
    /// The runs that are there for them.
    pub(crate) runs: Vec<String>,
    /// Whether a run of it is still to be made.
    pub(crate) waiting: bool,
    /// Whether a job works on the group now, here or in another program.
    pub(crate) busy: bool,
}

/// What each group of `project` begins with, as its file says it.
pub(crate) fn said_starts(project: &Project) -> Result<Vec<SaidStart>, CoreError> {
    let said = |group_id: String| match read_group(project, &group_id) {
        Ok(file) => Ok(file.start.map(|start| start.source)),
        // It went a moment ago.
        Err(CoreError::SeedGroup(SeedGroupError::UnknownGroup { .. })) => Ok(None),
        Err(error) => Err(vec![Unread {
            file: group_path(&group_id),
            reason: error.to_string(),
        }]),
    };
    Ok(group_names(project)?.into_iter().map(said).collect())
}

/// The groups of `project`, oldest first, without those whose file cannot be read: no run is
/// made for them.
pub(crate) fn groups_at_a_glance(project: &Project) -> Result<Vec<GroupAtAGlance>, CoreError> {
    let mut found = Vec::new();
    for group_id in group_names(project)? {
        let Ok(file) = read_group(project, &group_id) else {
            continue;
        };
        let lock = resolve_in_project(
            &project.folder,
            &format!("{GROUPS_FOLDER}/{group_id}{LOCK_SUFFIX}"),
            project.limits.graph.max_text_bytes,
        )?;
        let seeds = file.members.len();
        let runs: Vec<String> = file
            .members
            .into_iter()
            .filter(|member| has_folder(project, member))
            .filter_map(|member| member.run_id)
            .collect();
        found.push(GroupAtAGlance {
            data: file.recipe.data,
            start: file.start.map(|start| start.source),
            seeds,
            waiting: runs.len() < seeds,
            runs,
            busy: run_folder::is_held(&lock),
            group_id,
        });
    }
    Ok(found)
}

/// Whether the run of `member` is there. A removed one counts as none, whatever the file of the
/// group still says; one whose folder cannot be looked at does not.
fn has_folder(project: &Project, member: &GroupMember) -> bool {
    member.run_id.as_ref().is_some_and(|run_id| {
        !matches!(
            run_folder::existing(&project.folder, run_id, &project.limits),
            Err(CoreError::UnknownRun { .. })
        )
    })
}

/// Takes the run `run_id`, which was removed, out of every group of `project`: its seed then has
/// no run. A group none of whose runs is there any more goes with it. Every group is tried, also
/// after one that could not be changed.
///
/// # Errors
///
/// Why the first group that could not be changed was not, for example because a call works on it
/// now. It reads the same all the same: a run without a folder counts as none.
pub(crate) fn forget_run(project: &Project, run_id: &str) -> Result<(), CoreError> {
    let mut outcome = Ok(());
    for group_id in group_names(project)? {
        // Nobody makes a run for a group whose file cannot be read.
        let names_it = |member: &GroupMember| member.run_id.as_deref() == Some(run_id);
        if read_group(project, &group_id).is_ok_and(|file| file.members.iter().any(names_it)) {
            outcome = outcome.and(forget_in(project, &group_id, run_id));
        }
    }
    outcome
}

/// [`forget_run`] for the group `group_id`.
fn forget_in(project: &Project, group_id: &str, run_id: &str) -> Result<(), CoreError> {
    let _lock = lock_group(project, group_id)?;
    let mut file = read_group(project, group_id)?;
    for member in &mut file.members {
        if member.run_id.as_deref() == Some(run_id) {
            member.run_id = None;
        }
    }
    if file
        .members
        .iter()
        .any(|member| has_folder(project, member))
    {
        crash_points::reached("taking a removed run out of its group", || {});
        return write_group(project, &file, true).map(drop);
    }
    // The file first: without it nobody looks at the lock any more.
    for suffix in [GROUP_SUFFIX, LOCK_SUFFIX] {
        let relative = format!("{GROUPS_FOLDER}/{group_id}{suffix}");
        let path = resolve_in_project(
            &project.folder,
            &relative,
            project.limits.graph.max_text_bytes,
        )?;
        crash_points::reached("removing a file of a group without runs", || {});
        remove_file(&path, &RetryLimits::default())
            .map_err(|error| CoreError::io("removing the file", &path, &error))?;
    }
    Ok(())
}

/// Checks that `used`, the blocks of the project a run computes with and their checksums, are
/// the ones the group `file` was made with. `run` names the run if there is one already.
fn check_blocks<'b>(
    file: &GroupFile,
    run: Option<&str>,
    used: impl Iterator<Item = (&'b BlockId, &'b String)>,
) -> Result<(), SeedGroupError> {
    let used: BTreeMap<&BlockId, &String> = used.collect();
    let stated: BTreeMap<&BlockId, &String> = file
        .blocks
        .iter()
        .map(|block| (&block.id, &block.sha256))
        .collect();
    let ids: BTreeSet<&BlockId> = stated.keys().chain(used.keys()).copied().collect();
    match ids.into_iter().find(|id| stated.get(id) != used.get(id)) {
        None => Ok(()),
        Some(block) => Err(SeedGroupError::OtherBlock {
            group: file.group_id.clone(),
            run: run.map(str::to_owned),
            block: block.clone(),
            stated: stated.contains_key(block),
        }),
    }
}

/// Checks that the run `run_id` is the run of `seed` in the group `file`: the same graph,
/// the same data, the same versions of the blocks of the project and the same recipe but for
/// the seed, which has to be `seed`.
fn check_member(
    file: &GroupFile,
    seed: u64,
    run_id: &str,
    detail: &runs::RunDetail,
) -> Result<(), CoreError> {
    let mismatch = |detail: String| SeedGroupError::MemberMismatch {
        group: file.group_id.clone(),
        run: run_id.to_owned(),
        detail,
    };
    if detail.manifest.graph_sha256 != file.graph_sha256 {
        return Err(mismatch("it was made with another graph".to_owned()).into());
    }
    if detail.manifest.dataset_sha256 != file.dataset_sha256 {
        return Err(mismatch("it was made with other data".to_owned()).into());
    }
    let used = detail.manifest.blocks.iter();
    check_blocks(
        file,
        Some(run_id),
        used.map(|block| (&block.id, &block.sha256)),
    )?;
    if detail.manifest.start != file.start {
        return Err(mismatch("it started from other weights".to_owned()).into());
    }
    if without_seed(&detail.recipe)? != file.recipe_sha256_without_seed {
        return Err(mismatch("its recipe differs in more than the seed".to_owned()).into());
    }
    if detail.recipe.seed != seed {
        return Err(mismatch(format!(
            "its seed is {}, the group names it for the seed {seed}",
            detail.recipe.seed
        ))
        .into());
    }
    Ok(())
}

impl Core {
    /// Makes the group of runs of the recipe file `recipe_file` of `project` with the seeds
    /// `seeds`, in that order. No run starts yet; [`Core::run_seed_group`] computes them.
    pub fn create_seed_group(
        &self,
        project: &Project,
        recipe_file: &str,
        seeds: &[u64],
    ) -> Result<SeedGroup, CoreError> {
        self.create_group_in(project, recipe_file, seeds)
            .map_err(self.within(project))
    }

    fn create_group_in(
        &self,
        project: &Project,
        recipe_file: &str,
        seeds: &[u64],
    ) -> Result<SeedGroup, CoreError> {
        check_seeds(seeds)?;
        let project = self.open_project(&project.folder)?;
        let profile = project.effective.profile().ok_or(TrustError::ReadOnly)?;
        let maximum = profile.beginner_bounds().max_seeds.min(MAX_SEEDS_PER_GROUP);
        if seeds.len() > maximum {
            return Err(SeedGroupError::TooManySeeds {
                found: seeds.len(),
                maximum,
            }
            .into());
        }
        let limits = project.limits;
        let mut recipe = self.load_recipe(&project, recipe_file)?;
        recipe.check(&limits)?;
        start::allow(profile, &recipe)?;
        crate::training_kind::allow(profile, &recipe)?;
        let (graph, dataset_sha256) = project_files(&project, &recipe, &limits)?;
        let graph_sha256 = graph.fingerprint()?;
        let blocks: Vec<BlockSource> =
            used_blocks(&project.folder, &graph, Some(&recipe), &limits)?
                .iter()
                .map(UsedBlock::record)
                .collect();
        let mut start = None;
        if recipe.start.is_some() {
            let found = start::find(&project, &recipe, &graph, &blocks, &never)?;
            start = found.map(|found| found.record);
            // From here on the group names one file, whatever becomes the last checkpoint of
            // the run it starts from.
            recipe.start = start.as_ref().map(|start| start.source.clone());
        }
        let folder =
            resolve_in_project(&project.folder, GROUPS_FOLDER, limits.graph.max_text_bytes)?;
        match fs::create_dir(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(CoreError::io("creating the folder", &folder, &error)),
        }
        let now = Moment::now();
        let base = format!("group-{}", now.stamp());
        for number in 1..=NAME_TRIES {
            let group_id = if number == 1 {
                base.clone()
            } else {
                format!("{base}-{number}")
            };
            let path = resolve_in_project(
                &project.folder,
                &group_path(&group_id),
                limits.graph.max_text_bytes,
            )?;
            if path.symlink_metadata().is_ok() {
                continue;
            }
            let file = GroupFile {
                schema_version: SCHEMA_VERSION,
                group_id: group_id.clone(),
                created_utc: now.iso(),
                recipe_file: recipe_file.to_owned(),
                recipe: with_seed(&recipe, seeds[0]),
                recipe_sha256_without_seed: without_seed(&recipe)?,
                graph_sha256: graph_sha256.clone(),
                dataset_sha256: dataset_sha256.clone(),
                blocks: blocks.clone(),
                start: start.clone(),
                members: seeds
                    .iter()
                    .map(|seed| GroupMember {
                        seed: *seed,
                        run_id: None,
                    })
                    .collect(),
            };
            let left_over = write_group(&project, &file, false)?;
            // The group file is there: a temporary file of its write that stays is named
            // also when the group cannot be read back.
            let mut group = self
                .seed_group(&project, &group_id)
                .map_err(|error| error.leaving(left_over.clone().into_iter().collect()))?;
            group.left_over = left_over;
            return Ok(group);
        }
        Err(CoreError::Io {
            operation: "finding a free name for a group in",
            path: GROUPS_FOLDER.to_owned(),
            detail: "every name tried is taken".to_owned(),
        })
    }

    /// The group `group_id` of `project`, each of its runs with its state and checked
    /// against the group.
    pub fn seed_group(&self, project: &Project, group_id: &str) -> Result<SeedGroup, CoreError> {
        let read = || {
            let file = read_group(project, group_id)?;
            Ok(SeedGroup {
                group_id: file.group_id.clone(),
                recipe_file: file.recipe_file.clone(),
                graph: file.recipe.graph.clone(),
                steps: file.recipe.steps,
                members: members(project, &file, &self.config().hardware)?,
                left_over: None,
            })
        };
        read().map_err(self.within(project))
    }

    /// The names of the groups of `project`, oldest first.
    pub fn seed_groups(&self, project: &Project) -> Result<Vec<String>, CoreError> {
        group_names(project).map_err(self.within(project))
    }

    /// Starts or continues the next run of the group `group_id` that is not finished, in the
    /// order of its seeds, and returns its job; none once every run is finished. See the
    /// module text for the rules.
    pub fn next_seed_group_run(
        &self,
        project: &Project,
        group_id: &str,
        options: RunOptions,
    ) -> Result<Option<(u64, JobHandle)>, CoreError> {
        self.next_run_in(project, group_id, options)
            .map_err(self.within(project))
    }

    fn next_run_in(
        &self,
        project: &Project,
        group_id: &str,
        options: RunOptions,
    ) -> Result<Option<(u64, JobHandle)>, CoreError> {
        let project = self.open_project(&project.folder)?;
        let profile = project.effective.profile().ok_or(TrustError::ReadOnly)?;
        check_group_id(group_id, &project.limits)?;
        read_group(&project, group_id)?;
        let _lock = lock_group(&project, group_id)?;
        let mut file = read_group(&project, group_id)?;
        let states = members(&project, &file, &self.config().hardware)?;
        let next = states.iter().enumerate().find(|(_, member)| {
            member
                .run
                .as_ref()
                .is_none_or(|run| run.state != RunState::Finished)
        });
        let Some((index, member)) = next else {
            return Ok(None);
        };
        if profile.requires_confirmation() && !options.confirm_free {
            return Err(SeedGroupError::NeedsConfirmation {
                group: group_id.to_owned(),
            }
            .into());
        }
        let seed = member.seed;
        match &member.run {
            Some(run) => match run.state {
                RunState::Running => Err(CoreError::RunBusy {
                    run: run.run_id.clone(),
                }),
                RunState::Damaged => Err(SeedGroupError::MemberDamaged {
                    group: group_id.to_owned(),
                    run: run.run_id.clone(),
                    detail: run
                        .problem
                        .as_ref()
                        .map_or_else(String::new, ToString::to_string),
                }
                .into()),
                _ => self
                    .resume_run(&project, &run.run_id, options)
                    .map(|job| Some((seed, job))),
            },
            None => {
                let recipe = with_seed(&file.recipe, seed);
                let plan = prepare_new(
                    self.trust_store(),
                    &self.config().hardware,
                    &project,
                    &recipe,
                    options,
                )?;
                let run_id = plan.job.run_id.clone();
                let changed = if plan.job.graph_sha256 != file.graph_sha256 {
                    Some("graph")
                } else if plan.job.dataset_sha256 != file.dataset_sha256 {
                    Some("dataset")
                } else if plan.job.start.as_ref().map(|start| &start.sha256)
                    != file.start.as_ref().map(|start| &start.sha256)
                {
                    Some("start weights")
                } else {
                    None
                };
                let same = match changed {
                    Some(what) => Err(SeedGroupError::ProjectChanged {
                        group: group_id.to_owned(),
                        what: what.to_owned(),
                    }),
                    None => {
                        let used = plan.job.blocks.iter();
                        check_blocks(&file, None, used.map(|block| (&block.id, &block.sha256)))
                    }
                };
                file.members[index].run_id = Some(run_id.clone());
                let recorded = same
                    .map_err(CoreError::from)
                    .and_then(|()| write_group(&project, &file, true));
                if let Err(error) = recorded {
                    // The run never started: its folder goes again, so that no run is left
                    // that the group does not name.
                    let run_path = plan.run_path.clone();
                    drop(plan);
                    let _ = fs::remove_dir_all(run_path);
                    return Err(error);
                }
                Ok(Some((seed, self.spawn_plan(plan))))
            }
        }
    }

    /// Computes the runs of the group `group_id` one after another, as
    /// [`Core::next_seed_group_run`] chooses them, and passes what happens to `visit`. It
    /// returns once every run is finished, a run stopped or failed, or the time of the call
    /// passed.
    pub fn run_seed_group(
        &self,
        project: &Project,
        group_id: &str,
        options: &GroupRunOptions,
        visit: &mut dyn FnMut(&GroupProgress),
    ) -> Result<GroupEnd, CoreError> {
        let started = Instant::now();
        let mut runs = 0;
        loop {
            if options
                .time_limit
                .is_some_and(|limit| started.elapsed() >= limit)
                && !self.seed_group(project, group_id)?.is_finished()
            {
                return Ok(GroupEnd::TimeLimit { runs });
            }
            let Some((seed, job)) = self.next_seed_group_run(project, group_id, options.run)?
            else {
                return Ok(GroupEnd::Finished);
            };
            runs += 1;
            visit(&GroupProgress::Run {
                seed,
                run_id: job.run_id().to_owned(),
                steps: job.steps(),
            });
            let end = job.wait_with(&mut |message| match message {
                JobMessage::Event(event) => visit(&GroupProgress::Event {
                    seed,
                    event: event.clone(),
                }),
                JobMessage::LeftOver(left) => visit(&GroupProgress::LeftOver {
                    seed,
                    left: left.clone(),
                }),
                // A run answers nothing; only a job that tries a model out does. The runs of a
                // group are computed on this computer.
                JobMessage::Output(_) | JobMessage::Machine(_) | JobMessage::Ended(_) => {}
            });
            match end {
                JobEnd::Finished => {}
                JobEnd::Cancelled => {
                    return Ok(GroupEnd::Stopped {
                        run_id: job.run_id().to_owned(),
                    });
                }
                JobEnd::Failed(failure) => {
                    return Ok(GroupEnd::Failed {
                        run_id: job.run_id().to_owned(),
                        failure,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_SEEDS_PER_GROUP, SeedGroupError, check_seeds, parse_seeds};

    #[test]
    fn a_list_of_seeds_is_read_as_a_person_writes_it() {
        assert_eq!(parse_seeds("1,2,3").unwrap(), [1, 2, 3]);
        assert_eq!(parse_seeds(" 7 , 3 ,9").unwrap(), [7, 3, 9]);
        assert_eq!(parse_seeds("1-4").unwrap(), [1, 2, 3, 4]);
        assert_eq!(parse_seeds("10, 1-2").unwrap(), [10, 1, 2]);
        assert_eq!(parse_seeds("0").unwrap(), [0]);
        assert_eq!(parse_seeds("18446744073709551615").unwrap(), [u64::MAX]);
    }

    #[test]
    fn a_list_that_makes_no_sense_is_refused_with_its_code() {
        for (text, code) in [
            ("", "EL-CORE-101"),
            ("  ", "EL-CORE-101"),
            ("1,,2", "EL-CORE-104"),
            ("1,x", "EL-CORE-104"),
            ("-1", "EL-CORE-104"),
            ("1.5", "EL-CORE-104"),
            ("5-1", "EL-CORE-104"),
            ("18446744073709551616", "EL-CORE-104"),
            ("1,2,1", "EL-CORE-103"),
            ("1-3,2", "EL-CORE-103"),
            ("1-33", "EL-CORE-102"),
            ("0-18446744073709551615", "EL-CORE-102"),
        ] {
            let refused = parse_seeds(text).unwrap_err();
            assert_eq!(refused.code(), code, "{text:?}: {refused}");
        }
        let many: Vec<String> = (0..=MAX_SEEDS_PER_GROUP)
            .map(|seed| seed.to_string())
            .collect();
        assert_eq!(
            parse_seeds(&many.join(",")).unwrap_err(),
            SeedGroupError::TooManySeeds {
                found: MAX_SEEDS_PER_GROUP + 1,
                maximum: MAX_SEEDS_PER_GROUP
            }
        );
        let most: Vec<u64> = (0..MAX_SEEDS_PER_GROUP as u64).collect();
        assert!(check_seeds(&most).is_ok());
        assert_eq!(check_seeds(&[]).unwrap_err(), SeedGroupError::NoSeeds);
    }
}
