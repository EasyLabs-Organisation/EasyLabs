//! Every error of the check and of a release is explained in both languages, with the fields it
//! has and no gap, the way the texts of `easylabs-i18n` explain every code of the workspace.

use easylabs_i18n::{LANGUAGES, Language, Translator};
use easylabs_update::{InstallError, UpdateError, Version};

fn all() -> Vec<UpdateError> {
    let text = || "<text>".to_owned();
    vec![
        UpdateError::NotSetUp,
        UpdateError::SourceInvalid { reason: text() },
        UpdateError::TimedOut,
        UpdateError::Cancelled,
        UpdateError::Offline { detail: text() },
        UpdateError::NotSecure { detail: text() },
        UpdateError::ConnectionFailed { detail: text() },
        UpdateError::RedirectElsewhere { host: text() },
        UpdateError::RedirectNotHttps,
        UpdateError::TooManyRedirects { limit: 3 },
        UpdateError::RedirectRefused { reason: text() },
        UpdateError::Busy { status: 429 },
        UpdateError::NotFound { status: 404 },
        UpdateError::ServerTrouble { status: 503 },
        UpdateError::UnexpectedStatus { status: 418 },
        UpdateError::TooLarge { limit_kib: 2048 },
        UpdateError::Unreadable { detail: text() },
        UpdateError::WrongShape,
        UpdateError::BrokenOff { detail: text() },
    ]
}

/// Why a release cannot take the place of this program, without the errors of the network.
fn all_of_a_release() -> Vec<InstallError> {
    let detail = || "<text>".to_owned();
    let path = || "<path>".to_owned();
    vec![
        InstallError::SelfBuilt,
        InstallError::NotWritable { detail: detail() },
        InstallError::DriveCannot { detail: detail() },
        InstallError::NoSpace {
            needed_mib: 300,
            free_mib: 12,
        },
        InstallError::InTheWay { path: path() },
        InstallError::NewerForm,
        InstallError::NotInPlace,
        InstallError::NotOurs,
        InstallError::OtherFile,
        InstallError::OtherRelease,
        InstallError::Damaged { detail: detail() },
        InstallError::ImageClosed { detail: detail() },
        InstallError::Disk { detail: detail() },
        InstallError::InUse,
        InstallError::Silent {
            program: path(),
            detail: detail(),
        },
        InstallError::BeingReplaced,
        InstallError::Held {
            path: path(),
            detail: detail(),
        },
        InstallError::NotAllowed { detail: detail() },
        InstallError::Interrupted,
        InstallError::NotUndone {
            path: path(),
            detail: detail(),
        },
        InstallError::Mixed {
            version: Version::parse("0.1.0").unwrap(),
        },
    ]
}

#[test]
fn every_error_is_explained_in_both_languages_without_a_gap() {
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        let of_the_check = all()
            .into_iter()
            .map(|error| (error.code(), error.fields()));
        let of_a_release = all_of_a_release()
            .into_iter()
            .map(|error| (error.code(), error.fields()));
        for (code, fields) in of_the_check.chain(of_a_release) {
            let given: Vec<(&str, &str)> = fields
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            let explanation = translator.explain(code, &given);
            assert!(explanation.known, "{language:?}: {code} is not explained");
            for part in [&explanation.what, &explanation.why, &explanation.fix] {
                assert!(
                    part.chars().count() >= 20,
                    "{language:?}: a part of {code} is too short: {part:?}"
                );
                assert!(
                    !part.contains("[missing") && !part.contains('{') && !part.contains('}'),
                    "{language:?}: a part of {code} has a gap: {part:?}"
                );
            }
            let placeholders = translator.error_placeholders(code).unwrap();
            for name in &placeholders {
                assert!(
                    name == "code" || fields.iter().any(|(field, _)| field == name),
                    "{language:?}: {code} names {name}, which the error does not have"
                );
            }
            for (name, value) in &fields {
                if placeholders.contains(&(*name).to_owned()) {
                    let all = format!(
                        "{} {} {}",
                        explanation.what, explanation.why, explanation.fix
                    );
                    assert!(all.contains(value.as_str()), "{code}: {name} is not filled");
                }
            }
        }
    }
}

/// What it says has to help also where the person may not write, and where a file cannot be read
/// for good. A version unpacked over the folder does not count in either case.
#[test]
fn the_way_out_of_an_update_nobody_can_undo_is_another_folder() {
    for (language, words) in [
        (
            Language::En,
            ["as administrator", "into a new, empty folder"],
        ),
        (
            Language::De,
            ["als Administrator", "in einen neuen, leeren Ordner"],
        ),
    ] {
        let translator = Translator::builtin(language).unwrap();
        let fix = translator.explain("EL-UPDATE-081", &[]).fix;
        for word in words {
            assert!(fix.contains(word), "{language:?}: {fix}");
        }
    }
}

/// Closing other programs does not help with a file that is marked as read-only.
#[test]
fn a_file_that_cannot_be_exchanged_sends_the_person_to_its_mark_as_well() {
    for (language, words) in [
        (Language::En, "marked as read-only"),
        (Language::De, "als schreibgeschützt markiert"),
    ] {
        let translator = Translator::builtin(language).unwrap();
        let fix = translator.explain("EL-UPDATE-074", &[]).fix;
        assert!(fix.contains(words), "{language:?}: {fix}");
    }
}

/// What a person has to do on a Mac stands in the first sentence, in the words the Mac shows them.
#[test]
fn a_mac_is_told_in_one_sentence_what_to_do() {
    for (language, folder, setting) in [
        (
            Language::En,
            "Drag EasyLabs to the folder “Applications” and start it from there.",
            "“App Management”",
        ),
        (
            Language::De,
            "Zieh EasyLabs in den Ordner „Programme“ und starte es von dort.",
            "„App-Verwaltung“",
        ),
    ] {
        let translator = Translator::builtin(language).unwrap();
        let fix = |error: InstallError| translator.explain(error.code(), &[]).fix;
        let moved = fix(InstallError::NotInPlace);
        assert!(moved.starts_with(folder), "{language:?}: {moved}");
        let allowed = fix(InstallError::NotAllowed {
            detail: String::new(),
        });
        let (first, _) = allowed.split_once(". ").unwrap();
        assert!(first.contains(setting), "{language:?}: {allowed}");
    }
}

/// A computer whose battery is empty starts with a date long ago. No certificate is valid then,
/// and trying again later does not help.
#[test]
fn a_refused_certificate_sends_the_person_to_the_clock() {
    let error = UpdateError::NotSecure {
        detail: "the certificate is not valid yet".to_owned(),
    };
    for (language, word) in [(Language::En, "clock"), (Language::De, "Uhrzeit")] {
        let translator = Translator::builtin(language).unwrap();
        let fix = translator.explain(error.code(), &[]).fix;
        assert!(fix.contains(word), "{language:?}: {fix}");
    }
}
