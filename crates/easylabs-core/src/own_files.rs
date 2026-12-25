//! Where the files lie that come with the programs: the typefaces of the window, the licences of
//! the work of others, and the worker for other machines.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// The program that runs, as the file beside which the programs and files lie that come with it.
///
/// Whoever calls the command line from everywhere has a link to it in a folder of the search path.
/// macOS names a program that was started so by its link, and beside that lies nothing, so the link
/// is followed there. Linux names the file itself. On Windows the path stays as the system gives
/// it: following it would give every path another form.
///
/// # Errors
///
/// If the system does not say where the program is.
pub fn own_program() -> io::Result<PathBuf> {
    let program = env::current_exe()?;
    Ok(if cfg!(target_os = "macos") {
        behind_links(program)
    } else {
        program
    })
}

/// The file `program` leads to, or `program` as it is if that cannot be told.
fn behind_links(program: PathBuf) -> PathBuf {
    fs::canonicalize(&program).unwrap_or(program)
}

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
    use super::{behind_links, own_files, own_program};
    use std::path::Path;

    #[test]
    fn the_running_program_is_a_file_with_its_own_name() {
        let program = own_program().unwrap();
        assert!(program.is_file(), "{program:?}");
        assert_eq!(
            program.file_name(),
            std::env::current_exe().unwrap().file_name()
        );
    }

    /// What does not exist leads nowhere, and is named as it is.
    #[test]
    fn a_path_that_leads_nowhere_stays() {
        let nowhere = Path::new("no such folder").join("easylabs");
        assert_eq!(behind_links(nowhere.clone()), nowhere);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_behind_a_link_lies_where_its_file_does() {
        use std::{fs, os::unix::fs::symlink};
        let name = format!("easylabs-own-program-{}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&root);
        let programs = root.join("EasyLabs.app/Contents/MacOS");
        let everywhere = root.join("bin");
        fs::create_dir_all(&programs).unwrap();
        fs::create_dir_all(&everywhere).unwrap();
        let file = programs.join("easylabs");
        fs::write(&file, "a program").unwrap();
        let link = everywhere.join("easylabs");
        symlink(&file, &link).unwrap();
        let found = behind_links(link);
        assert_eq!(found, fs::canonicalize(&file).unwrap());
        assert!(own_files(&found).ends_with("EasyLabs.app/Contents/Resources"));
        fs::remove_dir_all(&root).unwrap();
    }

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
