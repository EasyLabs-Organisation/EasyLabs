//! The command that tries a model out: the answer appears as the model computes it. What is
//! to be known about the answer goes to the error output, so that the answer stays alone.

use crate::{args::Invocation, commands::project};
use easylabs_core::{
    Core, CoreError, JobEnd, JobHandle, JobMessage, TryOutChance, TryOutOptions, TryOutOutput,
    TryOutSettings,
};
use std::io::{Write, stdout};

/// Gives the input to the model of a run and writes its answer.
pub fn try_out(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let job = core.try_out(&project, invocation.text("run", ""), &options(invocation))?;
    answer(&job)
}

/// What to try out, from the arguments of `invocation`.
fn options(invocation: &Invocation) -> TryOutOptions {
    let default = TryOutSettings::default();
    let checkpoint = invocation.text("checkpoint", "");
    TryOutOptions {
        checkpoint: (!checkpoint.is_empty()).then(|| checkpoint.to_owned()),
        input: invocation.text("input", "").to_owned(),
        settings: TryOutSettings {
            temperature: invocation
                .number("temperature")
                .unwrap_or(default.temperature),
            top_k: invocation.count("top-k").unwrap_or(default.top_k),
            top_p: invocation.number("top-p").unwrap_or(default.top_p),
            penalty: invocation.number("penalty").unwrap_or(default.penalty),
            // A length beyond the type is beyond the range too, and the core says so.
            length: invocation.count("length").map_or(default.length, |length| {
                u32::try_from(length).unwrap_or(u32::MAX)
            }),
            seed: invocation.count("seed").unwrap_or(default.seed),
        },
    }
}

/// Writes the answer of `job` until it ends: text as it comes, and behind it how likely the
/// model found each of the first tokens to choose from; or the classes, one per line.
fn answer(job: &JobHandle) -> Result<(), CoreError> {
    let mut first: Vec<TryOutChance> = Vec::new();
    let mut open = false;
    let end = job.wait_with(&mut |message| match message {
        // A job that answers an input has no events, leaves no file and needs no other machine.
        JobMessage::Event(_)
        | JobMessage::LeftOver(_)
        | JobMessage::Machine(_)
        | JobMessage::Ended(_) => {}
        JobMessage::Output(TryOutOutput::EarlierBlocks { written, current }) => {
            eprintln!("{}", earlier_blocks(*written, *current));
        }
        JobMessage::Output(TryOutOutput::UnknownBlocks { current }) => {
            eprintln!("{}", unknown_blocks(*current));
        }
        JobMessage::Output(TryOutOutput::Token {
            index, text, best, ..
        }) => {
            if *index == 0 {
                first.clone_from(best);
            }
            print!("{text}");
            let _ = stdout().flush();
            open = true;
        }
        JobMessage::Output(TryOutOutput::Classes { count, best }) => {
            print!("{}", table(best));
            let left = usize::try_from(*count).map_or(0, |count| count.saturating_sub(best.len()));
            if left > 0 {
                println!("  and {left} less likely ones");
            }
        }
        JobMessage::Output(TryOutOutput::End { .. }) => {}
    });
    if open {
        // The answer ends where the model ended it, also in the middle of a line.
        println!();
    }
    match end {
        JobEnd::Finished => {
            if !first.is_empty() {
                println!("\nthe first token could have been:");
                print!("{}", table(&first));
            }
            Ok(())
        }
        JobEnd::Cancelled => Ok(()),
        JobEnd::Failed(failure) => Err(CoreError::Worker(failure)),
    }
}

/// The note for a checkpoint that the revision `written` of the built-in blocks wrote, while
/// this version computes with `current`.
fn earlier_blocks(written: u32, current: u32) -> String {
    format!(
        "note: an earlier version of EasyLabs wrote this checkpoint, with revision {written} of \
         the built-in blocks; this version computes with revision {current}. Some blocks compute \
         differently now, so the answer may differ from the one the model gave then."
    )
}

/// The note for a checkpoint of which nobody can tell which revision of the built-in blocks
/// wrote it, while this version computes with `current`.
fn unknown_blocks(current: u32) -> String {
    format!(
        "note: EasyLabs cannot tell with which revision of the built-in blocks this checkpoint \
         was written. It may come from a newer version of EasyLabs. This version computes with \
         revision {current}, so the answer may differ from the one the model gave then."
    )
}

/// One line for each of `chances`: its name and its probability in percent.
fn table(chances: &[TryOutChance]) -> String {
    let width = chances
        .iter()
        .map(|chance| chance.name.en.chars().count())
        .max()
        .unwrap_or(0);
    chances
        .iter()
        .map(|chance| {
            format!(
                "  {:width$}  {:6.2} %\n",
                chance.name.en,
                chance.probability * 100.0
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{earlier_blocks, options, table, unknown_blocks};
    use crate::args::{Request, parse};
    use easylabs_core::{TryOutChance, TryOutOptions, TryOutSettings, command_specs};
    use easylabs_ir::ClassName;
    use std::ffi::OsString;

    fn read(arguments: &[&str]) -> TryOutOptions {
        let line: Vec<OsString> = ["try", "--project", "lab", "--run", "r1"]
            .iter()
            .chain(arguments)
            .map(OsString::from)
            .collect();
        let Ok(Request::Run(invocation)) = parse(&command_specs(), &line) else {
            panic!("not a command: {arguments:?}");
        };
        options(&invocation)
    }

    #[test]
    fn without_settings_the_answer_is_the_one_that_repeats() {
        assert_eq!(read(&["The cat"]), TryOutOptions::input("The cat"));
    }

    #[test]
    fn every_setting_of_the_command_line_reaches_the_core() {
        let options = read(&[
            "--checkpoint",
            "30",
            "--temperature",
            "0.5",
            "--top-k",
            "4",
            "--top-p",
            "0.75",
            "--penalty",
            "1.25",
            "--length",
            "7",
            "--seed",
            "9",
            "The cat",
        ]);
        assert_eq!(
            options,
            TryOutOptions {
                checkpoint: Some("30".to_owned()),
                input: "The cat".to_owned(),
                settings: TryOutSettings {
                    temperature: 0.5,
                    top_k: 4,
                    top_p: 0.75,
                    penalty: 1.25,
                    length: 7,
                    seed: 9,
                },
            }
        );
        // Too long for the type is still too long, not cut to something that is allowed.
        let long = read(&["--length", "4294967360", "a"]);
        assert!(long.settings.check().is_err());
    }

    #[test]
    fn the_note_on_an_earlier_checkpoint_names_both_revisions_and_what_it_means() {
        let note = earlier_blocks(3, 4);
        assert!(note.starts_with("note: "), "{note}");
        assert!(
            note.contains("with revision 3 of the built-in blocks"),
            "{note}"
        );
        assert!(note.contains("computes with revision 4"), "{note}");
        assert!(note.contains("the answer may differ"), "{note}");
        assert_eq!(note.lines().count(), 1, "{note}");
    }

    #[test]
    fn the_note_on_a_checkpoint_of_unknown_origin_says_that_and_what_it_means() {
        let note = unknown_blocks(4);
        assert!(note.starts_with("note: EasyLabs cannot tell"), "{note}");
        assert!(note.contains("computes with revision 4"), "{note}");
        assert!(note.contains("the answer may differ"), "{note}");
        assert_eq!(note.lines().count(), 1, "{note}");
    }

    #[test]
    fn the_probabilities_stand_in_one_column() {
        let chance = |id: u32, name: &str, probability: f64| TryOutChance {
            id,
            name: ClassName {
                en: name.to_owned(),
                de: String::new(),
            },
            probability,
        };
        assert_eq!(
            table(&[chance(1, "yes", 0.995), chance(0, "ä", 0.005)]),
            "  yes   99.50 %\n  ä      0.50 %\n"
        );
    }
}
