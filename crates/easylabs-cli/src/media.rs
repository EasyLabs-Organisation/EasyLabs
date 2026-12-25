//! The commands for datasets of pictures, sounds and videos.

use crate::{
    args::Invocation,
    commands::{project, shown, shown_path, tell_left_over, typed_project},
};
use easylabs_core::{
    Core, CoreError, DataError, MediaImportChoice, MediaImportReport, MediaKind, MediaLabels,
    Progress, Stage,
};
use std::ops::ControlFlow;

/// The most skipped files, files with another ending and labels a command writes.
const MOST_LINES: usize = 20;

/// Said wherever a media dataset is shown.
const NOT_TRAINABLE: &str = "recorded and checked; training with media is not possible yet";

/// `count` files, in words.
pub fn files(count: u64) -> String {
    match count {
        1 => "1 file".to_owned(),
        _ => format!("{count} files"),
    }
}

/// `media`: lists the media datasets of a project and the imports that were stopped.
pub fn list(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let list = core.media_datasets(&project)?;
    if list.datasets.is_empty() {
        println!("the project has no datasets of pictures, sounds or videos yet");
    }
    for dataset in &list.datasets {
        let name = shown(&dataset.name);
        match &dataset.manifest {
            Ok(manifest) => {
                let bytes: u64 = manifest.files.iter().map(|file| file.bytes).sum();
                let count = u64::try_from(manifest.files.len()).unwrap_or(u64::MAX);
                println!("{name}  {}  {bytes} bytes", files(count));
            }
            Err(error @ DataError::MediaBeyondLimits { .. }) => {
                println!(
                    "{name}  larger than the safety profile allows, {}: {}",
                    error.code(),
                    shown(&error.to_string())
                );
                let step = |command: &str| {
                    let project = typed_project(invocation);
                    format!("easylabs {command} --project {project} --name {name}")
                };
                println!("    check it with: {}", step("media-check"));
                println!("    remove it with: {}", step("media-remove"));
                println!("    a freer profile reads it in full");
            }
            Err(error) => println!(
                "{name}  not usable, {}: {}",
                error.code(),
                shown(&error.to_string())
            ),
        }
    }
    for name in &list.unfinished {
        println!(
            "{}  not finished, an import that was stopped; remove what is left with: {}",
            shown(name),
            clean_hint(invocation, name)
        );
    }
    Ok(())
}

/// `media-import`: takes a folder in as a new media dataset.
pub fn import(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let choice = choice(invocation)?;
    let project = project(core, invocation)?;
    let folder = invocation.path("folder").cloned().unwrap_or_default();
    let mut stage = None;
    let report = core.import_media(&project, &folder, &choice, &mut |progress| {
        tell_stage(&mut stage, progress)
    })?;
    println!(
        "took {} with {} bytes from {} as the dataset {}",
        files(report.files),
        report.bytes,
        shown_path(&folder),
        shown(&choice.name)
    );
    tell_report(&report);
    println!("  {NOT_TRAINABLE}");
    report.left_over.iter().for_each(tell_left_over);
    Ok(())
}

/// How the folder is taken in, from the arguments of `invocation`.
fn choice(invocation: &Invocation) -> Result<MediaImportChoice, CoreError> {
    let labels = match invocation.text("labels", "folders") {
        "folders" => MediaLabels::FirstFolder,
        "none" => MediaLabels::None,
        other => {
            return Err(CoreError::Invalid {
                what: format!("the value \"{}\" of --labels", shown(other)),
                reason: "it has to be folders or none".to_owned(),
            });
        }
    };
    Ok(MediaImportChoice {
        name: invocation.text("name", "").to_owned(),
        labels,
        // A depth beyond the type is beyond every limit too.
        depth: invocation
            .count("depth")
            .map(|depth| usize::try_from(depth).unwrap_or(usize::MAX)),
    })
}

/// Writes one line when a new part of a step begins. Nothing here cancels the step.
fn tell_stage(last: &mut Option<Stage>, progress: Progress) -> ControlFlow<()> {
    if *last != Some(progress.stage) {
        *last = Some(progress.stage);
        match progress.stage {
            Stage::Collecting => println!("looking through the folder"),
            Stage::Copying => println!("copying {} bytes", progress.total_bytes),
            _ => println!(
                "comparing {} bytes with their checksums",
                progress.total_bytes
            ),
        }
    }
    ControlFlow::Continue(())
}

/// What an import left out or noticed.
fn tell_report(report: &MediaImportReport) {
    if report.unlabeled > 0 {
        println!(
            "  without a label, because in no subfolder: {}",
            files(report.unlabeled)
        );
    }
    if report.skipped_count > 0 {
        println!("  files and folders not taken: {}", report.skipped_count);
        for file in report.skipped.iter().take(MOST_LINES) {
            println!(
                "    {}: {} ({})",
                shown(&file.name),
                shown(&file.reason.to_string()),
                file.reason.code()
            );
        }
        tell_more(report.skipped_count, report.skipped.len());
    }
    if report.mismatched_count > 0 {
        println!(
            "  taken by their content, though their names say otherwise: {}",
            report.mismatched_count
        );
        for file in report.mismatched.iter().take(MOST_LINES) {
            println!("    {}: {}", shown(&file.name), file.format.extension());
        }
        tell_more(report.mismatched_count, report.mismatched.len());
    }
    let details = &report.photo_details;
    if details.found > 0 {
        println!(
            "  pictures that probably say where, when or with which device they were made: {}; \
             the copies keep that",
            details.found
        );
    }
    if details.not_checked > 0 {
        println!(
            "  pictures that could not be checked for such details: {}",
            details.not_checked
        );
    }
}

/// Says how many of `count` items a list left out that wrote at most [`MOST_LINES`] of the
/// `listed` ones.
fn tell_more(count: u64, listed: usize) {
    let written = u64::try_from(listed.min(MOST_LINES)).unwrap_or(u64::MAX);
    if count > written {
        println!("    and {} more", count - written);
    }
}

/// `media-check`: compares every file with the manifest.
pub fn check(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let name = invocation.text("name", "");
    let mut stage = None;
    let report = core.check_media(&project, name, &mut |progress| {
        tell_stage(&mut stage, progress)
    })?;
    println!(
        "{}: {} with {} bytes, all as they were taken in",
        shown(name),
        files(report.files),
        report.bytes
    );
    Ok(())
}

/// `media-describe`: shows what is in a media dataset.
pub fn describe(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let name = invocation.text("name", "");
    let mut stage = None;
    let found = core.describe_media(&project, name, &mut |progress| {
        tell_stage(&mut stage, progress)
    })?;
    println!(
        "{}: {} with {} bytes",
        shown(name),
        files(found.files),
        found.bytes
    );
    for (kind, count) in &found.kinds {
        println!("  {}: {count}", kind_name(*kind));
    }
    for (format, count) in &found.formats {
        println!("  format {}: {count}", format.extension());
    }
    if found.label_count > 0 {
        println!("  labels: {}", found.label_count);
        for (label, count) in found.labels.iter().take(MOST_LINES) {
            println!("    {}: {count}", shown(label));
        }
        tell_more(found.label_count, found.labels.len());
    }
    println!("  files without a label: {}", found.unlabeled);
    println!("  repeated files: {}", found.duplicates);
    println!(
        "  files whose name says another format: {}",
        found.mismatched
    );
    if let (Some(widths), Some(heights)) = (found.widths, found.heights) {
        println!(
            "  pictures of known size: {} to {} wide, {} to {} high",
            widths.0, widths.1, heights.0, heights.1
        );
    }
    println!(
        "  pictures that probably say where, when or with which device they were made: {}",
        found.photo_details.found
    );
    println!("  {NOT_TRAINABLE}");
    Ok(())
}

fn kind_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Image => "pictures",
        MediaKind::Audio => "sounds",
        MediaKind::Video => "videos",
    }
}

/// `media-remove`: removes a media dataset with its copies.
pub fn remove(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let name = invocation.text("name", "");
    match core.remove_media(&project, name)? {
        0 => println!("there is no dataset {}; nothing was removed", shown(name)),
        removed => println!(
            "removed the dataset {} ({}); the files it was made from stay",
            shown(name),
            files(removed)
        ),
    }
    Ok(())
}

/// `media-clean`: removes what a stopped import left.
pub fn clean(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let name = invocation.text("name", "");
    match core.remove_media_leftovers(&project, name)? {
        0 => println!("nothing is left of an import called {}", shown(name)),
        removed => println!(
            "removed what was left of the import {} ({})",
            shown(name),
            files(removed)
        ),
    }
    Ok(())
}

/// The command that frees the name of the dataset `error` is about, if an import or a split of
/// that name was stopped, whatever it took in.
pub fn clean_command(invocation: &Invocation, error: &CoreError) -> Option<String> {
    error
        .unfinished_dataset()
        .map(|name| clean_hint(invocation, name))
}

/// The command that removes what is left of the import `name`.
fn clean_hint(invocation: &Invocation, name: &str) -> String {
    format!(
        "easylabs media-clean --project {} --name {}",
        typed_project(invocation),
        shown(name)
    )
}
