//! Quoting for the shell of the remote machine.
//!
//! `ssh` hands the remote command to the login shell of the account as one string, so
//! everything that reaches that string has to be quoted. Every word is put in single
//! quotes; inside single quotes a POSIX shell, and `fish`, change nothing.
//!
//! The login shell may also be `cmd.exe` or PowerShell (an OpenSSH server on Windows), and
//! neither reads single quotes as a POSIX shell does. So every value (program, argument,
//! path) may hold only characters that none of the three reads as more than text: ASCII
//! letters, digits and `._-/:=,+@` (see `remote_path.rs`). Anything else is refused before
//! a line is sent, never changed. The fixed scripts of this crate are written without
//! `&`, `|`, `<` and `%`, so `cmd.exe` sees one command in each line; PowerShell sees only
//! strings next to each other, which it refuses to run. A shell of the `csh` family is
//! not supported.

use crate::{
    RemoteError,
    remote_path::{check_argument, check_line_length, check_program},
};

/// A fixed script that is run as `sh -c '<script>' sh <arguments>`. Each one starts with
/// the no-op `: easylabs-<tag>;`, so that a test double can tell what is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Script {
    /// `$1` is a folder: create it and prove that a file can be written in it.
    Probe,
    /// `$1` is a file: print its size in bytes (the first word of the output), or
    /// `missing`.
    Size,
    /// `$1` is a file: append standard input to it.
    Put,
    /// `$1` is a file: print `<sha256>  <name>` as the last line; exit code 127 without a
    /// tool for SHA-256.
    Hash,
    /// Ask the driver for the graphics cards. Ends as its program does, with 127 where there is
    /// none, but with 254 in place of 255, which `ssh` uses for its own failures.
    Cards,
    /// Print memory, the memory limit of the container from the files of both versions of
    /// control groups and, if `$1` is `cards`, the graphics cards.
    Sample,
}

/// The question to the driver, whose answer [`crate::parse_nvidia_smi`] reads.
macro_rules! ask_driver {
    () => {
        "nvidia-smi \
         --query-gpu=index,name,memory.used,memory.total,utilization.gpu,temperature.gpu \
         --format=csv,noheader,nounits"
    };
}

/// Marks the end of the memory figures in the output of [`Script::Sample`].
pub(crate) const SAMPLE_CGROUP: &str = "@@cgroup";
/// Marks the end of the container limit in the output of [`Script::Sample`].
pub(crate) const SAMPLE_GPU: &str = "@@gpu";

impl Script {
    /// The text of the script. It holds no single quote, no `&`, `|`, `<` or `%`, and an
    /// even number of double quotes; only [`Script::Put`] needs a `>`.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Probe => {
                ": easylabs-probe; set -e; mkdir -p -- \"$1\"; p=\"$1/.easylabs-probe-$$\"; touch -- \"$p\"; rm -f -- \"$p\""
            }
            Self::Size => {
                ": easylabs-size; if [ -f \"$1\" ]; then wc -c -- \"$1\"; else echo missing; fi"
            }
            Self::Put => ": easylabs-put; cat >> \"$1\"",
            Self::Hash => {
                ": easylabs-hash; if command -v sha256sum; then sha256sum -- \"$1\"; elif command -v shasum; then shasum -a 256 -- \"$1\"; else exit 127; fi"
            }
            Self::Cards => concat!(
                ": easylabs-cards; ",
                ask_driver!(),
                "; c=$?; if [ $c -eq 255 ]; then exit 254; fi; exit $c"
            ),
            Self::Sample => concat!(
                ": easylabs-sample; cat /proc/meminfo; echo @@cgroup; ",
                "cat /sys/fs/cgroup/memory.max; cat /sys/fs/cgroup/memory/memory.limit_in_bytes; ",
                "echo @@gpu; if [ \"$1\" = cards ]; then ",
                ask_driver!(),
                "; fi; exit 0"
            ),
        }
    }
}

/// One word in single quotes. A NUL byte cannot be passed and is refused.
pub(crate) fn word(text: &str) -> Result<String, RemoteError> {
    if text.contains('\0') {
        return Err(RemoteError::InvalidArgument {
            reason: "an argument holds a NUL byte",
        });
    }
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('\'');
    for character in text.chars() {
        if character == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(character);
        }
    }
    quoted.push('\'');
    Ok(quoted)
}

/// A program and its arguments as one command line, every word quoted. The program has
/// to be a plain name or a plain absolute path, every argument plain (see
/// `remote_path.rs`), the line at most 16 KiB; anything else is refused.
pub(crate) fn command(program: &str, args: &[String]) -> Result<String, RemoteError> {
    check_program(program)?;
    let mut line = word(program)?;
    for argument in args {
        check_argument(argument)?;
        line.push(' ');
        line.push_str(&word(argument)?);
    }
    check_line_length(&line)?;
    Ok(line)
}

/// A fixed script with its plain arguments as one command line.
pub(crate) fn script(script: Script, args: &[&str]) -> Result<String, RemoteError> {
    // Even the fixed words are quoted: PowerShell then sees only strings, which it does
    // not run, and `cmd.exe` finds no program of that name.
    let mut line = [word("sh")?, word("-c")?, word(script.text())?, word("sh")?].join(" ");
    for argument in args {
        check_argument(argument)?;
        line.push(' ');
        line.push_str(&word(argument)?);
    }
    check_line_length(&line)?;
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::{Script, command, script, word};

    /// Reads a line made of single-quoted words and `\'` the way a POSIX shell does.
    fn unquote(line: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut current = String::new();
        let mut started = false;
        let mut chars = line.chars();
        while let Some(character) = chars.next() {
            match character {
                '\'' => {
                    started = true;
                    for inner in chars.by_ref() {
                        if inner == '\'' {
                            break;
                        }
                        current.push(inner);
                    }
                }
                '\\' => {
                    started = true;
                    current.push(chars.next().expect("a character after the backslash"));
                }
                ' ' => {
                    if started {
                        words.push(std::mem::take(&mut current));
                        started = false;
                    }
                }
                plain if plain.is_ascii_alphanumeric() || plain == '-' => {
                    started = true;
                    current.push(plain);
                }
                other => panic!("unquoted character {other:?} in {line}"),
            }
        }
        if started {
            words.push(current);
        }
        words
    }

    const HOSTILE: &[&str] = &[
        "plain",
        "with space",
        "it's",
        "\"double\"",
        "a;b",
        "$HOME",
        "${x}",
        "`id`",
        "$(id)",
        "line1\nline2",
        "-rf",
        "--option=value",
        "a|b&c>d<e",
        "back\\slash",
        "*?[x]",
        "~",
        "#comment",
        "ends with '",
        "'",
        "''",
        "ü ß 日本",
        "",
    ];

    #[test]
    fn every_hostile_word_survives_one_round_trip() {
        for text in HOSTILE {
            let quoted = word(text).expect("quoted");
            assert_eq!(unquote(&quoted), [(*text).to_owned()], "{text:?}");
        }
    }

    #[test]
    fn a_command_line_keeps_plain_words_apart_and_refuses_the_others() {
        let plain = ["plain", "-rf", "--option=value", "a,b:c+d@e", "/x/y.z"];
        let args: Vec<String> = plain.iter().map(|text| (*text).to_owned()).collect();
        let line = command("echo", &args).expect("line");
        let mut expected = vec!["echo".to_owned()];
        expected.extend(args);
        assert_eq!(unquote(&line), expected);
        for text in HOSTILE.iter().filter(|text| !plain.contains(text)) {
            let error = command("echo", &[(*text).to_owned()]).expect_err(text);
            assert_eq!(error.code(), "EL-REMOTE-040", "{text:?}");
            assert!(script(Script::Size, &[text]).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_program_may_not_look_like_an_option_or_be_empty() {
        assert!(command("-rf", &[]).is_err());
        assert!(command("--help", &[]).is_err());
        assert!(command("", &[]).is_err());
        assert!(command("ok", &[]).is_ok());
    }

    #[test]
    fn nul_bytes_are_refused() {
        assert!(word("a\0b").is_err());
        assert!(command("echo", &["a\0".to_owned()]).is_err());
    }

    #[test]
    fn fixed_scripts_hold_no_single_quote_and_start_with_their_tag() {
        for script_kind in [
            Script::Probe,
            Script::Size,
            Script::Put,
            Script::Hash,
            Script::Cards,
            Script::Sample,
        ] {
            let text = script_kind.text();
            assert!(text.starts_with(": easylabs-"), "{text}");
            assert!(!text.contains('\''), "{text}");
            // What cmd.exe would read as a second command or a variable.
            for operator in ['&', '|', '<', '%', '!', '^', '\n'] {
                assert!(!text.contains(operator), "{operator:?} in {text}");
            }
            assert_eq!(text.matches('"').count() % 2, 0, "{text}");
            assert_eq!(text.contains('>'), script_kind == Script::Put, "{text}");
        }
    }

    /// What the shell of this system does with `line`, as the login shell of a machine would,
    /// and `input`: how it ends and what it prints.
    #[cfg(unix)]
    fn run(line: &str, input: &[u8]) -> (Option<i32>, String) {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let mut shell = Command::new("/bin/sh")
            .args(["-c", line])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("a shell");
        let mut pipe = shell.stdin.take().expect("its input");
        pipe.write_all(input).expect("the input is taken");
        drop(pipe);
        let output = shell.wait_with_output().expect("it ends");
        let printed = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.code(), printed)
    }

    /// The test double of `ssh` only recognises the scripts. Here a real shell runs them.
    #[cfg(unix)]
    #[test]
    fn a_real_shell_makes_the_folder_and_appends_measures_and_checks_a_file() {
        let own = std::env::temp_dir().join(format!("easylabs-scripts-{}", std::process::id()));
        let folder = own.join("work").join("run-1.a");
        let file = folder.join("model.part");
        let named = |path: &std::path::Path| path.to_str().expect("a plain path").to_owned();
        let on = |kind: Script, path: &std::path::Path| {
            run(&script(kind, &[&named(path)]).expect("line"), b"")
        };

        assert_eq!(on(Script::Probe, &folder), (Some(0), String::new()));
        let left = std::fs::read_dir(&folder).expect("the folder").count();
        assert_eq!(left, 0, "the check leaves nothing behind");
        let missing = (Some(0), "missing\n".to_owned());
        assert_eq!(on(Script::Size, &file), missing);

        let put = script(Script::Put, &[&named(&file)]).expect("line");
        for piece in [b"hel".as_slice(), b"lo"] {
            assert_eq!(run(&put, piece), (Some(0), String::new()));
        }
        assert_eq!(std::fs::read(&file).expect("the file"), b"hello");

        let (code, printed) = on(Script::Size, &file);
        assert_eq!(code, Some(0));
        assert_eq!(printed.split_whitespace().next(), Some("5"), "{printed}");
        let (code, printed) = on(Script::Hash, &file);
        assert_eq!(code, Some(0));
        let last = printed.lines().last().unwrap_or_default();
        assert_eq!(
            last.split_whitespace().next(),
            Some("2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"),
            "{printed}"
        );

        // A file cannot be a folder: the check says so.
        assert_ne!(on(Script::Probe, &file).0, Some(0));
        let _ = std::fs::remove_dir_all(&own);
    }

    /// What a measurement is called with: without a word, and to ask the driver, too.
    #[cfg(unix)]
    const MEASURED: [&[&str]; 2] = [&[], &["cards"]];

    #[cfg(target_os = "linux")]
    #[test]
    fn a_real_machine_is_measured() {
        for asked in MEASURED {
            let (code, printed) = run(&script(Script::Sample, asked).expect("line"), b"");
            assert_eq!(code, Some(0), "{printed}");
            let sample = super::super::machine::sample_of(&printed, 7).expect("a measurement");
            assert_eq!(sample.at_ms, 7);
            assert!(sample.ram_total_mib > sample.ram_used_mib, "{sample:?}");
        }
    }

    /// `ssh` ends with 255 when it fails itself, and so does the program of a driver that is
    /// broken. Whoever reads the code has to know which of the two it was.
    #[cfg(unix)]
    #[test]
    fn a_driver_that_fails_does_not_look_like_a_broken_connection() {
        let own = std::env::temp_dir().join(format!("easylabs-driver-{}", std::process::id()));
        std::fs::create_dir_all(&own).expect("a folder");
        let folder = own.to_str().expect("a plain path");
        let on = |script_kind: Script, asked: &[&str]| {
            let line = script(script_kind, asked).expect("line");
            run(&format!("PATH={folder}:/usr/bin:/bin {line}"), b"")
        };
        for (code, seen) in [(0, 0), (9, 9), (127, 127), (255, 254)] {
            // The shell writes the program: a file this process has open for writing cannot be
            // started.
            let program = format!("#!/bin/sh\necho no card\nexit {code}\n");
            let write = format!("cat > {folder}/nvidia-smi; chmod 755 {folder}/nvidia-smi");
            assert_eq!(run(&write, program.as_bytes()).0, Some(0));
            let answer = (Some(seen), "no card\n".to_owned());
            assert_eq!(on(Script::Cards, &[]), answer, "{code}");
            // A measurement asks the driver only when it is told to, and ends well either way.
            for asked in MEASURED {
                let (ended, printed) = on(Script::Sample, asked);
                assert_eq!(ended, Some(0), "{code}");
                let has_asked = printed.contains("no card");
                assert_eq!(has_asked, !asked.is_empty(), "{printed}");
            }
        }
        let _ = std::fs::remove_dir_all(&own);
    }

    #[test]
    fn a_script_line_is_sh_dash_c_script_and_quoted_arguments() {
        let line = script(Script::Size, &["/a-b/it.s"]).expect("line");
        let words = unquote(&line);
        assert_eq!(words[..2], ["sh", "-c"]);
        assert_eq!(words[2], Script::Size.text());
        assert_eq!(words[3], "sh");
        assert_eq!(words[4], "/a-b/it.s");
        assert_eq!(words.len(), 5);
        assert!(script(Script::Size, &["/a b/it's"]).is_err());
        let long = format!("/{}", "a".repeat(4095));
        assert!(script(Script::Size, &[&long]).is_ok());
        let many: Vec<&str> = vec![long.as_str(); 4];
        assert!(script(Script::Size, &many).is_err(), "longer than 16 KiB");
    }
}
