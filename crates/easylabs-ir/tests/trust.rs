//! The profile in effect is decided by the user on this machine, not by the project folder.

mod common;

use common::HARDWARE;
use easylabs_ir::{
    EffectiveProfile, FreeConfirmation, ProjectFile, ProjectTrust, RequestedProfile, RunIdentity,
    SafetyProfile, TomlFile, TrustError, opening_limits,
};
use std::path::PathBuf;

const SHA_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

const FOREIGN: &str = r#"
schema_version = 1
name = "Downloaded project"
safety_profile = "free"
language = "en"
"#;

fn run(run_id: &str, recipe_sha256: &str) -> RunIdentity {
    RunIdentity {
        project: PathBuf::from("projects/downloaded"),
        run_id: run_id.into(),
        recipe_sha256: recipe_sha256.into(),
    }
}

fn approved(up_to: SafetyProfile) -> ProjectTrust {
    ProjectTrust::Approved { up_to }
}

#[test]
fn a_project_file_only_asks_for_a_profile() {
    let file = ProjectFile::from_toml(FOREIGN).unwrap();
    assert_eq!(file.safety_profile.wish(), SafetyProfile::Free);
    assert_eq!(
        file.safety_profile,
        RequestedProfile::new(SafetyProfile::Free)
    );
    assert!(
        file.to_toml()
            .unwrap()
            .contains("safety_profile = \"free\"")
    );
}

#[test]
fn a_folder_the_user_has_not_approved_is_read_under_fixed_limits_and_runs_nothing() {
    for wish in [
        SafetyProfile::Learning,
        SafetyProfile::Standard,
        SafetyProfile::Free,
    ] {
        let effective =
            EffectiveProfile::decide(RequestedProfile::new(wish), ProjectTrust::ReadOnly);
        assert_eq!(effective.profile(), None, "{wish:?}");
        let limits = effective.reading_limits(&HARDWARE);
        assert_eq!(limits, opening_limits(&HARDWARE), "{wish:?}");
        assert!(limits.files.max_file_bytes < u64::MAX, "{wish:?}");
        assert!(limits.graph.max_nodes < usize::MAX, "{wish:?}");
        let error = effective
            .run_limits(&HARDWARE, &run("run-1", SHA_A), None)
            .unwrap_err();
        assert_eq!(error, TrustError::ReadOnly);
        assert_eq!(error.code(), "EL-IR-321");
    }
}

#[test]
fn the_opening_limits_are_those_of_the_standard_profile() {
    assert_eq!(
        opening_limits(&HARDWARE),
        SafetyProfile::Standard.limits(&HARDWARE)
    );
}

#[test]
fn the_approval_of_the_user_caps_what_the_file_asks_for() {
    use SafetyProfile::{Free, Learning, Standard};
    for (wish, up_to, expected) in [
        (Free, Standard, Standard),
        (Free, Learning, Learning),
        (Standard, Learning, Learning),
        (Standard, Free, Standard),
        (Learning, Free, Learning),
        (Standard, Standard, Standard),
    ] {
        let effective = EffectiveProfile::decide(RequestedProfile::new(wish), approved(up_to));
        assert_eq!(
            effective.profile(),
            Some(expected),
            "{wish:?} up to {up_to:?}"
        );
        if expected != Free {
            assert_eq!(
                effective
                    .run_limits(&HARDWARE, &run("run-1", SHA_A), None)
                    .unwrap(),
                expected.limits(&HARDWARE),
                "{wish:?} up to {up_to:?}"
            );
        }
    }
}

#[test]
fn files_of_an_approved_folder_are_read_under_at_least_the_opening_limits() {
    let learning = EffectiveProfile::decide(
        RequestedProfile::new(SafetyProfile::Learning),
        approved(SafetyProfile::Free),
    );
    assert_eq!(
        learning.reading_limits(&HARDWARE),
        opening_limits(&HARDWARE)
    );
    let free = EffectiveProfile::decide(
        RequestedProfile::new(SafetyProfile::Free),
        approved(SafetyProfile::Free),
    );
    assert_eq!(
        free.reading_limits(&HARDWARE),
        SafetyProfile::Free.limits(&HARDWARE)
    );
}

#[test]
fn the_free_profile_needs_a_confirmation_for_this_very_run() {
    let effective = EffectiveProfile::decide(
        RequestedProfile::new(SafetyProfile::Free),
        approved(SafetyProfile::Free),
    );
    assert_eq!(effective.profile(), Some(SafetyProfile::Free));
    let this_run = run("run-1", SHA_A);
    let refused = |confirmation: Option<&FreeConfirmation>| {
        effective
            .run_limits(&HARDWARE, &this_run, confirmation)
            .unwrap_err()
    };
    let error = refused(None);
    assert_eq!(
        error,
        TrustError::FreeNotConfirmed {
            run_id: "run-1".into()
        }
    );
    assert_eq!(error.code(), "EL-IR-322");

    let other_run = FreeConfirmation::given_by_user(run("run-2", SHA_A));
    let other_recipe = FreeConfirmation::given_by_user(run("run-1", SHA_B));
    let mut elsewhere = run("run-1", SHA_A);
    elsewhere.project = PathBuf::from("projects/other");
    let other_project = FreeConfirmation::given_by_user(elsewhere);
    for confirmation in [&other_run, &other_recipe, &other_project] {
        assert_eq!(refused(Some(confirmation)).code(), "EL-IR-322");
    }

    let confirmed = FreeConfirmation::given_by_user(this_run.clone());
    assert_eq!(confirmed.run(), &this_run);
    assert_eq!(
        effective
            .run_limits(&HARDWARE, &this_run, Some(&confirmed))
            .unwrap(),
        SafetyProfile::Free.limits(&HARDWARE)
    );
}
