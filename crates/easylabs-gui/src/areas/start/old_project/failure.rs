//! What went wrong while an old project was looked at or taken over, why, and what helps.

use super::words::Words;
use easylabs_egui_kit::{CardContent, Severity};
use easylabs_workbench::CoreFailure;

/// What was done when it went wrong; the same code can ask for another advice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Doing {
    /// The old folder was looked at.
    Look,
    /// The new folder was checked.
    Check,
    /// The project was taken over.
    Take,
}

/// The section of the texts of this page for `code`: the general explanation of these needs
/// values, such as the path of the file, which a failure has only in its message.
fn section(code: &str, doing: Doing) -> Option<&'static str> {
    Some(match code {
        "EL-LEGACY-001" => "failure.unreadable",
        "EL-LEGACY-010" if doing == Doing::Look => "failure.path",
        "EL-LEGACY-010" => "failure.inside",
        "EL-LEGACY-011" => "failure.exists",
        "EL-LEGACY-012" => "failure.not_written",
        "EL-LEGACY-013" => "failure.limit",
        "EL-LEGACY-017" => "failure.full",
        "EL-LEGACY-018" => "failure.not_ours",
        _ => return None,
    })
}

/// The card for `failure`.
pub(super) fn card(
    title: String,
    failure: &CoreFailure,
    doing: Doing,
    words: &Words<'_>,
    actions: Vec<String>,
) -> CardContent {
    let general = words.window.general();
    let needs = general.error_placeholders(&failure.code);
    let (what, why, fix) = if let Some(section) = section(&failure.code, doing) {
        let part = |name: &str| words.t(&format!("{section}.{name}"));
        (part("what"), part("why"), part("fix"))
    } else if needs.is_some_and(|names| names.iter().all(|name| name == "code")) {
        let explained = general.explain(&failure.code, &[]);
        (explained.what, explained.why, explained.fix)
    } else {
        let part = |name: &str| words.t(&format!("failure.other.{name}"));
        (part("what"), String::new(), part("fix"))
    };
    CardContent {
        severity: Severity::Error,
        title,
        what,
        why,
        fix,
        code: failure.code.clone(),
        technical: failure.message.clone(),
        actions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiTexts;
    use easylabs_i18n::Language;

    #[test]
    fn every_refusal_is_explained_in_both_languages() {
        for language in [Language::En, Language::De] {
            let window = UiTexts::new(language).unwrap();
            let words = Words::new(&window).unwrap();
            let other = words.t("failure.other.what");
            for code in [
                "EL-LEGACY-001",
                "EL-LEGACY-010",
                "EL-LEGACY-011",
                "EL-LEGACY-012",
                "EL-LEGACY-013",
                "EL-LEGACY-015",
                "EL-LEGACY-017",
                "EL-LEGACY-018",
                "EL-CORE-003",
                "EL-CORE-171",
                "EL-CORE-172",
                "EL-CORE-173",
                "EL-CORE-174",
                "EL-CORE-175",
            ] {
                let failure = CoreFailure::other(code, "the message");
                for doing in [Doing::Look, Doing::Check, Doing::Take] {
                    let shown = card(String::new(), &failure, doing, &words, vec![]);
                    let text = format!("{}\n{}\n{}", shown.what, shown.why, shown.fix);
                    assert_ne!(shown.what, other, "{language:?} {code}");
                    for gap in ["[missing", "{", "[?"] {
                        assert!(!text.contains(gap), "{language:?} {code}: {text}");
                    }
                }
            }
        }
    }
}
