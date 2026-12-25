//! Where the files lie that come with the programs: the typefaces of the window, the licences of
//! the work of others, and the worker for other machines.

use std::path::{Path, PathBuf};

/// The folder with the files that come with `program`: the one it lies in, in every package but
/// that for macOS. There the programs lie in `EasyLabs.app/Contents/MacOS`, beside which the
/// signature of a program allows other files only in `EasyLabs.app/Contents/Resources`.
///
/// Whether the folder is there, and what is in it, is not looked at.
pub fn own_files(program: &Path) -> PathBuf {
    let folder = program.parent().unwrap_or(Path::new(""));
    if folder.ends_with("Contents/MacOS") {
        folder.with_file_name("Resources")
    } else {
        folder.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::own_files;
    use std::path::Path;

    #[test]
    fn the_files_lie_beside_the_program_or_in_the_resources_of_a_bundle() {
        let folder = Path::new("a folder");
        for program in ["easylabs-gui", "easylabs-gui.exe", "easylabs"] {
            assert_eq!(own_files(&folder.join(program)), folder);
            let bundle = folder.join("EasyLabs.app");
            assert_eq!(
                own_files(&bundle.join("Contents/MacOS").join(program)),
                bundle.join("Contents/Resources")
            );
            // Only the place of a bundle counts, not a folder that is called like one half of it.
            let other = folder.join("MacOS");
            assert_eq!(own_files(&other.join(program)), other);
        }
    }
}
