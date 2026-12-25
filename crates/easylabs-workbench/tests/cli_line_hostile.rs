//! A command line is meant to be pasted into a terminal. A value that carries characters a
//! terminal acts on (line breaks, escape sequences, other control characters) or that hide
//! or reorder what a person reads (direction marks, invisible characters) is refused, so
//! that a pasted line never runs more than it shows.

use easylabs_api::{ArgumentKind, ArgumentSpec, CommandLevel, CommandSpec};
use easylabs_workbench::{Shell, cli_line};

fn run() -> CommandSpec {
    let argument = |name: &str, kind| ArgumentSpec {
        name: name.to_owned(),
        kind,
        required: false,
        summary: "An argument.".to_owned(),
    };
    CommandSpec {
        id: "check".to_owned(),
        level: CommandLevel::Read,
        title: "Check".to_owned(),
        summary: "Checks a project.".to_owned(),
        arguments: vec![
            argument("project", ArgumentKind::Path),
            argument("recipe", ArgumentKind::Text),
        ],
    }
}

fn line(name: &str, value: &str, shell: Shell) -> Result<String, easylabs_workbench::WbError> {
    cli_line(&run(), &[(name.to_owned(), value.to_owned())], shell)
}

#[test]
fn a_value_with_a_terminal_control_sequence_is_refused() {
    let hostile = [
        "proj\u{1b}[201~\ncalc.exe\r#",
        "line\nnext",
        "carriage\rreturn",
        "tab\there",
        "bell\u{7}",
        "ctrl-c\u{3}",
        "back\u{8}space",
        "escape\u{1b}",
        "delete\u{7f}",
        "c1\u{9b}31m",
        "next-line\u{85}",
    ];
    for value in hostile {
        for shell in [Shell::PowerShell, Shell::Posix] {
            for name in ["project", "recipe"] {
                let error = line(name, value, shell)
                    .expect_err(&format!("{value:?} as {name} for {shell:?}"));
                assert_eq!(error.code(), "EL-WB-052", "{value:?}");
                assert!(error.to_string().contains(name), "{error}");
            }
        }
    }
}

#[test]
fn a_value_with_direction_marks_or_invisible_characters_is_refused() {
    let hidden = [
        "report\u{202E}fdp.exe",
        "a\u{202A}b",
        "a\u{202C}b",
        "a\u{2066}b\u{2069}",
        "a\u{200E}b",
        "a\u{200F}b",
        "a\u{061C}b",
        "zero\u{200B}width",
        "join\u{200D}er",
        "word\u{2060}joiner",
        "bom\u{FEFF}",
        "soft\u{AD}hyphen",
        "line\u{2028}separator",
        "para\u{2029}graph",
        "tag\u{E0041}",
    ];
    for value in hidden {
        for shell in [Shell::PowerShell, Shell::Posix] {
            let error = line("project", value, shell).expect_err(&format!("{value:?}"));
            assert_eq!(error.code(), "EL-WB-052", "{value:?}");
        }
    }
}

/// Windows PowerShell 5.1 drops `"` when it hands an argument to a program, even inside
/// single quotes, which splits the value into several arguments.
#[test]
fn a_double_quote_is_refused_for_powershell_and_quoted_for_posix() {
    let error = line("recipe", "a\" --evil b", Shell::PowerShell).unwrap_err();
    assert_eq!(error.code(), "EL-WB-052");
    assert_eq!(
        line("recipe", "a\" --evil b", Shell::Posix).unwrap(),
        "easylabs check --recipe 'a\" --evil b'"
    );
}

#[test]
fn ordinary_values_beyond_ascii_still_pass() {
    for value in [
        "Größe – ß € 漢字",
        "My Project",
        "it's",
        "C:\\data\\Neues Projekt",
    ] {
        for shell in [Shell::PowerShell, Shell::Posix] {
            assert!(line("project", value, shell).is_ok(), "{value:?}");
        }
    }
}
