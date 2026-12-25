//! Finding the letters of a query in a text, in order but not necessarily side by side, and
//! rating how well they sit.
//!
//! Each word of the query must appear in the text as a subsequence, ignoring case. Of all
//! the ways it can appear, the best one counts: a letter at the start of a word and a letter
//! right after the previous one earn a bonus; letters skipped in between cost a little.

/// Every matched letter.
const MATCH: i32 = 16;
/// A letter at the start of a word.
const WORD_START: i32 = 24;
/// A letter at the very start of the text.
const FIRST: i32 = 8;
/// A letter right after the previous matched one; as much as a word start, so that a run of
/// letters is not beaten by letters scattered over many short words.
const CONSECUTIVE: i32 = 24;
/// The cost of a gap between two matched letters, on top of one point per skipped letter.
const GAP_START: i32 = 3;
/// The most a word loses for starting late in the text.
const LEADING_GAP_LIMIT: usize = 8;

/// The best way the query sits in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    /// Higher is better.
    pub(super) score: i32,
    /// The positions of the matched characters in the text, counted in characters, sorted.
    pub(super) positions: Vec<usize>,
}

/// `c` without case. A character whose lower case is more than one character stays as it
/// is.
pub(super) fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => c,
    }
}

/// The words of `query`, each folded.
pub(super) fn words(query: &str) -> Vec<Vec<char>> {
    query
        .split_whitespace()
        .map(|word| word.chars().map(fold).collect())
        .collect()
}

/// How `words` sit in `text`; `None` if one of them does not. With no words, every text
/// matches with score 0.
pub(super) fn find(words: &[Vec<char>], text: &str) -> Option<Found> {
    let original: Vec<char> = text.chars().collect();
    let folded: Vec<char> = original.iter().copied().map(fold).collect();
    let mut score = 0;
    let mut positions = Vec::new();
    for word in words {
        let (word_score, word_positions) = find_word(word, &original, &folded)?;
        score += word_score;
        positions.extend(word_positions);
    }
    positions.sort_unstable();
    positions.dedup();
    Some(Found { score, positions })
}

/// Whether the character at `index` starts a word: the first one, one after a character
/// that is not a letter or digit, or a capital after a small letter.
fn starts_word(original: &[char], index: usize) -> bool {
    match index.checked_sub(1).map(|before| original[before]) {
        None => true,
        Some(before) => {
            !before.is_alphanumeric() || (before.is_lowercase() && original[index].is_uppercase())
        }
    }
}

/// The score of a match at `index`, without what the neighbours add.
fn base(original: &[char], index: usize) -> i32 {
    let mut score = MATCH;
    if starts_word(original, index) {
        score += WORD_START;
    }
    if index == 0 {
        score += FIRST;
    }
    score
}

/// Converts a count of characters to a score; texts are far shorter than `i32::MAX`.
fn points(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// The best placement of `word` in the text, by dynamic programming over (letter of the
/// word, position in the text). Runs in time proportional to their product.
fn find_word(word: &[char], original: &[char], folded: &[char]) -> Option<(i32, Vec<usize>)> {
    let (rows, columns) = (word.len(), folded.len());
    if rows == 0 {
        return Some((0, Vec::new()));
    }
    if rows > columns || !is_subsequence(word, folded) {
        return None;
    }
    // best[row * columns + column]: the best score with letter `row` at `column`;
    // from[...]: where letter `row - 1` sits on that best way.
    // A table too large to count its cells in has no room in memory either: no match.
    let cells = rows.checked_mul(columns)?;
    let mut best: Vec<Option<i32>> = vec![None; cells];
    let mut from: Vec<usize> = vec![0; cells];
    for column in 0..columns {
        if folded[column] == word[0] {
            best[column] = Some(base(original, column) - points(column.min(LEADING_GAP_LIMIT)));
        }
    }
    for row in 1..rows {
        let above = (row - 1) * columns;
        // The best of `best[above + k] + k` over every k at least two columns back: a gap
        // of `column - 1 - k` letters then costs `GAP_START + column - 1 - k`.
        let mut far: Option<(i32, usize)> = None;
        for column in row..columns {
            if column >= 2 {
                let back = column - 2;
                if let Some(score) = best[above + back] {
                    let value = score + points(back);
                    if far.is_none_or(|(known, _)| value > known) {
                        far = Some((value, back));
                    }
                }
            }
            if folded[column] != word[row] {
                continue;
            }
            let mut choice =
                best[above + column - 1].map(|score| (score + CONSECUTIVE, column - 1));
            if let Some((value, back)) = far {
                let score = value - points(column - 1) - GAP_START;
                if choice.is_none_or(|(known, _)| score > known) {
                    choice = Some((score, back));
                }
            }
            if let Some((score, back)) = choice {
                best[row * columns + column] = Some(score + base(original, column));
                from[row * columns + column] = back;
            }
        }
    }
    let last = (rows - 1) * columns;
    let (mut column, score) = (0..columns)
        .filter_map(|column| best[last + column].map(|score| (column, score)))
        .fold(
            None,
            |found: Option<(usize, i32)>, (column, score)| match found {
                Some((_, known)) if known >= score => found,
                _ => Some((column, score)),
            },
        )?;
    let mut positions = vec![0; rows];
    for row in (0..rows).rev() {
        positions[row] = column;
        column = from[row * columns + column];
    }
    Some((score, positions))
}

/// Whether the letters of `word` appear in `text` in order.
fn is_subsequence(word: &[char], text: &[char]) -> bool {
    let mut letters = word.iter();
    let mut next = letters.next();
    for c in text {
        if next == Some(c) {
            next = letters.next();
        }
    }
    next.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score_of(query: &str, text: &str) -> Option<i32> {
        find(&words(query), text).map(|found| found.score)
    }

    #[test]
    fn letters_in_order_match_and_others_do_not() {
        assert!(score_of("trn", "Training starten").is_some());
        assert!(score_of("ntr", "Training").is_none());
        assert!(score_of("TRN", "training").is_some());
        assert!(score_of("", "anything").is_some());
        assert!(score_of("x", "").is_none());
    }

    #[test]
    fn the_best_placement_is_found_not_the_first() {
        // The greedy way takes the "n" inside "long"; the best way takes the start of
        // "node".
        let found = find(&words("no"), "a long node").unwrap();
        assert_eq!(found.positions, [7, 8]);
    }

    #[test]
    fn starts_of_words_and_neighbours_count_more() {
        let start = score_of("sa", "select all").unwrap();
        let inside = score_of("sa", "classical").unwrap();
        assert!(start > inside, "{start} {inside}");
        let together = score_of("zoom", "zoom in").unwrap();
        let apart = score_of("zoom", "z o o m").unwrap();
        assert!(together > apart, "{together} {apart}");
    }

    #[test]
    fn positions_count_characters_not_bytes() {
        let found = find(&words("gr"), "Größe rund").unwrap();
        assert_eq!(found.positions, [0, 1]);
        let found = find(&words("ß"), "Größe").unwrap();
        assert_eq!(found.positions, [3]);
    }

    #[test]
    fn every_word_must_match() {
        assert!(score_of("start run", "Start training").is_none());
        assert!(score_of("train start", "Start training").is_some());
    }
}
