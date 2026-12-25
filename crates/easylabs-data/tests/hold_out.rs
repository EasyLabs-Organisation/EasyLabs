//! Holding a part back for checking: while a file is taken in, and of a dataset that has
//! only the part to train on.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, DataLimits, HeldOut, HeldOutReport, HeldParts, HoldOut, ImportRequest,
    Progress, SplitUnit, Stage, TRAIN_SPLIT, VALIDATION_SPLIT, check_dataset, hold_out_part,
    import_in_parts, list_datasets,
};
use easylabs_ir::DatasetFormat;
use std::{fs, ops::ControlFlow, path::Path};

fn request<'a>(
    scratch: &'a Scratch,
    source: &'a Path,
    name: &'a str,
    format: DatasetFormat,
) -> ImportRequest<'a> {
    ImportRequest {
        source,
        project: &scratch.project,
        name,
        split: TRAIN_SPLIT,
        format,
        content: &Content::Any,
    }
}

fn try_add(
    scratch: &Scratch,
    name: &str,
    format: DatasetFormat,
    text: &str,
    hold_out: HoldOut,
    limits: &DataLimits,
) -> Result<HeldOutReport, DataError> {
    let source = scratch.source(&format!("{name}.source"), text.as_bytes());
    let request = request(scratch, &source, name, format);
    import_in_parts(&request, &hold_out, limits, &mut go)
}

fn add(scratch: &Scratch, name: &str, format: DatasetFormat, text: &str) -> HeldOutReport {
    try_add(scratch, name, format, text, HoldOut::default(), &limits()).unwrap()
}

fn parts(report: &HeldOutReport) -> &HeldParts {
    match &report.held_out {
        HeldOut::Parts(parts) => parts,
        other => panic!("no parts: {other:?}"),
    }
}

fn splits(report: &HeldOutReport) -> Vec<&str> {
    let splits = report.manifest.splits.iter();
    splits.map(|split| split.name.as_str()).collect()
}

fn read(scratch: &Scratch, file: &str) -> String {
    fs::read_to_string(scratch.project.join("data").join(file)).unwrap()
}

fn numbered_lines(count: usize) -> String {
    (0..count).map(|index| format!("line {index}\n")).collect()
}

fn paragraphs(count: usize) -> String {
    (0..count)
        .map(|index| format!("first of {index}\nsecond of {index}\n\n"))
        .collect()
}

/// `count` pairs; two that follow each other share their question.
fn pairs(count: usize) -> String {
    (0..count)
        .map(|index| {
            format!(
                "{{\"prompt\":\"question {}\",\"chosen\":\"good {index}\",\"rejected\":\"bad\"}}\n",
                index / 2
            )
        })
        .collect()
}

#[test]
fn a_text_with_paragraphs_becomes_one_dataset_with_two_parts() {
    let scratch = Scratch::new("hold-paragraphs");
    let report = add(&scratch, "prose", DatasetFormat::Text, &paragraphs(20));
    let made = parts(&report);
    assert_eq!(made.unit, SplitUnit::Paragraphs);
    assert_eq!((made.train.units, made.validation.units), (18, 2));
    assert_eq!((made.train.entries, made.validation.entries), (36, 4));
    assert_eq!(splits(&report), [TRAIN_SPLIT, VALIDATION_SPLIT]);
    assert_eq!(report.manifest_file, "data/prose.json");
    assert_eq!(
        scratch.project_tree(),
        [
            "data/",
            "data/prose.json",
            "data/prose/",
            "data/prose/train.txt",
            "data/prose/validation.txt",
        ]
    );
    let checked =
        check_dataset(&scratch.dataset("prose"), &Content::Any, &limits(), &mut go).unwrap();
    assert_eq!(checked.manifest, report.manifest);
    // Both lines of a paragraph are in the same part, and no line is in both.
    let (train, validation) = (
        read(&scratch, "prose/train.txt"),
        read(&scratch, "prose/validation.txt"),
    );
    for index in 0..20 {
        let held = validation.contains(&format!("first of {index}\n"));
        assert_eq!(validation.contains(&format!("second of {index}\n")), held);
        assert_eq!(train.contains(&format!("first of {index}\n")), !held);
        assert_eq!(train.contains(&format!("second of {index}\n")), !held);
    }
    scratch.remove();
}

#[test]
fn a_text_without_paragraphs_is_held_back_in_blocks_of_lines_that_follow_each_other() {
    let scratch = Scratch::new("hold-blocks");
    let report = add(&scratch, "lines", DatasetFormat::Text, &numbered_lines(800));
    let made = parts(&report);
    assert_eq!(made.unit, SplitUnit::Lines(8));
    assert_eq!((made.train.entries, made.validation.entries), (720, 80));
    let numbers: Vec<usize> = read(&scratch, "lines/validation.txt")
        .lines()
        .map(|line| line.trim_start_matches("line ").parse().unwrap())
        .collect();
    for block in numbers.chunks(8) {
        assert_eq!(block[0] % 8, 0, "{numbers:?}");
        assert!(block.windows(2).all(|two| two[1] == two[0] + 1));
    }
    scratch.remove();
}

#[test]
fn pairs_with_the_same_question_are_in_the_same_part() {
    let scratch = Scratch::new("hold-pairs");
    let report = add(&scratch, "taste", DatasetFormat::JsonLines, &pairs(40));
    let made = parts(&report);
    assert_eq!(made.unit, SplitUnit::Field("prompt".to_owned()));
    assert_eq!((made.train.units, made.validation.units), (18, 2));
    assert_eq!((made.train.entries, made.validation.entries), (36, 4));
    let question = |line: &str| -> String {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        value["prompt"].as_str().unwrap().to_owned()
    };
    let train = read(&scratch, "taste/train.jsonl");
    let validation = read(&scratch, "taste/validation.jsonl");
    for line in validation.lines() {
        assert!(train.lines().all(|other| question(other) != question(line)));
    }
    scratch.remove();
}

#[test]
fn other_json_lines_are_held_back_entry_by_entry() {
    let scratch = Scratch::new("hold-entries");
    // One entry without the question is enough: then no field keeps the entries together.
    let text = format!("{}{{\"text\":\"alone\"}}\n", pairs(19));
    let report = add(&scratch, "mixed", DatasetFormat::JsonLines, &text);
    let made = parts(&report);
    assert_eq!(made.unit, SplitUnit::Entries);
    assert_eq!((made.train.entries, made.validation.entries), (18, 2));
    scratch.remove();
}

#[test]
fn the_same_file_and_seed_give_the_same_parts_and_another_seed_others() {
    let scratch = Scratch::new("hold-seed");
    let text = numbered_lines(400);
    let format = DatasetFormat::Text;
    let limits = limits();
    let add = |name: &str, seed, per_mille| {
        let hold_out = HoldOut { seed, per_mille };
        try_add(&scratch, name, format, &text, hold_out, &limits).unwrap();
        (
            read(&scratch, &format!("{name}/train.txt")),
            read(&scratch, &format!("{name}/validation.txt")),
        )
    };
    let first = add("first", 7, 100);
    assert_eq!(add("second", 7, 100), first);
    assert_ne!(add("third", 8, 100).1, first.1);
    let half = add("half", 7, 500);
    assert_eq!(half.0.lines().count(), 200);
    assert_eq!(half.1.lines().count(), 200);
    scratch.remove();
}

#[test]
fn a_file_too_small_to_divide_is_taken_in_whole() {
    let scratch = Scratch::new("hold-few");
    let text = "one\ntwo\n\nthree\n";
    let report = add(&scratch, "short", DatasetFormat::Text, text);
    assert_eq!(report.held_out, HeldOut::TooFew { units: 1 });
    assert_eq!(splits(&report), [TRAIN_SPLIT]);
    assert_eq!(read(&scratch, "short/train.txt"), text);

    // The same line again and again is one piece, however often it is there.
    let repeated = "the cat sat on the mat\n".repeat(200);
    let report = add(&scratch, "same", DatasetFormat::Text, &repeated);
    assert_eq!(report.held_out, HeldOut::TooFew { units: 1 });
    assert_eq!(read(&scratch, "same/train.txt"), repeated);

    // Two questions are enough: each part gets one.
    let report = add(&scratch, "two", DatasetFormat::JsonLines, &pairs(4));
    let made = parts(&report);
    assert_eq!((made.train.entries, made.validation.entries), (2, 2));
    scratch.remove();
}

#[test]
fn blocks_that_share_a_line_and_hold_most_of_a_text_stay_in_the_part_to_train_on() {
    let scratch = Scratch::new("hold-largest");
    // Every second block has the line that joins it with the others.
    let text: String = (0..80)
        .map(|index| match index % 8 {
            0 => "yes, said the old man\n".to_owned(),
            _ => format!("line {index}\n"),
        })
        .collect();
    let format = DatasetFormat::Text;
    for seed in 0..12 {
        let name = format!("talk_{seed}");
        let hold_out = HoldOut {
            seed,
            per_mille: 100,
        };
        let report = try_add(&scratch, &name, format, &text, hold_out, &limits()).unwrap();
        let made = parts(&report);
        assert_eq!((made.train.units, made.validation.units), (10, 1));
        assert_eq!((made.train.entries, made.validation.entries), (76, 4));
        assert!(!read(&scratch, &format!("{name}/validation.txt")).contains("yes"));
    }
    scratch.remove();
}

/// `count` stories of three lines with `gap` between them; after each comes `divider` on a line
/// of its own, without a blank line around it, as collections of texts mark their ends.
fn stories(count: usize, gap: &str, divider: &str) -> String {
    (0..count)
        .map(|index| {
            format!(
                "story {index} begins\n{gap}story {index} goes on\n{gap}story {index} ends\n\
                 {divider}\n"
            )
        })
        .collect()
}

/// The lines of a part that are not blank.
fn lines_of(text: &str) -> Vec<&str> {
    text.lines().filter(|line| !line.is_empty()).collect()
}

#[test]
fn a_line_that_only_divides_does_not_tie_a_text_together() {
    let scratch = Scratch::new("hold-divided");
    let dividers = ["<|endoftext|>", "***", "---", "* * *"];
    for (number, divider) in dividers.into_iter().enumerate() {
        // Without blank lines every block of lines holds the divider, with them every paragraph
        // that ends a story or begins one. The units are the stories in the first case; in the
        // second the first paragraph, the middle ones, and each end with the next beginning.
        for (shape, gap, unit, units) in [
            ("blocks", "", SplitUnit::Lines(4), (90, 10)),
            ("paragraphs", "\n", SplitUnit::Paragraphs, (181, 20)),
        ] {
            let name = format!("{shape}_{number}");
            let text = stories(100, gap, divider);
            let report = add(&scratch, &name, DatasetFormat::Text, &text);
            let made = parts(&report);
            assert_eq!(made.unit, unit, "{name}");
            assert_eq!((made.train.units, made.validation.units), units, "{name}");
            assert_eq!(made.train.entries + made.validation.entries, 400, "{name}");
            let train = read(&scratch, &format!("{name}/train.txt"));
            let held = read(&scratch, &format!("{name}/validation.txt"));
            let (train, held) = (lines_of(&train), lines_of(&held));
            // Beginnings, middles and ends are held back, not only what stands apart from the
            // dividers, and no line with content is in both parts.
            for place in ["begins", "goes on", "ends"] {
                let found = held.iter().any(|line| line.ends_with(place));
                assert!(found, "{name}: nothing that {place}: {held:?}");
            }
            let both: Vec<&&str> = held.iter().filter(|line| train.contains(line)).collect();
            assert!(
                both.iter().all(|line| **line == divider),
                "{name}: {both:?}"
            );
        }
    }
    scratch.remove();
}

/// The dividers of a text do not change what is held back of it.
#[test]
fn a_text_is_divided_the_same_way_with_and_without_its_dividers() {
    let scratch = Scratch::new("hold-with-and-without");
    let text = |divider: &str| -> String {
        (0..40)
            .map(|index| format!("first of {index}\nsecond of {index}\n{divider}\n"))
            .collect()
    };
    add(&scratch, "plain", DatasetFormat::Text, &text(""));
    let marked = text("<|endoftext|>\n");
    let report = add(&scratch, "marked", DatasetFormat::Text, &marked);
    let made = parts(&report);
    assert_eq!((made.train.units, made.validation.units), (36, 4));
    for part in ["train.txt", "validation.txt"] {
        let content = |name: &str| -> Vec<String> {
            let text = read(&scratch, &format!("{name}/{part}"));
            let lines = text.lines().filter(|line| line.contains(" of "));
            lines.map(str::to_owned).collect()
        };
        assert_eq!(content("marked"), content("plain"), "{part}");
    }
    scratch.remove();
}

/// Dividers in paragraphs of their own never tied anything together: such a text is divided as
/// it always was.
#[test]
fn a_paragraph_that_only_divides_is_a_piece_like_any_other() {
    let scratch = Scratch::new("hold-divider-paragraphs");
    let text: String = (0..20)
        .map(|index| format!("first of {index}\nsecond of {index}\n\n***\n\n"))
        .collect();
    let report = add(&scratch, "scenes", DatasetFormat::Text, &text);
    let made = parts(&report);
    assert_eq!(made.unit, SplitUnit::Paragraphs);
    // Twenty paragraphs and, all of them alike, the dividers.
    assert_eq!((made.train.units, made.validation.units), (19, 2));
    assert_eq!(made.train.entries + made.validation.entries, 60);
    let train = read(&scratch, "scenes/train.txt");
    let held = read(&scratch, "scenes/validation.txt");
    assert_ne!(train.contains("***"), held.contains("***"));
    scratch.remove();
}

/// Lines that are nothing but marks are all there is in a drawing: it is divided all the same.
#[test]
fn a_text_without_a_letter_or_a_digit_is_divided_too() {
    let scratch = Scratch::new("hold-marks");
    // Mazes of four rows; the first row tells them apart.
    let text: String = (0..64_u32)
        .map(|index| {
            let row: String = (0..6)
                .map(|bit| if (index >> bit) & 1 == 1 { '#' } else { '.' })
                .collect();
            format!("{row}\n######\n#....#\n######\n")
        })
        .collect();
    let report = add(&scratch, "mazes", DatasetFormat::Text, &text);
    let made = parts(&report);
    assert_eq!(made.unit, SplitUnit::Lines(4));
    assert_eq!((made.train.units, made.validation.units), (58, 6));
    scratch.remove();
}

#[test]
fn a_file_with_more_entries_than_the_profile_can_decide_about_is_taken_in_whole() {
    let scratch = Scratch::new("hold-many");
    let mut small = limits();
    small.project.worker.memory_mib = 1;
    let most = small.max_split_entries();
    assert!(most < 3_000, "{most}");
    let text = numbered_lines(3_000);
    let (format, hold_out) = (DatasetFormat::Text, HoldOut::default());
    let report = try_add(&scratch, "long", format, &text, hold_out, &small).unwrap();
    let entries = 3_000;
    assert_eq!(report.held_out, HeldOut::TooMany { entries, most });
    assert_eq!(splits(&report), [TRAIN_SPLIT]);
    assert_eq!(read(&scratch, "long/train.txt"), text);

    // A dataset that is there already is not copied for nothing.
    let source = scratch.dataset("long");
    let before = scratch.project_tree();
    let error = hold_out_part(&source, TRAIN_SPLIT, "parts", &hold_out, &small, &mut go);
    let refused = DataError::TooManyEntries {
        file: "data/long/train.txt".to_owned(),
        limit: most,
    };
    assert_eq!(error, Err(refused));
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn a_cancel_in_every_reading_leaves_nothing_behind() {
    let scratch = Scratch::new("hold-cancel");
    let source = scratch.source("lines.txt", numbered_lines(400).as_bytes());
    let request = request(&scratch, &source, "lines", DatasetFormat::Text);
    for stage in [Stage::Describing, Stage::Grouping, Stage::Writing] {
        let mut stages = Vec::new();
        let mut cancel = |progress: Progress| {
            stages.push(progress.stage);
            if progress.stage == stage && progress.done_bytes > 0 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let hold_out = HoldOut::default();
        let result = import_in_parts(&request, &hold_out, &limits(), &mut cancel);
        assert_eq!(result, Err(DataError::Cancelled), "{stage:?}");
        assert_eq!(stages.last(), Some(&stage));
        // The data folder, which the import made, is gone too.
        assert!(scratch.project_tree().is_empty(), "{stage:?}");
    }
    // The name is free, and the next attempt succeeds.
    import_in_parts(&request, &HoldOut::default(), &limits(), &mut go).unwrap();
    scratch.remove();
}

#[test]
fn a_file_that_changes_between_two_readings_is_not_taken_in() {
    let scratch = Scratch::new("hold-changed");
    let first = numbered_lines(400);
    // Of another length, and of the same length.
    for other in [numbered_lines(401), first.replace("line 7\n", "LINE 7\n")] {
        for stage in [Stage::Describing, Stage::Grouping] {
            let source = scratch.source("lines.txt", first.as_bytes());
            let request = request(&scratch, &source, "lines", DatasetFormat::Text);
            let mut change = |progress: Progress| {
                if progress.stage == stage && progress.done_bytes == progress.total_bytes {
                    fs::write(&source, &other).unwrap();
                }
                ControlFlow::Continue(())
            };
            let hold_out = HoldOut::default();
            let error = import_in_parts(&request, &hold_out, &limits(), &mut change).unwrap_err();
            assert_eq!(error.code(), "EL-DATA-039", "{stage:?}: {error:?}");
            // The message names the file, not the folders above it.
            assert!(!error.to_string().contains("outside"), "{error}");
            assert!(scratch.project_tree().is_empty(), "{stage:?}");
        }
    }
    scratch.remove();
}

#[test]
fn a_share_out_of_range_a_taken_name_and_a_broken_file_are_refused_before_anything_is_written() {
    let scratch = Scratch::new("hold-refused");
    let text = numbered_lines(40);
    let format = DatasetFormat::Text;
    for per_mille in [0, 1_000] {
        let hold_out = HoldOut { seed: 0, per_mille };
        let error = try_add(&scratch, "lines", format, &text, hold_out, &limits()).unwrap_err();
        assert!(matches!(error, DataError::InvalidRequest { .. }));
    }
    let hold_out = HoldOut::default();
    let broken = format!("{text}{{");
    let json = DatasetFormat::JsonLines;
    let error = try_add(&scratch, "lines", json, &broken, hold_out, &limits()).unwrap_err();
    assert!(matches!(error, DataError::Entry { line: 1, .. }));
    assert!(scratch.project_tree().is_empty());

    add(&scratch, "lines", format, &text);
    let before = read(&scratch, "lines/train.txt");
    let error = try_add(&scratch, "lines", format, "x\n", hold_out, &limits()).unwrap_err();
    assert!(matches!(error, DataError::Exists { .. }), "{error:?}");
    assert_eq!(read(&scratch, "lines/train.txt"), before);
    scratch.remove();
}

#[test]
fn a_part_of_a_dataset_is_held_back_in_a_new_one_and_the_old_one_stays() {
    let scratch = Scratch::new("hold-existing");
    let text = pairs(40);
    scratch.import("taste", DatasetFormat::JsonLines, text.as_bytes());
    let old = read(&scratch, "taste.json");
    let hold_out = HoldOut::default();
    let source = scratch.dataset("taste");
    let report = hold_out_part(
        &source,
        TRAIN_SPLIT,
        "taste_parts",
        &hold_out,
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(report.manifest_file, "data/taste_parts.json");
    assert_eq!(splits(&report), [TRAIN_SPLIT, VALIDATION_SPLIT]);
    let made = parts(&report);
    assert_eq!((made.train.entries, made.validation.entries), (36, 4));
    assert_eq!(read(&scratch, "taste.json"), old);
    assert_eq!(read(&scratch, "taste/train.jsonl"), text);
    // The file itself, taken in with the same seed, gives the same parts.
    add(&scratch, "again", DatasetFormat::JsonLines, &text);
    for part in ["train.jsonl", "validation.jsonl"] {
        let again = read(&scratch, &format!("again/{part}"));
        assert_eq!(read(&scratch, &format!("taste_parts/{part}")), again);
    }
    scratch.remove();
}

#[test]
fn a_dataset_too_small_to_divide_gets_no_second_one() {
    let scratch = Scratch::new("hold-existing-few");
    scratch.import("short", DatasetFormat::Text, b"one\ntwo\n");
    let before = scratch.project_tree();
    let source = scratch.dataset("short");
    let hold_out = HoldOut::default();
    let result = hold_out_part(&source, TRAIN_SPLIT, "parts", &hold_out, &limits(), &mut go);
    let refused = DataError::TooFewUnits {
        file: "data/short/train.txt".to_owned(),
        units: 1,
    };
    assert_eq!(result, Err(refused));
    assert_eq!(scratch.project_tree(), before);
    let listed = list_datasets(&scratch.project, &limits()).unwrap();
    assert_eq!(listed.datasets.len(), 1);
    scratch.remove();
}
