//! What becomes of an old project: every file by what is made of it, with the reason for
//! every loss, before anything is written.

use super::lines::{Line, Lines};
use super::words::Words;
use crate::areas::data::{size_text, whole};
use easylabs_egui_kit::page;
use easylabs_workbench::{Handling, OldProject};
use egui::{Label, Ui};
use std::collections::{BTreeMap, BTreeSet};

/// What becomes of the files of one part of the overview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Losses,
    Unread,
    Whole,
    Readable,
    Unknown,
}

impl Part {
    /// Every part, the ones with losses first.
    const ALL: [Self; 5] = [
        Self::Losses,
        Self::Unread,
        Self::Whole,
        Self::Readable,
        Self::Unknown,
    ];

    /// The part of a file, with what is said about it.
    fn of(handling: &Handling) -> (Self, &str) {
        match handling {
            Handling::Full { assumed } => (Self::Whole, assumed),
            Handling::Partial { lost } => (Self::Losses, lost),
            Handling::ViewOnly { reason } => (Self::Readable, reason),
            Handling::Unsupported { reason } => (Self::Unread, reason),
            Handling::Unknown { reason } => (Self::Unknown, reason),
        }
    }

    /// The keys of its title and of the sentence below it.
    fn keys(self) -> (&'static str, &'static str) {
        match self {
            Self::Losses => ("overview.losses", "overview.losses_hint"),
            Self::Unread => ("overview.unread", "overview.unread_hint"),
            Self::Whole => ("overview.whole", "overview.whole_hint"),
            Self::Readable => ("overview.readable", "overview.readable_hint"),
            Self::Unknown => ("overview.unknown", "overview.unknown_hint"),
        }
    }

    /// Whether it is open from the start: what is lost is seen without a click.
    fn starts_open(self) -> bool {
        matches!(self, Self::Losses | Self::Unread)
    }
}

/// Files by the reason that holds for them.
type ByReason<'a> = BTreeMap<&'a str, Vec<&'a str>>;

/// Each reason once, with the files it holds for below it.
fn lines_of(files: &ByReason<'_>) -> Lines {
    let lines = files.iter().flat_map(|(reason, paths)| {
        let named = paths.iter().map(|path| Line::named(path));
        std::iter::once(Line::why(reason)).chain(named)
    });
    Lines::new(lines.collect())
}

fn count(files: &ByReason<'_>) -> u64 {
    files
        .values()
        .map(|paths| u64::try_from(paths.len()).unwrap_or(u64::MAX))
        .fold(0, u64::saturating_add)
}

/// What becomes of an old project, ready to be drawn. It is made in the background: the old
/// folder may hold many files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Overview {
    /// How many files the old folder holds.
    pub(super) files: u64,
    /// How many of them are copied, and how many bytes that is.
    copies: (u64, u64),
    parts: Vec<(Part, u64, Lines)>,
    /// What is not even copied.
    left_out: (u64, Lines),
    /// Whether files are among it that only their size keeps from being copied.
    too_large: bool,
}

impl Overview {
    pub(super) fn of(old: &OldProject) -> Self {
        // A file that is not copied stands there only: every part says that a copy stays.
        let too_large = old.plan.too_large.iter().chain(&old.plan.past_total);
        let too_large: BTreeSet<&str> = too_large.map(String::as_str).collect();
        let mut parts = Vec::new();
        for part in Part::ALL {
            let mut files = ByReason::new();
            for entry in &old.survey.files {
                let (found, said) = Part::of(&entry.handling);
                if found == part && !too_large.contains(entry.path.as_str()) {
                    files.entry(said).or_default().push(&entry.path);
                }
            }
            if !files.is_empty() {
                parts.push((part, count(&files), lines_of(&files)));
            }
        }
        let mut skipped = ByReason::new();
        for entry in &old.survey.skipped {
            let paths = skipped.entry(&entry.reason).or_default();
            paths.push(&entry.path);
        }
        for (reason, paths) in [
            (TOO_LARGE, &old.plan.too_large),
            (PAST_TOTAL, &old.plan.past_total),
        ] {
            if !paths.is_empty() {
                let paths = paths.iter().map(String::as_str).collect();
                skipped.insert(reason, paths);
            }
        }
        let number = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
        Self {
            files: number(old.survey.files.len()),
            copies: (number(old.plan.files), old.plan.bytes),
            parts,
            left_out: (count(&skipped), lines_of(&skipped)),
            too_large: !too_large.is_empty(),
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, words: &Words<'_>) {
        let title = words.t("overview.title");
        let hint = words.t("overview.hint");
        page::section(ui, "old_project.overview", &title, Some(&hint), |ui| {
            let (files, bytes) = self.copies;
            let size = size_text(bytes, words.window);
            ui.add(Label::new(words.n("copies", files, &[("size", &size)])).wrap());
            for (part, files, lines) in &mut self.parts {
                let (title, hint) = part.keys();
                let title = words.f(title, &[("count", &whole(*files, words.window))]);
                page::fold(ui, title_id(*part), &title, part.starts_open(), |ui| {
                    page::hint(ui, &words.t(hint));
                    lines.ui(ui, words);
                });
            }
            let too_large = self.too_large;
            let (files, lines) = &mut self.left_out;
            if !lines.is_empty() {
                let count = whole(*files, words.window);
                let title = words.f("overview.left_out", &[("count", &count)]);
                page::fold(ui, "old_project.left_out", &title, true, |ui| {
                    page::hint(ui, &words.t("overview.left_out_hint"));
                    if too_large {
                        ui.add(Label::new(words.t("overview.keep_old")).wrap());
                    }
                    lines.ui(ui, words);
                });
            }
        });
    }
}

/// Why a file is not copied, where the plan of the copies only lists it. The table of the
/// sentences holds these two as well.
const TOO_LARGE: &str = "the file is larger than a copy may be";
const PAST_TOTAL: &str = "all copies together would be larger than they may be";

/// What tells the fold of `part` from the others while its title changes.
fn title_id(part: Part) -> (&'static str, &'static str) {
    ("old_project", part.keys().0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiTexts;
    use easylabs_i18n::Language;
    use easylabs_workbench::{CopyPlan, SkippedEntry, Survey, SurveyEntry};

    fn entry(path: &str, handling: Handling) -> SurveyEntry {
        SurveyEntry {
            path: path.to_owned(),
            bytes: 10,
            format: None,
            handling,
            cut: false,
        }
    }

    /// The page finds them in its texts by the English sentence, so no key names them.
    #[test]
    fn why_a_file_is_not_copied_has_a_german_text() {
        let window = UiTexts::new(Language::De).unwrap();
        let words = Words::new(&window).unwrap();
        assert_eq!(
            words.reason(TOO_LARGE),
            "Die Datei ist größer, als eine Kopie sein darf."
        );
        assert_eq!(
            words.reason(PAST_TOTAL),
            "Alle Kopien zusammen wären größer, als sie sein dürfen."
        );
    }

    #[test]
    fn files_stand_below_the_reason_that_holds_for_them() {
        let lost = |lost: &str| Handling::Partial {
            lost: lost.to_owned(),
        };
        let old = OldProject {
            folder: "old".into(),
            survey: Survey {
                files: vec![
                    entry("b.json", lost("no place")),
                    entry(
                        "c.txt",
                        Handling::Full {
                            assumed: "listed".to_owned(),
                        },
                    ),
                    entry("a.json", lost("no place")),
                ],
                skipped: vec![SkippedEntry {
                    path: "target".to_owned(),
                    reason: "build output or version control".to_owned(),
                }],
            },
            plan: CopyPlan {
                files: 2,
                bytes: 20,
                too_large: vec!["c.txt".to_owned()],
                past_total: Vec::new(),
            },
        };
        let overview = Overview::of(&old);
        assert_eq!(overview.files, 3);
        assert_eq!(overview.copies, (2, 20));
        assert!(overview.too_large);
        let losses = Lines::new(vec![
            Line::why("no place"),
            Line::named("b.json"),
            Line::named("a.json"),
        ]);
        // The file that is too large would be taken over whole, but nothing of it is copied.
        assert_eq!(overview.parts, [(Part::Losses, 2, losses)]);
        let left_out = Lines::new(vec![
            Line::why("build output or version control"),
            Line::named("target"),
            Line::why(TOO_LARGE),
            Line::named("c.txt"),
        ]);
        assert_eq!(overview.left_out, (2, left_out));
    }
}
