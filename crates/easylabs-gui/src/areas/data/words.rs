//! Splitting the entries of a preview into words: a first look at what a model would read,
//! before a tokenizer is chosen. A word is a run of letters and digits; everything else
//! separates words. Words are counted in lower case.

use easylabs_workbench::{CoreFailure, TaskContext, WbError};
use std::collections::HashMap;

/// The longest word kept, in characters; longer runs are cut, so that a file of one huge
/// "word" cannot fill the memory.
const MAX_WORD_CHARS: usize = 64;

/// What splitting into words found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WordCount {
    /// The entries looked at.
    pub entries: usize,
    /// The words counted.
    pub words: u64,
    /// The different words among them.
    pub distinct: usize,
    /// The most frequent words with their counts, most frequent first; ties in the order
    /// of the alphabet.
    pub top: Vec<(String, u64)>,
    /// Whether counting stopped at the bound of words.
    pub stopped_early: bool,
}

/// Splits `entries` into words and counts them, up to `max_words` words, listing the
/// `listed` most frequent. Reports progress per entry through `task` and stops when it is
/// cancelled.
pub fn count_words(
    entries: &[String],
    max_words: usize,
    listed: usize,
    task: &TaskContext,
) -> Result<WordCount, CoreFailure> {
    let mut counts: HashMap<String, u64> = HashMap::new();
    let mut found = WordCount {
        entries: entries.len(),
        ..WordCount::default()
    };
    let total = Some(entries.len() as u64);
    'entries: for (index, entry) in entries.iter().enumerate() {
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        task.report(index as u64, total, None);
        for word in entry.split(|character: char| !character.is_alphanumeric()) {
            if word.is_empty() {
                continue;
            }
            if found.words >= max_words as u64 {
                found.stopped_early = true;
                break 'entries;
            }
            let kept: String = word.chars().take(MAX_WORD_CHARS).collect();
            *counts.entry(kept.to_lowercase()).or_insert(0) += 1;
            found.words += 1;
        }
    }
    task.report(entries.len() as u64, total, None);
    found.distinct = counts.len();
    let mut ranked: Vec<(String, u64)> = counts.into_iter().collect();
    ranked.sort_by(|(a, count_a), (b, count_b)| count_b.cmp(count_a).then_with(|| a.cmp(b)));
    ranked.truncate(listed);
    found.top = ranked;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| (*text).to_owned()).collect()
    }

    #[test]
    fn words_are_runs_of_letters_and_digits_counted_in_lower_case() {
        let found = count_words(
            &entries(&["The cat, the hat.", "Über 2 Katzen!"]),
            100,
            3,
            &TaskContext::detached(),
        )
        .unwrap();
        assert_eq!(found.words, 7);
        assert_eq!(found.distinct, 6);
        assert_eq!(found.top[0], ("the".to_owned(), 2));
        assert_eq!(found.top.len(), 3);
        assert!(!found.stopped_early);
    }

    #[test]
    fn counting_stops_at_the_bound_and_when_cancelled() {
        let found = count_words(&entries(&["a b c d e"]), 3, 10, &TaskContext::detached()).unwrap();
        assert_eq!(found.words, 3);
        assert!(found.stopped_early);
        let task = TaskContext::detached();
        task.cancel();
        let stopped = count_words(&entries(&["a"]), 3, 10, &task).unwrap_err();
        assert!(stopped.is_cancelled());
    }

    #[test]
    fn a_huge_word_is_cut() {
        let huge = "x".repeat(10_000);
        let found = count_words(&entries(&[&huge]), 10, 10, &TaskContext::detached()).unwrap();
        assert_eq!(found.top[0].0.chars().count(), MAX_WORD_CHARS);
    }
}
