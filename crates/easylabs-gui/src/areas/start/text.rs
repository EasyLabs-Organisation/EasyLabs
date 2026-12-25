//! How the area Start writes text: text from outside EasyLabs so that nothing in it can hide
//! or reorder what a person reads, and the small part of Markdown lesson texts use.

use crate::STRONG_FAMILY;
use easylabs_egui_kit::theme;
use egui::text::LayoutJob;
use egui::{Align, FontFamily, FontSelection, Label, RichText, TextStyle, Ui};

/// How far slanted letters reach into what follows them, in parts of their size.
const LEAN: f32 = 0.15;

/// Whether `character` changes what a reader sees without showing itself: a control
/// character, a mark that changes the direction of writing, or a character without width.
/// The one list of EasyLabs ([`easylabs_ir::is_hidden`]).
fn is_hidden(character: char) -> bool {
    easylabs_ir::is_hidden(character)
}

/// `text`, which comes from outside EasyLabs, with every hidden character written out as
/// `[U+XXXX]`. Line breaks and tabs stay as they are.
pub fn visible(text: &str) -> String {
    write_out(text, |character| {
        is_hidden(character) && character != '\n' && character != '\t'
    })
}

/// Like [`visible`], for text that must stay on one line, such as a name or a path: line
/// breaks and tabs are written out too.
pub fn visible_line(text: &str) -> String {
    write_out(text, is_hidden)
}

fn write_out(text: &str, hidden: impl Fn(char) -> bool) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        if hidden(character) {
            shown.push_str(&format!("[U+{:04X}]", u32::from(character)));
        } else {
            shown.push(character);
        }
    }
    shown
}

/// One piece of a line of lesson text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece<'a> {
    Plain(&'a str),
    Strong(&'a str),
    Emphasis(&'a str),
    Code(&'a str),
}

/// Splits a line into its pieces: `` `code` ``, `**strong**`, `*emphasis*`. A mark without
/// its closing partner stays as it is.
fn pieces(line: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let next = [("`", 1_usize), ("**", 2), ("*", 3)]
            .iter()
            .filter_map(|(mark, kind)| rest.find(mark).map(|at| (at, *mark, *kind)))
            .min_by_key(|(at, mark, _)| (*at, std::cmp::Reverse(mark.len())));
        let Some((at, mark, kind)) = next else {
            found.push(Piece::Plain(rest));
            break;
        };
        let inner_start = at + mark.len();
        let Some(length) = rest[inner_start..].find(mark) else {
            found.push(Piece::Plain(rest));
            break;
        };
        if at > 0 {
            found.push(Piece::Plain(&rest[..at]));
        }
        let inner = &rest[inner_start..inner_start + length];
        found.push(match kind {
            1 => Piece::Code(inner),
            2 => Piece::Strong(inner),
            _ => Piece::Emphasis(inner),
        });
        rest = &rest[inner_start + length + mark.len()..];
    }
    found
}

/// `line` without its marks of strong, emphasis and code, for places that show plain text
/// only, such as the label of a check box.
pub fn plain(line: &str) -> String {
    pieces(line)
        .into_iter()
        .map(|piece| match piece {
            Piece::Plain(text)
            | Piece::Strong(text)
            | Piece::Emphasis(text)
            | Piece::Code(text) => text,
        })
        .collect()
}

/// One block of lesson text: a paragraph or an item of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Block {
    Paragraph(String),
    Item { mark: String, text: String },
}

/// The blocks of `text`: paragraphs are separated by an empty line; a line that starts with
/// `- ` or a number and `. ` is an item of a list.
fn blocks(text: &str) -> Vec<Block> {
    let mut found = Vec::new();
    for paragraph in text.split("\n\n") {
        let mut plain = Vec::new();
        for line in paragraph.lines() {
            let trimmed = line.trim_start();
            let numbered = trimmed.split_once(". ").filter(|(number, _)| {
                !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
            });
            let item = if let Some(rest) = trimmed.strip_prefix("- ") {
                Some(("-".to_owned(), rest))
            } else {
                numbered.map(|(number, rest)| (format!("{number}."), rest))
            };
            match item {
                Some((mark, rest)) => {
                    if !plain.is_empty() {
                        found.push(Block::Paragraph(plain.join(" ")));
                        plain.clear();
                    }
                    found.push(Block::Item {
                        mark,
                        text: rest.to_owned(),
                    });
                }
                None if trimmed.is_empty() => {}
                None => {
                    // A line that follows an item and is indented continues it.
                    if line.starts_with(' ')
                        && plain.is_empty()
                        && let Some(Block::Item { text, .. }) = found.last_mut()
                    {
                        text.push(' ');
                        text.push_str(trimmed);
                        continue;
                    }
                    plain.push(trimmed);
                }
            }
        }
        if !plain.is_empty() {
            found.push(Block::Paragraph(plain.join(" ")));
        }
    }
    found
}

/// Draws `text` as lesson text: paragraphs, lists, strong, emphasis and code. With
/// `untrusted`, hidden characters are written out first.
pub fn lesson_text(ui: &mut Ui, text: &str, untrusted: bool) {
    let text = if untrusted {
        visible(text)
    } else {
        text.to_owned()
    };
    let gap = theme(ui).metrics().gap_s;
    for (index, block) in blocks(&text).into_iter().enumerate() {
        if index > 0 {
            ui.add_space(gap);
        }
        match block {
            Block::Paragraph(line) => {
                ui.add(Label::new(layout(ui, &line)).wrap());
            }
            Block::Item { mark, text } => {
                ui.horizontal_top(|ui| {
                    ui.add(Label::new(format!("{mark} ")).selectable(false));
                    ui.add(Label::new(layout(ui, &text)).wrap());
                });
            }
        }
    }
}

/// `text` in the letters that stand out in running text: the name of a button or an area, a
/// term, a short heading. The colour of strong text alone is that of all text.
pub fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .strong()
        .family(FontFamily::Name(STRONG_FAMILY.into()))
}

/// The pieces of `line` as one text with their looks.
fn layout(ui: &Ui, line: &str) -> LayoutJob {
    let style = ui.style();
    let lean = LEAN * TextStyle::Body.resolve(style).size;
    let mut job = LayoutJob::default();
    let mut after_slanted = false;
    for piece in pieces(line) {
        let slanted = matches!(piece, Piece::Emphasis(_));
        let rich = match piece {
            Piece::Plain(text) => RichText::new(text),
            Piece::Strong(text) => strong(text),
            Piece::Emphasis(text) => RichText::new(text).italics(),
            Piece::Code(text) => RichText::new(text).text_style(TextStyle::Monospace),
        };
        rich.append_to(&mut job, style, FontSelection::Default, Align::Center);
        // Else the last slanted letter lies over the space after it.
        if after_slanted && let Some(section) = job.sections.last_mut() {
            section.leading_space = lean;
        }
        after_slanted = slanted;
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_are_written_out() {
        assert_eq!(visible("a\u{202e}b"), "a[U+202E]b");
        assert_eq!(visible("a\u{200b}b\u{feff}"), "a[U+200B]b[U+FEFF]");
        assert_eq!(visible("bell\u{7}"), "bell[U+0007]");
        assert_eq!(visible("two\nlines\tand tab"), "two\nlines\tand tab");
        assert_eq!(visible_line("two\nlines"), "two[U+000A]lines");
        assert_eq!(visible("Überanpassung"), "Überanpassung");
    }

    #[test]
    fn a_line_splits_into_its_pieces() {
        assert_eq!(
            pieces("Open **Start**, then `easylabs new` and *look*."),
            vec![
                Piece::Plain("Open "),
                Piece::Strong("Start"),
                Piece::Plain(", then "),
                Piece::Code("easylabs new"),
                Piece::Plain(" and "),
                Piece::Emphasis("look"),
                Piece::Plain("."),
            ]
        );
        assert_eq!(pieces("2 * 3 = 6"), vec![Piece::Plain("2 * 3 = 6")]);
        assert_eq!(pieces("`a*b`"), vec![Piece::Code("a*b")]);
    }

    #[test]
    fn names_stand_out_and_slanted_letters_keep_their_distance() {
        let mut job = LayoutJob::default();
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            job = layout(ui, "Open **Start** and *look* now.");
        });
        // Nothing is painted.
        output.textures_delta.clear();
        let strong = FontFamily::Name(STRONG_FAMILY.into());
        let looks: Vec<(&str, bool, bool)> = job
            .sections
            .iter()
            .map(|section| {
                (
                    &job.text[section.byte_range.start.0..section.byte_range.end.0],
                    section.format.font_id.family == strong,
                    section.leading_space > 0.0,
                )
            })
            .collect();
        assert_eq!(
            looks,
            [
                ("Open ", false, false),
                ("Start", true, false),
                (" and ", false, false),
                ("look", false, false),
                (" now.", false, true),
            ]
        );
    }

    #[test]
    fn paragraphs_and_lists_become_blocks() {
        let text = "First line\nsame paragraph.\n\n- one\n- two\n  goes on\n\n1. first\n2. second";
        assert_eq!(
            blocks(text),
            vec![
                Block::Paragraph("First line same paragraph.".to_owned()),
                Block::Item {
                    mark: "-".to_owned(),
                    text: "one".to_owned()
                },
                Block::Item {
                    mark: "-".to_owned(),
                    text: "two goes on".to_owned()
                },
                Block::Item {
                    mark: "1.".to_owned(),
                    text: "first".to_owned()
                },
                Block::Item {
                    mark: "2.".to_owned(),
                    text: "second".to_owned()
                },
            ]
        );
    }
}
