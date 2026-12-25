//! The command line that does what an action does, written so that it can be pasted into
//! PowerShell or a POSIX shell as it is.

use easylabs_api::{ArgumentKind, ArgumentSpec, CommandLevel, CommandSpec};
use easylabs_i18n::Language;
use easylabs_workbench::{
    ActionId, ActionRegistry, CommandHint, PROGRAM, Shell, action_texts, cli_line, quote_argument,
};

fn argument(name: &str, kind: ArgumentKind, required: bool) -> ArgumentSpec {
    ArgumentSpec {
        name: name.to_owned(),
        kind,
        required,
        summary: "An argument.".to_owned(),
    }
}

fn command(id: &str, level: CommandLevel) -> CommandSpec {
    CommandSpec {
        id: id.to_owned(),
        level,
        title: "A command".to_owned(),
        summary: "Does something.".to_owned(),
        arguments: vec![
            argument("project", ArgumentKind::Path, true),
            argument("recipe", ArgumentKind::Text, true),
            argument("steps", ArgumentKind::Count, false),
            argument("force", ArgumentKind::Switch, false),
        ],
    }
}

fn run() -> CommandSpec {
    command("run", CommandLevel::Execute)
}

fn args(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

fn both(pairs: &[(&str, &str)]) -> (String, String) {
    let given = args(pairs);
    (
        cli_line(&run(), &given, Shell::PowerShell).unwrap(),
        cli_line(&run(), &given, Shell::Posix).unwrap(),
    )
}

/// Reads one word the way a POSIX shell does, for words made of plain characters, single
/// quotes and backslash escapes.
fn posix_word(word: &str) -> String {
    let mut out = String::new();
    let mut chars = word.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                for inner in chars.by_ref() {
                    if inner == '\'' {
                        break;
                    }
                    out.push(inner);
                }
            }
            '\\' => out.push(chars.next().unwrap()),
            other => out.push(other),
        }
    }
    out
}

/// Reads one word the way PowerShell does, for plain words and single-quoted strings, in
/// which any of its four single quote characters, doubled, stands for one.
fn powershell_word(word: &str) -> String {
    let is_quote = |c: char| matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}');
    let chars: Vec<char> = word.chars().collect();
    if chars.first().copied().is_some_and(is_quote) {
        assert!(
            chars.len() >= 2 && is_quote(chars[chars.len() - 1]),
            "{word}"
        );
        let inner = &chars[1..chars.len() - 1];
        let mut out = String::new();
        let mut index = 0;
        while index < inner.len() {
            out.push(inner[index]);
            if is_quote(inner[index]) {
                assert!(is_quote(inner[index + 1]), "a lone quote in {word}");
                index += 1;
            }
            index += 1;
        }
        out
    } else {
        word.to_owned()
    }
}

#[test]
fn plain_values_need_no_quotes() {
    let (powershell, posix) = both(&[("project", "tiny"), ("recipe", "recipes/train.json")]);
    assert_eq!(
        powershell,
        "easylabs run --project tiny --recipe recipes/train.json"
    );
    assert_eq!(posix, powershell);
    assert_eq!(PROGRAM, "easylabs");
}

#[test]
fn the_arguments_follow_the_order_of_the_command() {
    let (powershell, _) = both(&[
        ("force", ""),
        ("steps", "30"),
        ("recipe", "r.json"),
        ("project", "tiny"),
    ]);
    assert_eq!(
        powershell,
        "easylabs run --project tiny --recipe r.json --steps 30 --force"
    );
}

#[test]
fn spaces_quotes_dollars_and_umlauts_are_quoted_for_each_shell() {
    let cases: &[(&str, &str, &str)] = &[
        ("My Project", "'My Project'", "'My Project'"),
        ("it's", "'it''s'", "'it'\\''s'"),
        ("$HOME", "'$HOME'", "'$HOME'"),
        ("Größe", "'Größe'", "'Größe'"),
        ("a\"b", "'a\"b'", "'a\"b'"),
        ("it\u{2019}s", "'it\u{2019}\u{2019}s'", "'it\u{2019}s'"),
        ("", "''", "''"),
        ("-x", "'-x'", "'-x'"),
        ("a;b", "'a;b'", "'a;b'"),
        ("`x`", "'`x`'", "'`x`'"),
        ("line\nnext", "'line\nnext'", "'line\nnext'"),
        ("a,b", "'a,b'", "a,b"),
        (
            "C:\\Users\\x\\My Project",
            "'C:\\Users\\x\\My Project'",
            "'C:\\Users\\x\\My Project'",
        ),
        ("C:\\data\\tiny", "C:\\data\\tiny", "'C:\\data\\tiny'"),
    ];
    for (value, powershell, posix) in cases {
        assert_eq!(
            &quote_argument(value, Shell::PowerShell),
            powershell,
            "{value:?}"
        );
        assert_eq!(&quote_argument(value, Shell::Posix), posix, "{value:?}");
    }
}

#[test]
fn every_quoted_value_reads_back_as_it_was() {
    let values = [
        "plain",
        "two words",
        "it's",
        "''",
        "\u{2018}\u{2019}\u{201A}\u{201B}",
        "$(rm -rf /)",
        "a`b",
        "back\\slash",
        "tab\there",
        "100 %",
        "~/x",
        "#comment",
        "@splat",
        "{braces}",
        "Größe – ß € 漢字",
        "",
        "-",
        "--flag",
    ];
    for value in values {
        let powershell = quote_argument(value, Shell::PowerShell);
        assert_eq!(powershell_word(&powershell), value, "{powershell}");
        let posix = quote_argument(value, Shell::Posix);
        assert_eq!(posix_word(&posix), value, "{posix}");
    }
}

#[test]
fn a_switch_has_no_value() {
    let line = |value: &str| {
        cli_line(
            &run(),
            &args(&[("project", "p"), ("recipe", "r"), ("force", value)]),
            Shell::Posix,
        )
    };
    assert_eq!(
        line("").unwrap(),
        "easylabs run --project p --recipe r --force"
    );
    assert_eq!(
        line("true").unwrap(),
        "easylabs run --project p --recipe r --force"
    );
    assert_eq!(
        line("false").unwrap(),
        "easylabs run --project p --recipe r"
    );
    let error = line("yes").unwrap_err();
    assert_eq!(error.code(), "EL-WB-052");
    assert!(error.to_string().contains("force"), "{error}");
}

#[test]
fn a_missing_required_argument_is_refused_and_named() {
    let error = cli_line(&run(), &args(&[("project", "tiny")]), Shell::Posix).unwrap_err();
    assert_eq!(error.code(), "EL-WB-051");
    assert!(error.to_string().contains("recipe"), "{error}");
    assert!(error.to_string().contains("run"), "{error}");
}

#[test]
fn an_unknown_argument_is_refused_and_named() {
    let error = cli_line(
        &run(),
        &args(&[("project", "p"), ("recipe", "r"), ("speed", "fast")]),
        Shell::PowerShell,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-WB-050");
    assert!(error.to_string().contains("speed"), "{error}");
}

#[test]
fn values_that_no_command_line_could_carry_are_refused() {
    for (name, value) in [
        ("steps", "many"),
        ("steps", "-1"),
        ("steps", ""),
        ("recipe", "a\0b"),
    ] {
        let mut given = args(&[("project", "p"), ("recipe", "r")]);
        given.retain(|(existing, _)| existing != name);
        given.push((name.to_owned(), value.to_owned()));
        let error = cli_line(&run(), &given, Shell::Posix).unwrap_err();
        assert_eq!(error.code(), "EL-WB-052", "{name} = {value:?}");
    }
    let twice = args(&[("project", "p"), ("recipe", "r"), ("project", "q")]);
    let error = cli_line(&run(), &twice, Shell::Posix).unwrap_err();
    assert_eq!(error.code(), "EL-WB-052");
    assert!(error.to_string().contains("project"), "{error}");
}

#[test]
fn a_command_name_that_is_not_a_plain_word_is_refused() {
    let mut odd = run();
    odd.id = "run me".to_owned();
    let error = cli_line(
        &odd,
        &args(&[("project", "p"), ("recipe", "r")]),
        Shell::Posix,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-WB-053");
}

#[test]
fn an_action_shows_its_command_or_says_it_has_none() {
    let registry = ActionRegistry::standard().unwrap();
    let commands = [run(), command("check", CommandLevel::Read)];
    let given = args(&[("project", "My Project"), ("recipe", "r.json")]);

    let hint = registry
        .command_hint(ActionId::StartRun, &commands, &given, Shell::PowerShell)
        .unwrap();
    assert_eq!(
        hint,
        CommandHint::Line {
            text: "easylabs run --project 'My Project' --recipe r.json".to_owned(),
            level: CommandLevel::Execute,
        }
    );
    assert_eq!(hint.note(), None);

    let hint = registry
        .command_hint(ActionId::ZoomIn, &commands, &given, Shell::Posix)
        .unwrap();
    assert_eq!(hint, CommandHint::InterfaceOnly);

    // The core does not offer "resume" in this list yet.
    let hint = registry
        .command_hint(ActionId::ResumeRun, &commands, &given, Shell::Posix)
        .unwrap();
    assert_eq!(hint, CommandHint::NotOffered { command: "resume" });

    let error = registry
        .command_hint(ActionId::StartRun, &commands, &[], Shell::Posix)
        .unwrap_err();
    assert_eq!(error.code(), "EL-WB-051");

    let texts = action_texts().unwrap();
    for language in [Language::En, Language::De] {
        let translator = texts.translator(language);
        for hint in [
            CommandHint::InterfaceOnly,
            CommandHint::NotOffered { command: "resume" },
        ] {
            let note = hint.note().unwrap();
            let text = translator
                .try_format(note.key(), &[("command", "resume")])
                .or_else(|_| translator.try_format(note.key(), &[]))
                .unwrap();
            assert!(!text.is_empty());
            assert!(!note.render(&translator).contains("[missing"));
        }
    }
}

/// The subcommands an action may name.
#[test]
fn actions_name_only_subcommands_the_command_line_will_have() {
    let planned = [
        "new",
        "check",
        "run",
        "resume",
        "runs",
        "devices",
        "blocks",
        "data-import",
        "export",
        "evaluate",
        "resume-group",
        "media-import",
        "media-clean",
        "take-model",
        "make-block",
        "make-variant",
        "import-legacy",
        "remove-run",
    ];
    let registry = ActionRegistry::standard().unwrap();
    let mut named = Vec::new();
    for spec in registry.specs() {
        if let Some(cli) = spec.cli {
            assert!(
                planned.contains(&cli.command),
                "{:?}: {}",
                spec.id,
                cli.command
            );
            named.push(cli.command);
        }
    }
    for command in ["new", "check", "run", "resume", "data-import"] {
        assert!(named.contains(&command), "no action uses {command}");
    }
}

#[test]
fn the_shell_of_this_system_is_known() {
    let expected = if cfg!(windows) {
        Shell::PowerShell
    } else {
        Shell::Posix
    };
    assert_eq!(Shell::native(), expected);
}

#[test]
fn an_input_stands_without_a_name_behind_the_other_arguments() {
    let mut spec = command("try", CommandLevel::Read);
    spec.arguments = vec![
        argument("project", ArgumentKind::Path, true),
        argument("temperature", ArgumentKind::Number, false),
        argument("input", ArgumentKind::Input, true),
    ];
    let line = |pairs: &[(&str, &str)]| cli_line(&spec, &args(pairs), Shell::Posix);
    assert_eq!(
        line(&[
            ("input", "The cat"),
            ("project", "lab"),
            ("temperature", "0.7")
        ])
        .unwrap(),
        "easylabs try --project lab --temperature 0.7 'The cat'"
    );
    // What starts like the name of an argument stands behind a mark that ends them.
    assert_eq!(
        line(&[("input", "--help"), ("project", "lab")]).unwrap(),
        "easylabs try --project lab -- '--help'"
    );
    let missing = line(&[("project", "lab")]).unwrap_err();
    assert_eq!(missing.code(), "EL-WB-051");
    for number in ["0,7", "warm", "NaN", "inf", ""] {
        let given = [("input", "a"), ("project", "lab"), ("temperature", number)];
        let refused = line(&given).unwrap_err();
        assert_eq!(refused.code(), "EL-WB-052", "{number}");
    }
}
