//! Text of an agent, or of a file that came with a project. Anybody can have written it, and
//! it may try to look like something EasyLabs says. So it always stands in a frame of its
//! own under a line that says whose words it is, is one paragraph, shows every hidden
//! character, and ends after a bounded length.

use crate::areas::library::shown::visible;
use easylabs_egui_kit::{a11y, theme};
use easylabs_theme::Role;
use egui::accesskit::Role as A11yRole;
use egui::{Frame, Label, RichText, Ui};

/// The first `most` characters of `text` as they are shown, and how many are left out.
pub(super) fn cut(text: &str, most: usize) -> (String, usize) {
    match text.char_indices().nth(most) {
        None => (visible(text, false), 0),
        Some((end, _)) => (visible(&text[..end], false), text[end..].chars().count()),
    }
}

/// `text`, at most `most` characters of it, with "…" where it was cut.
pub(super) fn short(text: &str, most: usize) -> String {
    let (shown, left) = cut(text, most);
    if left > 0 {
        format!("{shown}…")
    } else {
        shown
    }
}

/// Draws `text` in the frame for words that are not those of EasyLabs, under `whose`, which
/// says whose they are. The frame carries `whose` as its name for assistive technology too.
pub(super) fn quote(ui: &mut Ui, whose: &str, text: &str) {
    ui.add(Label::new(RichText::new(whose).weak()).wrap());
    let kit = theme(ui);
    a11y::named_scope(ui, A11yRole::Group, whose, None, |ui| {
        Frame::new()
            .fill(kit.color(Role::InsetBg))
            .corner_radius(kit.corner(kit.metrics().radius_s))
            .inner_margin(kit.margin(kit.metrics().gap_s))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    Label::new(RichText::new(text).monospace())
                        .wrap()
                        .selectable(true),
                );
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_ends_and_a_hidden_character_is_seen() {
        assert_eq!(short("graph", 5), "graph");
        assert_eq!(short("graphs", 5), "graph…");
        assert_eq!(short("äöüß", 2), "äö…");
        assert_eq!(short("a\nb\u{202E}", 9), "a[U+000A]b[U+202E]");
        assert_eq!(cut("abc", 0), (String::new(), 3));
    }
}
