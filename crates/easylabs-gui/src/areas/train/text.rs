//! How the area Train writes text: values in the form of the language, text from outside
//! EasyLabs with nothing hidden in it, durations, and the messages of the recipe form.

use super::number::{self, NotFinite};
use crate::UiTexts;
use easylabs_workbench::{Arg, Msg, RunPlace};

/// Whether `character` changes what a reader sees without showing itself: a control
/// character, a mark that changes the direction of writing, or a character without width.
fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{00ad}'
                | '\u{061c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
        )
}

/// `text`, which comes from outside EasyLabs (a run name, a device name, a message of
/// the worker), on one line with every hidden character written out as `[U+XXXX]`.
pub fn visible_line(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        if is_hidden(character) {
            shown.push_str(&format!("[U+{:04X}]", u32::from(character)));
        } else {
            shown.push(character);
        }
    }
    shown
}

/// The machine of `place` in a sentence: its name, or that nobody can read which one it is.
pub fn machine(place: &RunPlace, texts: &UiTexts) -> String {
    match &place.machine {
        Some(name) => visible_line(name),
        None => texts.text("train_place.unknown_machine"),
    }
}

/// A loss or another measured value: the number, or its kind in words.
pub fn value(texts: &UiTexts, value: f64) -> String {
    number::measured(value, texts.language()).unwrap_or_else(|| {
        let kind = NotFinite::of(value).unwrap_or(NotFinite::Nan);
        texts.text(kind.key())
    })
}

/// A number of steps or other things, with its digit groups.
pub fn count(texts: &UiTexts, value: u64) -> String {
    number::count(value, texts.language())
}

/// A span of time in words, never "0" while it is not over: under a minute, minutes,
/// hours and minutes.
pub fn duration(texts: &UiTexts, ms: u64) -> String {
    let minutes = ms / 60_000;
    if minutes == 0 {
        return texts.text("train.time.under_minute");
    }
    if minutes < 60 {
        return texts.format("train.time.minutes", &[("minutes", &count(texts, minutes))]);
    }
    texts.format(
        "train.time.hours",
        &[
            ("hours", &count(texts, minutes / 60)),
            ("minutes", &(minutes % 60).to_string()),
        ],
    )
}

/// A message of the recipe form of the workbench in the language of the window. Its texts
/// live with the area under `train.check`; a key the area does not know is named as it is.
pub fn form_message(texts: &UiTexts, msg: &Msg) -> String {
    let key = match msg.key().strip_prefix("form.recipe.") {
        Some(name) => format!("train.check.{name}"),
        None => return msg.key().to_owned(),
    };
    let values: Vec<(String, String)> = msg
        .args()
        .iter()
        .map(|(name, arg)| {
            let shown = match arg {
                Arg::Text(text) => visible_line(text),
                Arg::Code(code) => visible_line(code),
                Arg::Int(whole) => whole.to_string(),
                Arg::Count(whole) => count(texts, *whole),
                Arg::Float { value: float, .. } => value(texts, *float),
                Arg::Word(key) => texts.text(key),
            };
            (name.to_string(), shown)
        })
        .collect();
    let args: Vec<(&str, &str)> = values
        .iter()
        .map(|(name, shown)| (name.as_str(), shown.as_str()))
        .collect();
    texts.format(&key, &args)
}

#[cfg(test)]
mod tests {
    use super::form_message;
    use crate::UiTexts;
    use easylabs_i18n::Language;
    use easylabs_workbench::{Arg, Msg};

    /// A word of the interface in a message of the recipe form is written in the language
    /// of the window, never as its key.
    #[test]
    fn a_word_in_a_form_message_is_written_in_the_language_of_the_window() {
        let msg = Msg::new("form.recipe.invalid").with("detail", Arg::Word("form.kind.int".into()));
        let german = form_message(&UiTexts::new(Language::De).unwrap(), &msg);
        assert!(german.contains("ganze Zahl"), "{german}");
        let english = form_message(&UiTexts::new(Language::En).unwrap(), &msg);
        assert!(english.contains("whole number"), "{english}");
        assert!(!german.contains("form.kind") && !english.contains("form.kind"));
    }
}
