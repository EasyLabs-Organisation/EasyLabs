//! What became of an old project: what comes next, the texts that name this computer, every
//! loss with its reason, and where the whole report is.

use super::super::text::visible_line;
use super::lines::{Line, Lines, place_line};
use super::words::{Words, in_brackets};
use crate::AreaContext;
use crate::areas::data::whole;
use easylabs_egui_kit::{Sign, page, primary_button, status_line, theme};
use easylabs_workbench::{ImportReport, Migration, OldProjectTaken, REPORT_FILE, ReportItem};
use egui::{Label, Ui};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What the person chose below the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Next {
    /// Look at the new project, which is open.
    Look,
    /// Open the new project again.
    Open(PathBuf),
    /// Take another old project over.
    Again,
}

/// Entries of a report by their reason.
type ByReason<'a> = BTreeMap<&'a str, Vec<&'a ReportItem>>;

/// A list with the number of its entries, and how many entries the import left out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entries {
    count: u64,
    lines: Lines,
    hidden: u64,
}

/// What became of an old project, ready to be drawn. It is made in the background: a report
/// may hold many entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Report {
    /// The name of the new project.
    pub(super) name: String,
    /// Its folder.
    pub(super) folder: PathBuf,
    has_models: bool,
    places: Entries,
    problems: Entries,
    lost: Entries,
    assumed: Entries,
    files: Entries,
}

fn number(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// The sum of what `of` counts in every report of `migration`.
fn sum(migration: &Migration, of: impl Fn(&ImportReport) -> u64) -> u64 {
    let reports = migration.files.iter().flat_map(|file| &file.reports);
    reports.map(of).fold(0, u64::saturating_add)
}

/// The fields of the new files that name this computer, below the file they are in.
fn places(migration: &Migration) -> Entries {
    let mut file = String::new();
    let lines: Vec<Line> = migration
        .files
        .iter()
        .flat_map(|outcome| &outcome.reports)
        .flat_map(|report| &report.places)
        .map(|place| place_line(&place.field, &place.value, &mut file))
        .collect();
    let fields = lines
        .iter()
        .filter(|line| matches!(line, Line::Field { .. }))
        .count();
    Entries {
        count: number(fields),
        lines: Lines::new(lines),
        hidden: sum(migration, |report| report.omitted.places),
    }
}

fn problems(migration: &Migration) -> Entries {
    let count: usize = migration.files.iter().map(|file| file.problems.len()).sum();
    let mut lines = Vec::new();
    for outcome in &migration.files {
        if outcome.problems.is_empty() {
            continue;
        }
        lines.push(Line::file(&outcome.path));
        lines.extend(outcome.problems.iter().map(|problem| Line::Problem {
            code: visible_line(&problem.code),
            message: visible_line(&problem.message),
        }));
    }
    Entries {
        count: number(count),
        lines: Lines::new(lines),
        hidden: 0,
    }
}

/// The entries that `of` gives of every report, below the file and the reason. An entry for a
/// whole file stands after them, below the reason it shares with other files.
fn by_file(migration: &Migration, of: impl Fn(&ImportReport) -> &[ReportItem]) -> (u64, Lines) {
    let mut lines = Vec::new();
    let mut whole_files: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for outcome in &migration.files {
        let mut reasons = ByReason::new();
        for item in outcome.reports.iter().flat_map(&of) {
            if in_brackets(&item.field) == Some("file") {
                let files = whole_files.entry(&item.reason).or_default();
                files.push(&outcome.path);
            } else {
                reasons.entry(&item.reason).or_default().push(item);
            }
        }
        if !reasons.is_empty() {
            lines.push(Line::file(&outcome.path));
        }
        for (reason, items) in &reasons {
            lines.push(Line::why(reason));
            let fields = items.iter();
            lines.extend(fields.map(|item| Line::field(&item.field, &item.value)));
        }
    }
    for (reason, files) in &whole_files {
        lines.push(Line::why(reason));
        lines.extend(files.iter().map(|path| Line::named(path)));
    }
    let count = sum(migration, |report| number(of(report).len()));
    (count, Lines::new(lines))
}

/// Every old file with the new ones made of it, and why it has no copy.
fn files(migration: &Migration) -> Entries {
    let mut lines = Vec::new();
    for outcome in &migration.files {
        lines.push(Line::file(&outcome.path));
        let made = outcome.made.iter().map(|path| visible_line(path)).collect();
        lines.push(Line::Made(made));
        if let Some(reason) = &outcome.not_copied {
            lines.push(Line::NotCopied(visible_line(reason)));
        }
    }
    Entries {
        count: number(migration.files.len()),
        lines: Lines::new(lines),
        hidden: 0,
    }
}

impl Report {
    pub(super) fn of(taken: &OldProjectTaken) -> Self {
        let migration = &taken.migration;
        let hidden = sum(migration, |report| report.omitted.lost);
        let (count, lines) = by_file(migration, |report| &report.lost);
        let lost = Entries {
            count: count + hidden,
            lines,
            hidden,
        };
        let hidden = sum(migration, |report| report.omitted.assumed);
        let (count, lines) = by_file(migration, |report| &report.assumed);
        let assumed = Entries {
            count: count + hidden,
            lines,
            hidden,
        };
        Self {
            name: visible_line(&taken.project.file.name),
            folder: taken.project.folder.clone(),
            has_models: !taken.project.graphs.is_empty(),
            places: places(migration),
            problems: problems(migration),
            lost,
            assumed,
            files: files(migration),
        }
    }

    /// Draws the report. With `focus`, the next step takes the keyboard focus.
    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        words: &Words<'_>,
        ctx: &AreaContext<'_>,
        focus: bool,
    ) -> Option<Next> {
        let next = self.next_ui(ui, words, ctx, focus);
        self.places_ui(ui, words);
        if !self.problems.lines.is_empty() {
            let title = words.t("done.problems_title");
            page::section(ui, "old_project.problems", &title, None, |ui| {
                self.problems.lines.ui(ui, words);
            });
        }
        let title = words.t("done.lost_title");
        page::section(ui, "old_project.lost", &title, None, |ui| {
            if self.lost.count == 0 {
                status_line(ui, Sign::Done, &words.t("done.lost_none"));
                return;
            }
            page::hint(ui, &words.t("done.lost_hint"));
            self.lost.ui(ui, words);
        });
        let title = words.t("done.report_title");
        page::section(ui, "old_project.report", &title, None, |ui| {
            page::fact(ui, &words.t("done.report"), REPORT_FILE, true);
            for (id, title, hint, entries) in [
                (
                    "old_project.assumed",
                    "done.assumed_title",
                    Some("done.assumed_hint"),
                    &mut self.assumed,
                ),
                (
                    "old_project.files",
                    "done.files_title",
                    None,
                    &mut self.files,
                ),
            ] {
                if entries.count == 0 {
                    continue;
                }
                let count = whole(entries.count, words.window);
                let title = words.f(title, &[("count", &count)]);
                page::fold(ui, id, &title, false, |ui| {
                    if let Some(hint) = hint {
                        page::hint(ui, &words.t(hint));
                    }
                    entries.ui(ui, words);
                });
            }
        });
        next
    }

    /// What comes next: nobody has approved the new project, and the window has its way to do
    /// that already.
    fn next_ui(
        &self,
        ui: &mut Ui,
        words: &Words<'_>,
        ctx: &AreaContext<'_>,
        focus: bool,
    ) -> Option<Next> {
        let open = ctx
            .state
            .project
            .as_ref()
            .filter(|project| project.info.folder == self.folder);
        let mut next = None;
        let title = words.t("done.next_title");
        page::section(ui, "old_project.next", &title, None, |ui| {
            let folder = visible_line(&self.folder.display().to_string());
            page::fact(ui, &words.t("done.folder"), &folder, true);
            let approved = open.map(|project| project.info.profile.profile().is_some());
            let (sign, key) = match approved {
                Some(true) => (Sign::Done, "done.approved"),
                Some(false) => (Sign::Attention, "done.read_only"),
                None => (Sign::Hint, "done.closed"),
            };
            status_line(ui, sign, &words.t(key));
            if self.has_models {
                page::hint(ui, &words.t("done.models"));
            }
            ui.add_space(theme(ui).metrics().gap_s);
            page::button_row(ui, |ui| {
                let label = if open.is_some() {
                    "done.look"
                } else {
                    "done.open"
                };
                let button = primary_button(ui, &words.t(label));
                if focus {
                    button.request_focus();
                    button.scroll_to_me(None);
                }
                if button.clicked() {
                    next = Some(match open {
                        Some(_) => Next::Look,
                        None => Next::Open(self.folder.clone()),
                    });
                }
                if ui.button(words.t("done.again")).clicked() {
                    next = Some(Next::Again);
                }
            });
        });
        next
    }

    /// Every text of the new files that names this computer, and what else to look at before
    /// the project is passed on.
    fn places_ui(&mut self, ui: &mut Ui, words: &Words<'_>) {
        let title = words.t("done.sharing_title");
        page::section(ui, "old_project.sharing", &title, None, |ui| {
            let sharing = words.general("legacy_import.before_sharing", &[]);
            ui.add(Label::new(sharing).wrap());
            ui.add_space(theme(ui).metrics().gap_s);
            page::subheading(ui, &words.t("done.places_title"));
            let all = self.places.count.saturating_add(self.places.hidden);
            if all == 0 {
                status_line(ui, Sign::Done, &words.t("done.places_none"));
                return;
            }
            let count = whole(all, words.window);
            let kept = words.general("legacy_import.places_kept", &[("count", &count)]);
            status_line(ui, Sign::Attention, &kept);
            page::hint(ui, &words.general("legacy_import.places_why", &[]));
            self.places.lines.ui(ui, words);
            if self.places.hidden > 0 {
                let count = whole(self.places.hidden, words.window);
                page::hint(ui, &words.f("done.places_hidden", &[("count", &count)]));
            }
        });
    }
}

impl Entries {
    fn ui(&mut self, ui: &mut Ui, words: &Words<'_>) {
        self.lines.ui(ui, words);
        if self.hidden > 0 {
            let count = whole(self.hidden, words.window);
            page::hint(ui, &words.f("done.hidden", &[("count", &count)]));
        }
    }
}
