//! The runs a verdict still lacks: which variant needs more of them and with which seeds, and
//! the way to get them.
//!
//! Runs of the variant that are in the project already are chosen. The others start in the
//! area Train with the recipe of the variant, and are chosen once they are there. No run starts
//! twice: the list is read again first, since a run may have ended since, and one that has begun
//! goes on instead. A run that would not repeat the earlier ones, because the graph, the data, a
//! block or the start weights have changed since, is not started either.

use super::analysis::{Group, variant_key};
use super::data::Loaded;
use super::parts::ComparePart;
use super::text::run_in_sentence;
use super::{CompareArea, List};
use crate::areas::part::AreaPart;
use crate::areas::training_jobs;
use crate::names::ListedRuns;
use crate::{AreaContext, ShellRequest};
use easylabs_compare::Design;
use easylabs_ir::Recipe;
use easylabs_workbench::{
    ActionId, Area, ChangedInput, Core, CoreFailure, Msg, ProjectInfo, RunId, RunRow, RunState,
    TaskContext, TaskHandle, TaskId, TaskPoll,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The runs one variant lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lacking {
    /// The name of the variant.
    pub label: String,
    /// One of its runs: the others are to have the same recipe.
    pub like: RunId,
    /// The seeds they are to have.
    pub seeds: Vec<u64>,
}

/// Seeds none of `used` is, counted on from the largest one.
fn fresh(used: &BTreeSet<u64>) -> impl Iterator<Item = u64> + '_ {
    let last = used.last().copied().unwrap_or_default();
    (1..=u64::MAX)
        .map(move |step| last.wrapping_add(step))
        .filter(move |seed| !used.contains(seed))
}

/// The runs `groups` lack until each has `needed` seeds and the statistics can tell how the runs
/// of two variants hang together. Read as pairs, the variants need seeds they share; read as
/// independent, any others. Where `design` leaves it open, the seeds say it
/// ([`design_for_seed_groups`](easylabs_compare::design_for_seed_groups)): either all variants
/// get the same ones, or no two share one. That is the way that takes fewer runs, and the same
/// seeds if both take as many, since pairs show a difference sooner. The variant with the fewest
/// seeds comes first.
pub fn lacking(groups: &[Group], design: Design, needed: usize) -> Vec<Lacking> {
    let own: Vec<BTreeSet<u64>> = groups
        .iter()
        .map(|group| group.seeds.iter().copied().collect())
        .collect();
    let used: BTreeSet<u64> = own.iter().flatten().copied().collect();
    let beside = |seeds: &[u64]| -> Vec<Vec<u64>> {
        let missing = |own: &BTreeSet<u64>| -> Vec<u64> {
            let seeds = seeds.iter().copied();
            seeds.filter(|seed| !own.contains(seed)).collect()
        };
        own.iter().map(missing).collect()
    };
    let shared = || {
        let more = needed.saturating_sub(used.len());
        let seeds: Vec<u64> = used
            .iter()
            .copied()
            .chain(fresh(&used).take(more))
            .collect();
        beside(&seeds)
    };
    let separate = || -> Vec<Vec<u64>> {
        let mut next = fresh(&used);
        let few = own.iter().map(|own| needed.saturating_sub(own.len()));
        few.map(|more| next.by_ref().take(more).collect()).collect()
    };
    let runs = |seeds: &[Vec<u64>]| seeds.iter().map(Vec::len).sum::<usize>();
    let missing = match design {
        Design::PairedBySeed => {
            // The seeds most variants have take the fewest runs.
            let held = |seed: &u64| own.iter().filter(|own| own.contains(seed)).count();
            let mut seeds: Vec<u64> = used.iter().copied().collect();
            seeds.sort_by_key(|seed| Reverse(held(seed)));
            seeds.extend(fresh(&used).take(needed));
            seeds.truncate(needed);
            seeds.sort_unstable();
            beside(&seeds)
        }
        Design::Independent => separate(),
        Design::Unstated => {
            let none_shared = own.iter().map(BTreeSet::len).sum::<usize>() == used.len();
            let (shared, separate) = (shared(), separate());
            if none_shared && runs(&separate) < runs(&shared) {
                separate
            } else {
                shared
            }
        }
    };
    let mut lacking: Vec<(usize, Lacking)> = groups
        .iter()
        .zip(&own)
        .zip(missing)
        .filter(|(_, seeds)| !seeds.is_empty())
        .filter_map(|((group, own), seeds)| {
            let lacking = Lacking {
                label: group.label.clone(),
                like: group.runs.first()?.clone(),
                seeds,
            };
            Some((own.len(), lacking))
        })
        .collect();
    lacking.sort_by_key(|(seeds, _)| *seeds);
    lacking.into_iter().map(|(_, lacking)| lacking).collect()
}

/// Runs of one variant that are looked for, or waited for.
#[derive(Debug, Clone)]
struct Wanted {
    /// A run of the variant.
    like: RunId,
    /// What tells the variant from every other one ([`variant_key`]).
    key: String,
    /// Its recipe; the seed in it does not count.
    recipe: Recipe,
    /// The seeds of the runs.
    seeds: Vec<u64>,
}

impl Wanted {
    /// The runs `lacking` names, which are to be like `loaded`; none if that one could not be read.
    fn of(lacking: &Lacking, loaded: &Loaded) -> Option<Self> {
        let run = loaded.result.as_ref().ok()?;
        Some(Self {
            like: run.id.clone(),
            key: variant_key(&run.recipe, &run.manifest),
            recipe: run.recipe.clone(),
            seeds: lacking.seeds.clone(),
        })
    }
}

/// Whether the run of `row` trains `graph` with one of `seeds`, as far as the table says it.
/// Whether it is of a variant, only its files say.
fn may_be(row: &RunRow, graph: &str, seeds: &[u64]) -> bool {
    row.graph.as_deref() == Some(graph) && row.seed.is_some_and(|seed| seeds.contains(&seed))
}

/// Whether the run of `row` has begun and is not finished: it is computed, or it can go on.
fn has_begun(row: &RunRow) -> bool {
    match row.state {
        RunState::Running => true,
        RunState::Interrupted | RunState::Cancelled => row.resumable,
        RunState::Finished | RunState::Failed | RunState::Damaged => false,
    }
}

/// What was found in the project.
#[derive(Debug)]
struct Found {
    /// The finished runs that are there, by their seeds.
    there: BTreeMap<u64, RunId>,
    /// One that has begun and is not finished, with its state.
    begun: Option<(RunId, RunState)>,
    /// What the project no longer has as it was for the variant; only known if a run is to
    /// start.
    changed: Option<ChangedInput>,
}

/// A look through the project that is under way.
struct Search {
    wanted: Wanted,
    /// The runs that are looked at.
    among: Vec<RunId>,
    /// Whether the area Train is to start the runs that are not there.
    start: bool,
    task: TaskHandle<Found>,
}

/// Whether the runs that are missing can be started now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// They can.
    Free,
    /// The person asked for them just now: they are looked for.
    Looking,
    /// They are being computed.
    Computing,
    /// Another run is being computed.
    Busy,
}

impl Start {
    /// The key of the sentence that says why not, where that is not over in a moment.
    pub(super) fn reason(self) -> Option<&'static str> {
        match self {
            Self::Free | Self::Looking => None,
            Self::Computing => Some("compare.missing.computing"),
            Self::Busy => Some("compare.missing.busy"),
        }
    }
}

/// The way to the runs that a verdict lacks.
#[derive(Default)]
pub(super) struct LackingPart {
    /// What the person asked for, and how many lists of runs had arrived then: it goes on with the
    /// next one.
    asked: Option<(Lacking, u64)>,
    search: Option<Search>,
    /// The runs the area Train was asked to start, until they are there.
    awaited: Option<Wanted>,
    /// The runs that came since and are none of those.
    others: BTreeSet<RunId>,
}

/// Which of `candidates` are the runs `wanted`, one for each seed; and what the project no
/// longer has for the others, if those are to `start`.
fn look_through(
    core: &dyn Core,
    project: &ProjectInfo,
    wanted: &Wanted,
    candidates: &[(RunId, RunState)],
    start: bool,
    task: &TaskContext,
) -> Result<Found, CoreFailure> {
    let mut there: BTreeMap<u64, RunId> = BTreeMap::new();
    let mut begun: BTreeMap<u64, (RunId, RunState)> = BTreeMap::new();
    for (run, state) in candidates {
        match core.run_detail_for(project, run, task) {
            Ok(detail) if variant_key(&detail.recipe, &detail.manifest) == wanted.key => {
                let seed = detail.recipe.seed;
                if *state == RunState::Finished {
                    there.entry(seed).or_insert_with(|| run.clone());
                } else {
                    begun.entry(seed).or_insert_with(|| (run.clone(), *state));
                }
            }
            Err(failure) if failure.is_cancelled() => return Err(failure),
            // A run of another variant, or one that nothing can be compared with.
            Ok(_) | Err(_) => {}
        }
    }
    begun.retain(|seed, _| !there.contains_key(seed));
    let begun = begun.into_values().next();
    let all_there = wanted.seeds.iter().all(|seed| there.contains_key(seed));
    let changed = if start && !all_there && begun.is_none() {
        core.changed_since_run(project, &wanted.like, task)?
    } else {
        None
    };
    Ok(Found {
        there,
        begun,
        changed,
    })
}

/// The key of the text that says why no run was started.
fn changed_key(changed: ChangedInput) -> &'static str {
    match changed {
        ChangedInput::Graph => "compare.missing.other_graph",
        ChangedInput::Data => "compare.missing.other_data",
        ChangedInput::Block => "compare.missing.other_block",
        ChangedInput::Start => "compare.missing.other_start",
    }
}

/// Leads to the area Train without starting a run, and says why.
fn only_lead(ctx: &mut AreaContext<'_>, why: &str) {
    let line = ctx.texts.text(why);
    ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Train)));
    ctx.request(ShellRequest::Announce(line));
}

/// Leads to the area Train, where `run`, called as `names` has it, can go on: it is one of those
/// that are missing.
fn go_on_with(run: &RunId, names: &ListedRuns, ctx: &mut AreaContext<'_>) {
    let run = run_in_sentence(run.as_str(), names, ctx.texts);
    let resume = ctx.texts.text("train.run.resume");
    let args = [("run", run.as_str()), ("resume", resume.as_str())];
    let line = ctx.texts.format("compare.missing.begun", &args);
    ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Train)));
    ctx.request(ShellRequest::Announce(line));
}

impl LackingPart {
    /// Gets the runs `lacking` names: the person asked for them. What the table says of the runs
    /// may be older than the end of one of them, which would then start once more: the list is
    /// read again first.
    pub(super) fn get(&mut self, lacking: &Lacking, area: &mut CompareArea, ctx: &AreaContext<'_>) {
        if self.is_looking() {
            return;
        }
        self.awaited = None;
        self.others.clear();
        self.asked = Some((lacking.clone(), area.lists));
        area.refresh(ctx, false);
    }

    /// Whether the runs are looked for that the person asked for, or those that came since.
    fn is_looking(&self) -> bool {
        self.asked.is_some() || self.search.is_some()
    }

    /// Whether the runs `lacking` names can be started now.
    pub(super) fn start_now(&self, lacking: &Lacking, area: &CompareArea) -> Start {
        // Between two of the runs none is computed, and the next one is in the list in a moment.
        let between = self.awaited.is_some() && area.again.is_some();
        if self.is_looking() || between {
            return Start::Looking;
        }
        if area.jobs.is_empty() {
            return Start::Free;
        }
        let like = area.cache.get(&lacking.like);
        let like = like.and_then(|loaded| loaded.result.as_ref().ok());
        let is_wanted =
            |row: &RunRow| like.is_some_and(|like| may_be(row, &like.recipe.graph, &lacking.seeds));
        let mut rows = area.table.rows().iter();
        if rows.any(|row| row.state == RunState::Running && is_wanted(row)) {
            Start::Computing
        } else {
            Start::Busy
        }
    }

    /// Goes on with what the person asked for once the list is read: looks which of the runs are
    /// there. Nothing starts where the list could not be read or the person stopped that.
    fn follow_asked(&mut self, area: &CompareArea, ctx: &AreaContext<'_>) {
        if area.again.is_some() {
            return;
        }
        let Some((lacking, lists)) = self.asked.take() else {
            return;
        };
        let is_read = area.lists != lists && matches!(area.list, List::Ready);
        if !is_read || !area.chosen.contains(&lacking.like) {
            return;
        }
        match area.cache.get(&lacking.like) {
            Some(loaded) => {
                if let Some(wanted) = Wanted::of(&lacking, loaded) {
                    let candidates = self.candidates(&wanted, true, area);
                    self.look(wanted, candidates, true, ctx);
                }
            }
            // It went on since, and is loaded again.
            None if area.loading.is_some() => self.asked = Some((lacking, lists)),
            None => {}
        }
    }

    /// The runs beside the chosen ones that may be `wanted`, with their states: the finished ones,
    /// and with `begun` those that have begun, too.
    fn candidates(
        &self,
        wanted: &Wanted,
        begun: bool,
        area: &CompareArea,
    ) -> Vec<(RunId, RunState)> {
        let rows = area.table.rows().iter();
        rows.filter(|row| {
            let counts = row.state == RunState::Finished || begun && has_begun(row);
            counts
                && may_be(row, &wanted.recipe.graph, &wanted.seeds)
                && !area.chosen.contains(&row.run)
                && !self.others.contains(&row.run)
        })
        .map(|row| (row.run.clone(), row.state))
        .collect()
    }

    /// Looks through `candidates` in the background.
    fn look(
        &mut self,
        wanted: Wanted,
        candidates: Vec<(RunId, RunState)>,
        start: bool,
        ctx: &AreaContext<'_>,
    ) {
        let Some(project) = ctx.state.project.as_ref() else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let info = project.info.clone();
        // One that is not finished is looked at again once it is.
        let finished = candidates
            .iter()
            .filter(|(_, state)| *state == RunState::Finished);
        self.others.extend(finished.map(|(run, _)| run.clone()));
        let among = candidates.iter().map(|(run, _)| run.clone()).collect();
        let asked = wanted.clone();
        let label = Msg::new("compare.task.missing");
        let task = ctx.tasks.spawn(label, true, move |task| {
            look_through(core.as_ref(), &info, &asked, &candidates, start, task)
        });
        self.search = Some(Search {
            wanted,
            among,
            start,
            task,
        });
    }

    /// Chooses what was found, and has the area Train start the rest.
    fn follow_search(&mut self, area: &mut CompareArea, ctx: &mut AreaContext<'_>) {
        let Some(search) = &self.search else {
            return;
        };
        let answer = match search.task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(answer) => Some(answer),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        let Some(Search {
            mut wanted,
            among,
            start,
            ..
        }) = self.search.take()
        else {
            return;
        };
        // Somebody went on to compare something else.
        if !area.chosen.contains(&wanted.like) {
            return;
        }
        let found = match answer {
            Some(Ok(found)) => found,
            Some(Err(failure)) if start && !failure.is_cancelled() => {
                only_lead(ctx, "compare.missing.unchecked");
                return;
            }
            _ => return,
        };
        // One of them was deleted meanwhile. One that was gone before it was looked at would even
        // start once more. What is missing now, the button says.
        let rows = area.table.rows();
        let is_gone = |run: &RunId| !rows.iter().any(|row| row.run == *run);
        if found.there.values().any(is_gone) || start && among.iter().any(is_gone) {
            return;
        }
        if !found.there.is_empty() {
            let count = found.there.len().to_string();
            let line = ctx
                .texts
                .format("compare.missing.there", &[("count", &count)]);
            ctx.request(ShellRequest::Announce(line));
            wanted.seeds.retain(|seed| !found.there.contains_key(seed));
            area.choose_too(found.there.into_values(), ctx);
        }
        if wanted.seeds.is_empty() {
            return;
        }
        if start {
            let computes = !training_jobs(ctx.services.core.as_ref()).is_empty();
            match (found.begun, found.changed) {
                (Some((_, RunState::Running)), _) => {
                    let line = ctx.texts.text("compare.missing.computing");
                    ctx.request(ShellRequest::Announce(line));
                }
                (Some((run, _)), _) => go_on_with(&run, &area.names, ctx),
                (None, Some(changed)) => {
                    only_lead(ctx, changed_key(changed));
                    return;
                }
                // One began while the project was looked through.
                (None, None) if computes => {
                    let line = ctx.texts.text("compare.missing.busy");
                    ctx.request(ShellRequest::Announce(line));
                }
                (None, None) => ctx.request(ShellRequest::TrainRecipe {
                    recipe: Box::new(wanted.recipe.clone()),
                    seeds: wanted.seeds.clone(),
                }),
            }
        }
        self.awaited = Some(wanted);
    }

    /// Looks for the runs that were started, among those that came since.
    fn follow_awaited(&mut self, area: &CompareArea, ctx: &AreaContext<'_>) {
        let listed = matches!(area.list, List::Ready) && ctx.state.area == Area::Compare;
        if !listed || self.search.is_some() {
            return;
        }
        let Some(wanted) = &self.awaited else {
            return;
        };
        if !area.chosen.contains(&wanted.like) {
            self.awaited = None;
            return;
        }
        let candidates = self.candidates(wanted, false, area);
        if candidates.is_empty() {
            return;
        }
        if let Some(wanted) = self.awaited.take() {
            self.look(wanted, candidates, false, ctx);
        }
    }
}

impl AreaPart<CompareArea> for LackingPart {
    fn forget(&mut self) {
        if let Some(search) = self.search.take() {
            search.task.cancel();
        }
        *self = Self::default();
    }

    fn update(&mut self, area: &mut CompareArea, ctx: &mut AreaContext<'_>) {
        self.follow_asked(area, ctx);
        self.follow_search(area, ctx);
        self.follow_awaited(area, ctx);
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        let mine = self
            .search
            .as_ref()
            .filter(|search| search.task.id() == task);
        mine.is_some_and(|search| search.task.cancel())
    }

    fn is_busy(&self) -> bool {
        self.is_looking()
    }
}

impl ComparePart for LackingPart {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Variants with these seeds, named `A`, `B`, ….
    fn groups(seeds: &[&[u64]]) -> Vec<Group> {
        let labels = ["A", "B", "C", "D"];
        let group = |(label, seeds): (&&str, &&[u64])| Group {
            label: (*label).to_owned(),
            runs: seeds
                .iter()
                .enumerate()
                .map(|(index, _)| RunId::new(format!("{label}-{index}")))
                .collect(),
            seeds: seeds.to_vec(),
        };
        labels.iter().zip(seeds).map(group).collect()
    }

    /// Which variant lacks which seeds, with 3 needed for each.
    fn missing(seeds: &[&[u64]], design: Design) -> Vec<(String, Vec<u64>)> {
        let lacking = lacking(&groups(seeds), design, 3);
        for one in &lacking {
            assert_eq!(one.like, RunId::new(format!("{}-0", one.label)));
        }
        let pairs = lacking.into_iter().map(|one| (one.label, one.seeds));
        pairs.collect()
    }

    fn named(expected: &[(&str, &[u64])]) -> Vec<(String, Vec<u64>)> {
        let pairs = expected.iter();
        pairs
            .map(|(label, seeds)| ((*label).to_owned(), seeds.to_vec()))
            .collect()
    }

    /// What is started has to lead to a verdict: afterwards every variant has seeds enough, and
    /// either all have the same ones or no two share one.
    #[test]
    fn the_seeds_that_are_missing_lead_to_a_verdict() {
        type Case<'a> = (&'a [&'a [u64]], &'a [(&'a str, &'a [u64])]);
        let cases: [Case<'_>; 9] = [
            // One run each, with the same seed: the same two for both.
            (&[&[7], &[7]], &[("A", &[8, 9]), ("B", &[8, 9])]),
            // The seeds the other variant has.
            (&[&[1, 2, 3], &[1]], &[("B", &[2, 3])]),
            (&[&[1, 2, 3], &[1, 2, 3], &[2]], &[("C", &[1, 3])]),
            // Nothing in common: two others are fewer runs than the same four for both.
            (&[&[1, 2, 3], &[4]], &[("B", &[5, 6])]),
            // As many runs either way: the same seeds.
            (&[&[7], &[8]], &[("A", &[8, 9]), ("B", &[7, 9])]),
            // Seeds shared in part give no verdict, however many there are.
            (&[&[1, 2, 3], &[2, 3, 4]], &[("A", &[4]), ("B", &[1])]),
            (&[&[1, 2, 3, 4], &[1, 2]], &[("B", &[3, 4])]),
            // Nothing is missing.
            (&[&[1, 2, 3], &[1, 2, 3]], &[]),
            (&[&[1, 2, 3], &[4, 5, 6]], &[]),
        ];
        for (seeds, expected) in cases {
            assert_eq!(
                missing(seeds, Design::Unstated),
                named(expected),
                "{seeds:?}"
            );
        }
        // After the last number there is another one all the same.
        let last = [u64::MAX];
        assert_eq!(
            missing(&[&last, &last], Design::Unstated),
            named(&[("A", &[0, 1]), ("B", &[0, 1])])
        );
    }

    /// Whoever says how the runs hang together has said which seeds do.
    #[test]
    fn a_design_that_was_said_takes_no_more_runs_than_it_needs() {
        let many: &[u64] = &[1, 2, 3, 4, 5, 6];
        assert_eq!(
            missing(&[many, &[1]], Design::PairedBySeed),
            named(&[("B", &[2, 3])])
        );
        assert_eq!(
            missing(&[&[1, 2, 3], &[3, 4, 5]], Design::PairedBySeed),
            named(&[("B", &[1, 2])])
        );
        assert_eq!(
            missing(&[many, &[1]], Design::Independent),
            named(&[("B", &[7, 8])])
        );
        assert_eq!(missing(&[many, many], Design::Independent), named(&[]));
    }
}
