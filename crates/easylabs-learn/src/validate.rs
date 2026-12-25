//! Checks that look at more than one file: references between lessons and glossary entries,
//! circles among prerequisites, and links that must be unambiguous.

use crate::{Glossary, LearnError, Lesson, StepKind, text::fold};
use easylabs_ir::Language;
use std::collections::{BTreeMap, BTreeSet};

/// Checks the references inside the glossary: groups, related entries, unique terms and
/// unambiguous links to blocks and error codes.
pub(crate) fn check_glossary(source: &str, glossary: &Glossary) -> Result<(), LearnError> {
    let unknown = |place: String, what: &'static str, id: &str| LearnError::UnknownReference {
        file: source.to_owned(),
        place,
        what,
        id: id.to_owned(),
    };
    let mut blocks: BTreeMap<&str, &str> = BTreeMap::new();
    let mut codes: BTreeMap<&str, &str> = BTreeMap::new();
    let mut terms: BTreeMap<(u8, String), &str> = BTreeMap::new();
    for (index, entry) in glossary.entries.iter().enumerate() {
        let place = format!("entries[{index}]");
        if glossary.group(&entry.group).is_none() {
            return Err(unknown(format!("{place}.group"), "group", &entry.group));
        }
        for (link, related) in entry.see_also.iter().enumerate() {
            if related == &entry.id || glossary.entry(related).is_none() {
                return Err(unknown(
                    format!("{place}.see_also[{link}]"),
                    "other glossary entry",
                    related,
                ));
            }
        }
        for language in [Language::En, Language::De] {
            let key = (
                u8::from(language == Language::De),
                fold(entry.term.get(language)),
            );
            if terms.insert(key, &entry.id).is_some() {
                return Err(LearnError::Duplicate {
                    file: source.to_owned(),
                    what: "term",
                    id: entry.term.get(language).to_owned(),
                });
            }
        }
        for block in &entry.blocks {
            if let Some(first) = blocks.insert(block.as_str(), &entry.id) {
                return Err(ambiguous("block", block.as_str(), first, &entry.id));
            }
        }
        for code in &entry.codes {
            if let Some(first) = codes.insert(code, &entry.id) {
                return Err(ambiguous("error code", code, first, &entry.id));
            }
        }
    }
    Ok(())
}

fn ambiguous(what: &'static str, link: &str, first: &str, second: &str) -> LearnError {
    LearnError::AmbiguousLink {
        what,
        link: link.to_owned(),
        first: first.to_owned(),
        second: second.to_owned(),
    }
}

/// Checks that every glossary term a lesson names exists.
pub(crate) fn check_terms(
    source: &str,
    lesson: &Lesson,
    glossary: &Glossary,
) -> Result<(), LearnError> {
    for (index, step) in lesson.steps.iter().enumerate() {
        if let StepKind::Terms { terms, .. } = &step.kind {
            for (at, term) in terms.iter().enumerate() {
                if glossary.entry(term).is_none() {
                    return Err(LearnError::UnknownReference {
                        file: source.to_owned(),
                        place: format!("steps[{index}].terms[{at}]"),
                        what: "glossary entry",
                        id: term.clone(),
                    });
                }
            }
        }
    }
    Ok(())
}

/// The first prerequisite of `lesson` that `exists` does not know, with its place.
pub(crate) fn unknown_prerequisite(
    lesson: &Lesson,
    exists: impl Fn(&str) -> bool,
) -> Option<(usize, &str)> {
    lesson
        .requires
        .iter()
        .enumerate()
        .find(|(_, required)| !exists(required))
        .map(|(index, required)| (index, required.as_str()))
}

/// A circle among the prerequisites that can be reached from `start`, following only the
/// lessons in `edges`. The circle starts with its smallest id.
pub(crate) fn circle_from(start: &str, edges: &BTreeMap<&str, Vec<&str>>) -> Option<Vec<String>> {
    // Depth-first search with an explicit stack, so that a long chain cannot exhaust the
    // call stack. `path` is the chain from `start` to the lesson being looked at, and
    // `on_path` says where on it each of its lessons stands.
    let mut finished: BTreeSet<&str> = BTreeSet::new();
    let mut path: Vec<(&str, usize)> = Vec::new();
    let mut on_path: BTreeMap<&str, usize> = BTreeMap::new();
    if edges.contains_key(start) {
        path.push((start, 0));
        on_path.insert(start, 0);
    }
    while let Some((lesson, next)) = path.last().copied() {
        let needs = edges.get(lesson).map_or(&[][..], Vec::as_slice);
        match needs.get(next) {
            None => {
                finished.insert(lesson);
                on_path.remove(lesson);
                path.pop();
            }
            Some(required) => {
                if let Some(last) = path.last_mut() {
                    last.1 += 1;
                }
                if let Some(&at) = on_path.get(required) {
                    let mut circle: Vec<String> =
                        path[at..].iter().map(|(id, _)| (*id).to_owned()).collect();
                    let smallest = circle
                        .iter()
                        .enumerate()
                        .min_by(|left, right| left.1.cmp(right.1))
                        .map_or(0, |(index, _)| index);
                    circle.rotate_left(smallest);
                    return Some(circle);
                }
                if edges.contains_key(required) && !finished.contains(required) {
                    on_path.insert(required, path.len());
                    path.push((required, 0));
                }
            }
        }
    }
    None
}

/// The first circle among the prerequisites of `lessons`, looking at the lessons in order.
pub(crate) fn first_circle(lessons: &[&Lesson]) -> Option<Vec<String>> {
    let edges: BTreeMap<&str, Vec<&str>> = lessons
        .iter()
        .map(|lesson| {
            (
                lesson.id.as_str(),
                lesson.requires.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    lessons
        .iter()
        .find_map(|lesson| circle_from(&lesson.id, &edges))
}

#[cfg(test)]
mod tests {
    use super::circle_from;
    use std::collections::BTreeMap;

    #[test]
    fn a_circle_is_found_and_starts_with_its_smallest_id() {
        let edges = BTreeMap::from([
            ("x", vec!["c"]),
            ("c", vec!["b"]),
            ("b", vec!["d"]),
            ("d", vec!["c"]),
        ]);
        assert_eq!(
            circle_from("x", &edges),
            Some(vec!["b".to_owned(), "d".to_owned(), "c".to_owned()])
        );
        let chain = BTreeMap::from([("a", vec!["b"]), ("b", vec!["c"]), ("c", vec![])]);
        assert_eq!(circle_from("a", &chain), None);
    }

    #[test]
    fn a_long_chain_does_not_exhaust_the_stack() {
        let names: Vec<String> = (0..100_000).map(|index| format!("l{index}")).collect();
        let mut edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for pair in names.windows(2) {
            edges.insert(&pair[0], vec![&pair[1]]);
        }
        edges.insert(&names[99_999], vec![&names[0]]);
        let circle = circle_from("l0", &edges).expect("one big circle");
        assert_eq!(circle.len(), 100_000);
        assert_eq!(circle[0], "l0");
    }
}
