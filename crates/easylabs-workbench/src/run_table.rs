//! The table of runs: sorted, filtered, with a selection.

use crate::{CoreFailure, RunId, RunPlace, RunState, RunSummary};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

/// One line of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRow {
    /// The run.
    pub run: RunId,
    /// Its state.
    pub state: RunState,
    /// When it was created, as the core wrote it; none if the core could not read it.
    pub created_utc: Option<String>,
    /// The graph it trains, relative to the project; none if the core could not read it.
    pub graph: Option<String>,
    /// The seed it trains with; none if the core could not read it.
    pub seed: Option<u64>,
    /// The step of its last event.
    pub last_step: Option<u64>,
    /// The loss of its last step.
    pub last_loss: Option<f64>,
    /// Whether it has a checkpoint.
    pub has_checkpoint: bool,
    /// Whether it can be continued now, as the core decides.
    pub resumable: bool,
    /// Why it is damaged, if it is.
    pub problem: Option<CoreFailure>,
    /// The other machine that computed it or may still compute it; none for this computer.
    pub place: Option<RunPlace>,
}

impl From<&RunSummary> for RunRow {
    fn from(summary: &RunSummary) -> Self {
        Self {
            run: summary.run.clone(),
            state: summary.state,
            created_utc: summary.created_utc.clone(),
            graph: summary.graph.clone(),
            seed: summary.seed,
            last_step: summary.last_step,
            last_loss: summary.last_loss,
            has_checkpoint: summary.has_checkpoint,
            resumable: summary.resumable,
            problem: summary.problem.clone(),
            place: summary.place.clone(),
        }
    }
}

/// The variant a run is of while runs are compared: what sets it apart from the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunVariant {
    /// Which of the compared variants it is, the first one with 0: the column goes by it.
    pub place: usize,
    /// What the window calls it.
    pub name: String,
}

/// A column of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunColumn {
    /// The name of the run.
    Run,
    /// Its state.
    Status,
    /// When it was created.
    Created,
    /// The graph.
    Graph,
    /// The seed.
    Seed,
    /// The steps done.
    Steps,
    /// The last loss.
    Loss,
    /// Whether there is a checkpoint.
    Checkpoint,
    /// The variant, for the runs that are compared.
    Variant,
}

/// Which way a column is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortDirection {
    /// Smallest first.
    Ascending,
    /// Largest first.
    Descending,
}

/// What the table is filtered by. Every part that is set has to match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunFilter {
    /// Text that has to be in the name, the graph or the date of the run, without regard
    /// to case. Empty matches everything. A window that shows them in other words says in
    /// which: [`RunTable::filter_shown`].
    pub text: String,
    /// Only runs in this state.
    pub state: Option<RunState>,
    /// Only runs that have a checkpoint.
    pub only_with_checkpoint: bool,
}

impl RunFilter {
    /// Whether `row` has the state and the checkpoint asked for, whatever its texts are.
    fn fits(&self, row: &RunRow) -> bool {
        self.state.is_none_or(|state| state == row.state)
            && (!self.only_with_checkpoint || row.has_checkpoint)
    }
}

/// The runs of a project as a table.
///
/// The rows keep the order they came in until a column is chosen, and go back to it when the
/// sorting is taken back ([`clear_sort`](Self::clear_sort)). Equal values keep a
/// fixed order (by the name of the run, counting `run-9` before `run-10`), and a run
/// without a value comes last in either direction. A selection of runs, for putting their
/// curves on top of each other, goes with the table, and so does what sets the compared runs
/// apart ([`set_variants`](Self::set_variants)): it is not known of a run by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct RunTable {
    rows: Vec<RunRow>,
    /// The runs in the order they came in, whatever the rows are sorted by.
    came: Vec<RunId>,
    sort: Option<(RunColumn, SortDirection)>,
    selected: BTreeSet<RunId>,
    variants: BTreeMap<RunId, RunVariant>,
}

impl RunTable {
    /// A table of `summaries`, in the order given.
    pub fn from_summaries(summaries: &[RunSummary]) -> Self {
        Self {
            rows: summaries.iter().map(RunRow::from).collect(),
            came: runs_of(summaries),
            sort: None,
            selected: BTreeSet::new(),
            variants: BTreeMap::new(),
        }
    }

    /// Puts a new list of runs into the table. The sort order stays; the selection keeps
    /// the runs that are still there.
    pub fn replace(&mut self, summaries: &[RunSummary]) {
        self.rows = summaries.iter().map(RunRow::from).collect();
        self.came = runs_of(summaries);
        let present: BTreeSet<&RunId> = self.rows.iter().map(|row| &row.run).collect();
        self.selected.retain(|run| present.contains(run));
        if let Some((column, direction)) = self.sort {
            self.sort_by(column, direction);
        }
    }

    /// Says which variant each compared run is of, and returns whether that is new. Rows sorted
    /// by the variant follow at once.
    pub fn set_variants(&mut self, variants: BTreeMap<RunId, RunVariant>) -> bool {
        if self.variants == variants {
            return false;
        }
        self.variants = variants;
        if let Some((RunColumn::Variant, direction)) = self.sort {
            self.sort_by(RunColumn::Variant, direction);
        }
        true
    }

    /// The variants of the compared runs, by run.
    pub fn variants(&self) -> &BTreeMap<RunId, RunVariant> {
        &self.variants
    }

    /// Takes `gone` out of the table and out of the selection. Everything else stays as it is.
    pub fn remove(&mut self, gone: &[RunId]) {
        self.rows.retain(|row| !gone.contains(&row.run));
        self.came.retain(|run| !gone.contains(run));
        self.selected.retain(|run| !gone.contains(run));
        self.variants.retain(|run, _| !gone.contains(run));
    }

    /// The rows in their current order.
    pub fn rows(&self) -> &[RunRow] {
        &self.rows
    }

    /// The column the table is sorted by, if any.
    pub fn sort(&self) -> Option<(RunColumn, SortDirection)> {
        self.sort
    }

    /// Sorts by `column`.
    pub fn sort_by(&mut self, column: RunColumn, direction: SortDirection) {
        let variants = &self.variants;
        self.rows
            .sort_by(|left, right| compare(left, right, column, direction, variants));
        self.sort = Some((column, direction));
    }

    /// What a click on a column header does: sorts by it ascending, or turns the order
    /// around if the table already is sorted by it.
    pub fn toggle_sort(&mut self, column: RunColumn) {
        let direction = match self.sort {
            Some((current, SortDirection::Ascending)) if current == column => {
                SortDirection::Descending
            }
            _ => SortDirection::Ascending,
        };
        self.sort_by(column, direction);
    }

    /// Takes the sorting back: the rows stand in the order they came in again.
    pub fn clear_sort(&mut self) {
        let places: BTreeMap<&RunId, usize> = self
            .came
            .iter()
            .enumerate()
            .map(|(place, run)| (run, place))
            .collect();
        self.rows.sort_by_key(|row| places.get(&row.run).copied());
        self.sort = None;
    }

    /// The rows that match `filter`, in the current order. The text is looked for in the name,
    /// the graph and the date as the core wrote them.
    pub fn filter(&self, filter: &RunFilter) -> Vec<&RunRow> {
        self.filter_shown(filter, |row| {
            [
                Some(row.run.as_str()),
                row.graph.as_deref(),
                row.created_utc.as_deref(),
            ]
            .into_iter()
            .flatten()
        })
    }

    /// Like [`filter`](Self::filter), but the text is looked for in what `shown` returns for a
    /// row: a window names runs and dates in other words than the core writes, and a person
    /// types what they see. Without a text to look for, `shown` is not asked.
    pub fn filter_shown<'a, I>(
        &'a self,
        filter: &RunFilter,
        shown: impl Fn(&'a RunRow) -> I,
    ) -> Vec<&'a RunRow>
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        let needle = filter.text.trim().to_lowercase();
        self.rows
            .iter()
            .filter(|row| filter.fits(row))
            .filter(|row| {
                needle.is_empty()
                    || shown(row)
                        .into_iter()
                        .any(|text| text.as_ref().to_lowercase().contains(&needle))
            })
            .collect()
    }

    /// Selects `run` if it is not selected and deselects it if it is; says whether it is
    /// selected now. A run that is not in the table cannot be selected.
    pub fn toggle_selected(&mut self, run: &RunId) -> bool {
        if self.selected.remove(run) {
            return false;
        }
        if self.rows.iter().any(|row| row.run == *run) {
            self.selected.insert(run.clone());
            return true;
        }
        false
    }

    /// The selected rows, in the current order.
    pub fn selected(&self) -> Vec<&RunRow> {
        self.rows
            .iter()
            .filter(|row| self.selected.contains(&row.run))
            .collect()
    }

    /// Deselects every run.
    pub fn clear_selection(&mut self) {
        self.selected.clear();
    }
}

/// The runs of `summaries`, in their order.
fn runs_of(summaries: &[RunSummary]) -> Vec<RunId> {
    summaries
        .iter()
        .map(|summary| summary.run.clone())
        .collect()
}

fn compare(
    left: &RunRow,
    right: &RunRow,
    column: RunColumn,
    direction: SortDirection,
    variants: &BTreeMap<RunId, RunVariant>,
) -> Ordering {
    let by = |ordering: Ordering| match direction {
        SortDirection::Ascending => ordering,
        SortDirection::Descending => ordering.reverse(),
    };
    let place = |row: &RunRow| variants.get(&row.run).map(|variant| variant.place);
    let primary = match column {
        RunColumn::Run => by(natural(left.run.as_str(), right.run.as_str())),
        RunColumn::Status => by(rank(left.state).cmp(&rank(right.state))),
        RunColumn::Created => missing_last(
            left.created_utc.as_deref(),
            right.created_utc.as_deref(),
            by,
            |left, right| left.cmp(right),
        ),
        RunColumn::Graph => missing_last(
            left.graph.as_deref(),
            right.graph.as_deref(),
            by,
            |left, right| natural(left, right),
        ),
        RunColumn::Seed => missing_last(left.seed, right.seed, by, u64::cmp),
        RunColumn::Steps => missing_last(left.last_step, right.last_step, by, u64::cmp),
        RunColumn::Loss => missing_last(left.last_loss, right.last_loss, by, f64::total_cmp),
        RunColumn::Checkpoint => by(left.has_checkpoint.cmp(&right.has_checkpoint)),
        RunColumn::Variant => missing_last(place(left), place(right), by, usize::cmp),
    };
    primary.then_with(|| natural(left.run.as_str(), right.run.as_str()))
}

/// Compares two optional values; a missing one is last whichever way `by` turns the order.
fn missing_last<T: Copy>(
    left: Option<T>,
    right: Option<T>,
    by: impl Fn(Ordering) -> Ordering,
    compare: impl Fn(&T, &T) -> Ordering,
) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => by(compare(&left, &right)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// The place of a state in the order of the table: the order of [`RunState::ALL`].
fn rank(state: RunState) -> usize {
    RunState::ALL
        .iter()
        .position(|known| *known == state)
        .unwrap_or(RunState::ALL.len())
}

/// Orders names so that `run-9` comes before `run-10`: runs of digits compare as numbers,
/// everything else as text without regard to case.
fn natural(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left.chars().peekable(), right.chars().peekable());
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a), Some(b)) if a.is_ascii_digit() && b.is_ascii_digit() => {
                let (a, b) = (take_number(&mut left), take_number(&mut right));
                let ordering = a.len().cmp(&b.len()).then_with(|| a.cmp(&b));
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            (Some(a), Some(b)) => {
                let ordering = a.to_lowercase().cmp(b.to_lowercase());
                if ordering != Ordering::Equal {
                    return ordering;
                }
                left.next();
                right.next();
            }
        }
    }
}

/// The digits at the front of `characters`, without leading zeros.
fn take_number(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut digits = String::new();
    while let Some(digit) = characters.next_if(char::is_ascii_digit) {
        digits.push(digit);
    }
    let trimmed = digits.trim_start_matches('0');
    trimmed.to_owned()
}
