//! A message window of the desktop on Linux, for a program whose own window does not open. No
//! function of the system shows one there, but nearly every desktop has a small program that
//! does.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The programs that show a message, the first that works is used: that of GNOME and the
/// desktops around it, that of KDE, and that of a plain X11. Only from the folder of the
/// system, never found through `PATH` or in the working folder.
const PROGRAMS: [(&str, &[&str]); 3] = [
    (
        "/usr/bin/zenity",
        &["--error", "--no-markup", "--width=520", "--title"],
    ),
    ("/usr/bin/kdialog", &["--title"]),
    (
        "/usr/bin/xmessage",
        &["-center", "-xrm", "*international: true", "-title"],
    ),
];

/// A program that ends with an error sooner than this showed nothing: no person reads and
/// closes a message that fast.
const TOO_FAST: Duration = Duration::from_millis(700);

/// Shows `text` in a window called `title` and returns once the person closed it; `false` if
/// none of the programs could show it.
#[cfg(target_os = "linux")]
pub(crate) fn show(title: &str, text: &str) -> bool {
    let has_screen = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    has_screen && show_with(title, text, &mut run)
}

/// [`show`] with `run`, which starts a program with arguments and says whether it showed the
/// message.
fn show_with(title: &str, text: &str, run: &mut dyn FnMut(&str, &[String]) -> bool) -> bool {
    PROGRAMS
        .iter()
        .any(|(program, before)| run(program, &arguments(program, before, title, text)))
}

/// What `program` is started with. The title and the text are arguments of their own, so
/// nothing in them is read as a command.
fn arguments(program: &str, before: &[&str], title: &str, text: &str) -> Vec<String> {
    let mut all: Vec<String> = before.iter().map(|&one| one.to_owned()).collect();
    all.push(title.to_owned());
    if program.ends_with("zenity") {
        all.push(format!("--text={text}"));
    } else {
        if program.ends_with("kdialog") {
            all.push("--error".to_owned());
        }
        all.push(text.to_owned());
    }
    all
}

/// Starts `program` and waits until it ends; whether it showed what it was given.
fn run(program: &str, arguments: &[String]) -> bool {
    if !Path::new(program).is_file() {
        return false;
    }
    let started = Instant::now();
    let ended = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    // Some of them end with an error when the person closes the window without the button.
    ended.is_ok_and(|ended| ended.success() || started.elapsed() >= TOO_FAST)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "EasyLabs could not open its window.\n\n<b>--help</b> $HOME";

    #[test]
    fn the_first_program_that_works_shows_the_whole_text_once() {
        for works in 0..PROGRAMS.len() {
            let mut started = Vec::new();
            let shown = show_with("EasyLabs", TEXT, &mut |program, arguments| {
                started.push((program.to_owned(), arguments.to_vec()));
                started.len() > works
            });
            assert!(shown);
            assert_eq!(started.len(), works + 1, "none is asked after it");
            for (program, arguments) in &started {
                assert!(program.starts_with("/usr/bin/"), "{program}");
                let last = arguments.last().unwrap();
                assert!(last.ends_with(TEXT), "{program}: {arguments:?}");
                assert!(arguments.iter().any(|one| one == "EasyLabs"), "{program}");
            }
        }
    }

    #[test]
    fn without_any_of_them_nobody_claims_that_it_was_shown() {
        assert!(!show_with("EasyLabs", TEXT, &mut |_, _| false));
        assert!(!run("/usr/bin/no-program-of-this-name", &[]));
    }
}
