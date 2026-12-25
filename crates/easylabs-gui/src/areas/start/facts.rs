//! What the window can tell a lesson about itself, for the tasks of the lessons.
//!
//! The window answers the narrow questions of `easylabs-learn` ([`AppState`]) from what it
//! knows today: the finished runs of the open project, asked of the core, and the commands
//! the area itself ran. It has no graph of the area Design yet, so conditions on the graph
//! cannot be checked automatically; such tasks are ticked off by hand.

use crate::AreaContext;
use crate::BuiltPlaces;
use crate::areas::training_jobs;
use easylabs_ir::Graph;
use easylabs_learn::{AppState, AskedChecks, Condition, Place};
use easylabs_workbench::{JobId, Milestone, Msg, RunState, TaskHandle, TaskPoll};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

/// What the window knows for the conditions of tasks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowFacts {
    /// The finished runs of the open project, once counted.
    pub finished_runs: Option<u64>,
    /// The commands the area ran itself, oldest first.
    pub commands: Vec<String>,
    /// What the person got done in this window, in any area.
    pub milestones: BTreeSet<Milestone>,
}

impl WindowFacts {
    /// The same, with the open project counted as one made here: for the first lesson, which
    /// takes the project a person has already.
    pub fn with_open_project(&self) -> Self {
        let mut facts = self.clone();
        facts.commands.push(super::NEW_COMMAND.to_owned());
        facts
    }
}

impl AppState for WindowFacts {
    fn current_graph(&self) -> Option<&Graph> {
        None
    }

    fn graph_check(&self) -> Option<bool> {
        None
    }

    fn checks_asked(&self) -> Option<AskedChecks> {
        None
    }

    fn finished_runs(&self) -> Option<u64> {
        self.finished_runs
    }

    fn recent_commands(&self) -> Vec<String> {
        self.commands.clone()
    }
}

/// Whether the window can check a condition now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// It cannot, because the step takes place where this build has nothing yet: the task
    /// cannot be done there, so it is never checked as done (it can be ticked off by hand).
    PlaceMissing,
    /// It can, and does so while the task is shown.
    Checkable,
    /// It can once a project is open.
    NeedsProject,
    /// It cannot yet: the window does not see what the condition asks about.
    NotYet,
}

/// Whether the window can check `condition` of a step at `place`: `built` says which places
/// the window has built, `project_open` whether a project is open, `observed` names the
/// commands whose running the window sees. A step at a place that is not built is never
/// checked, whatever its condition.
pub fn support(
    condition: &Condition,
    place: Option<Place>,
    built: &BuiltPlaces,
    project_open: bool,
    observed: &[&str],
) -> Support {
    if place.is_some_and(|place| !built.has(place)) {
        return Support::PlaceMissing;
    }
    match condition {
        Condition::GraphHasBlock { .. } | Condition::GraphCheck { .. } => Support::NotYet,
        Condition::RunsFinished { .. } if project_open => Support::Checkable,
        Condition::RunsFinished { .. } => Support::NeedsProject,
        Condition::CommandRan { command } if observed.contains(&command.as_str()) => {
            Support::Checkable
        }
        Condition::CommandRan { .. } => Support::NotYet,
    }
}

/// The count of finished runs of the open project, asked of the core in the background.
#[derive(Default)]
pub struct RunCount {
    counted: Option<(PathBuf, u64)>,
    counting: Option<(PathBuf, TaskHandle<u64>)>,
    /// The project for which the core could not count; asked again only on request.
    failed: Option<PathBuf>,
    /// The jobs that trained a run when the area last looked.
    jobs: Vec<JobId>,
    /// Whether a run started, ended or was deleted since the runs were last counted.
    stale: bool,
}

impl RunCount {
    /// The count for the open project, if it is known.
    pub fn get(&self, ctx: &AreaContext<'_>) -> Option<u64> {
        let folder = &ctx.state.project.as_ref()?.info.folder;
        self.counted
            .as_ref()
            .filter(|(counted, _)| counted == folder)
            .map(|(_, count)| *count)
    }

    /// Whether the core is being asked.
    pub fn is_busy(&self) -> bool {
        self.counting.is_some()
    }

    /// Whether the core could not count the runs of the open project and is not being
    /// asked again: the count waits for "Check again".
    pub fn has_failed(&self, ctx: &AreaContext<'_>) -> bool {
        ctx.state.project.as_ref().is_some_and(|project| {
            self.counting.is_none() && self.failed.as_ref() == Some(&project.info.folder)
        })
    }

    /// Asks the core for the count of the open project, unless it is known or being asked;
    /// with `again`, also when it is known.
    pub fn ask(&mut self, ctx: &AreaContext<'_>, again: bool) {
        let Some(project) = ctx.state.project.as_ref() else {
            return;
        };
        let folder = project.info.folder.clone();
        if self
            .counting
            .as_ref()
            .is_some_and(|(known, _)| *known == folder)
        {
            return;
        }
        let failed = self.failed.as_ref() == Some(&folder);
        if !again && (self.get(ctx).is_some() || failed) {
            return;
        }
        self.failed = None;
        let core = Arc::clone(&ctx.services.core);
        let info = project.info.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("task.count_runs"), false, move |task| {
                let runs = core.runs_for(&info, task)?;
                let finished = runs
                    .iter()
                    .filter(|run| run.state == RunState::Finished)
                    .count();
                Ok(u64::try_from(finished).unwrap_or(u64::MAX))
            });
        self.counting = Some((folder, task));
    }

    /// The runs changed: what is known of them is counted again.
    pub fn runs_changed(&mut self) {
        self.stale = true;
    }

    /// Looks at the task once, and counts again what is known once a run started or ended:
    /// whoever comes back from training finds the run counted. `true` when a new count arrived.
    pub fn update(&mut self, ctx: &AreaContext<'_>) -> bool {
        let arrived = self.poll();
        let jobs = training_jobs(ctx.services.core.as_ref());
        if self.jobs != jobs {
            self.jobs = jobs;
            self.stale = true;
        }
        if self.stale && self.counting.is_none() {
            self.stale = false;
            if self.get(ctx).is_some() {
                self.ask(ctx, true);
            }
        }
        arrived
    }

    fn poll(&mut self) -> bool {
        let Some((folder, task)) = &self.counting else {
            return false;
        };
        match task.poll() {
            TaskPoll::Running(_) => false,
            TaskPoll::Done(Ok(count)) => {
                self.counted = Some((folder.clone(), count));
                self.counting = None;
                true
            }
            TaskPoll::Done(Err(_)) => {
                self.failed = Some(folder.clone());
                self.counting = None;
                false
            }
            TaskPoll::Cancelled | TaskPoll::Collected => {
                self.counting = None;
                false
            }
        }
    }

    /// Forgets the count, when another project opens.
    pub fn forget(&mut self) {
        self.counted = None;
        self.failed = None;
        if let Some((_, task)) = self.counting.take() {
            task.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_ir::BlockId;

    /// `support` at no particular place, in the standard window.
    fn here(condition: &Condition, project_open: bool, observed: &[&str]) -> Support {
        support(
            condition,
            None,
            &BuiltPlaces::standard(),
            project_open,
            observed,
        )
    }

    #[test]
    fn what_the_window_cannot_see_is_not_checked() {
        let graph = Condition::GraphHasBlock {
            block: BlockId::new("std.linear"),
            at_least: 1,
        };
        assert_eq!(here(&graph, true, &["new"]), Support::NotYet);
        let check = Condition::GraphCheck { passes: true };
        assert_eq!(here(&check, true, &["new"]), Support::NotYet);
        let runs = Condition::RunsFinished { at_least: 1 };
        assert_eq!(here(&runs, true, &[]), Support::Checkable);
        assert_eq!(here(&runs, false, &[]), Support::NeedsProject);
        let new = Condition::CommandRan {
            command: "new".to_owned(),
        };
        assert_eq!(here(&new, false, &["new"]), Support::Checkable);
        assert_eq!(here(&new, false, &[]), Support::NotYet);
        let run = Condition::CommandRan {
            command: "run".to_owned(),
        };
        assert_eq!(here(&run, true, &["new"]), Support::NotYet);
    }
    /// Every place, built or not, with every kind of condition, with and without a project
    /// and with every command seen or not: a step at a place that is not built is never
    /// checked; anywhere else the place changes nothing.
    #[test]
    fn a_step_at_a_place_that_is_not_built_is_never_checked() {
        use easylabs_learn::Place;
        let places = [
            Place::Start,
            Place::Design,
            Place::Data,
            Place::Train,
            Place::Compare,
            Place::Library,
            Place::TryOut,
            Place::Paper,
        ];
        let conditions = [
            Condition::GraphHasBlock {
                block: BlockId::new("std.linear"),
                at_least: 1,
            },
            Condition::GraphCheck { passes: true },
            Condition::RunsFinished { at_least: 1 },
            Condition::CommandRan {
                command: "new".to_owned(),
            },
        ];
        let built = BuiltPlaces::standard();
        let mut cases = 0;
        for place in places {
            for condition in &conditions {
                for project_open in [false, true] {
                    for observed in [&[][..], &["new"][..]] {
                        let found = support(condition, Some(place), &built, project_open, observed);
                        if built.has(place) {
                            assert_eq!(found, here(condition, project_open, observed));
                        } else {
                            assert_eq!(found, Support::PlaceMissing, "{place:?} {condition:?}");
                        }
                        cases += 1;
                    }
                }
            }
        }
        assert_eq!(cases, 8 * 4 * 2 * 2);
    }
}
