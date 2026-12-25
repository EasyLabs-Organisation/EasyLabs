//! Every public function of the core that takes a number or a duration, at 0, 1 and the
//! largest value: none panics, and each keeps its promise there. (Reading the messages of
//! a job with every timeout is a scenario with a worker, in `fake_worker`; the preview of
//! a dataset is tried through the gateway, in `easylabs-live`.)

mod common;

use common::Scratch;
use easylabs_core::{
    clean_text, deadline_after,
    protocol::{LineRead, read_line_bounded},
    scan_log,
};
use std::{
    fs,
    io::Cursor,
    time::{Duration, Instant},
};

const SIZES: [usize; 6] = [0, 1, 2, 3, 4, usize::MAX];

#[test]
fn a_cleaned_text_fits_every_limit() {
    let texts = [
        "",
        "a",
        "ä",
        "€uro",
        "\u{1f600}",
        "\u{202e}gnp.exe",
        "line\nnext\ttab",
        "\u{7}\u{1b}[31m",
    ];
    for max in SIZES {
        for text in texts {
            for keep_lines in [false, true] {
                let cleaned = clean_text(text, keep_lines, max);
                assert!(cleaned.len() <= max, "{text:?} at {max}: {cleaned:?}");
                if max == usize::MAX {
                    assert_eq!(cleaned.chars().count(), text.chars().count(), "{text:?}");
                }
            }
        }
    }
}

#[test]
fn a_line_is_read_at_every_limit() {
    for max in SIZES {
        for input in [&b""[..], b"\n", b"a\n", b"abc", b"abcdef\nnext"] {
            let mut reader = Cursor::new(input);
            let found = read_line_bounded(&mut reader, max).unwrap();
            let first = input
                .split(|byte| *byte == b'\n')
                .next()
                .unwrap_or_default();
            match found {
                LineRead::Line(line) => {
                    assert!(line.len() <= max);
                    assert_eq!(line, first);
                }
                LineRead::TooLong => assert!(first.len() > max, "{input:?} at {max}"),
                LineRead::End { partial } => {
                    assert!(!input.contains(&b'\n'));
                    assert_eq!(partial, !input.is_empty());
                }
            }
        }
    }
}

#[test]
fn every_wait_has_an_end_and_none_panics() {
    for wait in [
        Duration::ZERO,
        Duration::from_nanos(1),
        Duration::from_secs(1),
        Duration::from_secs(u64::MAX),
        Duration::MAX,
    ] {
        let before = Instant::now();
        let deadline = deadline_after(wait);
        assert!(deadline >= before);
        assert!(deadline <= Instant::now() + Duration::from_secs(31 * 24 * 60 * 60));
    }
}

#[test]
fn a_log_is_read_with_every_plan_and_every_limit() {
    let scratch = Scratch::new("edges-log");
    let empty = scratch.path("empty.jsonl");
    fs::write(&empty, b"").unwrap();
    let junk = scratch.path("junk.jsonl");
    fs::write(&junk, b"{\"no\": \"event\"}\n").unwrap();
    for planned in [None, Some(0), Some(1), Some(u64::MAX)] {
        for max_bytes in [0, 1, u64::MAX] {
            let mut seen = 0;
            // An empty log holds nothing to break a limit or a plan.
            let read = scan_log(&empty, "run", planned, max_bytes, &mut |_| seen += 1);
            assert!(read.is_ok(), "{planned:?} {max_bytes}: {read:?}");
            // A line that is no event is refused, whatever the limits.
            let read = scan_log(&junk, "run", planned, max_bytes, &mut |_| seen += 1);
            assert!(read.is_err(), "{planned:?} {max_bytes}");
            assert_eq!(seen, 0);
        }
    }
}
