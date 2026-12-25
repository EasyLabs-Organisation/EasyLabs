//! What the chosen runs say together: which of them are repeats of one variant, how far
//! they can be compared at all, and what the statistics of `easylabs-compare` judge.
//!
//! Everything here is computed in a background task from the loaded runs; a frame only
//! draws the result.

use super::curve::{CurveProblem, DisplayCurve, RawPoint, display};
use super::data::{Bounds, LoadedRun};
use super::diffs::{DiffRow, GraphChanges, graph_changes, named_blocks, rows};
use super::lacking::{Lacking, lacking};
use super::style::SeriesLook;
use easylabs_compare::{
    CompareError, CompareOptions, Comparison, Design, NotEstablishedReason, PairVerdict, RunRecord,
    ScoreKind, Smoothing, Variant, compare, design_for_seed_groups,
};
use easylabs_ir::{BlockId, JsonFile as _, Recipe, RunManifest, RunStatus};
use easylabs_workbench::RunId;
use std::collections::{BTreeMap, BTreeSet};

/// What the person chose for the analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisSettings {
    /// How runs of different variants with the same seed relate.
    pub design: Design,
    /// What a run is reduced to for the verdict.
    pub score: ScoreKind,
    /// The confidence of the intervals.
    pub confidence: f64,
    /// The fewest runs each variant needs for a verdict, at least 2.
    pub min_runs: usize,
    /// How the curves are smoothed for drawing. The verdict always uses the losses as they
    /// are.
    pub smoothing: Smoothing,
}

impl Default for AnalysisSettings {
    fn default() -> Self {
        let standard = CompareOptions::standard();
        Self {
            design: standard.design,
            score: standard.score,
            confidence: standard.confidence,
            min_runs: standard.min_runs_per_variant,
            smoothing: Smoothing::None,
        }
    }
}

impl AnalysisSettings {
    /// The options of the comparison: no smoothing, whatever the curves show.
    pub fn options(&self) -> CompareOptions {
        CompareOptions {
            confidence: self.confidence,
            min_runs_per_variant: self.min_runs.max(2),
            score: self.score,
            smoothing: Smoothing::None,
            at_steps: Vec::new(),
            design: self.design,
        }
    }
}

/// Runs that differ only in their seed: repeats of one variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The name of the variant: `A`, `B`, …
    pub label: String,
    /// Its runs, in the order they were chosen.
    pub runs: Vec<RunId>,
    /// Their seeds, in the same order.
    pub seeds: Vec<u64>,
}

/// How far the chosen runs can be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Nothing found that limits the comparison.
    Comparable,
    /// The runs can be put side by side, but some differences may not be what they seem.
    Limited,
    /// The losses are not on the same footing: they cannot be compared directly.
    NotComparable,
}

/// One thing that limits the comparison, found in the files of the chosen runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    /// The runs were trained on different data.
    DifferentData,
    /// A run has no fingerprint of its data, so whether the data is the same cannot be
    /// checked.
    DataUnchecked,
    /// The runs measure their loss differently.
    DifferentLoss,
    /// The recipes plan different numbers of steps.
    DifferentSteps {
        /// The numbers of steps, smallest first.
        planned: Vec<u64>,
    },
    /// Runs that did not finish.
    NotFinished {
        /// The runs.
        runs: Vec<RunId>,
    },
    /// Runs with losses that are not finite.
    NotFinite {
        /// The runs.
        runs: Vec<RunId>,
    },
    /// Runs whose curve ends before the end of their log.
    CurveCut {
        /// The runs.
        runs: Vec<RunId>,
    },
    /// Runs that could not be loaded: nothing is known about them.
    NotLoaded {
        /// The runs.
        runs: Vec<RunId>,
    },
    /// A variant has a single run: a difference may come from the seed alone.
    SingleRuns,
    /// The batch sizes differ.
    DifferentBatch,
    /// The kinds of device differ.
    DifferentDevice,
    /// The engines differ.
    DifferentEngine,
    /// All chosen runs are repeats of one variant.
    OneVariant,
}

impl Finding {
    /// How much it limits the comparison.
    pub fn level(&self) -> Level {
        match self {
            // The statistics give no numbers for such runs ([`same_footing`]).
            Self::DifferentData | Self::DifferentLoss | Self::DifferentSteps { .. } => {
                Level::NotComparable
            }
            Self::OneVariant => Level::Comparable,
            _ => Level::Limited,
        }
    }
}

/// Why the statistics lack a run.
#[derive(Debug, Clone, PartialEq)]
pub enum Missing {
    /// The run could not be loaded.
    NotLoaded(RunId),
    /// The graph the run was computed from is not available.
    NoGraph(RunId),
    /// The files of the run do not hold together.
    Unreadable(RunId, CompareError),
}

/// What the statistics say.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Fewer than two runs are chosen.
    TooFewRuns,
    /// All chosen runs are repeats of one variant: there is nothing to compare them with.
    OneVariant,
    /// The statistics need every chosen run, and these are missing.
    Unavailable(Vec<Missing>),
    /// The comparison refused its input.
    Failed(CompareError),
    /// The comparison, with its blockers, caveats and numbers.
    Done(Box<Comparison>),
}

/// How the verdict on one pair is to be read.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// No verdict, and why.
    NotEstablished(NotEstablishedReason),
    /// The variants differ by more than the spread between seeds: `better` has the lower
    /// loss.
    Better {
        /// The variant with the lower loss.
        better: String,
    },
    /// The interval lies on one side of zero, but the difference is smaller than the
    /// spread between the seeds of a variant: no winner is named.
    WithinSpread {
        /// The larger standard deviation of the two variants.
        spread: f64,
    },
    /// With these runs no difference can be shown; that does not make them equal.
    NoDifferenceShown,
    /// The interval lies on one side of zero, but the runs are not on the same footing
    /// (other data or another loss): no winner is named.
    NoFooting,
}

/// How the verdict on `pair` is read. The rule is that of [`Comparison::reading`], so the
/// window and the copied report say the same; the window adds that it names no winner where
/// the runs are not on the same footing (`level` is [`Level::NotComparable`]). The
/// comparison itself gives no numbers for such runs.
pub fn reading(pair: &PairVerdict, comparison: &Comparison, level: Level) -> Reading {
    use easylabs_compare::Reading as Rule;
    match comparison.reading(pair) {
        Rule::NotEstablished { reason } => Reading::NotEstablished(reason),
        Rule::NoDifferenceShown => Reading::NoDifferenceShown,
        _ if level == Level::NotComparable => Reading::NoFooting,
        Rule::Better { better } => Reading::Better { better },
        Rule::WithinSpread { spread } => Reading::WithinSpread {
            spread: spread.unwrap_or(f64::NAN),
        },
    }
}

/// The key figures of one run, read from its losses as they are (never smoothed).
#[derive(Debug, Clone, PartialEq)]
pub struct RunFigures {
    /// What its log says.
    pub status: RunStatus,
    /// Its seed.
    pub seed: u64,
    /// The steps its recipe plans.
    pub planned: u64,
    /// The first loss, finite or not.
    pub first: Option<RawPoint>,
    /// The last loss, finite or not.
    pub last: Option<RawPoint>,
    /// The lowest finite loss.
    pub best: Option<RawPoint>,
    /// The number of losses that are not finite.
    pub not_finite: usize,
    /// Why the curve ends early, if it does.
    pub problem: Option<CurveProblem>,
}

impl RunFigures {
    /// The figures of `run`.
    pub fn of(run: &LoadedRun) -> Self {
        Self {
            status: run.status,
            seed: run.recipe.seed,
            planned: run.recipe.steps,
            first: run.curve.first(),
            last: run.curve.last(),
            best: run.curve.best(),
            not_finite: run.curve.non_finite(),
            problem: run.curve.problem,
        }
    }
}

/// Everything the panes draw from the chosen runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    /// The runs in the order they were chosen.
    pub order: Vec<RunId>,
    /// The curve of each loaded run, ready to draw.
    pub curves: BTreeMap<RunId, Result<DisplayCurve, CompareError>>,
    /// How the curve of each loaded run looks.
    pub looks: BTreeMap<RunId, SeriesLook>,
    /// The key figures of each loaded run.
    pub figures: BTreeMap<RunId, RunFigures>,
    /// The variants.
    pub groups: Vec<Group>,
    /// What limits the comparison.
    pub findings: Vec<Finding>,
    /// The statistics.
    pub verdict: Verdict,
    /// The runs that more seeds take, by variant.
    pub lacking: Vec<Lacking>,
    /// Whether those can be compared together with the chosen ones: only so many can at once.
    pub lacking_fit: bool,
    /// The settings side by side.
    pub rows: Vec<DiffRow>,
    /// How the graph of each run differs from the graph of the first one.
    pub graphs: Vec<(RunId, GraphChanges)>,
    /// Every block that `rows` and `graphs` name. Two of them with the same title are told
    /// apart wherever the area names one.
    pub blocks: BTreeSet<BlockId>,
}

impl Prepared {
    /// How far the runs can be compared: the most limiting finding.
    pub fn level(&self) -> Level {
        self.findings
            .iter()
            .map(Finding::level)
            .max()
            .unwrap_or(Level::Comparable)
    }

    /// The runs that could be loaded, in the order they were chosen: those the rows of the
    /// settings hold a value for, one each, in this order.
    pub fn compared(&self) -> impl Iterator<Item = &RunId> {
        self.order
            .iter()
            .filter(move |run| self.figures.contains_key(*run))
    }

    /// The variant of `run`.
    pub fn group_of(&self, run: &RunId) -> Option<&Group> {
        self.groups.iter().find(|group| group.runs.contains(run))
    }

    /// Whether `run` did all its steps, as far as its log says.
    pub fn is_finished(&self, run: &RunId) -> bool {
        let figures = self.figures.get(run);
        figures.is_some_and(|figures| figures.status == RunStatus::Finished)
    }

    /// The chosen runs that are another chosen one once more, of the same variant and with the
    /// same seed, and keep the statistics from a verdict. Of runs that are alike the last finished
    /// one is not among them, or else the last one.
    pub fn repeated(&self) -> Vec<RunId> {
        let mut repeated = Vec::new();
        for group in &self.groups {
            let mut stays: BTreeMap<u64, &RunId> = BTreeMap::new();
            for (run, seed) in group.runs.iter().zip(&group.seeds) {
                let goes = match stays.get(seed) {
                    Some(other) if self.is_finished(other) && !self.is_finished(run) => Some(run),
                    _ => stays.insert(*seed, run),
                };
                repeated.extend(goes.cloned());
            }
        }
        repeated
    }
}

/// Prepares the loaded `runs` (those that could not be loaded are `Err`) as `settings`
/// say. `None` if `cancelled` says so on the way.
pub fn prepare(
    order: &[RunId],
    runs: &[(RunId, Option<&LoadedRun>)],
    settings: &AnalysisSettings,
    bounds: &Bounds,
    cancelled: &dyn Fn() -> bool,
) -> Option<Prepared> {
    let loaded: Vec<&LoadedRun> = runs.iter().filter_map(|(_, run)| *run).collect();
    let mut curves = BTreeMap::new();
    let mut figures = BTreeMap::new();
    for run in &loaded {
        if cancelled() {
            return None;
        }
        let shown = display(&run.curve, settings.smoothing, bounds.display_points);
        curves.insert(run.id.clone(), shown);
        figures.insert(run.id.clone(), RunFigures::of(run));
    }
    let groups = groups(&loaded);
    let mut findings = findings(&loaded, &groups);
    let not_loaded: Vec<RunId> = runs
        .iter()
        .filter(|(_, run)| run.is_none())
        .map(|(id, _)| id.clone())
        .collect();
    if !not_loaded.is_empty() {
        // Nothing can be said about all chosen runs then.
        findings.retain(|finding| *finding != Finding::OneVariant);
        findings.insert(0, Finding::NotLoaded { runs: not_loaded });
    }
    if cancelled() {
        return None;
    }
    let verdict = verdict(runs, &groups, settings, bounds);
    let options = settings.options();
    let lacking = lacking(&groups, options.design, options.min_runs_per_variant);
    let more: usize = lacking.iter().map(|variant| variant.seeds.len()).sum();
    let lacking_fit = order.len() + more <= bounds.max_selected;
    let looks = looks(order, &groups);
    let rows = rows(&loaded);
    let graphs = graph_changes(&loaded, &bounds.compare);
    let blocks = named_blocks(&rows, &graphs);
    Some(Prepared {
        order: order.to_vec(),
        curves,
        looks,
        figures,
        groups,
        findings,
        verdict,
        lacking,
        lacking_fit,
        rows,
        graphs,
        blocks,
    })
}

/// What tells variants apart: everything of the recipe but the seed, and the graph, data,
/// start weights and block sources the manifest pins. A recipe may start from "the last
/// checkpoint" of a run that went on since, so its name alone does not say which weights.
pub(super) fn variant_key(recipe: &Recipe, manifest: &RunManifest) -> String {
    let mut seedless = recipe.clone();
    seedless.seed = 0;
    let seedless = seedless
        .fingerprint()
        .unwrap_or_else(|_| format!("{recipe:?}"));
    let blocks: Vec<String> = manifest
        .blocks
        .iter()
        .map(|block| format!("{}={}", block.id.as_str(), block.sha256))
        .collect();
    let start = manifest.start.as_ref();
    format!(
        "{seedless}|{}|{}|{}|{}",
        manifest.graph_sha256,
        manifest.dataset_sha256,
        start.map_or("", |record| record.sha256.as_str()),
        blocks.join(",")
    )
}

/// The name of the variant at `index`: `A` to `Z`, then `A2`, `B2`, …
fn label(index: usize) -> String {
    let letter = char::from(b'A' + (index % 26) as u8);
    match index / 26 {
        0 => letter.to_string(),
        round => format!("{letter}{}", round + 1),
    }
}

/// The runs grouped into variants, in the order they were chosen.
pub fn groups(runs: &[&LoadedRun]) -> Vec<Group> {
    let mut keys: Vec<String> = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    for run in runs {
        let key = variant_key(&run.recipe, &run.manifest);
        let index = match keys.iter().position(|known| *known == key) {
            Some(index) => index,
            None => {
                keys.push(key);
                groups.push(Group {
                    label: label(groups.len()),
                    runs: Vec::new(),
                    seeds: Vec::new(),
                });
                groups.len() - 1
            }
        };
        groups[index].runs.push(run.id.clone());
        groups[index].seeds.push(run.recipe.seed);
    }
    groups
}

/// How the curves of the runs in `order` look. The runs of a variant have one colour, and where
/// every variant and every seed can have a shape of its own, the shape says the same again: the
/// mark is that of the variant, the line pattern that of the seed. With more seeds than patterns
/// the pattern only tells the runs of a variant apart. Where a variant has too many runs for that,
/// pattern and mark go by the order of the runs. In every case the first sixteen curves differ in
/// their shape alone. Runs of one variant only have a colour each.
fn looks(order: &[RunId], groups: &[Group]) -> BTreeMap<RunId, SeriesLook> {
    let seeds: BTreeSet<u64> = groups
        .iter()
        .flat_map(|group| group.seeds.iter().copied())
        .collect();
    let each_once = |group: &Group| {
        let different: BTreeSet<u64> = group.seeds.iter().copied().collect();
        different.len() == group.seeds.len()
    };
    let a_mark_each = groups.len() <= SeriesLook::MARKS;
    let shapes_suffice =
        a_mark_each && seeds.len() <= SeriesLook::DASHES && groups.iter().all(each_once);
    let patterns_suffice = a_mark_each
        && groups
            .iter()
            .all(|group| group.runs.len() <= SeriesLook::DASHES);
    let mut looks = BTreeMap::new();
    for (index, run) in order.iter().enumerate() {
        let of_run = groups.iter().enumerate().find_map(|(variant, group)| {
            let at = group.runs.iter().position(|known| known == run)?;
            Some((variant, at, *group.seeds.get(at)?))
        });
        // A run that could not be loaded is of no variant and has no curve.
        let Some((variant, at, seed)) = of_run else {
            continue;
        };
        let look = if groups.len() < 2 {
            SeriesLook::at(index)
        } else if shapes_suffice {
            SeriesLook {
                color: variant,
                dash: seeds.range(..seed).count(),
                mark: variant,
            }
        } else if patterns_suffice {
            SeriesLook {
                color: variant,
                dash: at,
                mark: variant,
            }
        } else {
            SeriesLook {
                color: variant,
                ..SeriesLook::at(index)
            }
        };
        looks.insert(run.clone(), look);
    }
    looks
}

/// What the losses of `run` measure. The recipe names a loss of the project by its id alone; the
/// manifest pins its version. A run on preference pairs does not use it: its loss holds the `beta`
/// of the pairs.
fn measure_of(run: &LoadedRun) -> String {
    if let Some(preference) = &run.recipe.preference {
        return format!("{preference:?}");
    }
    let mut sources = run.manifest.blocks.iter();
    let source = sources.find(|block| block.id == run.recipe.loss.id);
    format!(
        "{:?}|{:?}",
        run.recipe.loss,
        source.map(|block| &block.sha256)
    )
}

/// Whether the losses of the two runs stand on the same footing, so that the statistics have
/// numbers for them: the same data, the same loss and as many steps.
pub(super) fn same_footing(run: &LoadedRun, other: &LoadedRun) -> bool {
    run.manifest.dataset_sha256 == other.manifest.dataset_sha256
        && run.recipe.steps == other.recipe.steps
        && measure_of(run) == measure_of(other)
}

/// Whether one of the two runs is the other once more: the same variant with the same seed. The
/// statistics take each seed of a variant once.
pub(super) fn same_run(run: &LoadedRun, other: &LoadedRun) -> bool {
    run.recipe.seed == other.recipe.seed
        && variant_key(&run.recipe, &run.manifest) == variant_key(&other.recipe, &other.manifest)
}

/// What limits the comparison of `runs`.
pub fn findings(runs: &[&LoadedRun], groups: &[Group]) -> Vec<Finding> {
    let mut found = Vec::new();
    if runs.len() < 2 {
        return found;
    }
    let differ = |value: &dyn Fn(&LoadedRun) -> String| {
        let first = value(runs[0]);
        runs.iter().any(|run| value(run) != first)
    };
    // The data is what its fingerprint says; its file name alone says nothing. Without a
    // fingerprint the file names are all there is to go by, and that is said.
    let fingerprints = runs
        .iter()
        .all(|run| !run.manifest.dataset_sha256.is_empty());
    if fingerprints {
        if differ(&|run| run.manifest.dataset_sha256.clone()) {
            found.push(Finding::DifferentData);
        }
    } else {
        found.push(Finding::DataUnchecked);
        if differ(&|run| run.recipe.data.clone()) {
            found.push(Finding::DifferentData);
        }
    }
    if differ(&measure_of) {
        found.push(Finding::DifferentLoss);
    }
    let mut planned: Vec<u64> = runs.iter().map(|run| run.recipe.steps).collect();
    planned.sort_unstable();
    planned.dedup();
    if planned.len() > 1 {
        found.push(Finding::DifferentSteps { planned });
    }
    let which = |keep: &dyn Fn(&LoadedRun) -> bool| -> Vec<RunId> {
        runs.iter()
            .filter(|run| keep(run))
            .map(|run| run.id.clone())
            .collect()
    };
    let unfinished = which(&|run| run.status != RunStatus::Finished);
    if !unfinished.is_empty() {
        found.push(Finding::NotFinished { runs: unfinished });
    }
    let not_finite = which(&|run| run.curve.non_finite() > 0);
    if !not_finite.is_empty() {
        found.push(Finding::NotFinite { runs: not_finite });
    }
    let cut = which(&|run| run.curve.problem.is_some());
    if !cut.is_empty() {
        found.push(Finding::CurveCut { runs: cut });
    }
    if groups.len() < 2 {
        found.push(Finding::OneVariant);
    } else if groups.iter().any(|group| group.runs.len() < 2) {
        found.push(Finding::SingleRuns);
    }
    if differ(&|run| run.recipe.batch.to_string()) {
        found.push(Finding::DifferentBatch);
    }
    if differ(&|run| format!("{:?}", run.recipe.device)) {
        found.push(Finding::DifferentDevice);
    }
    if differ(&|run| {
        format!(
            "{}|{}",
            run.manifest.engine.name, run.manifest.engine.version
        )
    }) {
        found.push(Finding::DifferentEngine);
    }
    found
}

/// How runs with the same seed relate, as the seeds of the variants with `min_runs` seeds or
/// more say it: pairs where every two of them have the same seeds, independent where no two
/// share one. Seeds shared only in part leave it unstated: then there is no verdict until the
/// person says it.
fn design_by_seeds(groups: &[Group], min_runs: usize) -> Design {
    let seeds: Vec<BTreeSet<u64>> = groups
        .iter()
        .map(|group| group.seeds.iter().copied().collect::<BTreeSet<u64>>())
        .filter(|seeds| seeds.len() >= min_runs)
        .collect();
    let mut answers = seeds.iter().enumerate().flat_map(|(index, first)| {
        seeds[index + 1..]
            .iter()
            .map(move |other| design_for_seed_groups(first, other))
    });
    let Some(answer) = answers.next() else {
        return Design::Unstated;
    };
    if answers.all(|other| other == answer) {
        answer
    } else {
        Design::Unstated
    }
}

/// The statistics of `runs` grouped as `groups`.
fn verdict(
    runs: &[(RunId, Option<&LoadedRun>)],
    groups: &[Group],
    settings: &AnalysisSettings,
    bounds: &Bounds,
) -> Verdict {
    if runs.len() < 2 {
        return Verdict::TooFewRuns;
    }
    let mut missing = Vec::new();
    let mut records: BTreeMap<&RunId, &RunRecord> = BTreeMap::new();
    for (id, run) in runs {
        match run {
            None => missing.push(Missing::NotLoaded(id.clone())),
            Some(run) => match &run.record {
                None => missing.push(Missing::NoGraph(id.clone())),
                Some(Err(error)) => missing.push(Missing::Unreadable(id.clone(), error.clone())),
                Some(Ok(record)) => {
                    records.insert(id, record);
                }
            },
        }
    }
    if !missing.is_empty() {
        return Verdict::Unavailable(missing);
    }
    if groups.len() < 2 {
        return Verdict::OneVariant;
    }
    let variants: Vec<Variant> = groups
        .iter()
        .map(|group| Variant {
            label: group.label.clone(),
            runs: group
                .runs
                .iter()
                .filter_map(|id| records.get(id).map(|record| (*record).clone()))
                .collect(),
        })
        .collect();
    let mut options = settings.options();
    if options.design == Design::Unstated {
        options.design = design_by_seeds(groups, options.min_runs_per_variant);
    }
    match compare(&variants, &options, &bounds.compare) {
        Ok(comparison) => Verdict::Done(Box::new(comparison)),
        Err(error) => Verdict::Failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::super::diffs::{Label, Value};
    use super::super::fixtures::{
        DATA_SHA, OTHER_SHA, bounds, loaded, loaded_with, recipe, variant,
    };
    use super::*;
    use easylabs_compare::Judgement;
    use easylabs_ir::{
        BlockSource, LoraSpec, LoraTarget, PreferenceSpec, Recipe, StartRecord, StartWeights,
    };

    fn run_prepare(runs: &[LoadedRun], settings: &AnalysisSettings) -> Prepared {
        let order: Vec<RunId> = runs.iter().map(|run| run.id.clone()).collect();
        let pairs: Vec<(RunId, Option<&LoadedRun>)> =
            runs.iter().map(|run| (run.id.clone(), Some(run))).collect();
        prepare(&order, &pairs, settings, &bounds(), &|| false).unwrap()
    }

    fn independent() -> AnalysisSettings {
        AnalysisSettings {
            design: Design::Independent,
            ..AnalysisSettings::default()
        }
    }

    fn first_reading(prepared: &Prepared) -> Reading {
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison: {:?}", prepared.verdict);
        };
        let results = comparison.results.as_ref().expect("numbers");
        reading(&results.verdicts[0], comparison, prepared.level())
    }

    fn both(a: Vec<LoadedRun>, b: Vec<LoadedRun>) -> Vec<LoadedRun> {
        a.into_iter().chain(b).collect()
    }

    #[test]
    fn repeats_that_differ_only_in_the_seed_form_one_variant() {
        let runs = both(
            variant("a", 0.001, &[1.0, 1.1, 0.9]),
            variant("b", 0.003, &[2.0, 2.1, 1.9]),
        );
        let prepared = run_prepare(&runs, &independent());
        assert_eq!(prepared.groups.len(), 2);
        assert_eq!(prepared.groups[0].label, "A");
        assert_eq!(prepared.groups[0].seeds, [1, 2, 3]);
        assert_eq!(prepared.groups[1].label, "B");
        assert_eq!(prepared.groups[1].runs.len(), 3);
    }

    /// The looks of `runs`, in their order.
    fn looks_of(runs: &[LoadedRun]) -> Vec<SeriesLook> {
        let prepared = run_prepare(runs, &AnalysisSettings::default());
        runs.iter().map(|run| prepared.looks[&run.id]).collect()
    }

    /// No two of `looks` have the same line pattern and the same marks.
    #[track_caller]
    fn assert_shapes_differ(looks: &[SeriesLook]) {
        let shapes: BTreeSet<(usize, usize)> =
            looks.iter().map(|look| (look.dash, look.mark)).collect();
        assert_eq!(shapes.len(), looks.len(), "{looks:?}");
    }

    /// The colour and the marks say which variant a curve is of, the line pattern which seed it
    /// has, in whatever order the runs were chosen.
    #[test]
    fn the_curves_of_a_variant_have_one_colour_and_those_of_a_seed_one_pattern() {
        let runs = [
            loaded("a-7", recipe(7, 0.001), &[4.0, 1.0]),
            loaded("b-9", recipe(9, 0.003), &[4.0, 2.0]),
            loaded("a-9", recipe(9, 0.001), &[4.0, 1.1]),
            loaded("b-7", recipe(7, 0.003), &[4.0, 2.1]),
            loaded("a-8", recipe(8, 0.001), &[4.0, 1.2]),
        ];
        let looks = looks_of(&runs);
        let look = |color, dash, mark| SeriesLook { color, dash, mark };
        assert_eq!(
            looks,
            [
                look(0, 0, 0),
                look(1, 2, 1),
                look(0, 2, 0),
                look(1, 0, 1),
                look(0, 1, 0),
            ]
        );
        assert_shapes_differ(&looks);
    }

    /// With more seeds than there are line patterns, the marks still say the variant.
    #[test]
    fn the_marks_say_the_variant_however_many_seeds_there_are() {
        let runs = [
            loaded("a-1", recipe(1, 0.001), &[4.0, 1.0]),
            loaded("a-2", recipe(2, 0.001), &[4.0, 1.1]),
            loaded("a-3", recipe(3, 0.001), &[4.0, 1.2]),
            loaded("b-4", recipe(4, 0.003), &[4.0, 2.0]),
            loaded("b-5", recipe(5, 0.003), &[4.0, 2.1]),
            loaded("b-6", recipe(6, 0.003), &[4.0, 2.2]),
        ];
        let looks = looks_of(&runs);
        let marks: Vec<usize> = looks.iter().map(|look| look.mark).collect();
        assert_eq!(marks, [0, 0, 0, 1, 1, 1]);
        assert_shapes_differ(&looks);
    }

    /// Runs that differ in nothing but their seed have nothing else to be told apart by.
    #[test]
    fn repeats_of_one_variant_have_a_colour_each() {
        let looks = looks_of(&variant("a", 0.001, &[1.0, 1.1, 0.9]));
        let colors: Vec<usize> = looks.iter().map(|look| look.color).collect();
        assert_eq!(colors, [0, 1, 2]);
        assert_shapes_differ(&looks);
    }

    /// With more seeds than line patterns, more variants than marks, or one seed twice, colour
    /// still says the variant, and up to sixteen curves differ in their shape alone.
    #[test]
    fn many_curves_keep_the_colour_of_their_variant_and_differ_in_shape() {
        let five: Vec<f64> = (0..5).map(|index| 1.0 + 0.1 * f64::from(index)).collect();
        let seeds = both(variant("a", 0.001, &five), variant("b", 0.003, &five));
        let variants: Vec<LoadedRun> = (1..=5)
            .flat_map(|number| {
                let rate = 0.001 * f64::from(number);
                variant(&format!("rate-{number}"), rate, &[1.0, 1.1])
            })
            .collect();
        let mut twice = variant("a", 0.001, &[1.0, 1.1]);
        twice.push(loaded("a-again", recipe(1, 0.001), &[4.0, 3.0, 2.5, 1.0]));
        twice.extend(variant("b", 0.003, &[2.0]));
        for (runs, expected) in [
            (seeds, vec![0, 0, 0, 0, 0, 1, 1, 1, 1, 1]),
            (variants, vec![0, 0, 1, 1, 2, 2, 3, 3, 4, 4]),
            (twice, vec![0, 0, 0, 1]),
        ] {
            let looks = looks_of(&runs);
            let colors: Vec<usize> = looks.iter().map(|look| look.color).collect();
            assert_eq!(colors, expected);
            assert_shapes_differ(&looks);
        }
    }

    /// A run that could not be loaded has no curve and takes no look from the others.
    #[test]
    fn a_run_that_is_not_loaded_has_no_look() {
        let known = loaded("a", recipe(1, 0.001), &[4.0, 1.0]);
        let (lost, there) = (RunId::new("lost"), known.id.clone());
        let order = [lost.clone(), there.clone()];
        let runs = [(lost.clone(), None), (there.clone(), Some(&known))];
        let settings = AnalysisSettings::default();
        let prepared = prepare(&order, &runs, &settings, &bounds(), &|| false).unwrap();
        assert_eq!(prepared.looks.get(&lost), None);
        assert!(prepared.looks.contains_key(&there));
    }

    #[test]
    fn one_run_per_variant_never_names_a_winner() {
        let runs = vec![
            loaded("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            loaded("b", recipe(2, 0.003), &[4.0, 3.0, 2.0, 0.1]),
        ];
        let prepared = run_prepare(&runs, &independent());
        assert!(prepared.findings.contains(&Finding::SingleRuns));
        assert!(matches!(
            first_reading(&prepared),
            Reading::NotEstablished(NotEstablishedReason::TooFewRuns { .. })
        ));
    }

    #[test]
    fn seeds_shared_in_part_without_a_stated_design_give_no_verdict() {
        let runs = both(
            variant("a", 0.001, &[1.0, 1.1, 0.9]),
            variant("b", 0.003, &[2.0, 2.1, 1.9, 2.05]),
        );
        let prepared = run_prepare(&runs, &AnalysisSettings::default());
        assert_eq!(
            first_reading(&prepared),
            Reading::NotEstablished(NotEstablishedReason::DesignNotStated {
                shared_seeds: vec![1, 2, 3]
            })
        );
    }

    #[test]
    fn the_same_seeds_without_a_stated_design_are_read_as_pairs() {
        let runs = both(
            variant("a", 0.001, &[1.0, 1.1, 0.9]),
            variant("b", 0.003, &[2.0, 2.2, 1.95]),
        );
        let prepared = run_prepare(&runs, &AnalysisSettings::default());
        assert_eq!(
            first_reading(&prepared),
            Reading::Better {
                better: "A".to_owned()
            }
        );
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison: {:?}", prepared.verdict);
        };
        let pair = &comparison.results.as_ref().expect("numbers").verdicts[0];
        assert_eq!((pair.design, pair.pairs), (Design::PairedBySeed, Some(3)));
    }

    #[test]
    fn a_clear_difference_beyond_the_spread_names_the_better_variant() {
        let runs = both(
            variant("a", 0.001, &[1.0, 1.1, 0.9]),
            variant("b", 0.003, &[2.0, 2.1, 1.9]),
        );
        let prepared = run_prepare(&runs, &independent());
        assert_eq!(prepared.level(), Level::Comparable);
        assert_eq!(
            first_reading(&prepared),
            Reading::Better {
                better: "A".to_owned()
            }
        );
    }

    #[test]
    fn a_difference_smaller_than_the_spread_between_seeds_names_no_winner() {
        // Twenty runs each: the interval excludes zero, but the difference of 0.9 is
        // smaller than the spread of about 1.03 between the seeds of either variant.
        let finals = |base: f64| -> Vec<f64> {
            (0..20)
                .map(|index| if index % 2 == 0 { base } else { base + 2.0 })
                .collect()
        };
        let runs = both(
            variant("a", 0.001, &finals(0.0)),
            variant("b", 0.003, &finals(0.9)),
        );
        let prepared = run_prepare(&runs, &independent());
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison");
        };
        let pair = &comparison.results.as_ref().unwrap().verdicts[0];
        assert!(
            matches!(pair.judgement, Judgement::Different { .. }),
            "the interval alone would name a winner: {:?}",
            pair.judgement
        );
        let Reading::WithinSpread { spread } = first_reading(&prepared) else {
            panic!("a winner was named");
        };
        assert!(spread > 0.9);
    }

    #[test]
    fn read_as_pairs_the_difference_the_interval_is_about_decides() {
        // Ten pairs by seed differ by about 1.5. Two runs of A without a partner end high,
        // so over all runs B is only about 1.17 above A. The larger spread between seeds is
        // about 1.23: the pairs the interval is about differ by more, all runs by less.
        let paired: Vec<f64> = (0..10)
            .map(|index| if index % 2 == 0 { 0.0 } else { 2.0 })
            .collect();
        let mut a = paired.clone();
        a.extend([3.0, 3.0]);
        let b: Vec<f64> = paired
            .iter()
            .enumerate()
            .map(|(index, value)| value + 1.5 + 0.01 * ((index % 3) as f64 - 1.0))
            .collect();
        let runs = both(variant("a", 0.001, &a), variant("b", 0.003, &b));
        let settings = AnalysisSettings {
            design: Design::PairedBySeed,
            ..AnalysisSettings::default()
        };
        let prepared = run_prepare(&runs, &settings);
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison: {:?}", prepared.verdict);
        };
        let pair = &comparison.results.as_ref().expect("numbers").verdicts[0];
        assert!(
            matches!(pair.judgement, Judgement::Different { .. }),
            "{:?}",
            pair.judgement
        );
        assert_eq!((pair.pairs, pair.left_out), (Some(10), 2));
        let means = pair.paired_means.expect("read as pairs");
        assert!(pair.observed_difference.abs() < 1.2, "{pair:?}");
        assert!(means.difference.abs() > 1.3, "{means:?}");
        assert_eq!(
            first_reading(&prepared),
            Reading::Better {
                better: "A".to_owned()
            }
        );
    }
    #[test]
    fn a_variant_without_spread_gives_no_verdict() {
        let runs = both(
            variant("a", 0.001, &[1.0, 1.0, 1.0]),
            variant("b", 0.003, &[2.0, 2.1, 1.9]),
        );
        let prepared = run_prepare(&runs, &independent());
        assert!(matches!(
            first_reading(&prepared),
            Reading::NotEstablished(NotEstablishedReason::NoSpread { .. })
        ));
    }

    #[test]
    fn runs_not_on_the_same_footing_name_no_winner() {
        let runs = both(
            variant("a", 0.001, &[1.0, 1.1, 0.9]),
            variant("b", 0.003, &[2.0, 2.1, 1.9]),
        );
        let prepared = run_prepare(&runs, &independent());
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison");
        };
        let pair = &comparison.results.as_ref().unwrap().verdicts[0];
        assert_eq!(
            reading(pair, comparison, Level::NotComparable),
            Reading::NoFooting
        );
    }

    #[test]
    fn other_data_is_not_comparable_and_gets_no_numbers() {
        let runs = vec![
            loaded("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            loaded_with("b", recipe(2, 0.001), &[4.0, 3.0, 2.0, 1.5], |manifest| {
                manifest.dataset_sha256 = OTHER_SHA.into();
            }),
        ];
        let prepared = run_prepare(&runs, &independent());
        assert!(prepared.findings.contains(&Finding::DifferentData));
        assert_eq!(prepared.level(), Level::NotComparable);
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison");
        };
        assert!(comparison.results.is_none());
        assert!(!comparison.blockers.is_empty());
    }

    /// The statistics give no numbers for runs of different lengths, and the window says so too.
    #[test]
    fn runs_with_other_steps_are_not_comparable_and_get_no_numbers() {
        let runs = vec![
            loaded("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            loaded("b", recipe(1, 0.003), &[4.0, 3.0, 2.0, 1.5, 1.0]),
        ];
        let prepared = run_prepare(&runs, &independent());
        assert!(prepared.findings.contains(&Finding::DifferentSteps {
            planned: vec![4, 5]
        }));
        assert_eq!(prepared.level(), Level::NotComparable);
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison");
        };
        assert!(comparison.results.is_none());
        assert!(!same_footing(&runs[0], &runs[1]));
    }

    /// Of a run that is there twice the later one stays, unless only the earlier one is finished.
    #[test]
    fn a_run_that_is_there_twice_is_named_once() {
        let mut runs = vec![
            loaded("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            loaded("again", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            loaded("other-seed", recipe(2, 0.001), &[4.0, 3.0, 2.0, 1.1]),
            loaded("other-rate", recipe(1, 0.003), &[4.0, 3.0, 2.0, 1.5]),
        ];
        assert!(same_run(&runs[0], &runs[1]));
        assert!(!same_run(&runs[0], &runs[2]) && !same_run(&runs[0], &runs[3]));
        let repeated = |runs: &[LoadedRun]| run_prepare(runs, &independent()).repeated();
        assert_eq!(repeated(&runs), [RunId::new("a")]);
        runs[1].status = RunStatus::Cancelled;
        assert_eq!(repeated(&runs), [RunId::new("again")]);
    }

    #[test]
    fn a_run_with_a_value_that_is_not_a_number_is_kept_out_of_the_statistics() {
        let runs = vec![
            loaded("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            loaded("b", recipe(2, 0.003), &[4.0, f64::NAN, 2.0, 1.5]),
        ];
        let prepared = run_prepare(&runs, &independent());
        assert!(prepared.findings.contains(&Finding::NotFinite {
            runs: vec![RunId::new("b")]
        }));
        let Verdict::Unavailable(missing) = &prepared.verdict else {
            panic!("the statistics took the run: {:?}", prepared.verdict);
        };
        assert!(matches!(&missing[0], Missing::Unreadable(run, _) if run.as_str() == "b"));
        // The curve keeps the value and does not bridge it.
        let curve = prepared.curves[&RunId::new("b")].as_ref().unwrap();
        assert_eq!(curve.pieces.len(), 2);
        assert_eq!(curve.non_finite, 1);
        assert!(prepared.figures[&RunId::new("b")].first.is_some());
    }

    #[test]
    fn a_run_without_its_graph_leaves_the_statistics_unavailable() {
        let mut without = loaded("b", recipe(2, 0.003), &[4.0, 3.0, 2.0, 1.5]);
        without.graph = super::super::data::RunGraph::NotAvailable { changed: true };
        without.record = None;
        let runs = vec![
            loaded("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]),
            without,
        ];
        let prepared = run_prepare(&runs, &independent());
        assert_eq!(
            prepared.verdict,
            Verdict::Unavailable(vec![Missing::NoGraph(RunId::new("b"))])
        );
        // The settings side by side are shown all the same.
        assert!(prepared.rows.iter().any(|row| !row.equal));
    }

    #[test]
    fn a_run_that_could_not_be_loaded_is_said_and_shifts_no_value_to_another_run() {
        let first = loaded("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0]);
        let last = loaded("c", recipe(1, 0.003), &[4.0, 3.0, 2.0, 1.5]);
        let [a, b, c] = ["a", "b", "c"].map(RunId::new);
        let lost = Finding::NotLoaded {
            runs: vec![b.clone()],
        };
        let prepared = |runs: &[(RunId, Option<&LoadedRun>)]| {
            let order: Vec<RunId> = runs.iter().map(|(run, _)| run.clone()).collect();
            prepare(&order, runs, &independent(), &bounds(), &|| false).unwrap()
        };
        let three = prepared(&[
            (a.clone(), Some(&first)),
            (b.clone(), None),
            (c.clone(), Some(&last)),
        ]);
        assert_eq!(three.compared().collect::<Vec<_>>(), [&a, &c]);
        assert!(three.rows.iter().all(|row| row.values.len() == 2));
        assert!(three.findings.contains(&lost));
        // With a single run left, nothing says that the two can be compared.
        let two = prepared(&[(b, None), (c, Some(&last))]);
        assert_eq!(two.findings, [lost]);
        assert_eq!(two.level(), Level::Limited);
    }

    #[test]
    fn missing_data_fingerprints_are_said_and_file_names_compared() {
        let runs = vec![
            loaded_with("a", recipe(1, 0.001), &[4.0, 3.0, 2.0, 1.0], |manifest| {
                manifest.dataset_sha256 = String::new();
            }),
            loaded("b", recipe(2, 0.001), &[4.0, 3.0, 2.0, 1.5]),
        ];
        let prepared = run_prepare(&runs, &independent());
        assert!(prepared.findings.contains(&Finding::DataUnchecked));
        assert!(!prepared.findings.contains(&Finding::DifferentData));
        assert_eq!(DATA_SHA.len(), 64);
    }

    #[test]
    fn all_repeats_of_one_variant_are_said_to_be_one_variant() {
        let runs = variant("a", 0.001, &[1.0, 1.1, 0.9]);
        let prepared = run_prepare(&runs, &independent());
        assert_eq!(prepared.verdict, Verdict::OneVariant);
        assert!(prepared.findings.contains(&Finding::OneVariant));
        assert_eq!(prepared.level(), Level::Comparable);
    }

    /// Two runs that differ in their seed and in the version of the block `my.own`, which
    /// `place` puts into their recipe.
    fn with_two_versions(place: fn(&mut Recipe)) -> Vec<LoadedRun> {
        [(1, DATA_SHA), (2, OTHER_SHA)]
            .map(|(seed, sha256)| {
                let mut recipe = recipe(seed, 0.001);
                place(&mut recipe);
                let run = format!("run-{seed}");
                loaded_with(&run, recipe, &[4.0, 3.0, 2.0, 1.0], |manifest| {
                    manifest.blocks = vec![BlockSource {
                        id: BlockId::new("my.own"),
                        file: "blocks/my.own.block.json".to_owned(),
                        sha256: sha256.to_owned(),
                    }];
                })
            })
            .into()
    }

    #[test]
    fn runs_with_two_versions_of_a_block_are_no_repeats_of_one_variant() {
        let optimizer = with_two_versions(|recipe| recipe.optimizer.id = BlockId::new("my.own"));
        let prepared = run_prepare(&optimizer, &independent());
        assert_eq!(prepared.groups.len(), 2);
        assert!(!prepared.findings.contains(&Finding::OneVariant));
        assert!(!prepared.findings.contains(&Finding::DifferentLoss));
        // Two versions of a loss measure two things, though the recipe is the same.
        let loss = with_two_versions(|recipe| recipe.loss.id = BlockId::new("my.own"));
        let prepared = run_prepare(&loss, &independent());
        assert_eq!(prepared.groups.len(), 2);
        assert!(prepared.findings.contains(&Finding::DifferentLoss));
        assert_eq!(prepared.level(), Level::NotComparable);
    }

    /// A run that began with the last checkpoint of the run `first`, which was the one after
    /// `step` with the checksum `sha256`; `edit` changes its recipe.
    fn started(
        run: &str,
        seed: u64,
        (step, sha256): (u64, &str),
        edit: impl FnOnce(&mut Recipe),
    ) -> LoadedRun {
        let mut recipe = recipe(seed, 0.001);
        let from = |step| StartWeights::Run {
            run: "first".to_owned(),
            step,
        };
        recipe.start = Some(from(None));
        edit(&mut recipe);
        loaded_with(run, recipe, &[4.0, 3.0, 2.0, 1.0], |manifest| {
            manifest.start = Some(StartRecord {
                source: from(Some(step)),
                sha256: sha256.to_owned(),
            });
        })
    }

    #[test]
    fn runs_on_pairs_are_held_to_beta_and_not_to_the_loss_of_their_recipe() {
        let on_pairs = |run: &str, beta: f64, loss: &str| {
            started(run, 1, (3, DATA_SHA), |recipe| {
                recipe.preference = Some(PreferenceSpec { beta });
                recipe.loss.id = BlockId::new(loss);
            })
        };
        let first = on_pairs("a", 0.1, "std.cross_entropy");
        let other_beta = [first.clone(), on_pairs("b", 0.5, "std.cross_entropy")];
        let prepared = run_prepare(&other_beta, &independent());
        assert!(prepared.findings.contains(&Finding::DifferentLoss));
        assert_eq!(prepared.level(), Level::NotComparable);
        let Verdict::Done(comparison) = &prepared.verdict else {
            panic!("no comparison: {:?}", prepared.verdict);
        };
        assert!(comparison.results.is_none());

        let unused_block = [first, on_pairs("b", 0.1, "my.own")];
        let prepared = run_prepare(&unused_block, &independent());
        assert!(!prepared.findings.contains(&Finding::DifferentLoss));
    }

    #[test]
    fn a_recipe_whose_start_went_on_since_makes_another_variant() {
        let same = [(1, DATA_SHA), (2, DATA_SHA)];
        let other = [(1, DATA_SHA), (2, OTHER_SHA)];
        for (starts, variants) in [(same, 1), (other, 2)] {
            let runs = starts.map(|(seed, sha256)| {
                started(&format!("run-{seed}"), seed, (3 * seed, sha256), |_| {})
            });
            let prepared = run_prepare(&runs, &independent());
            assert_eq!(prepared.groups.len(), variants);
        }
    }

    #[test]
    fn the_table_shows_start_weights_adapters_and_beta_only_where_a_run_has_them() {
        let plain = loaded("plain", recipe(1, 0.001), &[4.0, 3.0]);
        let keys = |runs: &[LoadedRun]| -> Vec<(&'static str, Vec<Value>)> {
            run_prepare(runs, &independent())
                .rows
                .into_iter()
                .filter_map(|row| match row.label {
                    Label::Key(key) => Some((key, row.values)),
                    _ => None,
                })
                .filter(|(key, _)| {
                    ["row.start", "row.adapter", "row.preference"]
                        .iter()
                        .any(|part| key.contains(part))
                })
                .collect()
        };
        assert!(keys(&[plain.clone(), plain.clone()]).is_empty());

        let special = started("special", 1, (3, DATA_SHA), |recipe| {
            recipe.adapter = Some(LoraSpec {
                rank: 4,
                alpha: 8.0,
                targets: vec![LoraTarget {
                    tensor: "*/weight".to_owned(),
                    block: Some(BlockId::new("std.linear")),
                }],
            });
            recipe.preference = Some(PreferenceSpec { beta: 0.1 });
        });
        let expected = [
            (
                "compare.diff.row.start",
                Value::Word("compare.diff.start_random"),
                Value::Text("first".to_owned()),
            ),
            (
                "compare.diff.row.start_step",
                Value::Absent,
                Value::Whole(3),
            ),
            (
                "compare.diff.row.start_fingerprint",
                Value::Absent,
                Value::Hash(DATA_SHA.to_owned()),
            ),
            (
                "compare.diff.row.adapter_rank",
                Value::Absent,
                Value::Whole(4),
            ),
            (
                "compare.diff.row.adapter_alpha",
                Value::Absent,
                Value::Float(8.0),
            ),
            (
                "compare.diff.row.adapter_targets",
                Value::Absent,
                Value::Targets(vec![LoraTarget {
                    tensor: "*/weight".to_owned(),
                    block: Some(BlockId::new("std.linear")),
                }]),
            ),
            (
                "compare.diff.row.preference_beta",
                Value::Absent,
                Value::Float(0.1),
            ),
        ]
        .map(|(key, plain, special)| (key, vec![plain, special]));
        assert_eq!(keys(&[plain, special]), expected);
    }

    #[test]
    fn a_cancelled_preparation_gives_nothing() {
        let runs = variant("a", 0.001, &[1.0, 1.1]);
        let order: Vec<RunId> = runs.iter().map(|run| run.id.clone()).collect();
        let pairs: Vec<(RunId, Option<&LoadedRun>)> =
            runs.iter().map(|run| (run.id.clone(), Some(run))).collect();
        assert!(prepare(&order, &pairs, &independent(), &bounds(), &|| true).is_none());
    }
}
