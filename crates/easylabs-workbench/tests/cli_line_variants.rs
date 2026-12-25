//! A command line never holds a character that is not drawn, so that two lines that look
//! the same are the same: besides controls, direction marks and invisible characters, also
//! the variation selectors (U+FE00 to U+FE0F and U+E0100 to U+E01EF) are refused, in every
//! argument and for every shell.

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

#[test]
fn variation_selectors_are_refused_in_every_argument_and_shell() {
    let selectors = (0xFE00..=0xFE0F).chain(0xE0100..=0xE01EF);
    for code in selectors {
        let c = char::from_u32(code).unwrap();
        for name in ["project", "recipe"] {
            for shell in [Shell::PowerShell, Shell::Posix] {
                let value = format!("a{c}b");
                let refused = cli_line(&run(), &[(name.to_owned(), value)], shell)
                    .expect_err("refused")
                    .code();
                assert_eq!(refused, "EL-WB-052", "U+{code:X} in {name} for {shell:?}");
            }
        }
    }
}

#[test]
fn letters_of_many_scripts_still_pass() {
    for value in ["Müller", "東京", "مرحبا", "Ελλάδα", "a-b_c.d", "emoji😀"] {
        for shell in [Shell::PowerShell, Shell::Posix] {
            assert!(
                cli_line(&run(), &[("recipe".to_owned(), value.to_owned())], shell).is_ok(),
                "{value} for {shell:?}"
            );
        }
    }
}
