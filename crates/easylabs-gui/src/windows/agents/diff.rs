//! The difference a proposal makes, as it is read: the lines that change with a few lines
//! around them, how many lines in between stay the same, and in pages, so that a large file
//! never fills the window at once.

use super::foreign;
use easylabs_workbench::{SourceChange, SourceLine};
use std::collections::BTreeSet;

/// How many lines that stay the same are shown before and after a change.
const AROUND: usize = 3;

/// How many pieces one page holds.
const PAGE: usize = 200;

/// The most characters of one line that are shown.
const MAX_LINE_CHARS: usize = 2_000;

/// A piece of the difference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Piece {
    /// A line with its mark (`-` goes, `+` comes, a space stays), as it is shown. The end of
    /// a very long one is shown only once the person asks for it.
    Line {
        /// The mark and the text.
        text: String,
        /// The end that is left out at first, as it is shown.
        rest: String,
        /// How many characters of the file that end has.
        cut: usize,
    },
    /// So many lines that stay the same are not shown.
    Same(usize),
}

/// The difference of one proposal, ready to be drawn.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Difference {
    pieces: Vec<Piece>,
    pages: usize,
    /// The places of the long lines that are shown in full.
    whole: BTreeSet<usize>,
    /// How many lines go.
    pub(super) removed: usize,
    /// How many lines come.
    pub(super) added: usize,
}

impl Difference {
    /// The difference of `lines`, with its first page open.
    pub(super) fn new(lines: &[SourceLine]) -> Self {
        let of = |change: SourceChange| lines.iter().filter(|line| line.change == change).count();
        Self {
            pieces: pieces(lines),
            pages: 1,
            whole: BTreeSet::new(),
            removed: of(SourceChange::Removed),
            added: of(SourceChange::Added),
        }
    }

    /// The pieces of the open pages, page by page, each page with the place of its first.
    pub(super) fn open(&self) -> impl Iterator<Item = (usize, &[Piece])> {
        let pages = self.pieces.chunks(PAGE).take(self.pages).enumerate();
        pages.map(|(page, pieces)| (page * PAGE, pieces))
    }

    /// How many lines of the file the pages that are not open yet stand for.
    pub(super) fn left(&self) -> usize {
        self.pieces
            .iter()
            .skip(self.pages * PAGE)
            .map(|piece| match piece {
                Piece::Line { .. } => 1,
                Piece::Same(lines) => *lines,
            })
            .sum()
    }

    /// How many lines of the open pages are not shown to their end.
    pub(super) fn cut_short(&self) -> usize {
        let open = self.pieces.iter().take(self.pages * PAGE).enumerate();
        open.filter(|(at, piece)| {
            matches!(piece, Piece::Line { cut: 1.., .. }) && !self.is_whole(*at)
        })
        .count()
    }

    /// Whether the person has been shown every change to its end.
    pub(super) fn all_shown(&self) -> bool {
        self.left() == 0 && self.cut_short() == 0
    }

    /// Whether the long line at the place `at` is shown in full.
    pub(super) fn is_whole(&self, at: usize) -> bool {
        self.whole.contains(&at)
    }

    /// Shows the long line at the place `at` in full.
    pub(super) fn show_whole(&mut self, at: usize) {
        self.whole.insert(at);
    }

    /// Whether `other` shows the same, however much of it is open.
    pub(super) fn is_of(&self, other: &Self) -> bool {
        self.pieces == other.pieces
    }

    /// Opens one more page.
    pub(super) fn open_more(&mut self) {
        self.pages += 1;
    }
}

/// `lines` without the long stretches that stay the same.
fn pieces(lines: &[SourceLine]) -> Vec<Piece> {
    let mut shown = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        if line.change != SourceChange::Same {
            let end = (at + AROUND + 1).min(lines.len());
            shown[at.saturating_sub(AROUND)..end].fill(true);
        }
    }
    let mut pieces = Vec::new();
    let mut same = 0;
    for (line, shown) in lines.iter().zip(shown) {
        if !shown {
            same += 1;
            continue;
        }
        if same > 0 {
            pieces.push(Piece::Same(same));
            same = 0;
        }
        let mark = match line.change {
            SourceChange::Same => ' ',
            SourceChange::Removed => '-',
            SourceChange::Added => '+',
        };
        let line = line.text.replace('\t', "    ");
        let (text, cut) = foreign::cut(&line, MAX_LINE_CHARS);
        let rest: String = line.chars().skip(MAX_LINE_CHARS).collect();
        pieces.push(Piece::Line {
            text: format!("{mark} {text}"),
            rest: foreign::cut(&rest, cut).0,
            cut,
        });
    }
    if same > 0 {
        pieces.push(Piece::Same(same));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(change: SourceChange, text: &str) -> SourceLine {
        SourceLine {
            change,
            before: None,
            after: None,
            text: text.to_owned(),
        }
    }

    fn shown(text: &str) -> Piece {
        Piece::Line {
            text: text.to_owned(),
            rest: String::new(),
            cut: 0,
        }
    }

    #[test]
    fn long_stretches_that_stay_are_counted_and_a_change_keeps_lines_around_it() {
        let mut lines = vec![line(SourceChange::Same, "x"); 10];
        lines.push(line(SourceChange::Removed, "old"));
        lines.push(line(SourceChange::Added, "new"));
        lines.push(line(SourceChange::Same, "y"));
        let difference = Difference::new(&lines);
        assert_eq!((difference.removed, difference.added), (1, 1));
        assert_eq!(
            difference.pieces,
            [
                Piece::Same(7),
                shown("  x"),
                shown("  x"),
                shown("  x"),
                shown("- old"),
                shown("+ new"),
                shown("  y"),
            ]
        );
        assert_eq!(difference.left(), 0);
    }

    #[test]
    fn nothing_is_shown_of_a_file_that_stays_as_it_is() {
        let lines = vec![line(SourceChange::Same, "x"); 4];
        assert_eq!(Difference::new(&lines).pieces, [Piece::Same(4)]);
        assert!(Difference::new(&[]).pieces.is_empty());
    }

    #[test]
    fn a_large_difference_opens_page_by_page_until_all_of_it_is_shown() {
        let lines = vec![line(SourceChange::Added, "x"); 2 * PAGE + 1];
        let mut difference = Difference::new(&lines);
        let open = |difference: &Difference| -> usize {
            difference.open().map(|(_, pieces)| pieces.len()).sum()
        };
        assert_eq!(open(&difference), PAGE);
        assert_eq!(difference.left(), PAGE + 1);
        assert!(!difference.all_shown());
        difference.open_more();
        difference.open_more();
        assert_eq!(difference.left(), 0);
        assert_eq!(open(&difference), 2 * PAGE + 1);
        assert!(difference.all_shown());
    }

    #[test]
    fn a_stretch_that_stays_counts_with_all_its_lines_while_it_is_not_shown() {
        let mut lines = vec![line(SourceChange::Added, "x"); PAGE];
        lines.extend(vec![line(SourceChange::Same, "y"); 50]);
        lines.push(line(SourceChange::Added, "z"));
        let mut difference = Difference::new(&lines);
        assert_eq!(difference.left(), 51);
        difference.open_more();
        assert_eq!(difference.left(), 0);
    }

    #[test]
    fn a_long_line_is_shown_to_its_end_once_it_is_asked_for() {
        let long = format!("{}\u{202E}end", "a".repeat(MAX_LINE_CHARS));
        let lines = [
            line(SourceChange::Same, "x"),
            line(SourceChange::Added, &long),
        ];
        let mut difference = Difference::new(&lines);
        assert_eq!((difference.left(), difference.cut_short()), (0, 1));
        assert!(!difference.all_shown());
        let Piece::Line { rest, cut, .. } = &difference.pieces[1] else {
            panic!("a line");
        };
        assert_eq!((rest.as_str(), *cut), ("[U+202E]end", 4));
        difference.show_whole(1);
        assert!(difference.is_whole(1) && difference.all_shown());
    }

    #[test]
    fn a_line_shows_hidden_characters_and_says_how_much_of_it_is_missing() {
        let long = "a".repeat(MAX_LINE_CHARS + 7);
        let lines = [
            line(SourceChange::Added, "a\u{202E}b\tc"),
            line(SourceChange::Added, &long),
        ];
        let pieces = Difference::new(&lines).pieces;
        assert_eq!(pieces[0], shown("+ a[U+202E]b    c"));
        assert!(matches!(&pieces[1], Piece::Line { cut: 7, .. }));
    }
}
