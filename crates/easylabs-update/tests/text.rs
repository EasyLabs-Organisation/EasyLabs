//! Text of an answer is freed of what a reader cannot see and shortened, before it is shown
//! anywhere.

use easylabs_update::{Cleaned, clean_block, clean_line};

/// Every character that must never reach the screen.
const HIDDEN: [char; 24] = [
    '\u{0000}',
    '\u{0007}',
    '\u{001B}',
    '\u{007F}',
    '\u{0085}',
    '\u{009B}',
    '\u{061C}',
    '\u{200B}',
    '\u{200D}',
    '\u{200E}',
    '\u{200F}',
    '\u{202A}',
    '\u{202D}',
    '\u{202E}',
    '\u{2060}',
    '\u{2066}',
    '\u{2067}',
    '\u{2069}',
    '\u{FEFF}',
    '\u{00AD}',
    '\u{E0041}',
    '\u{FE0F}',
    '\u{FFFC}',
    '\u{2028}',
];

fn line(text: &str, max: usize) -> String {
    clean_line(text, max).text
}

#[test]
fn hidden_characters_are_removed_from_a_line() {
    for hidden in HIDDEN {
        let text = format!("Version{hidden} 2.0");
        let cleaned = line(&text, 100);
        assert!(
            !cleaned.contains(hidden),
            "U+{:04X} survived",
            u32::from(hidden)
        );
        assert_eq!(cleaned, "Version 2.0", "U+{:04X}", u32::from(hidden));
    }
}

#[test]
fn a_text_cannot_run_backwards() {
    // "invoice<RLO>fdp.exe" looks like "invoiceexe.pdf" where the override is drawn.
    let cleaned = line("invoice\u{202E}fdp.exe", 100);
    assert_eq!(cleaned, "invoicefdp.exe");
    let isolated = line("a\u{2067}b\u{2069}c\u{2066}d", 100);
    assert_eq!(isolated, "abcd");
}

#[test]
fn a_line_is_one_line_without_runs_of_space() {
    assert_eq!(
        line("  First\r\nsecond\tthird \n\n fourth  ", 100),
        "First second third fourth"
    );
    assert_eq!(line("a\u{2028}b\u{2029}c", 100), "a b c");
    assert_eq!(line("\u{202E}\u{200B}", 100), "");
    assert_eq!(line("", 100), "");
}

#[test]
fn a_long_line_is_cut_with_an_ellipsis() {
    let cleaned = clean_line(&"x".repeat(500), 120);
    assert!(cleaned.cut);
    assert_eq!(cleaned.text.chars().count(), 120);
    assert!(cleaned.text.ends_with('…'));
    let exact = clean_line(&"y".repeat(120), 120);
    assert_eq!(
        exact,
        Cleaned {
            text: "y".repeat(120),
            cut: false
        }
    );
    // Characters, not bytes: umlauts are never split.
    let umlauts = clean_line(&"ä".repeat(300), 10);
    assert_eq!(umlauts.text, format!("{}…", "ä".repeat(9)));
}

#[test]
fn a_block_keeps_its_lines_but_nothing_hidden() {
    let cleaned = clean_block(
        "## Changes\r\n\r\n- Faster\u{202E} training\r- New\tlesson\u{2028}- Fix   \n\n\n\n\nEnd\u{0007}",
        1000,
        40,
    );
    assert_eq!(
        cleaned.text,
        "## Changes\n\n- Faster training\n- New lesson\n- Fix\n\nEnd"
    );
    assert!(!cleaned.cut);
    for hidden in HIDDEN {
        let text = format!("a{hidden}b\nc");
        let cleaned = clean_block(&text, 100, 10).text;
        assert!(!cleaned.contains(hidden), "U+{:04X}", u32::from(hidden));
    }
}

#[test]
fn markup_stays_plain_text() {
    let text = "<script>alert(1)</script> [click](https://elsewhere.example) **bold**";
    assert_eq!(clean_block(text, 1000, 10).text, text);
    assert_eq!(line(text, 1000), text);
}

#[test]
fn a_block_is_bounded_in_lines_and_characters() {
    let many: String = (0..100).map(|index| format!("line {index}\n")).collect();
    let cleaned = clean_block(&many, 10_000, 40);
    assert!(cleaned.cut);
    assert_eq!(cleaned.text.lines().count(), 40);
    assert!(cleaned.text.starts_with("line 0\n"));
    assert!(cleaned.text.ends_with("line 39…"), "{:?}", cleaned.text);

    let long = "word ".repeat(2000);
    let cleaned = clean_block(&long, 3000, 40);
    assert!(cleaned.cut);
    assert!(cleaned.text.chars().count() <= 3000);
    assert!(cleaned.text.ends_with('…'));

    let blank = clean_block("\n\n\n  \n", 100, 10);
    assert_eq!(blank.text, "");
    assert!(!blank.cut);
}
