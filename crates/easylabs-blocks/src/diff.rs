//! The difference of two sources, line by line.

/// What happened to one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineChange {
    /// The line is in both texts.
    Same,
    /// The line is only in the old text.
    Removed,
    /// The line is only in the new text.
    Added,
}

/// One line of a difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    /// What happened to the line.
    pub change: LineChange,
    /// Its number in the old text, counted from 1; `None` for an added line.
    pub old_line: Option<usize>,
    /// Its number in the new text, counted from 1; `None` for a removed line.
    pub new_line: Option<usize>,
    /// The text of the line, without its line break.
    pub text: String,
}

/// The difference of two texts: every line of both, in order, with removed lines before
/// the added lines that replace them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceDiff {
    /// The lines.
    pub lines: Vec<DiffLine>,
    /// Whether the search for the shortest difference stopped at its work limit. Then the
    /// part between the first and the last changed line is shown whole: all its old lines
    /// removed, all its new lines added. Both texts can still be read from the lines.
    pub coarse: bool,
    /// Whether the two texts are the same bytes. The lines alone cannot show every change:
    /// a line break `\r\n` for `\n`, or a missing last line break, leaves them the same,
    /// but not the checksum of the source.
    pub same_bytes: bool,
}

impl Default for SourceDiff {
    /// The difference of two empty texts.
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            coarse: false,
            same_bytes: true,
        }
    }
}

impl SourceDiff {
    /// Whether the two texts are the same: the same bytes, and so the same lines. For a
    /// variant the old text is the starting point the project holds; whether the variant
    /// still is the block it names is
    /// [`VariantDiff::is_original`](crate::VariantDiff::is_original).
    pub fn is_unchanged(&self) -> bool {
        self.same_bytes
    }
}

/// The shortest line difference of `old` and `new` (the algorithm of Myers), found with
/// at most `max_work` steps of work: one for each position the search keeps and each pair
/// of lines it compares. Beyond that, the difference is [`SourceDiff::coarse`].
///
/// Lines end at `\n`; a `\r` before it is not part of the line. Whether the texts are the
/// same bytes is in [`SourceDiff::same_bytes`]. Without the limit, time and memory would
/// grow with the square of the number of changed lines.
pub fn diff_lines(old: &str, new: &str, max_work: u64) -> SourceDiff {
    let same_bytes = old == new;
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old_middle, new_middle) = (
        &old[prefix..old.len() - suffix],
        &new[prefix..new.len() - suffix],
    );
    // With one side empty, removing or adding it all is the shortest difference already.
    let found = if old_middle.is_empty() || new_middle.is_empty() {
        None
    } else {
        edits(old_middle, new_middle, max_work)
    };
    let coarse = found.is_none() && !old_middle.is_empty() && !new_middle.is_empty();
    let middle = found.unwrap_or_else(|| {
        let removed = old_middle.iter().map(|_| LineChange::Removed);
        removed
            .chain(new_middle.iter().map(|_| LineChange::Added))
            .collect()
    });
    let mut lines = Vec::with_capacity(old.len().max(new.len()));
    let (mut at_old, mut at_new) = (0, 0);
    let mut push = |change: LineChange, lines: &mut Vec<DiffLine>| {
        let (old_line, new_line) = match change {
            LineChange::Same => {
                at_old += 1;
                at_new += 1;
                (Some(at_old), Some(at_new))
            }
            LineChange::Removed => {
                at_old += 1;
                (Some(at_old), None)
            }
            LineChange::Added => {
                at_new += 1;
                (None, Some(at_new))
            }
        };
        let text = match change {
            LineChange::Added => new[at_new - 1],
            _ => old[at_old - 1],
        };
        lines.push(DiffLine {
            change,
            old_line,
            new_line,
            text: text.to_owned(),
        });
    };
    for _ in 0..prefix {
        push(LineChange::Same, &mut lines);
    }
    for change in middle {
        push(change, &mut lines);
    }
    for _ in 0..suffix {
        push(LineChange::Same, &mut lines);
    }
    SourceDiff {
        lines,
        coarse,
        same_bytes,
    }
}

/// The furthest positions in the old text after one number of edits, for the diagonals
/// that number can reach: `reach[k + d]` for `k` from `-d` to `d`.
struct Round {
    d: isize,
    reach: Vec<isize>,
}

impl Round {
    /// The furthest position on diagonal `k`.
    fn at(&self, k: isize) -> isize {
        usize::try_from(k + self.d)
            .ok()
            .and_then(|index| self.reach.get(index))
            .copied()
            .unwrap_or(0)
    }
}

/// Whether the path to diagonal `k` after `d` edits comes down from diagonal `k + 1` (an
/// added line) rather than from `k - 1` (a removed line).
fn comes_down(previous: &Round, k: isize, d: isize) -> bool {
    k == -d || (k != d && previous.at(k - 1) < previous.at(k + 1))
}

/// The edit script of `old` into `new`, removals before additions at each place; `None`
/// if finding it takes more than `max_work` steps.
fn edits(old: &[&str], new: &[&str], max_work: u64) -> Option<Vec<LineChange>> {
    let (n, m) = (as_signed(old.len()), as_signed(new.len()));
    let mut work: u64 = 0;
    let mut step = |count: u64| {
        work = work.saturating_add(count);
        work <= max_work
    };
    // `rounds[d]` holds the furthest positions after `d` edits.
    let mut rounds: Vec<Round> = Vec::new();
    let mut d = 0;
    loop {
        let mut reach = Vec::new();
        let mut done = false;
        for k in (-d..=d).step_by(2) {
            if !step(2) {
                return None;
            }
            let mut x = match rounds.last() {
                None => 0,
                Some(previous) if comes_down(previous, k, d) => previous.at(k + 1),
                Some(previous) => previous.at(k - 1) + 1,
            };
            let mut y = x - k;
            while x < n && y < m && line(old, x) == line(new, y) {
                if !step(1) {
                    return None;
                }
                x += 1;
                y += 1;
            }
            reach.push(x);
            reach.push(0);
            done |= x >= n && y >= m;
        }
        reach.pop();
        rounds.push(Round { d, reach });
        if done || d > n + m {
            break;
        }
        d += 1;
    }
    Some(walk_back(&rounds, n, m))
}

/// Walks the rounds of the search back from the end and returns the edit script.
fn walk_back(rounds: &[Round], n: isize, m: isize) -> Vec<LineChange> {
    let mut script = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (1..rounds.len()).rev() {
        let (previous, d) = (&rounds[d - 1], as_signed(d));
        let k = x - y;
        let down = comes_down(previous, k, d);
        let previous_k = if down { k + 1 } else { k - 1 };
        let previous_x = previous.at(previous_k);
        let previous_y = previous_x - previous_k;
        let (start_x, start_y) = if down {
            (previous_x, previous_y + 1)
        } else {
            (previous_x + 1, previous_y)
        };
        while x > start_x && y > start_y {
            script.push(LineChange::Same);
            x -= 1;
            y -= 1;
        }
        script.push(if down {
            LineChange::Added
        } else {
            LineChange::Removed
        });
        x = previous_x;
        y = previous_y;
    }
    while x > 0 && y > 0 {
        script.push(LineChange::Same);
        x -= 1;
        y -= 1;
    }
    script.reverse();
    order_removals_first(script)
}

/// The line at `at`, if there is one.
fn line<'a>(text: &[&'a str], at: isize) -> Option<&'a str> {
    usize::try_from(at)
        .ok()
        .and_then(|at| text.get(at).copied())
}

/// A count as a signed number; no text has more lines than that.
fn as_signed(count: usize) -> isize {
    isize::try_from(count).unwrap_or(isize::MAX)
}

/// Within each run of changes, puts the removed lines before the added ones.
fn order_removals_first(script: Vec<LineChange>) -> Vec<LineChange> {
    let mut ordered = Vec::with_capacity(script.len());
    let mut run: Vec<LineChange> = Vec::new();
    for change in script {
        if change == LineChange::Same {
            run.sort_by_key(|change| *change == LineChange::Added);
            ordered.append(&mut run);
            ordered.push(change);
        } else {
            run.push(change);
        }
    }
    run.sort_by_key(|change| *change == LineChange::Added);
    ordered.append(&mut run);
    ordered
}

#[cfg(test)]
#[path = "diff_tests.rs"]
mod tests;
