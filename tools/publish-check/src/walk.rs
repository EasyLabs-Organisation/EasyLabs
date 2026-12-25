//! Lists the files of the tree that would be published.

use crate::patterns::UNPUBLISHED_TOP_FOLDERS;
use std::io;
use std::path::Path;
use std::process::Command;

/// Whether the folder `name` at the top of the tree is left out: it is never published, or
/// `skipped` names it.
fn is_left_out(name: &str, skipped: &[String]) -> bool {
    UNPUBLISHED_TOP_FOLDERS.contains(&name) || skipped.iter().any(|folder| folder == name)
}

/// Every file under `root` on disk, relative and with `/` between folders, sorted. Skips
/// the unpublished top folders, those that `skipped` names, and every folder that marks
/// itself as a build cache (`CACHEDIR.TAG`).
pub fn files_on_disk(root: &Path, skipped: &[String]) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    walk(root, "", skipped, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk(folder: &Path, prefix: &str, skipped: &[String], out: &mut Vec<String>) -> io::Result<()> {
    if folder.join("CACHEDIR.TAG").is_file() {
        return Ok(());
    }
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if prefix.is_empty() && is_left_out(&name, skipped) {
            continue;
        }
        let relative = format!("{prefix}{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&entry.path(), &format!("{relative}/"), skipped, out)?;
        } else {
            out.push(relative);
        }
    }
    Ok(())
}

/// The files git tracks under `root`, relative to it, without the unpublished top folders
/// and those that `skipped` names.
pub fn files_from_git(root: &Path, skipped: &[String]) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z"])
        .output()
        .map_err(|error| format!("git could not be started: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let mut out: Vec<String> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|item| !item.is_empty())
        .map(|item| String::from_utf8_lossy(item).into_owned())
        .filter(|path| {
            let top = path.split('/').next().unwrap_or_default();
            !is_left_out(top, skipped)
        })
        .collect();
    out.sort();
    Ok(out)
}
