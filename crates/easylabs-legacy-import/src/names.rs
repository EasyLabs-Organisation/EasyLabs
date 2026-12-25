//! Names of the earlier application made into identifiers.

use crate::facts_of;
use easylabs_ir::{check_file_identifier, check_identifier};
use std::{
    collections::{HashMap, HashSet},
    iter::once,
};

/// The endings a name may not have, as it would stand for another file then:
/// `graphs/x.layout.json` holds the arrangement of the graph `x`, and `data/x.json` is the
/// manifest of the dataset `x`, so no dataset is named `x.json`.
const TAKEN_ENDINGS: [&str; 2] = [".layout", ".json"];

/// How many digits of the checksum of the old path a name that was cut ends in.
const MARK_DIGITS: usize = 8;

const CUT: &str = "the path of the old file makes a longer name than the safety profile Learning allows; the new name is cut and ends in the first digits of the checksum of that path";
const ENDING: &str = "a name that ends in .layout or .json stands for another file in EasyLabs, so its last dot became _";

/// `name` as an identifier: every character an identifier does not allow becomes `_`, a
/// name that does not start with a letter or `_` gets `_` in front, and the result is cut
/// to `max_bytes`. The result may still fail [`check_identifier`] when `max_bytes` is 0.
pub(crate) fn identifier(name: &str, max_bytes: usize) -> String {
    let mut id: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.') {
                character
            } else {
                '_'
            }
        })
        .collect();
    if !id.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') {
        id.insert(0, '_');
    }
    id.truncate(max_bytes);
    id
}

/// `name` as an identifier that can also be a file name ([`check_file_identifier`]): as
/// [`identifier`], with a trailing dot replaced and a Windows device name given `_` in
/// front. `None` if no such name fits into `max_bytes`.
fn file_identifier(name: &str, max_bytes: usize) -> Option<String> {
    let mut id = identifier(name, max_bytes);
    while id.ends_with('.') {
        id.pop();
        id.push('_');
    }
    if check_identifier(&id, max_bytes).is_ok() && check_file_identifier(&id, max_bytes).is_err() {
        id.insert(0, '_');
        id.truncate(max_bytes);
    }
    check_file_identifier(&id, max_bytes).is_ok().then_some(id)
}

/// The base of the names of the new files made of one old file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewName {
    pub stem: String,
    /// Why it is not the path of the old file with other characters only.
    pub changed: Option<&'static str>,
}

impl NewName {
    /// The name for the old file `path`, at most `max_bytes` long, or `None` if none fits: its
    /// path as a file identifier, without its extension. One that is too long is cut and ends
    /// in the start of the checksum of `path`, so that two paths with the same start differ
    /// and one path gives the same name each time.
    fn of(path: &str, max_bytes: usize) -> Option<Self> {
        let mut stem = file_identifier(&stem_of(path), usize::MAX)?;
        let mut changed = None;
        let lower = stem.to_ascii_lowercase();
        if TAKEN_ENDINGS.iter().any(|ending| lower.ends_with(ending)) {
            let dot = stem.rfind('.')?;
            stem.replace_range(dot..=dot, "_");
            changed = Some(ENDING);
        }
        if stem.len() > max_bytes {
            let checksum = facts_of(path.as_bytes()).sha256;
            let mark = format!("-{}", checksum.get(..MARK_DIGITS)?);
            // An identifier is ASCII, so it can be cut anywhere.
            stem.truncate(max_bytes.checked_sub(mark.len()).filter(|kept| *kept > 0)?);
            stem.push_str(&mark);
            changed = Some(CUT);
        }
        check_file_identifier(&stem, max_bytes).ok()?;
        Some(Self { stem, changed })
    }
}

/// The path without its extension, with `_` for `/`.
fn stem_of(path: &str) -> String {
    let without = match path.rsplit_once('.') {
        Some((stem, extension)) if !extension.contains('/') && !stem.is_empty() => stem,
        _ => path,
    };
    without.replace('/', "_")
}

/// Names handed out once each: the first request for a base gets the base itself, later
/// ones `<base>-2`, `<base>-3` and so on. Names that differ in case only count as one, as
/// they do on the file systems of Windows and macOS. A name counts together with every name
/// that is made of it by adding an ending.
///
/// The next number is kept per base, so handing out `n` names takes time linear in `n`.
#[derive(Default)]
pub(crate) struct Reserved {
    taken: HashSet<String>,
    next: HashMap<String, u64>,
}

impl Reserved {
    /// The name for the new files of the old file `path`, to which each of `endings` may be
    /// added: the longest result has at most `max_bytes`. `None` if no such name fits.
    pub(crate) fn name(
        &mut self,
        path: &str,
        endings: &[&str],
        max_bytes: usize,
    ) -> Option<NewName> {
        let longest = endings.iter().map(|ending| ending.len()).max();
        let room = max_bytes.checked_sub(longest.unwrap_or(0))?;
        let wanted = NewName::of(path, room)?;
        let stem = self.take(&wanted.stem, endings, room)?;
        Some(NewName { stem, ..wanted })
    }

    /// A name made from `base` (a file identifier) that was not handed out before, neither
    /// itself nor with one of `endings`, at most `max_bytes` long without them: `base` is cut
    /// to make room for the number. `None` if no such name fits.
    fn take(&mut self, base: &str, endings: &[&str], max_bytes: usize) -> Option<String> {
        if self.claim(base, endings) {
            return Some(base.to_owned());
        }
        let key = base.to_ascii_lowercase();
        let mut number = self.next.get(&key).copied().unwrap_or(2);
        loop {
            let suffix = format!("-{number}");
            number = number.checked_add(1)?;
            let room = max_bytes.checked_sub(suffix.len())?;
            let cut: String = base
                .char_indices()
                .take_while(|(at, character)| at + character.len_utf8() <= room)
                .map(|(_, character)| character)
                .collect();
            let candidate = format!("{cut}{suffix}");
            check_file_identifier(&candidate, max_bytes).ok()?;
            if self.claim(&candidate, endings) {
                self.next.insert(key, number);
                return Some(candidate);
            }
        }
    }

    /// Hands out `name` with every name that one of `endings` makes of it, if all are free.
    fn claim(&mut self, name: &str, endings: &[&str]) -> bool {
        let name = name.to_ascii_lowercase();
        let all: Vec<String> = once(&"")
            .chain(endings)
            .map(|ending| format!("{name}{ending}"))
            .collect();
        let free = all.iter().all(|name| !self.taken.contains(name));
        if free {
            self.taken.extend(all);
        }
        free
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_identifiers() {
        assert_eq!(identifier("Lauf A01", 64), "Lauf_A01");
        assert_eq!(identifier("1st", 64), "_1st");
        assert_eq!(identifier("ä/../x", 64), "__.._x");
        assert_eq!(identifier("abcdef", 3), "abc");
    }

    #[test]
    fn file_names_avoid_devices_and_dots() {
        assert_eq!(file_identifier("CON", 64).as_deref(), Some("_CON"));
        assert_eq!(file_identifier("run.", 64).as_deref(), Some("run_"));
        assert_eq!(file_identifier("x", 0), None);
    }

    #[test]
    fn every_name_is_handed_out_once() {
        let mut names = Reserved::default();
        let mut take = |base: &str, max: usize| names.take(base, &[], max);
        assert_eq!(take("a_b", 64).as_deref(), Some("a_b"));
        assert_eq!(take("A_b", 64).as_deref(), Some("A_b-2"));
        assert_eq!(take("a_b-2", 64).as_deref(), Some("a_b-2-2"));
        assert_eq!(take("a_b", 64).as_deref(), Some("a_b-3"));
        assert_eq!(take("abcd", 4).as_deref(), Some("abcd"));
        assert_eq!(take("abcd", 4).as_deref(), Some("ab-2"));
        assert_eq!(take("x", 1).as_deref(), Some("x"));
        assert_eq!(take("x", 1), None);
    }

    #[test]
    fn a_name_with_an_ending_is_never_the_name_of_another_file() {
        let endings = ["-pretraining", "-sft"];
        let mut names = Reserved::default();
        let mut name = |path: &str, endings: &[&str]| {
            let name = names.name(path, endings, 64);
            name.map(|name| name.stem).unwrap_or_default()
        };
        assert_eq!(name("job.json", &endings), "job");
        assert_eq!(name("job-pretraining.json", &[]), "job-pretraining-2");
        assert_eq!(name("Other-SFT.json", &[]), "Other-SFT");
        assert_eq!(name("other.json", &endings), "other-2");
    }

    #[test]
    fn a_name_that_is_too_long_is_cut_and_marked_by_its_path() {
        let folder = "a".repeat(80);
        let (one, two) = (format!("{folder}/1.json"), format!("{folder}/2.json"));
        let endings = ["-pretraining", "-sft"];
        let name = |path: &str| Reserved::default().name(path, &endings, 64).unwrap();
        for path in [&one, &two] {
            let NewName { stem, changed } = name(path);
            assert_eq!(stem.len() + "-pretraining".len(), 64, "{stem}");
            let checksum = facts_of(path.as_bytes()).sha256;
            assert!(stem.ends_with(&format!("a-{}", &checksum[..8])), "{stem}");
            assert_eq!(changed, Some(CUT));
        }
        assert_ne!(name(&one), name(&two));
        assert_eq!(name(&one), name(&one), "the same in a further attempt");
        // A name that just fits stays as it is.
        let fits = format!("{}.json", "a".repeat(64));
        let whole = Reserved::default().name(&fits, &[], 64).unwrap();
        assert_eq!((whole.stem.len(), whole.changed), (64, None));
        assert_eq!(Reserved::default().name(&fits, &[], 9), None);
    }

    #[test]
    fn a_name_never_ends_like_that_of_another_kind_of_file() {
        for (path, stem) in [
            ("a/Graph.layout.json", "a_Graph_layout"),
            ("GRAPH.LAYOUT.JSON", "GRAPH_LAYOUT"),
            ("pairs.json.json", "pairs_json"),
            ("x.json.layout.json", "x.json_layout"),
        ] {
            let name = NewName::of(path, 64).unwrap();
            assert_eq!((name.stem.as_str(), name.changed), (stem, Some(ENDING)));
        }
        let plain = NewName::of("layout.json", 64).unwrap();
        assert_eq!((plain.stem.as_str(), plain.changed), ("layout", None));
    }
}
