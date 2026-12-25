//! Safety profiles and the limits they stand for.

use easylabs_ir::{Hardware, Limits, SafetyProfile};

const SMALL: Hardware = Hardware { memory_mib: 8_192 };
const LARGE: Hardware = Hardware {
    memory_mib: 131_072,
};

#[test]
fn learning_is_the_default_and_asks_for_no_confirmation() {
    assert_eq!(SafetyProfile::default(), SafetyProfile::Learning);
    assert!(!SafetyProfile::Learning.requires_confirmation());
    assert!(!SafetyProfile::Standard.requires_confirmation());
    assert!(SafetyProfile::Free.requires_confirmation());
}

#[test]
fn profiles_are_written_as_lower_case_words() {
    let written = serde_json::to_string(&[
        SafetyProfile::Learning,
        SafetyProfile::Standard,
        SafetyProfile::Free,
    ])
    .unwrap();
    assert_eq!(written, r#"["learning","standard","free"]"#);
    assert!(serde_json::from_str::<SafetyProfile>(r#""Learning""#).is_err());
}

#[test]
fn learning_budgets_do_not_grow_with_the_machine() {
    let small = SafetyProfile::Learning.limits(&SMALL);
    let large = SafetyProfile::Learning.limits(&LARGE);
    assert_eq!(small.graph, large.graph);
    assert_eq!(small.training, large.training);
    assert_eq!(small.formula, large.formula);
    assert_eq!(small.files, large.files);
    assert_eq!(large.worker.memory_mib, 4_096);
    assert_eq!(small.worker.memory_mib, 2_048);
}

#[test]
fn standard_budgets_follow_the_machine() {
    let small = SafetyProfile::Standard.limits(&SMALL);
    let large = SafetyProfile::Standard.limits(&LARGE);
    assert_eq!(small.worker.memory_mib, 4_096);
    assert_eq!(large.worker.memory_mib, 65_536);
    assert!(large.training.max_parameters > small.training.max_parameters);
}

/// A run goes from a machine with much memory to one with little: only what follows the memory
/// gives way, so that a run of a freer profile stays over the limits of a stricter one.
#[test]
fn limits_go_along_to_a_machine_with_less_memory() {
    for profile in [
        SafetyProfile::Learning,
        SafetyProfile::Standard,
        SafetyProfile::Free,
    ] {
        let (small, large) = (profile.limits(&SMALL), profile.limits(&LARGE));
        assert_eq!(large.with_the_memory_of(&small), small, "{profile:?}");
        assert_eq!(small.with_the_memory_of(&large), small, "{profile:?}");
    }
    let learning = SafetyProfile::Learning.limits(&SMALL);
    let of_freer = SafetyProfile::Standard.limits(&LARGE);
    let there = of_freer.with_the_memory_of(&learning);
    assert_eq!(there.worker.memory_mib, learning.worker.memory_mib);
    assert_eq!(there.worker.cpu_percent, of_freer.worker.cpu_percent);
    assert_eq!(there.graph, of_freer.graph);
    assert_eq!(there.training.max_steps, of_freer.training.max_steps);
}

#[test]
fn each_profile_allows_at_least_what_the_stricter_one_allows() {
    for hardware in [SMALL, LARGE] {
        let learning = SafetyProfile::Learning.limits(&hardware);
        let standard = SafetyProfile::Standard.limits(&hardware);
        let free = SafetyProfile::Free.limits(&hardware);
        for (stricter, freer) in [(&learning, &standard), (&standard, &free)] {
            assert!(stricter.graph.max_nodes <= freer.graph.max_nodes);
            assert!(stricter.graph.max_text_bytes <= freer.graph.max_text_bytes);
            assert!(stricter.worker.cpu_percent <= freer.worker.cpu_percent);
            assert!(stricter.worker.memory_mib <= freer.worker.memory_mib);
            assert!(stricter.training.max_steps <= freer.training.max_steps);
            assert!(stricter.training.max_batch <= freer.training.max_batch);
            assert!(stricter.training.max_parameters <= freer.training.max_parameters);
            assert!(stricter.formula.max_source_bytes <= freer.formula.max_source_bytes);
            assert!(stricter.formula.max_nodes <= freer.formula.max_nodes);
            assert!(stricter.formula.max_constant <= freer.formula.max_constant);
            assert!(stricter.files.max_file_bytes <= freer.files.max_file_bytes);
            assert!(stricter.files.max_streamed_bytes <= freer.files.max_streamed_bytes);
            assert!(stricter.files.max_file_bytes <= stricter.files.max_streamed_bytes);
            assert!(stricter.files.max_entries <= freer.files.max_entries);
        }
    }
}

#[test]
fn an_import_of_media_looks_at_more_entries_the_freer_the_profile_is() {
    let [learning, standard, free] = [
        SafetyProfile::Learning,
        SafetyProfile::Standard,
        SafetyProfile::Free,
    ]
    .map(|profile| profile.max_media_entries());
    assert_eq!((learning, standard), (2_000, 4_096));
    assert_eq!(free, usize::MAX);
    // Reading a project keeps at least to the files the standard profile lets in.
    let reading = SafetyProfile::Standard.limits(&SMALL).files.max_entries;
    assert!(standard <= reading);
}

#[test]
fn the_worker_limits_stay_valid_on_any_machine() {
    let machines = [0, 1, 3, 8_192, u64::MAX];
    for memory_mib in machines {
        for profile in [
            SafetyProfile::Learning,
            SafetyProfile::Standard,
            SafetyProfile::Free,
        ] {
            let worker = profile.limits(&Hardware { memory_mib }).worker;
            assert!((1..=100).contains(&worker.cpu_percent), "{profile:?}");
            assert!(worker.memory_mib >= 1, "{profile:?} on {memory_mib} MiB");
        }
    }
}

#[test]
fn free_uses_the_whole_machine() {
    let free = SafetyProfile::Free.limits(&SMALL);
    assert_eq!(free.worker.cpu_percent, 100);
    assert_eq!(free.worker.memory_mib, 8_192);
    assert_eq!(free.training.max_steps, u64::MAX);
}

#[test]
fn limits_survive_a_round_trip_and_refuse_an_unknown_field() {
    let limits = SafetyProfile::Free.limits(&LARGE);
    let written = serde_json::to_value(limits).unwrap();
    assert_eq!(
        serde_json::from_value::<Limits>(written.clone()).unwrap(),
        limits
    );
    let mut extra = written;
    extra["worker"]["gpu_memory_mib"] = 1.into();
    assert!(serde_json::from_value::<Limits>(extra).is_err());
}

#[test]
fn the_learning_profile_keeps_a_beginner_on_safe_ground() {
    let bounds = SafetyProfile::Learning.beginner_bounds();
    assert_eq!(bounds.max_adapter_rank, 16);
    assert_eq!((bounds.beta_min, bounds.beta_max), (0.05, 2.0));
    assert_eq!(bounds.max_seeds, 5);
    assert!(bounds.preference_needs_adapter);
    assert!(!bounds.library_models_allowed);
}

#[test]
fn a_freer_profile_never_binds_a_beginner_tighter() {
    let learning = SafetyProfile::Learning.beginner_bounds();
    for profile in [SafetyProfile::Standard, SafetyProfile::Free] {
        let bounds = profile.beginner_bounds();
        assert!(bounds.max_adapter_rank >= learning.max_adapter_rank);
        assert!(bounds.beta_min <= learning.beta_min);
        assert!(bounds.beta_max >= learning.beta_max);
        assert!(bounds.max_seeds >= learning.max_seeds);
        assert!(!bounds.preference_needs_adapter);
        assert!(bounds.library_models_allowed);
    }
}
