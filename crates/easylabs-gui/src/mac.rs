//! What the window does only on a Mac. There the menu and the ways to quit belong to the system
//! and not to the window. On every other system nothing happens here.

use crate::UiTexts;

/// The titles in the menu of the program: what tells about it, the services of other programs,
/// hiding it, hiding the others, showing all, and quitting.
#[cfg(any(target_os = "macos", test))]
const TITLES: [&str; 6] = [
    "mac_menu.about",
    "mac_menu.services",
    "mac_menu.hide",
    "mac_menu.hide_others",
    "mac_menu.show_all",
    "mac_menu.quit",
];

/// Gives the program its name in the menu. To be called before the window opens.
pub fn before_the_window() {
    #[cfg(target_os = "macos")]
    easylabs_caps::desktop::name_program("EasyLabs");
}

/// Lets Cmd+Q, "Quit" in the menu and in the Dock and the end of the session ask what the red
/// button of the window asks. To be called once the window is there.
pub fn window_opened() {
    #[cfg(target_os = "macos")]
    if !easylabs_caps::desktop::quit_through_the_window() {
        eprintln!("quitting ends this program without a question: the system does not ask it");
    }
}

/// Says whether quitting ends the program at once, because nothing would be asked.
pub(crate) fn may_quit(at_once: bool) {
    #[cfg(target_os = "macos")]
    easylabs_caps::desktop::may_end_at_once(at_once);
    #[cfg(not(target_os = "macos"))]
    let _ = at_once;
}

/// Writes the menu of the program in the language of `texts`.
pub(crate) fn name_menu(texts: &UiTexts) {
    #[cfg(target_os = "macos")]
    {
        let [about, services, hide, hide_others, show_all, quit] =
            &TITLES.map(|key| texts.text(key));
        easylabs_caps::desktop::name_menu(&easylabs_caps::desktop::MenuTitles {
            about,
            services,
            hide,
            hide_others,
            show_all,
            quit,
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = texts;
}

#[cfg(test)]
mod tests {
    use super::TITLES;
    use crate::UiTexts;
    use easylabs_i18n::Language;

    #[test]
    fn the_menu_has_its_titles_in_both_languages() {
        let titles = |language| {
            let texts = UiTexts::new(language).unwrap();
            TITLES.map(|key| texts.text(key))
        };
        let (english, german) = (titles(Language::En), titles(Language::De));
        for (english, german) in english.iter().zip(&german) {
            assert!(!english.contains("[missing"), "{english}");
            assert_ne!(english, german);
        }
        assert_eq!(german[5], "EasyLabs beenden");
    }
}
