//! The commands for datasets of text and JSON Lines: taking a file in, holding a part back for
//! checking, and removing a dataset.

use crate::{
    args::Invocation,
    commands::{project, shown, shown_path, tell_left_over, tell_names},
    media::files,
};
use easylabs_core::{
    Core, CoreError, DatasetImport, DatasetUse, FEW_HELD_OUT_PAIRS, HeldOut, HeldParts, HoldOut,
    PartReport, Progress, SplitUnit, Stage,
};
use std::ops::ControlFlow;

/// `count` entries, in words.
fn entries(count: u64) -> String {
    match count {
        1 => "1 entry".to_owned(),
        _ => format!("{count} entries"),
    }
}

/// How much is held back, from the arguments of `invocation`; nothing for 0 percent.
fn hold_out(invocation: &Invocation) -> Result<Option<HoldOut>, CoreError> {
    let usual = HoldOut::default();
    let per_mille = match invocation.count("held-out") {
        None => usual.per_mille,
        Some(0) => return Ok(None),
        Some(percent) => match u16::try_from(percent) {
            Ok(percent @ 1..=99) => percent * 10,
            _ => {
                return Err(CoreError::Invalid {
                    what: format!("the value {percent} of --held-out"),
                    reason: "it has to be at most 99 percent".to_owned(),
                });
            }
        },
    };
    Ok(Some(HoldOut {
        seed: invocation.count("seed").unwrap_or(usual.seed),
        per_mille,
    }))
}

/// `data-import`: takes a file in as a new dataset.
pub fn import(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let hold_out = hold_out(invocation)?;
    let project = project(core, invocation)?;
    let file = invocation.path("file").cloned().unwrap_or_default();
    let name = invocation.text("name", "");
    let mut stage = None;
    let made = core.import_dataset(&project, &file, name, hold_out, &mut |progress| {
        tell_stage(&mut stage, progress)
    })?;
    println!(
        "took {} in as the dataset {}",
        shown_path(&file),
        shown(name)
    );
    tell_parts(&made);
    Ok(())
}

/// `data-hold-out`: makes a dataset with two parts of one that has only the part to train on.
pub fn hold_back(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let Some(hold_out) = hold_out(invocation)? else {
        return Err(CoreError::Invalid {
            what: "the value 0 of --held-out".to_owned(),
            reason: "this command holds a part back, so it has to be at least 1 percent".to_owned(),
        });
    };
    let project = project(core, invocation)?;
    let source = invocation.text("data", "");
    let name = invocation.text("name", "");
    let mut stage = None;
    let made = core.hold_out_part(&project, source, name, hold_out, &mut |progress| {
        tell_stage(&mut stage, progress)
    })?;
    println!(
        "made the dataset {} from {}, which stays as it is",
        shown(name),
        shown(source)
    );
    tell_parts(&made);
    Ok(())
}

/// `data-remove`: removes a dataset with its files, and says what still names it.
pub fn remove(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let name = invocation.text("name", "");
    let removal = core.remove_dataset(&project, name)?;
    match removal.files {
        0 => println!("there is no dataset {}; nothing was removed", shown(name)),
        removed => {
            println!(
                "removed the dataset {} ({}); the file it was taken from stays",
                shown(name),
                files(removed)
            );
            tell_used(&removal.used);
        }
    }
    Ok(())
}

/// What used the dataset that was removed, and what of it cannot go on.
fn tell_used(used: &DatasetUse) {
    for (what, names) in [
        (
            "recipes that still name it and need another dataset",
            &used.recipes,
        ),
        ("runs that cannot go on without it", &used.unfinished),
        (
            "finished runs, which stay with their results",
            &used.finished,
        ),
        ("files it named elsewhere, which stay", &used.kept),
    ] {
        tell_names(what, names);
    }
}

/// Writes one line when a new part of a step begins. Nothing here cancels the step.
fn tell_stage(last: &mut Option<Stage>, progress: Progress) -> ControlFlow<()> {
    if *last != Some(progress.stage) {
        *last = Some(progress.stage);
        let bytes = progress.total_bytes;
        match progress.stage {
            Stage::Describing => println!("reading {bytes} bytes"),
            Stage::Grouping => println!("deciding what is held back"),
            Stage::Writing => println!("writing the two parts"),
            _ => println!("copying {bytes} bytes"),
        }
    }
    ControlFlow::Continue(())
}

/// What is in each part of the new dataset, or why it has only one.
fn tell_parts(made: &DatasetImport) {
    match &made.held_out {
        None => println!("  no part of it is held back for checking"),
        Some(HeldOut::Parts(parts)) => tell_both(parts),
        Some(HeldOut::TooFew { .. }) => println!(
            "  nothing is held back for checking: the file is too short, or repeats itself, to \
             be divided"
        ),
        Some(HeldOut::TooMany { entries, most }) => println!(
            "  nothing is held back for checking: deciding about {entries} entries needs more \
             memory than the profile gives; it is enough for {most}"
        ),
    }
    made.left_over.iter().for_each(tell_left_over);
}

fn tell_both(parts: &HeldParts) {
    let held_back = part(&parts.validation);
    println!("  train, to train on: {}", part(&parts.train));
    println!("  validation, held back for checking: {held_back}");
    println!("  kept together: {}", unit_name(&parts.unit));
    // Entries with a question are pairs, and pairs are counted one by one.
    let pairs = matches!(parts.unit, SplitUnit::Field(_));
    if pairs && parts.validation.entries < FEW_HELD_OUT_PAIRS {
        println!("  so few pairs give only a rough number");
    }
}

fn part(part: &PartReport) -> String {
    format!("{} with {} bytes", entries(part.entries), part.bytes)
}

/// What stayed together, in words.
fn unit_name(unit: &SplitUnit) -> String {
    match unit {
        SplitUnit::Entries => "every entry by itself".to_owned(),
        SplitUnit::Field(name) => format!("entries with the same \"{}\"", shown(name)),
        SplitUnit::Lines(1) => "every line by itself".to_owned(),
        SplitUnit::Lines(count) => format!("blocks of {count} lines"),
        SplitUnit::Paragraphs => "paragraphs".to_owned(),
    }
}
