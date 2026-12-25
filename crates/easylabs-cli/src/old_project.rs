//! The command that takes a project of the earlier application over into a new one.

use crate::{
    args::Invocation,
    commands::{shown, shown_path, tell_left_over, typed},
};
use easylabs_core::{
    Core, CoreError, NewFolder, OldProject, OldProjectTaken,
    old_files::{
        FileOutcome, Handling, ImportReport, Progress, REPORT_FILE, ReportItem, Stage, SurveyEntry,
    },
};
use std::{collections::BTreeSet, ops::ControlFlow, path::Path};

/// `count` files, in words.
fn files(count: usize) -> String {
    match count {
        1 => "1 file".to_owned(),
        _ => format!("{count} files"),
    }
}

/// `import-legacy`: shows what becomes of an old project, and takes it over with `--yes`.
pub fn import_legacy(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let from = invocation.path("from").cloned().unwrap_or_default();
    let to = invocation.path("to").cloned().unwrap_or_default();
    let name = invocation.text("name", "");
    let mut on = |_: Progress| ControlFlow::Continue(());
    let old = core.look_at_old_project(&from, &mut on)?;
    tell_overview(&old);
    let new = core.check_new_folder(&old, &to)?;
    if new == NewFolder::Unfinished {
        println!(
            "{} holds a take-over that was stopped; what it wrote is cleared away, and it \
             starts again",
            shown_path(&to)
        );
    }
    if !invocation.switch("yes") {
        println!("nothing is written yet; to take the project over, add --yes:");
        println!("  {}", again(&from, &to, name));
        return Ok(());
    }
    let mut told = None;
    let taken = core.take_over_project(&old, &to, name, &mut |progress| {
        tell_progress(&mut told, progress)
    })?;
    tell_report(&taken, &to);
    Ok(())
}

/// The command that takes the project over, ready to be typed.
fn again(from: &Path, to: &Path, name: &str) -> String {
    let named = match name {
        "" => String::new(),
        _ => format!(" --name \"{}\"", shown(name)),
    };
    format!(
        "easylabs import-legacy --from {} --to {}{named} --yes",
        typed(from),
        typed(to)
    )
}

/// The part of the overview a file stands in, with what is said about it.
fn part_of(handling: &Handling) -> (Part, &str) {
    match handling {
        Handling::Full { assumed } => (Part::Whole, assumed),
        Handling::Partial { lost } => (Part::Losses, lost),
        Handling::ViewOnly { reason } => (Part::Readable, reason),
        Handling::Unsupported { reason } => (Part::Unread, reason),
        Handling::Unknown { reason } => (Part::Unknown, reason),
    }
}

/// The parts of the overview, by what becomes of the files in them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Whole,
    Losses,
    Readable,
    Unread,
    Unknown,
}

impl Part {
    const ALL: [Self; 5] = [
        Self::Whole,
        Self::Losses,
        Self::Readable,
        Self::Unread,
        Self::Unknown,
    ];

    /// What becomes of the files, in words.
    fn title(self) -> &'static str {
        match self {
            Self::Whole => "taken over whole",
            Self::Losses => "taken over with losses",
            Self::Readable => "not used by EasyLabs; a copy and, where possible, a summary stay",
            Self::Unread => "cannot be read; a copy stays",
            Self::Unknown => "not from the earlier application; a copy stays",
        }
    }
}

/// What becomes of every file, before anything is written.
fn tell_overview(old: &OldProject) {
    let survey = &old.survey;
    let plan = &old.plan;
    // A file that is not copied is listed as that only: every part says that a copy stays.
    let too_large = plan.too_large.iter().chain(&plan.past_total);
    let too_large: BTreeSet<&str> = too_large.map(String::as_str).collect();
    println!(
        "{} holds {}, {} of them from the earlier application alone",
        shown_path(&old.folder),
        files(survey.files.len()),
        survey.own_files().count()
    );
    for part in Part::ALL {
        let in_part: Vec<(&SurveyEntry, &str)> = survey
            .files
            .iter()
            .filter(|entry| !too_large.contains(entry.path.as_str()))
            .filter_map(|entry| match part_of(&entry.handling) {
                (found, said) if found == part => Some((entry, said)),
                _ => None,
            })
            .collect();
        if in_part.is_empty() {
            continue;
        }
        println!("{}: {}", part.title(), files(in_part.len()));
        for (entry, said) in in_part {
            let format = entry
                .format
                .as_deref()
                .map_or_else(String::new, |format| format!(" ({})", shown(format)));
            println!("  {}{format}: {}", shown(&entry.path), shown(said));
        }
    }
    if !survey.skipped.is_empty() {
        println!("left out: {}", survey.skipped.len());
        for skipped in &survey.skipped {
            println!("  {}: {}", shown(&skipped.path), shown(&skipped.reason));
        }
    }
    for (list, why) in [
        (&plan.too_large, "larger than a copy may be"),
        (
            &plan.past_total,
            "past the bytes that all copies may take together",
        ),
    ] {
        for path in list {
            println!("stays in the old folder, {why}: {}", shown(path));
        }
    }
    if !too_large.is_empty() {
        println!(
            "keep the old folder: nothing else holds the files that are too large to be copied"
        );
    }
    println!(
        "copied unchanged: {}, {} bytes; the new files made of them come on top",
        files(plan.files),
        plan.bytes
    );
}

/// Writes one line when a new part of the work begins. Nothing here stops it; a program that
/// is ended leaves a folder on which the same command goes on.
fn tell_progress(last: &mut Option<Stage>, progress: Progress) -> ControlFlow<()> {
    if *last != Some(progress.stage) {
        *last = Some(progress.stage);
        let all = files(progress.all_files.unwrap_or_default());
        match progress.stage {
            Stage::Survey => println!("looking at the old folder"),
            Stage::Copy => println!("copying {all}"),
            Stage::Convert => println!("making new files of {all}"),
            Stage::Finish => println!("writing the report"),
        }
    }
    ControlFlow::Continue(())
}

/// What became of every file, what names this computer, and what comes next.
fn tell_report(taken: &OldProjectTaken, new: &Path) {
    let migration = &taken.migration;
    println!(
        "took the project over as \"{}\" in {}",
        shown(&taken.project.file.name),
        shown_path(new)
    );
    migration.files.iter().for_each(tell_outcome);
    let places: Vec<&ReportItem> = migration
        .files
        .iter()
        .flat_map(|file| &file.reports)
        .flat_map(|report| &report.places)
        .collect();
    if let Some(first) = places.first() {
        println!("texts in the new files that name this computer, a folder of it or its user:");
        for place in &places {
            println!("  {} = {}", shown(&place.field), shown(&place.value));
        }
        println!("  why: {}", shown(&first.reason));
    }
    let hidden = count(migration.files.iter(), |report| report.omitted.places);
    if hidden > 0 {
        println!("  and {hidden} more that are not listed; look through the new files yourself");
    }
    migration.left_over.iter().for_each(tell_left_over);
    println!("the whole report: {REPORT_FILE} in the new project");
    println!("{}", shown(migration.before_sharing));
    println!(
        "the new project is open for reading only, because the old folder may come from someone \
         else; look through it, then allow runs with: easylabs trust --project {}",
        typed(new)
    );
}

/// What `of` counts in every report of `outcomes`, together.
fn count<'a>(
    outcomes: impl Iterator<Item = &'a FileOutcome>,
    of: impl Fn(&ImportReport) -> u64,
) -> u64 {
    outcomes
        .flat_map(|file| &file.reports)
        .map(of)
        .fold(0, u64::saturating_add)
}

/// What became of one old file: the files made of it, and every loss and problem.
fn tell_outcome(outcome: &FileOutcome) {
    let made = match outcome.made.as_slice() {
        [] => "no new file".to_owned(),
        made => shown(&made.join(", ")),
    };
    println!("{}: {made}", shown(&outcome.path));
    if let Some(why) = &outcome.not_copied {
        println!("  not copied: {}", shown(why));
    }
    for report in &outcome.reports {
        for lost in &report.lost {
            println!(
                "  lost: {} = {}: {}",
                shown(&lost.field),
                shown(&lost.value),
                shown(&lost.reason)
            );
        }
        for assumed in &report.assumed {
            println!(
                "  assumed: {} = {}: {}",
                shown(&assumed.field),
                shown(&assumed.value),
                shown(&assumed.reason)
            );
        }
    }
    let hidden = count(std::iter::once(outcome), |report| {
        report.omitted.lost.saturating_add(report.omitted.assumed)
    });
    if hidden > 0 {
        println!("  and {hidden} more that are not listed; the unchanged copy holds them");
    }
    for problem in &outcome.problems {
        println!(
            "  problem {}: {}",
            shown(&problem.code),
            shown(&problem.message)
        );
    }
}
