//! Every error has its own stable code and names its fields.

use easylabs_update::{InstallError, StatementFault, UpdateError, Version};
use std::collections::BTreeSet;

fn all() -> Vec<UpdateError> {
    let text = || "x".to_owned();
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

#[test]
fn every_kind_has_its_own_code() {
    let errors = all();
    let codes: BTreeSet<&str> = errors.iter().map(UpdateError::code).collect();
    assert_eq!(codes.len(), errors.len());
    for code in codes {
        assert!(code.starts_with("EL-UPDATE-") && code.len() == 13, "{code}");
    }
}

#[test]
fn only_a_fault_of_the_set_up_cannot_pass_by_itself() {
    for error in all() {
        let set_up = matches!(
            error,
            UpdateError::NotSetUp | UpdateError::SourceInvalid { .. }
        );
        assert_eq!(error.may_pass(), !set_up, "{error:?}");
    }
}

#[test]
fn the_fields_are_named_for_the_explanation() {
    assert_eq!(
        UpdateError::Busy { status: 429 }.fields(),
        vec![("status", "429".to_owned())]
    );
    assert_eq!(
        UpdateError::RedirectElsewhere {
            host: "evil.example".to_owned()
        }
        .fields(),
        vec![("host", "evil.example".to_owned())]
    );
    assert!(UpdateError::NotSetUp.fields().is_empty());
}

/// The message of the connection ends the explanation: with one full stop, whether it brings
/// its own or not.
#[test]
fn the_message_behind_an_error_ends_like_a_sentence() {
    for (message, shown) in [
        ("the name was not found", "the name was not found."),
        ("The name was not found.", "The name was not found."),
        ("what now?", "what now?"),
        ("cut short…", "cut short…"),
        ("", ""),
    ] {
        let detail = || message.to_owned();
        for error in [
            UpdateError::Offline { detail: detail() },
            UpdateError::NotSecure { detail: detail() },
            UpdateError::ConnectionFailed { detail: detail() },
            UpdateError::Unreadable { detail: detail() },
            UpdateError::BrokenOff { detail: detail() },
        ] {
            assert_eq!(error.fields(), vec![("detail", shown.to_owned())]);
        }
    }
}

/// Why a release cannot take the place of this program, without the errors of the network.
fn all_of_a_release() -> Vec<InstallError> {
    let detail = || "x".to_owned();
    let path = || "assets/x.txt".to_owned();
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
        InstallError::OtherAccount {
            folder: path(),
            command: detail(),
        },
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
fn a_release_has_codes_of_its_own() {
    let mut codes: BTreeSet<&str> = all().iter().map(UpdateError::code).collect();
    let of_the_check = codes.len();
    let errors = all_of_a_release();
    codes.extend(errors.iter().map(InstallError::code));
    assert_eq!(codes.len(), of_the_check + errors.len());
    for code in codes {
        assert!(code.starts_with("EL-UPDATE-") && code.len() == 13, "{code}");
    }
}

/// The network fails the same way for a release as for the question whether there is one.
#[test]
fn an_error_of_the_network_keeps_its_code_and_its_fields() {
    for error in all() {
        let passed_on = InstallError::from(error.clone());
        assert_eq!(passed_on.code(), error.code());
        assert_eq!(passed_on.fields(), error.fields());
        assert_eq!(passed_on.to_string(), error.to_string());
    }
}

/// The names of the fields the explanations use.
#[test]
fn the_fields_of_a_release_are_named_for_the_explanation() {
    assert_eq!(
        InstallError::NoSpace {
            needed_mib: 300,
            free_mib: 12
        }
        .fields(),
        vec![
            ("needed_mib", "300".to_owned()),
            ("free_mib", "12".to_owned())
        ]
    );
    assert_eq!(
        InstallError::Held {
            path: "easylabs.exe".to_owned(),
            detail: "access denied".to_owned()
        }
        .fields(),
        vec![
            ("path", "easylabs.exe".to_owned()),
            ("detail", "access denied.".to_owned())
        ]
    );
    assert!(InstallError::InUse.fields().is_empty());
}

/// A release somebody else made is told from one of ours that does not fit.
#[test]
fn every_fault_of_the_signed_text_has_its_error() {
    for (fault, error) in [
        (StatementFault::NotSigned, InstallError::NotOurs),
        (StatementFault::OtherForm, InstallError::NewerForm),
        (StatementFault::OtherVersion, InstallError::OtherRelease),
        (StatementFault::OtherSystem, InstallError::OtherRelease),
        (StatementFault::NotNewer, InstallError::OtherRelease),
    ] {
        assert_eq!(InstallError::from(fault), error);
    }
}
