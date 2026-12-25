//! The one folder the projects of a person go to, so that making one asks for nothing but a
//! name.

use easylabs_workbench::{EasyLabsHome, HOME_VARIABLE};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The name of the folder for somebody who chose English.
const IN_ENGLISH: &str = "EasyLabs Projects";

/// The name of the folder for somebody who chose German.
const IN_GERMAN: &str = "EasyLabs-Projekte";

/// The folder new projects go to until the person sets another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardProjects {
    /// The folder for somebody who chose English, or for everybody.
    pub folder: PathBuf,
    /// The folder for somebody who chose German; `None` where the language does not decide.
    pub german: Option<PathBuf>,
}

/// The folder new projects go to until the person sets another one: `EasyLabs Projects` in
/// their own folder, or `EasyLabs-Projekte` for somebody who chose German. If one of the two is
/// there already it stays the folder, whatever the language, so that nobody misses a project.
///
/// It is not in their documents: OneDrive often keeps those in step, they can lie in a network,
/// and Windows can keep programs it does not know out of them, while a run writes large files
/// all the time. And it is not called `EasyLabs`, as the folder of the programs and a clone of
/// the source are: whoever deletes one of those must not delete the projects with it.
///
/// With `EASYLABS_HOME` everything of EasyLabs stays together: then it is `projects` in that
/// folder. The same goes for a computer that does not say where the person has their folder.
///
/// Nothing is made here; the first project makes the folder.
pub fn standard_projects_folder(home: &EasyLabsHome) -> StandardProjects {
    standard_with(home, &|name| std::env::var_os(name), &Path::is_dir)
}

/// [`standard_projects_folder`] for the environment `variable` answers for, on a disk with the
/// folders `is_there` says yes to.
fn standard_with(
    home: &EasyLabsHome,
    variable: &dyn Fn(&str) -> Option<OsString>,
    is_there: &dyn Fn(&Path) -> bool,
) -> StandardProjects {
    let named = |name: &str| variable(name).filter(|value| !value.is_empty());
    let own = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    match named(own).map(PathBuf::from) {
        Some(own) if named(HOME_VARIABLE).is_none() => {
            let [english, german] = [IN_ENGLISH, IN_GERMAN].map(|name| own.join(name));
            let (folder, german) = if is_there(&english) {
                (english.clone(), english)
            } else if is_there(&german) {
                (german.clone(), german)
            } else {
                (english, german)
            };
            StandardProjects {
                folder,
                german: Some(german),
            }
        }
        _ => StandardProjects {
            folder: home.root().join("projects"),
            german: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folders on a computer with the variables `known` and the folders `there`.
    fn standard(known: &[(&str, &str)], there: &[PathBuf]) -> StandardProjects {
        let variable = |name: &str| {
            known
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, value)| OsString::from(value))
        };
        let is_there = |folder: &Path| there.iter().any(|known| known == folder);
        standard_with(
            &EasyLabsHome::at("the home of EasyLabs"),
            &variable,
            &is_there,
        )
    }

    fn joined(parts: &[&str]) -> PathBuf {
        parts.iter().collect()
    }

    const ADA: [(&str, &str); 2] = [("USERPROFILE", "ada"), ("HOME", "ada")];

    /// The name is not the one of the folder the programs are unpacked in: that one can lie in
    /// the same place, and it is deleted to remove EasyLabs.
    #[test]
    fn projects_go_to_a_folder_of_their_own_in_the_one_of_the_person() {
        let folders = standard(&ADA, &[]);
        assert_eq!(folders.folder, joined(&["ada", "EasyLabs Projects"]));
        let german = joined(&["ada", "EasyLabs-Projekte"]);
        assert_eq!(folders.german, Some(german));
    }

    /// Projects that are there already are not left behind for a folder in another language.
    #[test]
    fn a_folder_that_is_there_stays_whatever_the_language() {
        for name in ["EasyLabs Projects", "EasyLabs-Projekte"] {
            let there = joined(&["ada", name]);
            let folders = standard(&ADA, std::slice::from_ref(&there));
            assert_eq!(folders.folder, there);
            assert_eq!(folders.german, Some(there));
        }
        let both = ["EasyLabs Projects", "EasyLabs-Projekte"].map(|name| joined(&["ada", name]));
        let folders = standard(&ADA, &both);
        assert_eq!(folders.folder, both[0]);
        assert_eq!(folders.german.as_ref(), Some(&both[0]));
    }

    /// Tests and a copy on a stick must not write into the folder of the person.
    #[test]
    fn with_a_home_of_its_own_everything_stays_together() {
        let [one, other] = ADA;
        let folders = standard(&[one, other, (HOME_VARIABLE, "stick")], &[]);
        assert_eq!(
            folders.folder,
            joined(&["the home of EasyLabs", "projects"])
        );
        assert_eq!(folders.german, None);
    }

    #[test]
    fn without_a_folder_of_the_person_everything_stays_together_too() {
        let together = StandardProjects {
            folder: joined(&["the home of EasyLabs", "projects"]),
            german: None,
        };
        assert_eq!(standard(&[], &[]), together);
        assert_eq!(
            standard(&[("USERPROFILE", ""), ("HOME", "")], &[]),
            together
        );
    }
}
