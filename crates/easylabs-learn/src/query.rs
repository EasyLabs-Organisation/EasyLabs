//! What the window asks: the next lesson, locked lessons and why, and "What is this?".

use crate::{Catalog, GlossaryEntry, Lesson, Progress, text::fold};
use easylabs_ir::Language;

/// A lesson that cannot be started yet, in the chosen language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked<'a> {
    /// The id of the lesson.
    pub id: &'a str,
    /// Its title.
    pub title: &'a str,
    /// The prerequisites that are not complete, as (id, title), in the order the lesson
    /// lists them.
    pub missing: Vec<(&'a str, &'a str)>,
}

/// A glossary entry in the chosen language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermView<'a> {
    /// The id of the entry.
    pub id: &'a str,
    /// The name of its group.
    pub group: &'a str,
    /// The word that is explained.
    pub term: &'a str,
    /// One sentence in everyday language.
    pub summary: &'a str,
    /// A few sentences with more detail.
    pub detail: &'a str,
    /// Related entries, as (id, term).
    pub see_also: Vec<(&'a str, &'a str)>,
}

impl Catalog {
    /// The prerequisites of `lesson` that are not complete.
    pub fn missing_prerequisites<'a>(
        &'a self,
        lesson: &Lesson,
        progress: &Progress,
    ) -> Vec<&'a Lesson> {
        lesson
            .requires
            .iter()
            .filter_map(|id| self.lesson(id))
            .filter(|required| !progress.is_completed(required))
            .collect()
    }

    /// Whether the lesson `id` exists and cannot be started yet.
    pub fn is_locked(&self, id: &str, progress: &Progress) -> bool {
        self.lesson(id)
            .is_some_and(|lesson| !self.missing_prerequisites(lesson, progress).is_empty())
    }

    /// The lesson to suggest next: a lesson that was begun and is not complete comes first;
    /// otherwise the first lesson, in the order of [`Catalog::lessons`], that is neither
    /// complete nor locked. `None` when every open lesson is complete.
    pub fn next_lesson(&self, progress: &Progress) -> Option<&Lesson> {
        let open = |lesson: &&Lesson| {
            !progress.is_completed(lesson)
                && self.missing_prerequisites(lesson, progress).is_empty()
        };
        let begun = |lesson: &&Lesson| {
            lesson
                .steps
                .iter()
                .any(|step| progress.is_step_done(&lesson.id, &step.id))
        };
        self.lessons
            .iter()
            .filter(open)
            .find(begun)
            .or_else(|| self.lessons.iter().find(open))
    }

    /// Every lesson that cannot be started yet, with the prerequisites it waits for, in
    /// `language`.
    pub fn locked(&self, progress: &Progress, language: Language) -> Vec<Locked<'_>> {
        self.lessons
            .iter()
            .filter_map(|lesson| {
                let missing = self.missing_prerequisites(lesson, progress);
                (!missing.is_empty()).then(|| Locked {
                    id: &lesson.id,
                    title: lesson.title.get(language),
                    missing: missing
                        .iter()
                        .map(|required| (required.id.as_str(), required.title.get(language)))
                        .collect(),
                })
            })
            .collect()
    }

    fn view<'a>(&'a self, entry: &'a GlossaryEntry, language: Language) -> TermView<'a> {
        TermView {
            id: &entry.id,
            group: self
                .glossary
                .group(&entry.group)
                .map_or("", |group| group.title.get(language)),
            term: entry.term.get(language),
            summary: entry.summary.get(language),
            detail: entry.detail.get(language),
            see_also: entry
                .see_also
                .iter()
                .filter_map(|id| self.glossary.entry(id))
                .map(|related| (related.id.as_str(), related.term.get(language)))
                .collect(),
        }
    }

    /// The glossary entry `id` in `language`.
    pub fn term(&self, id: &str, language: Language) -> Option<TermView<'_>> {
        self.glossary
            .entry(id)
            .map(|entry| self.view(entry, language))
    }

    /// The glossary entry that explains the block `block`, such as `std.linear`.
    pub fn term_for_block(&self, block: &str, language: Language) -> Option<TermView<'_>> {
        self.glossary
            .entries
            .iter()
            .find(|entry| entry.blocks.iter().any(|known| known.as_str() == block))
            .map(|entry| self.view(entry, language))
    }

    /// The glossary entry that explains the error code `code`, such as `EL-API-404`.
    pub fn term_for_code(&self, code: &str, language: Language) -> Option<TermView<'_>> {
        self.glossary
            .entries
            .iter()
            .find(|entry| entry.codes.iter().any(|known| known == code))
            .map(|entry| self.view(entry, language))
    }

    /// The glossary entries that match `query`, best first, in `language`.
    ///
    /// The search ignores case, and an umlaut matches its spelling with `e` (`ä` and `ae`).
    /// Ranked from best: the term in `language` is the query, starts with it, contains it;
    /// then the same for the term in the other language; then the query appears in the
    /// summary, then in the detail, both in `language`. Equal ranks keep the order of the
    /// glossary. A query of only spaces finds nothing.
    pub fn search_glossary(&self, query: &str, language: Language) -> Vec<TermView<'_>> {
        let query = fold(query);
        if query.is_empty() {
            return Vec::new();
        }
        let other = match language {
            Language::En => Language::De,
            Language::De => Language::En,
        };
        let term_rank = |term: &str| {
            let term = fold(term);
            if term == query {
                Some(0)
            } else if term.starts_with(&query) {
                Some(1)
            } else if term.contains(&query) {
                Some(2)
            } else {
                None
            }
        };
        let mut hits: Vec<(u8, usize, &GlossaryEntry)> = self
            .glossary
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let rank = term_rank(entry.term.get(language))
                    .or_else(|| term_rank(entry.term.get(other)).map(|rank| rank + 3))
                    .or_else(|| {
                        fold(entry.summary.get(language))
                            .contains(&query)
                            .then_some(6)
                    })
                    .or_else(|| {
                        fold(entry.detail.get(language))
                            .contains(&query)
                            .then_some(7)
                    })?;
                Some((rank, index, entry))
            })
            .collect();
        hits.sort_by_key(|(rank, index, _)| (*rank, *index));
        hits.into_iter()
            .map(|(_, _, entry)| self.view(entry, language))
            .collect()
    }
}
