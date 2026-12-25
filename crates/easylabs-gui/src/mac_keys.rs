//! The names of keys as a Mac writes them in its menus: `⇧⌘Z`, without a plus in between.

use easylabs_i18n::Translator;
use easylabs_workbench::{KeyChord, shortcut_label};

/// The keys that have a sign of their own there.
const SIGNS: [(&str, &str); 4] = [
    ("Enter", "↩"),
    ("Backspace", "⌫"),
    ("Delete", "⌦"),
    ("Tab", "⇥"),
];

/// A name with more letters is a word, which stands apart from the signs before it.
const LONGEST_SIGN: usize = 3;

/// The name of `chord` with the words of `texts`. The keys held come first, in the order of the
/// menus. What is Ctrl on other systems is the command key.
pub(crate) fn label(chord: &KeyChord, texts: &Translator<'_>) -> String {
    let held = [
        (chord.alt(), '⌥'),
        (chord.shift(), '⇧'),
        (chord.ctrl(), '⌘'),
    ];
    let mut label: String = held
        .iter()
        .filter_map(|(held, sign)| held.then_some(*sign))
        .collect();
    let sign = SIGNS.iter().find(|(key, _)| *key == chord.key());
    let key = sign.map_or_else(
        || {
            KeyChord::new(chord.key(), false, false, false).map_or_else(
                |_| chord.key().to_owned(),
                |alone| shortcut_label(&alone, texts),
            )
        },
        |(_, sign)| (*sign).to_owned(),
    );
    if !label.is_empty() && key.chars().count() > LONGEST_SIGN {
        label.push(' ');
    }
    label.push_str(&key);
    label
}

#[cfg(test)]
mod tests {
    use crate::UiTexts;
    use easylabs_i18n::Language;
    use easylabs_workbench::KeyChord;

    #[test]
    fn keys_are_named_as_in_the_menus_of_a_mac() {
        for (chord, english, german) in [
            ("Ctrl+K", "⌘K", "⌘K"),
            ("Ctrl+Shift+Z", "⇧⌘Z", "⇧⌘Z"),
            ("Ctrl+Shift+Alt+S", "⌥⇧⌘S", "⌥⇧⌘S"),
            ("Alt+ArrowLeft", "⌥←", "⌥←"),
            ("Ctrl+Enter", "⌘↩", "⌘↩"),
            ("Ctrl+Comma", "⌘,", "⌘,"),
            ("Shift+F8", "⇧F8", "⇧F8"),
            ("Ctrl+Space", "⌘ Space", "⌘ Leertaste"),
            ("F2", "F2", "F2"),
            ("Space", "Space", "Leertaste"),
        ] {
            let chord = KeyChord::parse(chord).unwrap();
            for (language, name) in [(Language::En, english), (Language::De, german)] {
                let texts = UiTexts::new(language).unwrap().with_mac_keys(true);
                assert_eq!(texts.key_label(&chord), name);
            }
        }
    }

    /// The fonts egui brings along have none of the signs. The words name keys that work as well:
    /// the window takes Ctrl on a Mac, too.
    #[test]
    fn without_the_signs_in_the_fonts_the_keys_are_named_in_words() {
        let texts = UiTexts::new(Language::De).unwrap();
        let texts = texts.with_mac_keys(true).with_plain_keys(true);
        let chord = KeyChord::parse("Ctrl+Shift+ArrowUp").unwrap();
        assert_eq!(texts.key_label(&chord), "Strg+Umschalt+Hoch");
    }
}
