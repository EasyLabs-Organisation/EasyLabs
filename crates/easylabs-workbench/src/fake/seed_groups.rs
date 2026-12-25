//! Groups of runs that differ only in their seed, in [`FakeCore`]. The runs of a group are
//! ordinary runs of the fake core and play its scripts.

use super::{
    FakeCore,
    planned::offered,
    state::{FakeState, not_found},
};
use crate::{
    CoreFailure, CoreMethod, ProjectInfo, RunId, SeedGroupId, SeedGroupInfo, SeedGroupRun,
    SeedMember, TaskContext,
};
use easylabs_ir::{Recipe, RunStatus};
use std::collections::BTreeSet;

/// The most seeds of a group, as in the real core.
const MAX_SEEDS: usize = 32;

/// What [`FakeCore`] knows of groups. The default offers nothing.
///
/// - Empty: `groups: Some(vec![])`; from then on groups can be made and computed.
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::SeedGroups`],
///   [`CoreMethod::SeedGroup`] or [`CoreMethod::CreateSeedGroup`].
/// - Failure: [`FakeCore::set_failure`]; a failed or cancelled run through its script
///   ([`FakeCoreBuilder::run_script`](super::FakeCoreBuilder::run_script)).
#[derive(Debug, Clone, Default)]
pub struct FakeSeedGroups {
    /// The groups, made before or by the test.
    pub groups: Option<Vec<FakeSeedGroup>>,
}

/// A group of [`FakeCore`].
#[derive(Debug, Clone, PartialEq)]
pub struct FakeSeedGroup {
    /// Its name.
    pub group: SeedGroupId,
    /// Its recipe; the seed in it does not count.
    pub recipe: Recipe,
    /// The seeds with the runs made for them.
    pub members: Vec<(u64, Option<RunId>)>,
}

impl FakeSeedGroup {
    /// The group `name` of `recipe` with `seeds`, none started.
    pub fn new(name: &str, recipe: Recipe, seeds: &[u64]) -> Self {
        Self {
            group: SeedGroupId::new(name),
            recipe,
            members: seeds.iter().map(|seed| (*seed, None)).collect(),
        }
    }

    fn info(&self, state: &FakeState, project: &ProjectInfo) -> Result<SeedGroupInfo, CoreFailure> {
        let runs = &state.project(&project.folder)?.runs;
        let members = self.members.iter().map(|(seed, run)| {
            let known = run.as_ref().and_then(|run| Some((run, runs.get(run)?)));
            SeedMember {
                seed: *seed,
                run: known.map(|(run, known)| known.summary(run, state.is_running(run))),
                finished: known.is_some_and(|(_, run)| run.log().status() == RunStatus::Finished),
            }
        });
        Ok(SeedGroupInfo {
            group: self.group.clone(),
            graph: self.recipe.graph.clone(),
            steps: self.recipe.steps,
            members: members.collect(),
        })
    }
}

/// Refuses the seeds the real core refuses, with its codes.
fn check_seeds(seeds: &[u64]) -> Result<(), CoreFailure> {
    if seeds.is_empty() {
        return Err(CoreFailure::other(
            "EL-CORE-101",
            "a group needs at least one seed",
        ));
    }
    if seeds.len() > MAX_SEEDS {
        return Err(CoreFailure::other(
            "EL-CORE-102",
            format!("a group has at most {MAX_SEEDS} seeds"),
        ));
    }
    let mut seen = BTreeSet::new();
    match seeds.iter().find(|seed| !seen.insert(**seed)) {
        Some(seed) => Err(CoreFailure::other(
            "EL-CORE-103",
            format!("the seed {seed} was given twice"),
        )),
        None => Ok(()),
    }
}

impl FakeCore {
    pub(super) fn answer_parse_seeds(&self, text: &str) -> Result<Vec<u64>, CoreFailure> {
        self.enter(CoreMethod::ParseSeeds, None)?;
        offered(
            self.planned().seed_groups.groups.as_ref().map(|_| ()),
            CoreMethod::ParseSeeds,
        )?;
        let refused = |reason: String| CoreFailure::other("EL-CORE-104", reason);
        let number = |piece: &str| {
            let number = piece.trim().parse::<u64>();
            number.map_err(|_| refused(format!("\"{piece}\" is not a whole number from 0")))
        };
        let mut seeds = Vec::new();
        for part in text.split(',').filter(|_| !text.trim().is_empty()) {
            match part.split_once('-') {
                Some((first, last)) => {
                    let (first, last) = (number(first)?, number(last)?);
                    if first > last {
                        return Err(refused(format!("the range {part} runs backwards")));
                    }
                    seeds.extend((first..=last).take(MAX_SEEDS + 1));
                }
                None => seeds.push(number(part)?),
            }
        }
        check_seeds(&seeds)?;
        Ok(seeds)
    }

    pub(super) fn answer_create_seed_group(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        seeds: &[u64],
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        self.enter(CoreMethod::CreateSeedGroup, Some(task))?;
        self.refuse_when_read_only(project)?;
        let mut planned = self.planned();
        let groups = offered(
            planned.seed_groups.groups.as_mut(),
            CoreMethod::CreateSeedGroup,
        )?;
        check_seeds(seeds)?;
        let name = format!("group-{}", groups.len() + 1);
        let group = FakeSeedGroup::new(&name, recipe.clone(), seeds);
        let info = group.info(&self.lock(), project)?;
        groups.push(group);
        Ok(info)
    }

    pub(super) fn answer_next_seed_group_run(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        confirm_free: bool,
    ) -> Result<Option<SeedGroupRun>, CoreFailure> {
        self.enter(CoreMethod::NextSeedGroupRun, None)?;
        self.refuse_when_read_only(project)?;
        let known = self.known_group(group, CoreMethod::NextSeedGroupRun)?;
        let info = known.info(&self.lock(), project)?;
        let Some(index) = info.members.iter().position(|member| !member.finished) else {
            return Ok(None);
        };
        let (seed, run) = &known.members[index];
        let ticket = match run {
            Some(run) => self.continue_run(project, run, confirm_free)?,
            None => {
                let mut recipe = known.recipe.clone();
                recipe.seed = *seed;
                self.new_run(project, &recipe, confirm_free)?
            }
        };
        let mut planned = self.planned();
        let groups = planned.seed_groups.groups.iter_mut().flatten();
        if let Some(member) = groups
            .filter(|known| known.group == *group)
            .find_map(|known| known.members.get_mut(index))
        {
            member.1 = Some(ticket.run.clone());
        }
        Ok(Some(SeedGroupRun {
            seed: *seed,
            ticket,
        }))
    }

    pub(super) fn answer_seed_groups(
        &self,
        task: &TaskContext,
    ) -> Result<Vec<SeedGroupId>, CoreFailure> {
        self.enter(CoreMethod::SeedGroups, Some(task))?;
        let groups = offered(
            self.planned().seed_groups.groups.clone(),
            CoreMethod::SeedGroups,
        )?;
        let mut names: Vec<SeedGroupId> = groups.into_iter().map(|group| group.group).collect();
        names.sort();
        Ok(names)
    }

    pub(super) fn answer_seed_group(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        self.enter(CoreMethod::SeedGroup, Some(task))?;
        self.known_group(group, CoreMethod::SeedGroup)?
            .info(&self.lock(), project)
    }

    fn known_group(
        &self,
        group: &SeedGroupId,
        method: CoreMethod,
    ) -> Result<FakeSeedGroup, CoreFailure> {
        offered(self.planned().seed_groups.groups.clone(), method)?
            .into_iter()
            .find(|known| known.group == *group)
            .ok_or_else(|| not_found("group", group))
    }
}
