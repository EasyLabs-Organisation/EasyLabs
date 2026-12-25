//! The scenarios: each starts runs with a fake worker and checks what the core made of it.

#[path = "asked_by_agents.rs"]
mod asked_by_agents;
#[path = "away.rs"]
mod away;
#[path = "dataset_removal.rs"]
mod dataset_removal;
#[path = "run_removal.rs"]
mod run_removal;
#[path = "spare_checkpoints.rs"]
mod spare_checkpoints;
#[path = "try_out.rs"]
mod try_out;

use crate::{
    common::{Scratch, config},
    worker::{CARD_DRIVERS, DEVICE, LONG_TEXT, OTHER_DEVICE},
};
use easylabs_core::{
    Core, CoreConfig, EvaluateOptions, ExportOptions, GROUPS_FOLDER, GraphWrite, JobEnd, JobHandle,
    JobMessage, MODELS_LOCK_FILE, ModelFile, ModelToTake, Project, RunOptions, RunState,
    WorkerProgram,
    protocol::{BlockVerdict, StartJob, StartKind},
};
use easylabs_ir::{
    BlockId, BlockUse, DatasetManifest, Event, EventLog, Hardware, JsonFile, LeftOver, LoraSpec,
    LoraTarget, Recipe, RetryLimits, RunManifest, RunStatus, StartRecord, StartWeights,
    faults::{FileSystem, on_this_thread},
    remove_left_over,
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Every scenario, by name.
pub const ALL: &[(&str, fn())] = &[
    (
        "an_honest_worker_finishes_a_run_the_core_records",
        honest_run,
    ),
    (
        "the_messages_of_a_job_are_read_with_every_timeout_without_a_panic",
        every_timeout,
    ),
    (
        "a_stopped_run_continues_from_its_checkpoint",
        stop_and_resume,
    ),
    (
        "a_torn_tail_is_kept_aside_before_a_run_continues",
        torn_tail,
    ),
    (
        "a_run_whose_log_ends_in_zeros_after_a_power_cut_continues",
        zeros_after_a_power_cut,
    ),
    ("a_run_in_use_is_not_continued_by_a_second_job", busy_run),
    (
        "a_dataset_is_not_removed_while_a_run_computes_with_it",
        dataset_removal::kept_while_a_run_computes,
    ),
    (
        "a_dataset_is_kept_for_a_run_that_just_begins_or_may_compute_elsewhere",
        dataset_removal::kept_for_a_run_nobody_can_see,
    ),
    (
        "runs_and_groups_stay_readable_when_their_dataset_is_removed",
        dataset_removal::runs_outlive_it,
    ),
    (
        "a_run_is_not_removed_while_it_computes",
        run_removal::kept_while_it_computes,
    ),
    (
        "a_run_is_not_removed_while_it_may_compute_elsewhere",
        run_removal::kept_while_it_may_compute_elsewhere,
    ),
    (
        "a_run_is_not_removed_while_somebody_reads_it",
        run_removal::kept_while_somebody_reads_it,
    ),
    (
        "a_run_with_a_file_another_program_holds_stays_whole",
        run_removal::kept_while_another_program_holds_a_file,
    ),
    (
        "a_run_goes_whole_whatever_state_its_files_are_in",
        run_removal::goes_in_every_state,
    ),
    (
        "a_removal_ended_hard_at_any_step_leaves_the_run_whole_or_gone",
        run_removal::ended_hard_at_any_point,
    ),
    (
        "a_removal_of_the_last_run_of_a_group_ended_hard_at_any_step_leaves_both_whole_or_gone",
        run_removal::the_last_of_a_group_ended_hard_at_any_point,
    ),
    (
        "what_needs_a_run_is_told_before_it_is_removed",
        run_removal::what_needs_it_is_told,
    ),
    (
        "the_runs_built_on_a_run_are_told_before_it_is_removed",
        run_removal::what_is_built_on_it_is_told,
    ),
    (
        "a_group_stays_readable_when_its_runs_are_removed",
        run_removal::its_groups_stay_readable,
    ),
    (
        "a_run_is_removed_while_a_call_works_on_its_group",
        run_removal::goes_while_its_group_is_busy,
    ),
    (
        "the_older_checkpoints_of_a_finished_run_go_and_nothing_offers_them_any_more",
        spare_checkpoints::all_but_the_last_go,
    ),
    (
        "a_checkpoint_a_run_a_group_or_a_recipe_begins_with_stays",
        spare_checkpoints::those_begun_with_stay,
    ),
    (
        "no_checkpoint_goes_that_the_question_did_not_name",
        spare_checkpoints::no_more_goes_than_was_told,
    ),
    (
        "while_a_file_that_may_need_one_cannot_be_read_every_checkpoint_stays",
        spare_checkpoints::in_doubt_all_of_them_stay,
    ),
    (
        "a_run_that_is_not_finished_or_is_used_keeps_every_checkpoint",
        spare_checkpoints::a_run_that_needs_them_keeps_them,
    ),
    (
        "a_checkpoint_another_program_holds_goes_the_next_time",
        spare_checkpoints::one_that_is_held_goes_later,
    ),
    (
        "freeing_the_space_of_a_run_ended_hard_at_any_step_leaves_it_finished",
        spare_checkpoints::ended_hard_at_any_point,
    ),
    (
        "two_runs_in_one_project_do_not_disturb_each_other",
        two_runs,
    ),
    (
        "a_worker_that_breaks_the_rules_is_ended_with_a_code",
        rule_breakers,
    ),
    (
        "a_worker_that_fails_before_the_start_leaves_no_run",
        early_failures,
    ),
    (
        "a_worker_that_never_greets_is_ended_after_the_timeout",
        hang_before_hello,
    ),
    (
        "a_worker_that_ignores_the_cancel_is_ended_after_the_grace",
        hang_after_start,
    ),
    ("dropping_the_core_ends_every_worker", drop_core),
    (
        "a_run_on_another_machine_is_a_run_like_any_other",
        away::runs_like_here,
    ),
    (
        "a_run_on_another_machine_survives_a_break_at_any_event",
        away::survives_a_break,
    ),
    (
        "connecting_again_takes_up_what_the_core_had_half_done",
        away::takes_up_what_was_half_done,
    ),
    (
        "connecting_again_takes_a_checkpoint_that_has_both_names",
        away::takes_a_checkpoint_that_has_both_names,
    ),
    (
        "connecting_again_fetches_once_more_what_is_gone_here",
        away::fetches_once_more_what_is_gone_here,
    ),
    (
        "a_run_stopped_on_another_machine_goes_on_here",
        away::stops_and_goes_on_here,
    ),
    (
        "a_failure_on_another_machine_is_reported_like_one_here",
        away::reports_failures,
    ),
    (
        "dropping_the_core_lets_go_of_a_run_on_another_machine",
        away::dropping_the_core_lets_go,
    ),
    (
        "a_checkpoint_missing_in_the_log_does_not_shift_the_events_of_a_machine",
        away::a_checkpoint_the_log_lacks,
    ),
    (
        "connecting_again_fetches_a_checkpoint_before_the_machine_is_cleared",
        away::fetches_before_it_clears,
    ),
    (
        "a_run_does_not_go_on_here_while_files_of_it_are_on_a_machine",
        away::fetches_before_it_goes_on_here,
    ),
    (
        "what_a_machine_computed_unheard_stays_there_until_the_log_can_take_it",
        away::keeps_what_the_log_cannot_take,
    ),
    (
        "a_run_on_a_machine_goes_on_when_this_computer_fails",
        away::goes_on_when_this_computer_fails,
    ),
    (
        "a_crash_while_connected_to_a_run_on_a_machine_clears_nothing",
        away::a_crash_while_connected,
    ),
    (
        "a_run_on_a_machine_whose_start_is_refused_stays_there",
        away::keeps_a_run_whose_start_it_refuses,
    ),
    (
        "a_run_given_up_on_its_machine_goes_on_here",
        away::gives_a_run_up,
    ),
    (
        "a_run_whose_note_cannot_be_read_goes_nowhere_before_it_is_given_up",
        away::a_note_nobody_can_read,
    ),
    (
        "a_run_that_is_only_a_note_nobody_can_read_stays_in_the_list_until_it_is_given_up",
        away::an_unreadable_note_alone,
    ),
    (
        "connecting_clears_what_a_failed_start_left_on_a_machine",
        away::clears_after_a_failed_start,
    ),
    (
        "a_log_the_machine_does_not_know_stays_as_it_is",
        away::a_log_the_machine_does_not_know,
    ),
    (
        "only_what_was_shown_is_sent_to_a_machine",
        away::sends_only_what_was_shown,
    ),
    (
        "files_left_on_a_machine_are_not_forgotten_when_the_run_goes_on",
        away::remembers_what_is_left,
    ),
    (
        "a_run_is_not_looked_for_over_another_connection",
        away::refuses_another_connection,
    ),
    (
        "a_run_is_followed_over_another_connection_if_its_folder_is_there",
        away::follows_the_same_machine_over_another_connection,
    ),
    (
        "nothing_of_a_run_changes_where_its_folder_is_missing",
        away::changes_nothing_where_the_folder_of_the_run_is_missing,
    ),
    (
        "a_folder_missing_on_a_machine_does_not_count_as_removed",
        away::a_missing_folder_is_not_a_removed_one,
    ),
    (
        "a_project_open_for_reading_only_is_not_computed_on_another_machine",
        away::refuses_a_project_open_for_reading_only,
    ),
    ("a_run_is_not_continued_with_another_engine", other_engine),
    (
        "a_run_continues_after_its_worker_crashed",
        resume_after_crash,
    ),
    (
        "the_failure_of_a_worker_is_cleaned_and_keeps_its_node",
        failure_cleaned,
    ),
    (
        "an_evaluation_goes_on_while_its_worker_reports",
        slow_evaluation,
    ),
    (
        "an_evaluation_whose_worker_falls_silent_or_lies_is_ended",
        broken_evaluations,
    ),
    (
        "a_run_without_a_checkpoint_of_weights_is_not_exported",
        export_needs_weights,
    ),
    (
        "an_export_writes_nothing_into_a_project_open_for_reading_only",
        export_only_reads,
    ),
    (
        "a_temporary_file_the_worker_names_in_a_way_of_its_own_is_reported_while_it_stays",
        odd_left_over,
    ),
    ("the_cap_limits_the_memory_of_the_worker", cap_bites),
    (
        "a_worker_that_falls_silent_while_it_trains_is_ended_with_its_children",
        silent_worker,
    ),
    (
        "a_worker_that_does_not_read_its_order_cannot_block_the_core",
        deaf_worker,
    ),
    (
        "a_log_that_claims_an_early_finish_is_damaged",
        forged_finish,
    ),
    (
        "a_finish_without_its_checkpoint_is_damaged",
        unproven_finish,
    ),
    (
        "a_log_that_breaks_the_rules_of_a_run_is_damaged",
        broken_logs,
    ),
    (
        "a_run_without_a_final_event_is_interrupted_and_continues",
        interrupted_run,
    ),
    (
        "a_run_that_passed_over_the_start_of_its_recipe_is_not_continued",
        start_not_continued,
    ),
    (
        "a_run_starts_from_the_checkpoint_of_another_run_and_records_it",
        start_from_run,
    ),
    (
        "a_run_begins_again_with_its_start_until_it_has_a_checkpoint",
        start_until_checkpoint,
    ),
    (
        "every_run_of_a_group_starts_from_the_same_checkpoint",
        group_start_is_pinned,
    ),
    (
        "a_run_does_not_begin_again_with_another_model_of_the_same_name",
        start_replaced,
    ),
    (
        "a_run_that_started_from_other_weights_belongs_to_no_group",
        group_start_differs,
    ),
    (
        "a_group_of_runs_never_mixes_two_versions_of_a_block",
        group_blocks_are_pinned,
    ),
    (
        "a_trained_adapter_is_named_recorded_and_proven_with_its_run",
        adapter_recorded,
    ),
    (
        "a_worker_that_finishes_without_its_adapter_or_misstates_it_is_ended",
        adapter_missing,
    ),
    (
        "how_many_numbers_train_is_recorded_after_every_start",
        counts_recorded,
    ),
    (
        "a_start_after_the_end_of_a_finished_run_is_damaged",
        start_after_finish,
    ),
    (
        "a_damaged_run_is_damaged_also_while_its_lock_is_held",
        damaged_while_locked,
    ),
    (
        "the_events_of_an_unproven_finish_are_not_shown_as_a_result",
        events_of_unproven_finish,
    ),
    (
        "a_run_whose_copies_are_missing_or_wrong_is_damaged",
        missing_copies,
    ),
    (
        "a_run_whose_log_or_last_checkpoint_is_lost_is_damaged",
        lost_log,
    ),
    (
        "a_finish_counts_only_while_its_checkpoint_outlives_the_worker",
        vanished_finish,
    ),
    (
        "no_message_of_a_worker_passes_the_budget_or_a_control_character",
        bounded_messages,
    ),
    (
        "a_caller_that_does_not_read_holds_a_bounded_backlog_and_loses_no_event",
        unread_backlog,
    ),
    (
        "a_cancel_does_not_wait_for_the_check_of_a_large_checkpoint",
        cancel_during_check,
    ),
    (
        "a_cancel_while_the_last_checkpoint_is_checked_loses_nothing_and_is_no_failure",
        cancel_during_last_check,
    ),
    (
        "a_cancel_does_not_wait_for_the_large_files_a_run_was_made_from",
        cancel_while_looking_for_changes,
    ),
    (
        "a_held_lock_does_not_hide_the_state_of_a_run",
        lock_hides_nothing,
    ),
    (
        "a_cancel_is_not_queued_behind_a_flood_of_lines",
        cancel_behind_flood,
    ),
    (
        "a_lock_of_a_run_that_leads_out_of_the_project_is_never_opened",
        lock_out_of_project,
    ),
    (
        "a_check_of_a_project_open_for_reading_only_has_the_strictest_limits",
        check_limits_follow_trust,
    ),
    (
        "what_a_worker_says_about_the_nodes_of_a_graph_is_made_safe_or_refused",
        survey_of_a_graph,
    ),
    (
        "a_worker_gets_neither_the_environment_nor_the_folders_of_the_core",
        worker_environment,
    ),
    (
        "a_run_moves_to_another_device_only_with_consent_and_the_caller_learns_of_it",
        other_device,
    ),
    (
        "a_run_goes_on_after_the_driver_of_its_card_was_updated",
        new_driver,
    ),
    (
        "a_temporary_file_a_new_group_file_leaves_is_named",
        group_file_left_over,
    ),
    (
        "a_temporary_file_a_new_group_file_leaves_is_named_when_the_group_cannot_be_read",
        group_file_left_over_on_error,
    ),
    (
        "a_run_whose_log_does_not_prove_where_it_stands_never_starts_again",
        unproven_position,
    ),
    (
        "a_cancel_asked_for_again_keeps_the_checkpoint_of_the_stop",
        cancel_again,
    ),
    (
        "no_text_from_a_file_a_worker_or_a_caller_passes_on_unbounded",
        every_text_bounded,
    ),
    (
        "a_run_whose_log_is_lost_or_ends_in_what_begins_no_event_is_damaged",
        lost_logs,
    ),
    (
        "a_run_made_under_freer_limits_keeps_its_state_but_is_not_continued_under_stricter_ones",
        stricter_profile,
    ),
    (
        "a_new_run_ended_hard_at_any_write_is_interrupted_and_continues",
        crash_new_run,
    ),
    (
        "a_continued_run_ended_hard_at_any_write_is_interrupted_and_continues",
        crash_resumed_run,
    ),
    (
        "a_run_with_an_adapter_ended_hard_at_any_write_continues",
        crash_adapter_run,
    ),
    (
        "a_worker_ended_while_it_writes_a_checkpoint_leaves_a_run_that_continues",
        worker_ended_while_writing,
    ),
    (
        "a_run_with_more_checkpoints_than_a_folder_may_list_is_finished",
        many_checkpoints,
    ),
    (
        "a_run_looked_at_while_it_computes_is_running_and_never_damaged",
        listed_while_computing,
    ),
    (
        "a_run_whose_record_was_changed_in_any_field_is_damaged",
        changed_record,
    ),
    (
        "a_continued_run_computes_under_the_limits_its_record_names",
        continued_under_the_record,
    ),
    (
        "a_run_is_continued_on_a_computer_with_less_memory",
        continued_with_less_memory,
    ),
    (
        "a_run_whose_lock_cannot_be_opened_is_not_offered_to_continue",
        lock_not_looked_at,
    ),
    (
        "an_answer_of_a_model_reaches_the_caller_token_by_token_and_writes_nothing",
        try_out::passes_the_answer_on,
    ),
    (
        "a_worker_that_breaks_the_rules_of_an_answer_is_ended_with_a_code",
        try_out::ends_a_worker_that_breaks_the_rules,
    ),
    (
        "two_answers_at_a_time_are_each_cancelled_in_the_middle",
        try_out::stops_in_the_middle,
    ),
    (
        "what_cannot_be_tried_out_is_refused_before_a_worker_starts",
        try_out::refuses_before_a_worker_starts,
    ),
    (
        "an_agent_is_told_the_line_and_the_code_of_a_damaged_log_and_nothing_it_says",
        asked_by_agents::damaged_log,
    ),
    (
        "an_agent_is_told_the_code_of_a_failed_run_and_not_its_message",
        asked_by_agents::failed_run,
    ),
    (
        "an_agent_is_shown_the_newest_hundred_runs_and_told_that_there_are_more",
        asked_by_agents::many_runs,
    ),
    (
        "an_agent_reads_at_most_the_last_five_hundred_lines_of_a_log",
        asked_by_agents::long_log,
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_1",
        || state_table(crate::run_cases::Lock::Free, 0),
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_2",
        || state_table(crate::run_cases::Lock::Free, 1),
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_3",
        || state_table(crate::run_cases::Lock::Free, 2),
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_4",
        || state_table(crate::run_cases::Lock::Free, 3),
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_5",
        || state_table(crate::run_cases::Lock::Free, 4),
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_6",
        || state_table(crate::run_cases::Lock::Free, 5),
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_7",
        || state_table(crate::run_cases::Lock::Free, 6),
    ),
    (
        "every_combination_of_the_files_of_a_free_run_has_the_state_of_the_one_table_part_8",
        || state_table(crate::run_cases::Lock::Free, 7),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_1",
        || state_table(crate::run_cases::Lock::Held, 0),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_2",
        || state_table(crate::run_cases::Lock::Held, 1),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_3",
        || state_table(crate::run_cases::Lock::Held, 2),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_4",
        || state_table(crate::run_cases::Lock::Held, 3),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_5",
        || state_table(crate::run_cases::Lock::Held, 4),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_6",
        || state_table(crate::run_cases::Lock::Held, 5),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_7",
        || state_table(crate::run_cases::Lock::Held, 6),
    ),
    (
        "every_combination_of_the_files_of_a_held_run_has_the_state_of_the_one_table_part_8",
        || state_table(crate::run_cases::Lock::Held, 7),
    ),
];

/// Every event of `job` and how it ended; fails if it does not end within `limit`.
fn finish_within(job: &JobHandle, limit: Duration) -> (Vec<Event>, JobEnd) {
    let deadline = Instant::now() + limit;
    let mut events = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match job.next(left) {
            Some(JobMessage::Event(event)) => events.push(event),
            Some(JobMessage::Ended(end)) => return (events, end),
            Some(
                other @ (JobMessage::LeftOver(_) | JobMessage::Output(_) | JobMessage::Machine(_)),
            ) => {
                panic!("unexpected: {other:?}")
            }
            None => panic!("the job did not end within {limit:?}; events so far: {events:?}"),
        }
    }
}

/// Whether the lock on the file at `path` is free within `limit`, which means that the
/// process that held it has ended.
fn lock_frees(path: &std::path::Path, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if let Ok(file) = fs::OpenOptions::new().write(true).open(path)
            && file.try_lock().is_ok()
        {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn fake(mode: &str) -> WorkerProgram {
    WorkerProgram {
        program: std::env::current_exe().unwrap(),
        arguments: vec!["--fake-worker".into(), mode.into()],
    }
}

/// A project from the template, with the core of `mode`.
struct Lab {
    scratch: Scratch,
    project: Project,
    recipe: Recipe,
}

impl Lab {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), fake("good")));
        let project = core
            .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
            .unwrap();
        let recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
        Self {
            scratch,
            project,
            recipe,
        }
    }

    fn core(&self, mode: &str) -> Core {
        self.core_with(mode, |_| {})
    }

    fn core_with(&self, mode: &str, adjust: impl FnOnce(&mut CoreConfig)) -> Core {
        let mut config = config(&self.scratch.path("settings"), fake(mode));
        adjust(&mut config);
        Core::new(config)
    }

    fn start(&self, core: &Core, stop_after: Option<u64>) -> JobHandle {
        let options = RunOptions {
            confirm_free: false,
            stop_after,
            allow_other_device: false,
        };
        core.start_run(&self.project, &self.recipe, options)
            .unwrap()
    }

    fn run_path(&self, run_id: &str) -> PathBuf {
        self.project.folder.join("runs").join(run_id)
    }

    fn log(&self, run_id: &str) -> EventLog {
        EventLog::load(&self.run_path(run_id).join("events.jsonl"), 1 << 24).unwrap()
    }

    fn run_count(&self) -> usize {
        fs::read_dir(self.project.folder.join("runs"))
            .map(|entries| entries.count())
            .unwrap_or(0)
    }
}

/// Every event of `job` and how it ended.
fn finish(job: &JobHandle) -> (Vec<Event>, JobEnd) {
    let mut events = Vec::new();
    let end = job.wait_with(&mut |message| match message {
        JobMessage::Event(event) => events.push(event.clone()),
        other => panic!("unexpected: {other:?}"),
    });
    (events, end)
}

fn failed_with(end: &JobEnd, code: &str) -> String {
    match end {
        JobEnd::Failed(failure) => {
            assert_eq!(failure.code, code, "{failure}");
            failure.message.clone()
        }
        other => panic!("expected the code {code}, got {other:?}"),
    }
}

/// The messages of a job read with every timeout: none panics, the longest waits for the
/// next message, and after the end each answers the end at once.
fn every_timeout() {
    let lab = Lab::new("timeouts");
    let core = lab.core("good");
    let job = lab.start(&core, None);
    for timeout in [Duration::ZERO, Duration::from_nanos(1)] {
        let _ = job.next(timeout);
    }
    let end = loop {
        match job.next(Duration::MAX) {
            Some(JobMessage::Ended(end)) => break end,
            Some(JobMessage::Event(_)) => {}
            Some(
                other @ (JobMessage::LeftOver(_) | JobMessage::Output(_) | JobMessage::Machine(_)),
            ) => {
                panic!("unexpected: {other:?}")
            }
            None => panic!("a wait without a limit ended without a message"),
        }
    };
    assert_eq!(end, JobEnd::Finished);
    for timeout in [
        Duration::ZERO,
        Duration::from_nanos(1),
        Duration::from_secs(u64::MAX),
        Duration::MAX,
    ] {
        let asked = Instant::now();
        assert_eq!(job.next(timeout), Some(JobMessage::Ended(JobEnd::Finished)));
        assert!(asked.elapsed() < Duration::from_secs(5), "{timeout:?}");
    }
}

fn honest_run() {
    let lab = Lab::new("honest");
    let core = lab.core("good");
    let job = lab.start(&core, None);
    let (events, end) = finish(&job);
    assert_eq!(end, JobEnd::Finished);
    let log = lab.log(job.run_id());
    assert_eq!(log.events, events);
    assert_eq!(log.status(), RunStatus::Finished);
    assert_eq!(log.last_step(), Some(30));
    let checkpoints: Vec<u64> = log
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Checkpoint { step, .. } => Some(*step),
            _ => None,
        })
        .collect();
    assert_eq!(checkpoints, [10, 20, 30]);
    let manifest = RunManifest::from_json(
        &fs::read(lab.run_path(job.run_id()).join("manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(manifest.run_id, job.run_id());
    assert_eq!(manifest.engine.name, "fake");
    assert_eq!(manifest.device, DEVICE);
    assert_eq!(manifest.recipe_sha256, lab.recipe.fingerprint().unwrap());
    let runs = core.runs(&lab.project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, RunState::Finished);
    assert_eq!(runs[0].steps, Some(30));
    let detail = core.run_detail(&lab.project, job.run_id()).unwrap();
    assert_eq!(detail.manifest, manifest);
    // The graph of the run is the one it was computed from, also after the project moved on.
    let trained = core.load_graph(&lab.project, &lab.recipe.graph).unwrap();
    let mut changed = trained.clone();
    changed.name = "changed".to_owned();
    core.save_graph(
        &lab.project,
        &lab.recipe.graph,
        &changed,
        GraphWrite::Replace,
    )
    .unwrap();
    let kept = core.run_graph(&lab.project, job.run_id()).unwrap();
    assert_eq!(kept, Some(trained));
    let error = core.run_graph(&lab.project, "run-of-nobody").unwrap_err();
    assert_eq!(error.code(), "EL-CORE-006", "{error}");
    let error = core
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-007", "{error}");
}

fn stop_and_resume() {
    let lab = Lab::new("stop");
    let core = lab.core("good");
    let job = lab.start(&core, Some(10));
    let (_, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let log = lab.log(&run);
    assert_eq!(log.status(), RunStatus::Cancelled);
    assert_eq!(log.last_step(), Some(10));
    let resumed = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    let (events, end) = finish(&resumed);
    assert_eq!(end, JobEnd::Finished);
    assert!(
        matches!(events[0], Event::Started { step: 10, .. }),
        "{events:?}"
    );
    let log = lab.log(&run);
    assert_eq!(log.status(), RunStatus::Finished);
    let starts = log
        .events
        .iter()
        .filter(|event| matches!(event, Event::Started { .. }))
        .count();
    assert_eq!(starts, 2);
    // Each segment wrote into a folder of its own.
    let folders = fs::read_dir(lab.run_path(&run).join("checkpoints"))
        .unwrap()
        .count();
    assert_eq!(folders, 2);
}

fn torn_tail() {
    let lab = Lab::new("torn");
    let core = lab.core("good");
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let events = lab.run_path(job.run_id()).join("events.jsonl");
    let mut bytes = fs::read(&events).unwrap();
    bytes.extend_from_slice(b"{\"event\":\"step\",\"st");
    fs::write(&events, &bytes).unwrap();
    let runs = core.runs(&lab.project).unwrap();
    assert_eq!(runs[0].state, RunState::Interrupted);
    let resumed = core
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Finished);
    let side = fs::read(lab.run_path(job.run_id()).join("events.torn-1.jsonl")).unwrap();
    assert_eq!(side, b"{\"event\":\"step\",\"st");
    assert_eq!(lab.log(job.run_id()).status(), RunStatus::Finished);
}

/// The lines a power cut takes back can stay as zeros: the run stands at its last checkpoint
/// and goes on from there.
fn zeros_after_a_power_cut() {
    let lab = Lab::new("zeros");
    let core = lab.core("good");
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let events_path = lab.run_path(&run).join("events.jsonl");
    let mut events = read_events(&lab, &run);
    let stop = events.pop().unwrap();
    write_events(&lab, &run, &events);
    let mut bytes = fs::read(&events_path).unwrap();
    let zeros = vec![0; stop.to_line().unwrap().len()];
    bytes.extend_from_slice(&zeros);
    fs::write(&events_path, &bytes).unwrap();
    let summary = listed(&lab, &core, &run);
    assert_eq!(summary.state, RunState::Interrupted, "{summary:?}");
    assert_eq!(summary.checkpoint_step, Some(10));
    let resumed = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Finished);
    let side = fs::read(lab.run_path(&run).join("events.torn-1.jsonl")).unwrap();
    assert_eq!(side, zeros);
    assert_eq!(lab.log(&run).status(), RunStatus::Finished);
}

fn busy_run() {
    let lab = Lab::new("busy");
    // The worker does not finish before it is cancelled, however long the checks below take.
    let core = lab.core("until-cancel");
    let job = lab.start(&core, None);
    loop {
        match job.next(Duration::from_secs(20)) {
            Some(JobMessage::Event(Event::Step { .. })) => break,
            Some(JobMessage::Event(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    let error = core
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-005", "{error}");
    // Another core, as another program would see it, finds the run in use.
    let other = lab.core("good");
    let summary = &other.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Running, "{summary:?}");
    assert_eq!(summary.problem, None);
    core.cancel_job(job.job()).unwrap();
    let (_, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    let error = core.cancel_job(easylabs_core::JobId(999)).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-020");
}

fn two_runs() {
    let lab = Lab::new("two");
    let core = lab.core("slow");
    let first = lab.start(&core, None);
    let second = lab.start(&core, None);
    assert_ne!(first.run_id(), second.run_id());
    let (first_events, first_end) = finish(&first);
    let (second_events, second_end) = finish(&second);
    assert_eq!(first_end, JobEnd::Finished);
    assert_eq!(second_end, JobEnd::Finished);
    assert_eq!(lab.log(first.run_id()).events, first_events);
    assert_eq!(lab.log(second.run_id()).events, second_events);
    assert_eq!(first_events.len(), second_events.len());
    assert_eq!(lab.run_count(), 2);
}

/// A time of the core that no case of a test waits out: far beyond the limit of a scenario.
const PATIENT: Duration = Duration::from_secs(3_600);

fn rule_breakers() {
    let lab = Lab::new("rules");
    for (mode, code, detail) in [
        ("garbage", "EL-CORE-011", "this is not a line"),
        ("huge-line", "EL-CORE-011", "longer than"),
        ("wrong-step", "EL-CORE-014", "step 3 does not follow step 1"),
        ("late-counts", "EL-CORE-014", "right after the start"),
        ("bad-checksum", "EL-CORE-015", "checksum"),
        (
            "escape-checkpoint",
            "EL-CORE-014",
            "inside the project folder",
        ),
        ("foreign-checkpoint", "EL-CORE-015", "the core expects"),
        ("lying-finished", "EL-CORE-014", "finished at step 30"),
        ("failed-event", "EL-CORE-014", "failure message"),
        ("exit-early", "EL-CORE-013", "fake worker gave up"),
        ("panic", "EL-CORE-013", "fake worker panics on purpose"),
        ("crash-mid-line", "EL-CORE-013", "in the middle of a line"),
        ("abort", "EL-CORE-013", "stopped before it was done"),
    ] {
        // Each case ends by what the worker does: a line or the end of its process, never a
        // time of the core. A worker that ends by `abort` is held by the error reporting of
        // Windows for seconds, longer on a busy machine; times that cannot run out first keep
        // the outcome from depending on the clock. The test program stops a scenario that does
        // not end within its limit.
        let core = lab.core_with(mode, |config| {
            config.times.greeting = PATIENT;
            config.times.silence = PATIENT;
            config.times.exit = PATIENT;
        });
        let job = lab.start(&core, None);
        let (_, end) = finish(&job);
        let message = failed_with(&end, code);
        assert!(message.contains(detail), "{mode}: {message}");
        // What the core passes on and writes is cleaned and bounded.
        assert!(message.len() <= 16_384, "{mode}: {} bytes", message.len());
        assert!(
            !message
                .chars()
                .any(|character| character.is_control() && !matches!(character, '\n' | '\t')),
            "{mode}: {message}"
        );
        let log = lab.log(job.run_id());
        assert_eq!(log.status(), RunStatus::Failed, "{mode}");
        match log.events.last() {
            Some(Event::Failed {
                code: logged, step, ..
            }) => {
                assert_eq!(logged, code, "{mode}");
                assert_eq!(*step, if mode == "exit-early" { 2 } else { 1 }, "{mode}");
            }
            other => panic!("{mode}: {other:?}"),
        }
    }
}

fn early_failures() {
    let lab = Lab::new("early");
    for (mode, code) in [
        ("silent", "EL-CORE-013"),
        ("wrong-run-id", "EL-CORE-014"),
        ("bad-code", "EL-CORE-011"),
    ] {
        let core = lab.core(mode);
        let job = lab.start(&core, None);
        let (events, end) = finish(&job);
        failed_with(&end, code);
        assert!(events.is_empty(), "{mode}: {events:?}");
        assert_eq!(lab.run_count(), 0, "{mode}");
    }
}

fn hang_before_hello() {
    let lab = Lab::new("no-hello");
    let core = lab.core_with("hang-before-hello", |config| {
        config.times.greeting = Duration::from_secs(2);
    });
    let started = Instant::now();
    let job = lab.start(&core, None);
    // Before its start the run has no manifest and no log yet: it is running, not damaged.
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Running, "{summary:?}");
    assert_eq!(summary.problem, None);
    let (_, end) = finish(&job);
    failed_with(&end, "EL-CORE-012");
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(lab.run_count(), 0);
}

fn hang_after_start() {
    let lab = Lab::new("ignores-cancel");
    let core = lab.core_with("hang-after-start", |config| {
        config.times.cancel = Duration::from_secs(1);
    });
    let job = lab.start(&core, None);
    loop {
        match job.next(Duration::from_secs(20)) {
            Some(JobMessage::Event(Event::Step { .. })) => break,
            Some(JobMessage::Event(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    let asked = Instant::now();
    job.cancel();
    let (_, end) = finish(&job);
    assert_eq!(end, JobEnd::Cancelled);
    assert!(
        asked.elapsed() < Duration::from_secs(10),
        "{:?}",
        asked.elapsed()
    );
    let log = lab.log(job.run_id());
    assert_eq!(log.events.last(), Some(&Event::Cancelled { step: 1 }));
}

fn drop_core() {
    let lab = Lab::new("drop");
    let core = lab.core_with("hang-after-start", |config| {
        config.times.cancel = Duration::from_secs(1);
    });
    let job = lab.start(&core, None);
    loop {
        match job.next(Duration::from_secs(20)) {
            Some(JobMessage::Event(Event::Step { .. })) => break,
            Some(JobMessage::Event(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    let asked = Instant::now();
    drop(core);
    assert!(
        asked.elapsed() < Duration::from_secs(10),
        "{:?}",
        asked.elapsed()
    );
    assert_eq!(job.wait_with(&mut |_| {}), JobEnd::Cancelled);
    let log = lab.log(job.run_id());
    assert_eq!(log.events.last(), Some(&Event::Cancelled { step: 1 }));
}

fn other_device() {
    let lab = Lab::new("device");
    let first = lab.core("good");
    let job = lab.start(&first, Some(10));
    assert_eq!(job.steps(), lab.recipe.steps);
    assert_eq!(job.recorded_device(), None);
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let events = lab.run_path(&run).join("events.jsonl");
    let before = fs::read(&events).unwrap();
    let consent = |stop_after| RunOptions {
        allow_other_device: true,
        stop_after,
        ..RunOptions::default()
    };

    // On another device the numbers of a run may differ from those of a run in one piece:
    // without consent the run is not continued there, and it is left as it was.
    let other = lab.core("other-device");
    let refused = other
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    let (seen, end) = finish(&refused);
    assert!(seen.is_empty(), "{seen:?}");
    let message = failed_with(&end, "EL-CORE-026");
    assert!(
        message.contains(DEVICE) && message.contains(OTHER_DEVICE),
        "{message}"
    );
    assert_eq!(fs::read(&events).unwrap(), before);
    let summary = &other.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Cancelled, "{:?}", summary.problem);
    // Nor does the refused segment leave a folder of checkpoints the log does not name.
    assert!(!lab.run_path(&run).join("checkpoints/part2").exists());

    // With consent it continues there, and the caller learns of the move.
    let moved = other
        .resume_run(&lab.project, &run, consent(Some(20)))
        .unwrap();
    assert_eq!(moved.steps(), lab.recipe.steps);
    assert_eq!(moved.recorded_device(), Some(DEVICE));
    let (seen, end) = finish(&moved);
    assert_eq!(end, JobEnd::Cancelled);
    assert!(
        matches!(&seen[0], Event::Started { device, .. } if device == OTHER_DEVICE),
        "{seen:?}"
    );

    // From now on the run continues from a checkpoint of the other device: going back
    // is a move again, staying is not.
    let back = first
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    failed_with(&finish(&back).1, "EL-CORE-026");
    let stay = other
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&stay).1, JobEnd::Finished);

    // The log records the device of every segment.
    let devices: Vec<String> = lab
        .log(&run)
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Started { device, .. } => Some(device.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(devices, [DEVICE, OTHER_DEVICE, OTHER_DEVICE]);
}

fn new_driver() {
    let lab = Lab::new("driver");
    let before = lab.core("old-driver");
    let job = lab.start(&before, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();

    // The driver of the card was updated meanwhile: nobody has to agree to anything.
    let after = lab.core("new-driver");
    let resumed = after
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Finished);
    let devices: Vec<String> = lab
        .log(&run)
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Started { device, .. } => Some(device.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(devices, CARD_DRIVERS);
}

fn other_engine() {
    let lab = Lab::new("engine");
    // A core that is dropped cancels its jobs, so each core lives as long as its job.
    let first = lab.core("good");
    let job = lab.start(&first, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let events = lab.run_path(job.run_id()).join("events.jsonl");
    let before = fs::read(&events).unwrap();
    let core = lab.core("other-engine");
    let resumed = core
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap();
    let (_, end) = finish(&resumed);
    let message = failed_with(&end, "EL-CORE-016");
    assert!(
        message.contains("fake 1.0") && message.contains("other 1.0"),
        "{message}"
    );
    assert_eq!(fs::read(&events).unwrap(), before);
}

fn resume_after_crash() {
    let lab = Lab::new("crash");
    let crashing = lab.core("exit-after-checkpoint");
    let job = lab.start(&crashing, None);
    let (_, end) = finish(&job);
    failed_with(&end, "EL-CORE-013");
    let summary = &crashing.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Failed);
    assert_eq!(summary.checkpoint_step, Some(10));
    assert_eq!(summary.last_step, Some(12));
    let good = lab.core("good");
    let resumed = good
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap();
    let (events, end) = finish(&resumed);
    assert_eq!(end, JobEnd::Finished);
    assert!(
        matches!(events[0], Event::Started { step: 10, .. }),
        "{events:?}"
    );
    assert_eq!(lab.log(job.run_id()).status(), RunStatus::Finished);
}

fn failure_cleaned() {
    let lab = Lab::new("failure");
    let core = lab.core("failure");
    let job = lab.start(&core, None);
    let (_, end) = finish(&job);
    let JobEnd::Failed(failure) = end else {
        panic!("{end:?}");
    };
    assert_eq!(failure.code, "EL-API-403");
    assert_eq!(
        failure.node.as_ref().map(|node| node.as_str()),
        Some("hidden")
    );
    assert!(!failure.message.chars().any(char::is_control), "{failure}");
    match lab.log(job.run_id()).events.last() {
        Some(Event::Failed {
            step,
            code,
            message,
        }) => {
            assert_eq!((*step, code.as_str()), (1, "EL-API-403"));
            assert!(!message.chars().any(char::is_control), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

fn export_needs_weights() {
    let lab = Lab::new("export");
    let target = lab.scratch.path("export");
    // The run failed before its first checkpoint.
    let failing = lab.core("failure");
    let job = lab.start(&failing, None);
    let _ = finish(&job);
    let error = failing
        .export_run(
            &lab.project,
            job.run_id(),
            &target,
            &ExportOptions::default(),
        )
        .unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-036", "{error}");
    assert!(!target.exists());
    // The checkpoint has the checksum the log records, but it is not a weight file.
    let crashing = lab.core("exit-after-checkpoint");
    let job = lab.start(&crashing, None);
    let _ = finish(&job);
    let error = crashing
        .export_run(
            &lab.project,
            job.run_id(),
            &target,
            &ExportOptions::default(),
        )
        .unwrap_err();
    assert!(error.code().starts_with("EL-WEIGHTS-00"), "{error}");
    assert!(!target.exists());
    assert_eq!(
        fs::read_dir(lab.scratch.path("")).unwrap().count(),
        2,
        "only the settings and the project are there"
    );
}

fn export_only_reads() {
    use crate::run_cases;
    let lab = Lab::new("export-read-only");
    let crashing = lab.core("exit-after-checkpoint");
    let job = lab.start(&crashing, None);
    let run = job.run_id().to_owned();
    let _ = finish(&job);
    drop((job, crashing));
    let lock = lab.run_path(&run).join("run.lock");
    let stranger = Core::new(config(&lab.scratch.path("other-settings"), fake("good")));
    let project = stranger.open_project(&lab.project.folder).unwrap();
    assert_eq!(project.effective.profile(), None);
    let export = |core: &Core, project: &Project| {
        let target = lab.scratch.path("export");
        let options = ExportOptions::default();
        core.export_run(project, &run, &target, &options)
            .unwrap_err()
    };
    // The checkpoint is no weight file, so every export gets that far and ends there.
    let error = export(&stranger, &project);
    assert!(error.code().starts_with("EL-WEIGHTS-00"), "{error}");
    // A run that came without its lock file gets none.
    fs::remove_file(&lock).unwrap();
    let before = run_cases::snapshot(&lab.run_path(&run));
    let error = export(&stranger, &project);
    assert!(error.code().starts_with("EL-WEIGHTS-00"), "{error}");
    assert!(!lock.exists());
    assert_eq!(run_cases::snapshot(&lab.run_path(&run)), before);
    // In a project the user allowed, the export makes the lock, so that no job goes on with
    // the run meanwhile.
    let error = export(&lab.core("good"), &lab.project);
    assert!(error.code().starts_with("EL-WEIGHTS-00"), "{error}");
    assert!(lock.exists());
    // A run somebody works on is not exported by a reader either.
    let held = run_cases::hold(&lab.run_path(&run));
    let error = export(&stranger, &project);
    assert_eq!(error.code(), "EL-CORE-005", "{error}");
    drop(held);
}

fn odd_left_over() {
    // Nobody holds the file when the job ends: it goes with the staging folder, and no message
    // names a file that is gone.
    let (lab, run, left) = left_over_of_a_job("odd-left-over-free", |_| None);
    assert_eq!(left, []);
    assert!(!lab.run_path(&run).join("staging").exists());
    // Something keeps the file until after the end: one message, with the place it has.
    if !crate::common::links::rights_bind(&lab.run_path(&run)) {
        return;
    }
    let (lab, run, left) = left_over_of_a_job("odd-left-over-held", |path| Some(held(path)));
    let named: Vec<&str> = left.iter().map(|stays| stays.shown.as_str()).collect();
    let expected = format!("runs/{run}/staging/step1.safetensors.partial");
    assert_eq!(named, [expected.as_str()], "{left:?}");
    assert!(left[0].reason.contains("a scanner holds it"), "{left:?}");
    let path = lab.run_path(&run).join("staging/step1.safetensors.partial");
    assert_eq!(fs::read(path).unwrap(), b"half");
}

/// What keeps a file from being removed for as long as it lives: on Windows another program
/// that has it open.
#[cfg(windows)]
type Held = fs::File;

/// Elsewhere a file that is open can be removed, but not out of a folder nobody may change:
/// this folder.
#[cfg(not(windows))]
struct Held(PathBuf);

#[cfg(not(windows))]
impl Drop for Held {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

/// Keeps everyone from removing `path`.
#[cfg(windows)]
fn held(path: &Path) -> Held {
    use std::os::windows::fs::OpenOptionsExt;

    // Others may read and write the file, but not delete it.
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(path)
        .unwrap()
}

/// Keeps everyone from removing `path`.
#[cfg(not(windows))]
fn held(path: &Path) -> Held {
    use std::os::unix::fs::PermissionsExt;
    let folder = path.parent().unwrap().to_owned();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    Held(folder)
}

/// Lets a worker leave a temporary file with a name of its own in the staging folder and fail;
/// `hold` may open the file before the worker goes on, and what it returns lives until the job
/// has ended. Returns the lab, the run and the files the job reported.
fn left_over_of_a_job(
    name: &str,
    hold: impl Fn(&Path) -> Option<Held>,
) -> (Lab, String, Vec<LeftOver>) {
    let lab = Lab::new(name);
    let core = lab.core("odd-left-over");
    let job = lab.start(&core, None);
    let path = lab
        .run_path(job.run_id())
        .join("staging/step1.safetensors.partial");
    let mut left = Vec::new();
    let mut holder = None;
    let end = job.wait_with(&mut |message| match message {
        // The core has handled the message about the file, which came before this one.
        JobMessage::Event(Event::Checkpoint { .. }) => {
            assert_eq!(fs::read(&path).unwrap(), b"half");
            holder = hold(&path);
            fs::write(lab.project.folder.join("go"), b"").unwrap();
        }
        JobMessage::LeftOver(stays) => left.push(stays.clone()),
        _ => {}
    });
    drop(holder);
    failed_with(&end, "EL-TEST-002");
    let run = job.run_id().to_owned();
    (lab, run, left)
}

fn cap_bites() {
    let lab = Lab::new("cap");
    let small = lab.core_with("allocate", |config| {
        config.hardware = Hardware { memory_mib: 256 };
    });
    let (_, end) = finish(&lab.start(&small, None));
    if cfg!(target_os = "macos") {
        // The system refuses nothing there, so the cap ended the worker, and the message says why.
        let message = failed_with(&end, "EL-CORE-032");
        assert!(message.contains("more than the 64 MiB"), "{message}");
    } else {
        let message = failed_with(&end, "EL-TEST-001");
        assert!(message.contains("refused"), "{message}");
    }
    let large = lab.core("allocate");
    let (_, end) = finish(&lab.start(&large, None));
    let message = failed_with(&end, "EL-TEST-001");
    assert!(message.contains("granted"), "{message}");
}

/// The longest silence of the workers of [`evaluating_lab`].
const SHORT_SILENCE: Duration = Duration::from_secs(3);

/// A lab with a finished run, and a core whose worker evaluates in the way `mode` and may be
/// silent for [`SHORT_SILENCE`]; the time for the answer to a short order is over at once.
fn evaluating_lab(mode: &str) -> (Lab, Core, String) {
    let lab = Lab::new(mode);
    let run = finished_run(&lab, &lab.core("good"));
    let core = lab.core_with(mode, |config| {
        config.times.answer = Duration::ZERO;
        config.times.silence = SHORT_SILENCE;
    });
    (lab, core, run)
}

fn slow_evaluation() {
    let (lab, core, run) = evaluating_lab("evaluate-slow");
    let mut reports = Vec::new();
    let began = Instant::now();
    let report = core
        .evaluate_run_cancellable(
            &lab.project,
            &run,
            &EvaluateOptions::split("train"),
            &mut |progress| reports.push((progress.done_batches, progress.total_batches)),
            &|| false,
        )
        .unwrap();
    // It took longer than a worker may be silent, and nobody ended it.
    assert!(began.elapsed() > SHORT_SILENCE);
    assert_eq!(report.loss.to_bits(), 1.5_f64.to_bits());
    assert_eq!(report.batches, 8);
    let expected: Vec<(u64, u64)> = (0..=8).map(|done| (done, 8)).collect();
    assert_eq!(reports, expected);
}

fn broken_evaluations() {
    for (mode, code, says) in [
        ("evaluate-stuck", "EL-CORE-012", "evaluates"),
        ("evaluate-backwards", "EL-CORE-011", "0 of 8 parts"),
    ] {
        let (lab, core, run) = evaluating_lab(mode);
        let began = Instant::now();
        let error = core
            .evaluate_run(&lab.project, &run, &EvaluateOptions::split("train"))
            .unwrap_err();
        assert_eq!(error.code(), code, "{mode}: {error}");
        assert!(error.to_string().contains(says), "{mode}: {error}");
        let took = began.elapsed();
        assert!(took < Duration::from_secs(60), "{mode}: {took:?}");
        // The run is what it was.
        assert_eq!(lab.log(&run).status(), RunStatus::Finished);
    }
}

fn silent_worker() {
    let lab = Lab::new("silent");
    let core = lab.core_with("silent-with-child", |config| {
        config.times.silence = Duration::from_secs(2);
        config.times.cancel = Duration::from_secs(1);
    });
    let started = Instant::now();
    let job = lab.start(&core, None);
    let (events, end) = finish_within(&job, Duration::from_secs(90));
    let message = failed_with(&end, "EL-CORE-012");
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "{:?}",
        started.elapsed()
    );
    assert!(message.contains("trains"), "{message}");
    assert!(
        matches!(events.last(), Some(Event::Failed { step: 1, .. })),
        "{events:?}"
    );
    // The child the worker started ended with it: its lock on a file is free again.
    let lock = lab.project.folder.join("child.lock");
    assert!(lock.exists());
    assert!(
        lock_frees(&lock, Duration::from_secs(20)),
        "the child of the worker still runs"
    );
    let log = lab.log(job.run_id());
    assert_eq!(log.status(), RunStatus::Failed);
    assert_eq!(log.events, events);
    assert_eq!(core.runs(&lab.project).unwrap()[0].state, RunState::Failed);
    // The run is left in a state that can be continued.
    let good = lab.core("good");
    let resumed = good
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap();
    let (events, end) = finish_within(&resumed, Duration::from_secs(90));
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert_eq!(lab.log(job.run_id()).status(), RunStatus::Finished);
}

/// A graph whose check order is far larger than the buffer of a pipe.
fn large_graph() -> easylabs_ir::Graph {
    let limits = easylabs_ir::SafetyProfile::Learning
        .limits(&crate::common::hardware())
        .graph;
    let note = "n".repeat(limits.max_text_bytes / 2);
    let nodes: Vec<serde_json::Value> = (0..limits.max_nodes)
        .map(|index| {
            let mut node = serde_json::json!({
                "id": format!("n{index}"),
                "block": "std.gelu",
                "params": {"note": note},
            });
            if index > 0 {
                node["inputs"] =
                    serde_json::json!({"x": {"node": format!("n{}", index - 1), "port": "out"}});
            }
            node
        })
        .collect();
    let last = limits.max_nodes - 1;
    let graph = serde_json::json!({
        "schema_version": 1,
        "name": "large",
        "nodes": nodes,
        "outputs": [{"node": format!("n{last}"), "port": "out"}],
    });
    easylabs_ir::Graph::from_json(&serde_json::to_vec(&graph).unwrap()).unwrap()
}

fn deaf_worker() {
    let lab = Lab::new("deaf");
    let core = lab.core_with("deaf", |config| {
        config.times.answer = Duration::from_secs(2);
        config.times.exit = Duration::from_secs(1);
    });
    let graph = large_graph();
    assert!(serde_json::to_vec(&graph).unwrap().len() > 200_000);
    let asked = Instant::now();
    let error = core.check_graph(&lab.project, &graph).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-012", "{error}");
    assert!(
        asked.elapsed() < Duration::from_secs(30),
        "{:?}",
        asked.elapsed()
    );
}

/// The events of the log of `run`, read with the rules of `easylabs-ir` alone.
fn read_events(lab: &Lab, run: &str) -> Vec<Event> {
    lab.log(run).events
}

/// Writes the log of `run` anew with every start bound to the record `manifest`, and the
/// first start on the device it names, as a log of a run whose record and copies were
/// changed together would have to be.
fn rebind(lab: &Lab, run: &str, manifest: &RunManifest) {
    let mut first = true;
    let events: Vec<Event> = read_events(lab, run)
        .into_iter()
        .map(|event| match event {
            Event::Started {
                schema_version,
                run_id,
                step,
                device,
                ..
            } => Event::Started {
                schema_version,
                run_id,
                step,
                device: if std::mem::take(&mut first) {
                    manifest.device.clone()
                } else {
                    device
                },
                inputs_sha256: Some(manifest.record_fingerprint().unwrap()),
            },
            other => other,
        })
        .collect();
    write_events(lab, run, &events);
}

/// Replaces the log of `run` with `events`, each one a well-formed line.
fn write_events(lab: &Lab, run: &str, events: &[Event]) {
    let text: String = events
        .iter()
        .map(|event| event.to_line().unwrap())
        .collect();
    fs::write(lab.run_path(run).join("events.jsonl"), text).unwrap();
}

/// The core reports `run` as damaged with `code`: never as finished, not shown as a
/// result, not continued.
fn assert_damaged(lab: &Lab, core: &Core, run: &str, code: &str, what: &str) {
    let summary = core
        .runs(&lab.project)
        .unwrap()
        .into_iter()
        .find(|summary| summary.run_id == run)
        .unwrap();
    assert_eq!(summary.state, RunState::Damaged, "{what}");
    let problem = summary
        .problem
        .as_ref()
        .unwrap_or_else(|| panic!("{what}: the run is listed without a problem: {summary:?}"));
    assert_eq!(problem.code, code, "{what}: {problem}");
    let error = core.run_detail(&lab.project, run).unwrap_err();
    assert_eq!(error.code(), code, "{what}: {error}");
    let error = core
        .resume_run(&lab.project, run, RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), code, "{what}: {error}");
}

fn forged_finish() {
    let lab = Lab::new("forged-finish");
    let core = lab.core("good");
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let mut events = read_events(&lab, &run);
    assert_eq!(events.last(), Some(&Event::Cancelled { step: 10 }));
    // The last line replaced: 10 of the 30 planned steps, reported as finished.
    *events.last_mut().unwrap() = Event::Finished {
        step: 10,
        loss: 0.1,
    };
    write_events(&lab, &run, &events);
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-IR-235",
        "a finish before the planned steps",
    );
    let message = core.run_detail(&lab.project, &run).unwrap_err().to_string();
    assert!(message.contains("30"), "{message}");
}

fn unproven_finish() {
    let lab = Lab::new("unproven-finish");
    let core = lab.core("good");
    let job = lab.start(&core, None);
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let run = job.run_id().to_owned();
    let Some(Event::Checkpoint { file, .. }) = read_events(&lab, &run)
        .into_iter()
        .rev()
        .find(|event| matches!(event, Event::Checkpoint { .. }))
    else {
        panic!("no checkpoint");
    };
    let checkpoint = lab.run_path(&run).join(&file);
    let original = fs::read(&checkpoint).unwrap();
    fs::remove_file(&checkpoint).unwrap();
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-CORE-025",
        "the checkpoint of the last step is gone",
    );
    let mut changed = original.clone();
    changed[0] ^= 1;
    fs::write(&checkpoint, &changed).unwrap();
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-CORE-025",
        "the checkpoint of the last step changed",
    );
    fs::write(&checkpoint, &original).unwrap();
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Finished, "{summary:?}");
    assert_eq!(summary.problem, None);
    assert!(core.run_detail(&lab.project, &run).is_ok());
}

fn broken_logs() {
    let lab = Lab::new("broken-logs");
    let core = lab.core("good");
    // One run in two segments: stopped after 10 and after 20 steps.
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let options = RunOptions {
        confirm_free: false,
        stop_after: Some(20),
        allow_other_device: false,
    };
    let resumed = core.resume_run(&lab.project, &run, options).unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Cancelled);
    let honest = read_events(&lab, &run);
    let last_checkpoint = honest
        .iter()
        .rposition(|event| matches!(event, Event::Checkpoint { step: 20, .. }))
        .unwrap();
    let mut cases: Vec<(&str, &str, Vec<Event>)> = Vec::new();
    // The checkpoint of step 20 twice.
    let mut twice = honest.clone();
    twice.insert(last_checkpoint, honest[last_checkpoint].clone());
    cases.push(("the same checkpoint twice", "EL-IR-232", twice));
    // A third segment that starts at the older checkpoint of step 10.
    let mut older = honest.clone();
    older.push(Event::Started {
        schema_version: 1,
        run_id: run.clone(),
        step: 10,
        device: DEVICE.to_owned(),
        inputs_sha256: None,
    });
    cases.push(("a start at an older checkpoint", "EL-IR-232", older));
    // The checkpoint of the second segment named in the folder of the first.
    let mut foreign = honest.clone();
    if let Event::Checkpoint { file, .. } = &mut foreign[last_checkpoint] {
        *file = file.replace("part2", "part1");
    }
    cases.push((
        "a checkpoint in the folder of another segment",
        "EL-IR-235",
        foreign,
    ));
    // A step beyond the 30 steps of the recipe.
    let mut beyond = honest.clone();
    beyond.truncate(last_checkpoint + 1);
    for step in 21..=31 {
        beyond.push(Event::Step {
            step,
            loss: 0.5,
            learning_rate: 0.1,
        });
    }
    cases.push(("a step beyond the plan", "EL-IR-235", beyond));
    for (what, code, events) in cases {
        write_events(&lab, &run, &events);
        assert_damaged(&lab, &core, &run, code, what);
    }
    // Nothing may follow the end of a finished run, not even the rest of a line.
    write_events(&lab, &run, &honest);
    let resumed = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Finished);
    let events_path = lab.run_path(&run).join("events.jsonl");
    let mut bytes = fs::read(&events_path).unwrap();
    bytes.extend_from_slice(b"{\"event\":\"started\"");
    fs::write(&events_path, &bytes).unwrap();
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-IR-232",
        "a torn line after the finish",
    );
}

fn interrupted_run() {
    let lab = Lab::new("interrupted");
    let core = lab.core("good");
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    // The program ended before it could write the final event of the run.
    let mut events = read_events(&lab, &run);
    assert_eq!(events.pop(), Some(Event::Cancelled { step: 10 }));
    write_events(&lab, &run, &events);
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Interrupted, "{summary:?}");
    assert_eq!(summary.checkpoint_step, Some(10));
    assert_eq!(summary.problem, None);
    let detail = core.run_detail(&lab.project, &run).unwrap();
    assert_eq!(detail.summary.state, RunState::Interrupted);
    let resumed = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    let (events, end) = finish(&resumed);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert!(
        matches!(events[0], Event::Started { step: 10, .. }),
        "{events:?}"
    );
    assert_eq!(
        core.runs(&lab.project).unwrap()[0].state,
        RunState::Finished
    );
}

/// A run another version made of a recipe with a start, which it passed over: its files are
/// whole, but it began with random numbers and is not what its recipe says.
fn start_not_continued() {
    let lab = Lab::new("start-not-continued");
    let core = lab.core("good");
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    drop(job);
    let path = lab.run_path(&run);
    let mut recipe = Recipe::from_json(&fs::read(path.join("recipe.json")).unwrap()).unwrap();
    recipe.start = Some(StartWeights::Run {
        run: "run-1".to_owned(),
        step: Some(3),
    });
    fs::write(path.join("recipe.json"), recipe.to_json().unwrap()).unwrap();
    let mut manifest =
        RunManifest::from_json(&fs::read(path.join("manifest.json")).unwrap()).unwrap();
    manifest.recipe_sha256 = recipe.fingerprint().unwrap();
    fs::write(path.join("manifest.json"), manifest.to_json().unwrap()).unwrap();
    rebind(&lab, &run, &manifest);
    let before = read_events(&lab, &run);
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.problem, None, "{summary:?}");
    let error = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .map(|_| ())
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-017", "{error}");
    assert!(error.to_string().contains("starts from"), "{error}");
    assert_eq!(read_events(&lab, &run), before);
    // The run stays in the list, whole.
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.problem, None, "{summary:?}");
}

/// The recipe of `lab` started from the run `run`, at `step` or at its last checkpoint.
fn starting_from(lab: &Lab, run: &str, step: Option<u64>) -> Recipe {
    let mut recipe = lab.recipe.clone();
    recipe.start = Some(StartWeights::Run {
        run: run.to_owned(),
        step,
    });
    recipe
}

/// The checkpoints the log of `run` records: step, file inside the project and checksum.
fn recorded_checkpoints(lab: &Lab, run: &str) -> Vec<(u64, String, String)> {
    read_events(lab, run)
        .into_iter()
        .filter_map(|event| match event {
            Event::Checkpoint { step, file, sha256 } => {
                Some((step, format!("runs/{run}/{file}"), sha256))
            }
            _ => None,
        })
        .collect()
}

/// The weights each order named, as the worker of the mode `record-start` noted them.
fn noted_starts(lab: &Lab) -> Vec<Option<StartJob>> {
    fs::read_to_string(lab.project.folder.join("worker-starts.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The recipe of the lab that trains an adapter on the last checkpoint of the run `run`.
fn adapting(lab: &Lab, run: &str) -> Recipe {
    let mut recipe = starting_from(lab, run, None);
    recipe.adapter = Some(LoraSpec {
        rank: 2,
        alpha: 4.0,
        targets: vec![LoraTarget {
            tensor: "*/weight".to_owned(),
            block: None,
        }],
    });
    recipe
}

fn adapter_recorded() {
    let lab = Lab::new("adapter");
    let core = lab.core("good");
    let first = finished_run(&lab, &core);
    let recipe = adapting(&lab, &first);
    let start = |stop_after| {
        let options = RunOptions {
            stop_after,
            ..RunOptions::default()
        };
        let job = core.start_run(&lab.project, &recipe, options).unwrap();
        (job.run_id().to_owned(), finish(&job).1)
    };
    // In one piece, and stopped once: the adapter lies in the folder of the last segment.
    let (whole, end) = start(None);
    assert_eq!(end, JobEnd::Finished);
    let (stopped, end) = start(Some(12));
    assert_eq!(end, JobEnd::Cancelled);
    let detail = core.run_detail(&lab.project, &stopped).unwrap();
    assert_eq!(detail.log.adapter, None);
    let resumed = core
        .resume_run(&lab.project, &stopped, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Finished);
    drop(resumed);
    for (run, part) in [(&whole, 1), (&stopped, 2)] {
        let detail = core.run_detail(&lab.project, run).unwrap();
        assert_eq!(detail.summary.state, RunState::Finished);
        let record = detail.log.adapter.unwrap();
        assert_eq!(record.file, format!("files/part{part}/adapter.safetensors"));
        let bytes = fs::read(lab.run_path(run).join(&record.file)).unwrap();
        assert_eq!(record.sha256, easylabs_ir::fingerprint(&bytes));
        assert_eq!(record.bytes, bytes.len() as u64);
        assert!(!lab.run_path(run).join("staging").exists());
        assert_eq!(
            fs::read_dir(lab.run_path(run).join("files"))
                .unwrap()
                .count(),
            1
        );
    }

    // Changed or gone, the finish is proven no more.
    let path = lab.run_path(&whole).join("files/part1/adapter.safetensors");
    let bytes = fs::read(&path).unwrap();
    let mut changed = bytes.clone();
    changed[0] ^= 1;
    fs::write(&path, changed).unwrap();
    assert_damaged(&lab, &core, &whole, "EL-CORE-025", "a changed adapter");
    fs::remove_file(&path).unwrap();
    assert_damaged(&lab, &core, &whole, "EL-CORE-025", "a lost adapter");
    fs::write(&path, &bytes).unwrap();
    // A file beside it, and one in the folder of a segment that never reached the end.
    for other in ["files/part1/notes.txt", "files/part3/adapter.safetensors"] {
        let other_path = lab.run_path(&whole).join(other);
        fs::create_dir_all(other_path.parent().unwrap()).unwrap();
        fs::write(&other_path, &bytes).unwrap();
        assert_damaged(&lab, &core, &whole, "EL-CORE-017", other);
        fs::remove_file(&other_path).unwrap();
    }
    let detail = core.run_detail(&lab.project, &whole).unwrap();
    assert_eq!(detail.summary.state, RunState::Finished);
    // A run that trained the whole model has no adapter.
    let foreign = lab.run_path(&first).join("files/part1");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("adapter.safetensors"), &bytes).unwrap();
    assert_damaged(&lab, &core, &first, "EL-CORE-017", "a foreign adapter");
}

fn adapter_missing() {
    let lab = Lab::new("adapter-missing");
    let good = lab.core("good");
    let first = finished_run(&lab, &good);
    let recipe = adapting(&lab, &first);
    for (mode, code, words) in [
        (
            "no-adapter",
            "EL-CORE-014",
            "without the file of the adapter",
        ),
        ("short-adapter", "EL-CORE-015", "bytes"),
    ] {
        let core = lab.core(mode);
        let job = core
            .start_run(&lab.project, &recipe, RunOptions::default())
            .unwrap();
        let message = failed_with(&finish(&job).1, code);
        assert!(message.contains(words), "{mode}: {message}");
        let run = job.run_id().to_owned();
        drop(job);
        // Every step is done and saved: an honest worker only adds the adapter.
        let resumed = good
            .resume_run(&lab.project, &run, RunOptions::default())
            .unwrap();
        let (events, end) = finish(&resumed);
        assert_eq!(end, JobEnd::Finished, "{mode}: {events:?}");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Step { .. })),
            "{mode}: {events:?}"
        );
    }
}

fn start_from_run() {
    let lab = Lab::new("start-from-run");
    let first = finished_run(&lab, &lab.core("good"));
    let checkpoints = recorded_checkpoints(&lab, &first);
    assert_eq!(checkpoints.len(), 3, "{checkpoints:?}");
    let core = lab.core("record-start");
    // Without a step the last checkpoint is meant; the record always states the step.
    for (asked, (step, file, sha256)) in [(None, &checkpoints[2]), (Some(10), &checkpoints[0])] {
        let recipe = starting_from(&lab, &first, asked);
        let job = core
            .start_run(&lab.project, &recipe, RunOptions::default())
            .unwrap();
        assert_eq!(finish(&job).1, JobEnd::Finished);
        let detail = core.run_detail(&lab.project, job.run_id()).unwrap();
        assert_eq!(detail.summary.problem, None);
        assert_eq!(detail.recipe.start, recipe.start);
        assert_eq!(
            detail.manifest.start,
            Some(StartRecord {
                source: StartWeights::Run {
                    run: first.clone(),
                    step: Some(*step),
                },
                sha256: sha256.clone(),
            })
        );
        assert_eq!(
            noted_starts(&lab).pop().unwrap(),
            Some(StartJob {
                file: file.clone(),
                sha256: sha256.clone(),
                kind: StartKind::Checkpoint,
            })
        );
    }
    // A run without a start says nothing of one, neither to the worker nor in its record.
    let plain = finished_run(&lab, &core);
    assert_eq!(noted_starts(&lab).pop().unwrap(), None);
    let manifest = fs::read_to_string(lab.run_path(&plain).join("manifest.json")).unwrap();
    assert!(!manifest.contains("\"start\""), "{manifest}");
}

fn start_until_checkpoint() {
    let lab = Lab::new("start-until-checkpoint");
    let first = finished_run(&lab, &lab.core("good"));
    let core = lab.core("record-start");
    let recipe = starting_from(&lab, &first, None);
    let start = |stop_after| {
        let options = RunOptions {
            stop_after,
            ..RunOptions::default()
        };
        let job = core.start_run(&lab.project, &recipe, options).unwrap();
        assert_eq!(finish(&job).1, JobEnd::Cancelled);
        job.run_id().to_owned()
    };
    let resume = |run: &str, stop_after| {
        let options = RunOptions {
            stop_after,
            ..RunOptions::default()
        };
        core.resume_run(&lab.project, run, options)
    };
    // Stopped before its first step, the run has no checkpoint: it begins again with the
    // same weights. With a checkpoint of its own it needs them no more.
    let run = start(Some(0));
    assert_eq!(finish(&resume(&run, Some(4)).unwrap()).1, JobEnd::Cancelled);
    assert_eq!(finish(&resume(&run, None).unwrap()).1, JobEnd::Finished);
    let noted = noted_starts(&lab);
    assert_eq!(noted.len(), 3, "{noted:?}");
    assert!(noted[0].is_some(), "{noted:?}");
    assert_eq!(noted[1], noted[0]);
    assert_eq!(noted[2], None);

    // Without the file the run started from, only a run with a checkpoint goes on.
    let (without, with) = (start(Some(0)), start(Some(4)));
    let (_, file, _) = recorded_checkpoints(&lab, &first).pop().unwrap();
    let path = lab.project.folder.join(file);
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let before = read_events(&lab, &without);
    assert!(resume(&without, None).map(|_| ()).is_err());
    assert_eq!(read_events(&lab, &without), before);
    assert_eq!(finish(&resume(&with, None).unwrap()).1, JobEnd::Finished);
    fs::write(&path, bytes).unwrap();
    assert_eq!(finish(&resume(&without, None).unwrap()).1, JobEnd::Finished);
}

fn group_start_is_pinned() {
    let lab = Lab::new("group-start");
    let core = lab.core("record-start");
    // The run the group starts from is stopped, and goes on once the group is made.
    let job = lab.start(&core, Some(12));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let first = job.run_id().to_owned();
    drop(job);
    let recipe = starting_from(&lab, &first, None);
    fs::write(
        lab.project.folder.join("recipes/start.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();
    let group = core
        .create_seed_group(&lab.project, "recipes/start.json", &[1, 2])
        .unwrap();
    let next = || {
        core.next_seed_group_run(&lab.project, &group.group_id, RunOptions::default())
            .map(|next| next.map(|(seed, job)| (seed, job.run_id().to_owned(), finish(&job).1)))
    };
    let (seed, one, end) = next().unwrap().unwrap();
    assert_eq!((seed, end), (1, JobEnd::Finished));
    let resumed = core
        .resume_run(&lab.project, &first, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Finished);
    let (seed, two, end) = next().unwrap().unwrap();
    assert_eq!((seed, end), (2, JobEnd::Finished));
    let start = |run: &str| {
        core.run_detail(&lab.project, run)
            .unwrap()
            .manifest
            .start
            .unwrap()
    };
    assert_eq!(start(&one), start(&two));
    assert_eq!(
        start(&one).source,
        StartWeights::Run {
            run: first,
            step: Some(12),
        }
    );
    assert!(next().unwrap().is_none());
    assert!(
        core.seed_group(&lab.project, &group.group_id)
            .unwrap()
            .is_finished()
    );
}

/// Puts a model called `tiny` with the weights `weights` into the project of `lab`, in the
/// place of one it has.
fn put_model(lab: &Lab, core: &Core, weights: &[u8]) {
    let library = lab.scratch.path("library");
    fs::create_dir_all(&library).unwrap();
    let _ = fs::remove_dir_all(lab.project.folder.join("models"));
    let _ = fs::remove_file(lab.project.folder.join(MODELS_LOCK_FILE));
    let file = |path: &str, content: &[u8]| {
        let from = library.join(path);
        // A new file: the one there may be the same file as that of the project.
        let _ = fs::remove_file(&from);
        fs::write(&from, content).unwrap();
        ModelFile {
            path: path.to_owned(),
            from,
            sha256: easylabs_ir::fingerprint(content),
            bytes: content.len() as u64,
        }
    };
    let model = ModelToTake {
        name: "tiny".to_owned(),
        source: "https://example.org/tiny".to_owned(),
        revision: "main@1".to_owned(),
        files: vec![
            file("config.json", b"{ \"model_type\": \"llama\" }"),
            file("model.safetensors", weights),
        ],
    };
    core.take_model(&lab.project, &model).unwrap();
}

fn start_replaced() {
    let mut lab = Lab::new("start-replaced");
    lab.allow(easylabs_ir::SafetyProfile::Standard);
    let core = lab.core("record-start");
    let mut recipe = lab.recipe.clone();
    recipe.start = Some(StartWeights::Model {
        name: "tiny".to_owned(),
    });
    put_model(&lab, &core, b"the numbers of a model");
    // Stopped before its first checkpoint, the run needs the weights it started from again.
    let options = RunOptions {
        stop_after: Some(0),
        ..RunOptions::default()
    };
    let job = core.start_run(&lab.project, &recipe, options).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    drop(job);
    let before = read_events(&lab, &run);

    // Everything about the new model is in order, but it is not the one of the run.
    put_model(&lab, &core, b"the numbers of another model");
    core.model_weights(&lab.project, "tiny").unwrap();
    let refused = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .map(|_| ())
        .unwrap_err();
    assert_eq!(refused.code(), "EL-CORE-017", "{refused}");
    assert!(refused.to_string().contains("no longer the file"));
    assert_eq!(read_events(&lab, &run), before);
    assert_eq!(noted_starts(&lab).len(), 1, "no worker was asked");

    put_model(&lab, &core, b"the numbers of a model");
    let job = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let noted = noted_starts(&lab);
    assert_eq!((noted.len(), &noted[0]), (2, &noted[1]), "{noted:?}");
}

fn group_start_differs() {
    let lab = Lab::new("group-start-differs");
    let core = lab.core("record-start");
    let first = finished_run(&lab, &core);
    fs::write(
        lab.project.folder.join("recipes/start.json"),
        starting_from(&lab, &first, None).to_json().unwrap(),
    )
    .unwrap();
    let group = core
        .create_seed_group(&lab.project, "recipes/start.json", &[1, 2])
        .unwrap();
    let (_, job) = core
        .next_seed_group_run(&lab.project, &group.group_id, RunOptions::default())
        .unwrap()
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let start = core.run_detail(&lab.project, job.run_id()).unwrap();
    let sha256 = start.manifest.start.unwrap().sha256;
    let shown = || core.seed_group(&lab.project, &group.group_id);
    shown().unwrap();

    // The group states the same checkpoint of the same run, with other numbers in it: the
    // checksum alone tells the two apart.
    let path = lab
        .project
        .folder
        .join(GROUPS_FOLDER)
        .join(format!("{}.json", group.group_id));
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches(&sha256).count(), 1, "{text}");
    fs::write(&path, text.replace(&sha256, &"0".repeat(64))).unwrap();
    let refused = shown().unwrap_err();
    assert_eq!(refused.code(), "EL-CORE-107", "{refused}");
    assert!(refused.to_string().contains("other weights"), "{refused}");
    fs::write(&path, text).unwrap();
    shown().unwrap();
}

fn group_blocks_are_pinned() {
    let lab = Lab::new("group-blocks");
    let core = lab.core("good");
    fs::create_dir_all(lab.project.folder.join("blocks")).unwrap();
    let write_loss = |factor: u32| {
        let text = format!(
            "schema_version = 1\nid = \"my.loss\"\nkind = \"loss\"\ntitle = \"Loss\"\n\
             summary = \"A loss.\"\nsource = \"{factor} * mean(square(pred - 1))\"\n"
        );
        fs::write(lab.project.folder.join("blocks/my.loss.toml"), text).unwrap();
    };
    write_loss(1);
    let recipe = Recipe {
        loss: BlockUse {
            id: BlockId::new("my.loss"),
            params: BTreeMap::new(),
        },
        ..lab.recipe.clone()
    };
    fs::write(
        lab.project.folder.join("recipes/own.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();
    let group = core
        .create_seed_group(&lab.project, "recipes/own.json", &[1, 2, 3])
        .unwrap()
        .group_id;
    let next = |group: &str, stop_after: Option<u64>| {
        let options = RunOptions {
            stop_after,
            ..RunOptions::default()
        };
        core.next_seed_group_run(&lab.project, group, options)
            .map(|next| next.map(|(seed, job)| (seed, finish(&job).1)))
    };
    let finished = |seed: u64| Some((seed, JobEnd::Finished));
    assert_eq!(next(&group, None).unwrap(), finished(1));
    assert_eq!(next(&group, Some(4)).unwrap(), Some((2, JobEnd::Cancelled)));

    // The stopped run goes on with its own copy. A new one would take the other version, so
    // it does not start, and its folder is gone again.
    write_loss(2);
    assert_eq!(next(&group, None).unwrap(), finished(2));
    let error = next(&group, None).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-112", "{error}");
    let text = error.to_string();
    assert!(
        text.contains("\"my.loss\"") && text.contains(&group),
        "{text}"
    );
    assert_eq!(core.runs(&lab.project).unwrap().len(), 2);
    let state = core.seed_group(&lab.project, &group).unwrap();
    assert!(state.members[2].run.is_none(), "{state:?}");
    write_loss(1);
    assert_eq!(next(&group, None).unwrap(), finished(3));
    assert_eq!(next(&group, None).unwrap(), None);

    // A run of another version is no run of the group, and neither is any run if the group
    // does not say which version it was made with, as an earlier one.
    let path = |group: &str| lab.project.folder.join(format!("groups/{group}.json"));
    let read = |group: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(path(group)).unwrap()).unwrap()
    };
    let refused = |file: &serde_json::Value| {
        fs::write(path(&group), file.to_string()).unwrap();
        let shown = core.seed_group(&lab.project, &group).unwrap_err();
        assert_eq!(shown.code(), "EL-CORE-112", "{shown}");
        assert_eq!(next(&group, None).unwrap_err().code(), "EL-CORE-112");
        shown.to_string()
    };
    let mut file = read(&group);
    assert_eq!(file["blocks"][0]["id"], "my.loss");
    file["blocks"][0]["sha256"] = serde_json::Value::from("0".repeat(64));
    let run = state.members[0].run.as_ref().unwrap();
    let text = refused(&file);
    assert!(text.contains(&run.run_id), "{text}");
    file.as_object_mut().unwrap().remove("blocks");
    let text = refused(&file);
    assert!(text.contains("does not state"), "{text}");

    // Without a block of the project there is nothing to state, and such a group runs.
    let plain = core
        .create_seed_group(&lab.project, "recipes/default.json", &[1])
        .unwrap()
        .group_id;
    assert!(read(&plain).get("blocks").is_none());
    assert_eq!(next(&plain, None).unwrap(), finished(1));
}

fn counts_recorded() {
    let lab = Lab::new("counts");
    let core = lab.core("counts");
    let job = lab.start(&core, Some(4));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    drop(job);
    let resumed = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&resumed).1, JobEnd::Finished);
    let counted: Vec<u64> = read_events(&lab, &run)
        .iter()
        .filter_map(|event| match event {
            Event::Parameters {
                step,
                trainable: 12,
                frozen: 0,
            } => Some(*step),
            _ => None,
        })
        .collect();
    assert_eq!(counted, [0, 4]);
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Finished, "{summary:?}");
}

fn start_after_finish() {
    let lab = Lab::new("start-after-finish");
    let core = lab.core("good");
    let job = lab.start(&core, None);
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let run = job.run_id().to_owned();
    let honest = read_events(&lab, &run);
    // A new start at the last checkpoint, as if the finished run were continued.
    let mut started = honest.clone();
    started.push(Event::Started {
        schema_version: 1,
        run_id: run.clone(),
        step: 30,
        device: DEVICE.to_owned(),
        inputs_sha256: None,
    });
    write_events(&lab, &run, &started);
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-IR-232",
        "a start after the end of a finished run",
    );
    // And a second finish after that start, with another loss.
    started.push(Event::Finished {
        step: 30,
        loss: 0.0001,
    });
    write_events(&lab, &run, &started);
    assert_damaged(&lab, &core, &run, "EL-IR-232", "a second finish");
    // The honest log is finished again and is not continued.
    write_events(&lab, &run, &honest);
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Finished, "{summary:?}");
    let error = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-007", "{error}");
}

/// The core reports `run` as damaged with some code, in the list and in its details, and
/// does not continue it. Returns the code.
fn assert_damaged_somehow(lab: &Lab, core: &Core, run: &str, what: &str) -> String {
    let summary = core
        .runs(&lab.project)
        .unwrap()
        .into_iter()
        .find(|summary| summary.run_id == run)
        .unwrap();
    assert_eq!(summary.state, RunState::Damaged, "{what}: {summary:?}");
    let problem = summary
        .problem
        .clone()
        .unwrap_or_else(|| panic!("{what}: the run is listed without a problem: {summary:?}"));
    let detail = core.run_detail(&lab.project, run);
    assert!(detail.is_err(), "{what}: {detail:?}");
    let resumed = core.resume_run(&lab.project, run, RunOptions::default());
    assert!(resumed.is_err(), "{what}: the run was continued");
    problem.code
}

/// A finished run of the honest worker and its name.
fn finished_run(lab: &Lab, core: &Core) -> String {
    let job = lab.start(core, None);
    assert_eq!(finish(&job).1, JobEnd::Finished);
    job.run_id().to_owned()
}

fn damaged_while_locked() {
    let lab = Lab::new("damaged-locked");
    let core = lab.core("good");
    let run = finished_run(&lab, &core);
    fs::write(lab.run_path(&run).join("manifest.json"), b"{corrupt").unwrap();
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Damaged, "{summary:?}");
    // Another program holds the lock of the run, as a job or a look at it would.
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(lab.run_path(&run).join("run.lock"))
        .unwrap();
    lock.lock().unwrap();
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Damaged, "{summary:?}");
    assert!(summary.problem.is_some(), "{summary:?}");
    // A broken log is damaged under a lock as well.
    drop(lock);
    let other = finished_run(&lab, &core);
    let events = lab.run_path(&other).join("events.jsonl");
    let mut bytes = fs::read(&events).unwrap();
    bytes.extend_from_slice(b"not an event\n");
    fs::write(&events, &bytes).unwrap();
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(lab.run_path(&other).join("run.lock"))
        .unwrap();
    lock.lock().unwrap();
    let summary = core
        .runs(&lab.project)
        .unwrap()
        .into_iter()
        .find(|summary| summary.run_id == other)
        .unwrap();
    assert_eq!(summary.state, RunState::Damaged, "{summary:?}");
}

fn events_of_unproven_finish() {
    let lab = Lab::new("events-unproven");
    let core = lab.core("good");
    let run = finished_run(&lab, &core);
    let Some(Event::Checkpoint { file, .. }) = read_events(&lab, &run)
        .into_iter()
        .rev()
        .find(|event| matches!(event, Event::Checkpoint { .. }))
    else {
        panic!("no checkpoint");
    };
    fs::remove_file(lab.run_path(&run).join(&file)).unwrap();
    let mut seen = Vec::new();
    let read = core.run_events(&lab.project, &run, &mut |event| seen.push(event.clone()));
    let error = read.expect_err("the events of an unproven finish were read as a result");
    assert_eq!(error.code(), "EL-CORE-025", "{error}");
    // The visitor never learns of a finish that is not proven.
    assert!(
        matches!(seen.last(), Some(Event::Checkpoint { step: 30, .. })),
        "{:?}",
        seen.last()
    );
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::Finished { .. })),
        "the visitor was told of the finish"
    );
}

fn missing_copies() {
    let lab = Lab::new("missing-copies");
    let core = lab.core("good");
    for copy in ["graph.json", "dataset.json"] {
        let run = finished_run(&lab, &core);
        fs::remove_file(lab.run_path(&run).join(copy)).unwrap();
        assert_damaged_somehow(&lab, &core, &run, &format!("{copy} is missing"));
        // The graph of the run is told missing, not made up, and is there if only another
        // copy is gone.
        let graph = core.run_graph(&lab.project, &run).unwrap();
        assert_eq!(graph.is_none(), copy == "graph.json", "{copy}");
    }
    // A copy of the graph that is not the graph the manifest records.
    let run = finished_run(&lab, &core);
    let graph_path = lab.run_path(&run).join("graph.json");
    let mut graph = easylabs_ir::Graph::from_json(&fs::read(&graph_path).unwrap()).unwrap();
    graph.name = format!("{} changed", graph.name);
    fs::write(&graph_path, graph.to_json().unwrap()).unwrap();
    let code = assert_damaged_somehow(&lab, &core, &run, "graph.json changed");
    assert_eq!(code, "EL-CORE-017");
    let error = core.run_graph(&lab.project, &run).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-017", "{error}");
    // A recipe of zero steps, with a manifest and a log that agree with it.
    let run = finished_run(&lab, &core);
    let path = lab.run_path(&run);
    let mut recipe = Recipe::from_json(&fs::read(path.join("recipe.json")).unwrap()).unwrap();
    recipe.steps = 0;
    fs::write(path.join("recipe.json"), recipe.to_json().unwrap()).unwrap();
    let mut manifest =
        RunManifest::from_json(&fs::read(path.join("manifest.json")).unwrap()).unwrap();
    manifest.recipe_sha256 = recipe.fingerprint().unwrap();
    fs::write(path.join("manifest.json"), manifest.to_json().unwrap()).unwrap();
    let bytes = b"a checkpoint of no step".to_vec();
    let file = "checkpoints/part9/step0.safetensors";
    fs::create_dir_all(path.join("checkpoints/part9")).unwrap();
    fs::write(path.join(file), &bytes).unwrap();
    write_events(
        &lab,
        &run,
        &[
            Event::Started {
                schema_version: 1,
                run_id: run.clone(),
                step: 0,
                device: DEVICE.to_owned(),
                inputs_sha256: None,
            },
            Event::Checkpoint {
                step: 0,
                file: file.to_owned(),
                sha256: easylabs_ir::fingerprint(&bytes),
            },
            Event::Finished { step: 0, loss: 0.5 },
        ],
    );
    assert_damaged_somehow(&lab, &core, &run, "a recipe of zero steps");
}

impl Lab {
    /// Lets the project ask for `profile` and allows it up to that profile.
    fn allow(&mut self, profile: easylabs_ir::SafetyProfile) {
        use easylabs_ir::TomlFile;
        let path = self.project.folder.join(easylabs_core::PROJECT_FILE);
        let mut file =
            easylabs_ir::ProjectFile::from_toml(&fs::read_to_string(&path).unwrap()).unwrap();
        file.safety_profile = easylabs_ir::RequestedProfile::new(profile);
        fs::write(&path, file.to_toml().unwrap()).unwrap();
        let core = self.core("good");
        self.project = core.trust_project(&self.project.folder, profile).unwrap();
        assert_eq!(self.project.effective.profile(), Some(profile));
    }
}

fn cancel_behind_flood() {
    let mut lab = Lab::new("flood");
    lab.allow(easylabs_ir::SafetyProfile::Standard);
    let mut recipe = lab.recipe.clone();
    recipe.steps = 1_000;
    recipe.checkpoint_every = recipe.steps;
    let core = lab.core_with("flood", |config| {
        config.times.cancel = Duration::from_millis(200);
        config.times.exit = Duration::from_secs(1);
    });
    let job = core
        .start_run(&lab.project, &recipe, RunOptions::default())
        .unwrap();
    loop {
        match job.next(Duration::from_secs(20)) {
            Some(JobMessage::Event(Event::Checkpoint { .. })) => break,
            Some(JobMessage::Event(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    // The worker has written hundreds of steps and checkpoints meanwhile; the cancel does not
    // wait behind them.
    let asked = Instant::now();
    job.cancel();
    let (events, end) = finish_within(&job, Duration::from_secs(120));
    let took = asked.elapsed();
    assert_eq!(end, JobEnd::Cancelled);
    assert!(
        took < Duration::from_secs(5),
        "the cancel took {took:?}; {} events came after it",
        events.len()
    );
    let log = lab.log(job.run_id());
    assert!(
        matches!(log.events.last(), Some(Event::Cancelled { .. })),
        "{:?}",
        log.events.last()
    );
}

fn lock_out_of_project() {
    let lab = Lab::new("lock-link");
    let core = lab.core("good");
    let run = finished_run(&lab, &core);
    // The lock of the run leads to a folder outside the project.
    let elsewhere = lab.scratch.path("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let lock = lab.run_path(&run).join("run.lock");
    fs::remove_file(&lock).unwrap();
    if !crate::common::links::link_folder_to_go_through(&lock, &elsewhere) {
        return;
    }
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-IR-303",
        "a lock that leads out of the project",
    );
}

/// What a worker says about the nodes of a graph is made safe to show like every other text of
/// it, and an answer about nodes the graph does not have is none.
fn survey_of_a_graph() {
    let lab = Lab::new("survey");
    let main = fs::read(lab.project.folder.join("graphs/main.json")).unwrap();
    let graph = easylabs_ir::Graph::from_json(&main).unwrap();
    let first = &graph.nodes[0].id;
    let core = lab.core("survey-dirty");
    let report = core.survey_graph(&lab.project, &graph).unwrap();
    assert_eq!(report.nodes.len(), 1);
    assert_eq!(&report.nodes[0].node, first);
    assert_eq!(report.nodes[0].parameter_count, 7);
    // An output nobody could write down is left out.
    let outputs: Vec<&String> = report.nodes[0].outputs.keys().collect();
    assert_eq!(outputs, ["out"]);
    for problem in &report.problems {
        assert_failure_shown("a problem of a graph", &problem.failure);
        assert_eq!(problem.values.len(), 1);
        for (name, value) in &problem.values {
            assert_shown("the name of what a problem states", name);
            assert_shown("what a problem states", value);
        }
    }
    // A node the graph does not have is not named.
    let nodes: Vec<_> = report
        .problems
        .iter()
        .map(|problem| problem.failure.node.as_ref())
        .collect();
    assert_eq!(nodes, [Some(first), None]);
    let error = core.check_graph(&lab.project, &graph).unwrap_err();
    assert_error_shown("the first problem of a graph", &error);
    assert_eq!(error.code(), "EL-API-232");
    assert_eq!(error.node(), Some(first));

    for way in ["survey-twice", "survey-stranger"] {
        let refused = lab.core(way).survey_graph(&lab.project, &graph);
        assert_eq!(refused.unwrap_err().code(), "EL-CORE-011", "{way}");
    }
}

/// The most nodes, processor share and memory a check of `project` was sent, as the worker
/// of the mode `echo` reports them.
fn check_limits(core: &Core, project: &Project) -> (u64, Vec<String>) {
    let graph =
        easylabs_ir::Graph::from_json(&fs::read(project.folder.join("graphs/main.json")).unwrap())
            .unwrap();
    let report = core.check_graph(project, &graph).unwrap();
    (report.parameter_count, report.outputs)
}

/// The title of the one block the worker of the mode `echo` reports for `project`.
fn blocks_title(core: &Core, project: Option<&Project>) -> String {
    let blocks = core.blocks(project).unwrap();
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    blocks[0].title.clone()
}

fn check_limits_follow_trust() {
    use easylabs_ir::SafetyProfile;
    let mut lab = Lab::new("check-limits");
    let hardware = crate::common::hardware();
    let learning = SafetyProfile::Learning.limits(&hardware);
    let standard = SafetyProfile::Standard.limits(&hardware);
    let nodes = |limits: &easylabs_ir::Limits| u64::try_from(limits.graph.max_nodes).unwrap();
    let echo = lab.core("echo");
    // A project the user allowed in the learning profile is checked with its limits.
    let (max_nodes, _) = check_limits(&echo, &lab.project);
    assert_eq!(max_nodes, nodes(&learning));
    // The same folder, open for reading only on a machine whose user has not decided
    // about it, gets no freer limits.
    let stranger = Core::new(config(&lab.scratch.path("other-settings"), fake("echo")));
    let read_only = stranger.open_project(&lab.project.folder).unwrap();
    assert_eq!(read_only.effective.profile(), None);
    let (max_nodes, outputs) = check_limits(&stranger, &read_only);
    assert_eq!(max_nodes, nodes(&learning), "{outputs:?}");
    assert_eq!(
        outputs,
        [
            format!("cpu {}", learning.worker.cpu_percent),
            format!("memory {}", learning.worker.memory_mib),
        ]
    );
    let title = blocks_title(&stranger, Some(&read_only));
    assert!(
        title.starts_with(&format!("nodes {} ", learning.graph.max_nodes)),
        "{title}"
    );
    // A recipe on the graphics card would start its driver: not for a folder open for
    // reading only.
    let mut on_gpu = lab.recipe.clone();
    on_gpu.device = easylabs_ir::DeviceChoice::Gpu;
    let error = stranger.check(&read_only, &on_gpu).unwrap_err();
    assert_eq!(error.code(), "EL-IR-321", "{error}");
    // The free profile without a confirmation checks with the limits of the standard one.
    lab.allow(SafetyProfile::Free);
    let echo = lab.core("echo");
    let (max_nodes, _) = check_limits(&echo, &lab.project);
    assert_eq!(max_nodes, nodes(&standard));
    let title = blocks_title(&echo, Some(&lab.project));
    assert!(
        title.starts_with(&format!("nodes {} ", standard.graph.max_nodes)),
        "{title}"
    );
}

fn worker_environment() {
    let lab = Lab::new("environment");
    let core = lab.core("echo");
    let lines: Vec<String> = core
        .devices()
        .unwrap()
        .into_iter()
        .map(|device| device.name)
        .collect();
    let seen: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("variable "))
        .collect();
    // Variables that name the user or the machine, or that the program using the core set
    // for itself, do not reach the worker.
    let own: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    let private: Vec<&String> = own
        .iter()
        .filter(|name| {
            let upper = name.to_ascii_uppercase();
            upper.starts_with("USER") || upper.starts_with("COMPUTER") || upper.starts_with("CARGO")
        })
        .collect();
    assert!(!private.is_empty(), "the test has no variable to look for");
    for name in private {
        assert!(
            !seen.iter().any(|seen| seen.eq_ignore_ascii_case(name)),
            "the worker sees the variable {name}"
        );
    }
    // The worker runs in the folder for temporary files, not in the folder of the core. The
    // core names that folder by what it is in every text it passes on, and only that folder
    // itself, not one inside it, by exactly this name.
    let folder = lines
        .iter()
        .find_map(|line| line.strip_prefix("folder "))
        .unwrap();
    assert_eq!(folder, easylabs_core::TEMP_FOLDER);
    // A list of blocks without a project names no folder at all.
    let blocks = core.blocks(None).unwrap();
    assert!(blocks[0].title.ends_with(" project null"), "{blocks:?}");
}

fn group_file_left_over() {
    let lab = Lab::new("group-left-over");
    let core = lab.core("good");
    let group = on_this_thread(
        FileSystem::keeping_temporary_files("held by a scanner"),
        || core.create_seed_group(&lab.project, "recipes/default.json", &[1, 2]),
    )
    .unwrap();
    let left = group
        .left_over
        .clone()
        .expect("the temporary file that stayed is named");
    assert!(
        left.shown
            .starts_with(&format!("groups/.{}.json.", group.group_id))
            && left.shown.ends_with(".tmp"),
        "{left:?}"
    );
    assert!(left.reason.contains("held by a scanner"), "{left:?}");
    // The group file is complete, and a group that is read names no temporary file.
    let again = core.seed_group(&lab.project, &group.group_id).unwrap();
    assert_eq!(again.seeds(), [1, 2]);
    assert_eq!(again.left_over, None);
    let group_file = lab
        .project
        .folder
        .join("groups")
        .join(format!("{}.json", group.group_id));
    let cleanup = remove_left_over(&group_file, &RetryLimits::default()).unwrap();
    assert_eq!(cleanup.removed.len(), 1, "{cleanup:?}");
    assert!(fs::metadata(&left.path).is_err());
}

fn group_file_left_over_on_error() {
    let lab = Lab::new("group-left-over-error");
    let core = lab.core("good");
    // A scanner holds the temporary file of the new group file, and another program spoils
    // the file through it before the group is read back.
    let file_system = FileSystem {
        remove: Box::new(|path: &std::path::Path| {
            let temporary = path.file_name().is_some_and(|name| {
                name.to_string_lossy()
                    .ends_with(easylabs_ir::TEMPORARY_SUFFIX)
            });
            if temporary {
                fs::write(path, b"{ spoiled")?;
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "held by a scanner",
                ))
            } else {
                fs::remove_file(path)
            }
        }),
        ..FileSystem::default()
    };
    let error = on_this_thread(file_system, || {
        core.create_seed_group(&lab.project, "recipes/default.json", &[1, 2])
    })
    .unwrap_err();
    let left: Vec<_> = error.left_over();
    assert_eq!(
        left.len(),
        1,
        "the temporary file that stays is named: {error}"
    );
    assert!(
        left[0].shown.starts_with("groups/.") && left[0].shown.ends_with(".tmp"),
        "{left:?}"
    );
    assert!(left[0].reason.contains("held by a scanner"), "{left:?}");
    assert!(error.to_string().contains(&left[0].shown), "{error}");
    assert!(fs::metadata(&left[0].path).is_ok());
}

/// The checkpoint file of step `step` that the log of `run` records.
fn checkpoint_file(lab: &Lab, run: &str, step: u64) -> PathBuf {
    let file = read_events(lab, run)
        .into_iter()
        .find_map(|event| match event {
            Event::Checkpoint { step: at, file, .. } if at == step => Some(file),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the log of {run} records no checkpoint of step {step}"));
    lab.run_path(run).join(file)
}

fn lost_log() {
    let lab = Lab::new("lost-log");
    let core = lab.core("good");
    // A finished run whose log is gone: with all its checkpoints, and without the one of
    // its last step.
    for without_last in [false, true] {
        let run = finished_run(&lab, &core);
        if without_last {
            fs::remove_file(checkpoint_file(&lab, &run, 30)).unwrap();
        }
        let log = lab.run_path(&run).join("events.jsonl");
        fs::remove_file(&log).unwrap();
        let what = format!("a finished run without its log (last checkpoint gone: {without_last})");
        assert_damaged(&lab, &core, &run, "EL-CORE-017", &what);
        assert!(!log.exists(), "{what}: a log was made again");
    }
    // A run stopped after 10 steps whose log is gone.
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    fs::remove_file(lab.run_path(&run).join("events.jsonl")).unwrap();
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-CORE-017",
        "a stopped run without its log",
    );
    // A finished run whose log was emptied: its checkpoints remain.
    let run = finished_run(&lab, &core);
    fs::write(lab.run_path(&run).join("events.jsonl"), b"").unwrap();
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-CORE-017",
        "a finished run with an empty log",
    );
    // The log records a checkpoint whose file is gone: the list shows the run as damaged
    // already, not only the attempt to continue it.
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    fs::remove_file(checkpoint_file(&lab, &run, 10)).unwrap();
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-IR-311",
        "the last checkpoint is gone",
    );
    // A run with a manifest that left nothing behind but an empty log does not prove where
    // it stands: a job writes the start before the manifest. It is damaged and is not
    // started again from step 0. (A run that never made a step keeps its start in the log;
    // see `unproven_position`.)
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let path = lab.run_path(&run);
    fs::write(path.join("events.jsonl"), b"").unwrap();
    fs::remove_dir_all(path.join("checkpoints")).unwrap();
    fs::create_dir_all(path.join("checkpoints").join("part1")).unwrap();
    assert_damaged(
        &lab,
        &core,
        &run,
        "EL-CORE-017",
        "an empty log beside an empty segment folder",
    );
}

fn vanished_finish() {
    let lab = Lab::new("vanish");
    // The worker deletes the file only once its input is closed; the core waits for its end
    // however busy the machine is.
    let core = lab.core_with("vanish", |config| config.times.exit = PATIENT);
    let job = lab.start(&core, None);
    let (events, end) = finish(&job);
    // The worker deleted the checkpoint of its last step after it reported the finish:
    // the job does not end as finished, and the finish is neither passed on nor written.
    let message = failed_with(&end, "EL-CORE-015");
    assert!(message.contains("step30"), "{message}");
    let finished = |event: &Event| matches!(event, Event::Finished { .. });
    assert!(!events.iter().any(finished), "{events:?}");
    let log = lab.log(job.run_id());
    assert!(!log.events.iter().any(finished), "{:?}", log.events);
    assert_eq!(log.events, events);
    assert_eq!(log.status(), RunStatus::Failed);
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Damaged, "{summary:?}");
}

/// Fails if `text` is longer than the text budget of the learning profile or holds a
/// control character other than a line break or a tab.
fn assert_bounded(what: &str, text: &str) {
    assert!(
        text.len() <= LONG_TEXT,
        "{what}: {} bytes, more than {LONG_TEXT}",
        text.len()
    );
    assert!(
        !text
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\t')),
        "{what}: a control character passed"
    );
}

fn bounded_messages() {
    let lab = Lab::new("bounded");
    let failed = |end: JobEnd, what: &str| match end {
        JobEnd::Failed(failure) => failure,
        other => panic!("{what}: {other:?}"),
    };
    // Training, before the start and while the worker trains: the failure the caller gets,
    // the failure in the log and the last failure of the list are one and the same and
    // within the budget.
    for (mode, code) in [
        ("unknown-type-first", "EL-CORE-011"),
        ("bad-long-first", "EL-CORE-011"),
        ("loud-exit-first", "EL-CORE-013"),
        ("unknown-type", "EL-CORE-011"),
        ("bad-long", "EL-CORE-011"),
        ("loud-exit", "EL-CORE-013"),
    ] {
        let core = lab.core(mode);
        let job = lab.start(&core, None);
        let failure = failed(finish(&job).1, mode);
        assert_eq!(failure.code, code, "{mode}: {failure}");
        assert_bounded(mode, &failure.message);
        assert_bounded(mode, &failure.to_string()[failure.code.len() + 2..]);
        if mode.ends_with("-first") {
            continue;
        }
        match lab.log(job.run_id()).events.last() {
            Some(Event::Failed {
                code: logged,
                message,
                ..
            }) => {
                assert_eq!(logged, code, "{mode}");
                assert_eq!(message, &failure.message, "{mode}");
            }
            other => panic!("{mode}: {other:?}"),
        }
        let summary = core
            .runs(&lab.project)
            .unwrap()
            .into_iter()
            .find(|summary| summary.run_id == job.run_id())
            .unwrap();
        let last = summary.last_failure.unwrap();
        assert_bounded(mode, &last.message);
    }
    // Short orders: the devices, the blocks, a check.
    let graph = easylabs_ir::Graph::from_json(
        &fs::read(lab.project.folder.join("graphs/main.json")).unwrap(),
    )
    .unwrap();
    for (mode, code) in [
        ("unknown-type-first", "EL-CORE-011"),
        ("bad-long-first", "EL-CORE-011"),
        ("loud-exit-first", "EL-CORE-013"),
        ("unknown-answer", "EL-CORE-011"),
    ] {
        // The worker that does not end after its answer is ended soon.
        let core = lab.core_with(mode, |config| {
            config.times.exit = Duration::from_millis(300);
        });
        for (order, error) in [
            ("devices", core.devices().unwrap_err()),
            ("blocks", core.blocks(Some(&lab.project)).unwrap_err()),
            ("check", core.check_graph(&lab.project, &graph).unwrap_err()),
        ] {
            let what = format!("{mode} {order}");
            assert_eq!(error.code(), code, "{what}: {error}");
            assert_bounded(&what, &error.to_string());
            if let easylabs_core::CoreError::Worker(failure) = &error {
                assert_bounded(&what, &failure.message);
            }
        }
    }
    // A block whose texts and problem are all too long.
    let blocks = lab.core("long-problem").blocks(None).unwrap();
    for block in &blocks {
        for text in [&block.kind, &block.title, &block.summary, &block.source] {
            assert_bounded("a block", text);
        }
        assert_bounded("a block", block.file.as_deref().unwrap_or_default());
        let problem = block.problem.as_ref().unwrap();
        assert_eq!(block.fault, None, "a code that is none has no explanation");
        assert_eq!(problem.code, "EL-CORE-011");
        assert_bounded("the problem of a block", &problem.message);
    }
    // A run made on a device with a long name is continued elsewhere without consent, and
    // with an engine of a long name.
    // (A core that is dropped cancels its jobs, so each lives as long as its job.)
    let (long_device, good) = (lab.core("long-device"), lab.core("good"));
    let job = lab.start(&long_device, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let resumed = good
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap();
    let failure = failed(finish(&resumed).1, "device");
    assert_eq!(failure.code, "EL-CORE-026", "{failure}");
    assert_bounded("another device", &failure.message);
    let long_engine = lab.core("long-engine");
    let job = lab.start(&good, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let resumed = long_engine
        .resume_run(&lab.project, job.run_id(), RunOptions::default())
        .unwrap();
    let failure = failed(finish(&resumed).1, "engine");
    assert_eq!(failure.code, "EL-CORE-016", "{failure}");
    assert_bounded("another engine", &failure.message);
}

/// The most messages that wait for a caller of a job who does not read: the events the
/// job keeps for it, a reference to the event log for the rest, and the end.
const HELD: usize = 1_024 + 2;

fn unread_backlog() {
    let lab = Lab::new("backlog");
    let mut recipe = lab.recipe.clone();
    recipe.steps = 2_000;
    recipe.checkpoint_every = recipe.steps;
    let core = lab.core("good");
    for read in ["poll", "next", "wait_with"] {
        let job = core
            .start_run(&lab.project, &recipe, RunOptions::default())
            .unwrap();
        // The caller does not read until the job let go of its run.
        let lock = lab.run_path(job.run_id()).join("run.lock");
        assert!(lock_frees(&lock, Duration::from_secs(120)), "{read}");
        let log = lab.log(job.run_id());
        assert_eq!(log.status(), RunStatus::Finished, "{read}");
        assert!(log.events.len() > HELD, "{read}: {}", log.events.len());
        let (events, end) = match read {
            "poll" => {
                let mut events = Vec::new();
                let deadline = Instant::now() + Duration::from_secs(60);
                let end = loop {
                    let batch = job.poll();
                    assert!(batch.len() <= HELD, "{} messages waited", batch.len());
                    let mut ended = None;
                    for message in batch {
                        match message {
                            JobMessage::Event(event) => events.push(event),
                            JobMessage::Ended(end) => ended = Some(end),
                            other @ (JobMessage::LeftOver(_)
                            | JobMessage::Output(_)
                            | JobMessage::Machine(_)) => {
                                panic!("unexpected: {other:?}")
                            }
                        }
                    }
                    if let Some(end) = ended {
                        break end;
                    }
                    assert!(Instant::now() < deadline, "the end did not come");
                    std::thread::sleep(Duration::from_millis(10));
                };
                (events, end)
            }
            "next" => finish(&job),
            _ => {
                let mut events = Vec::new();
                let end = job.wait_with(&mut |message| match message {
                    JobMessage::Event(event) => events.push(event.clone()),
                    other => panic!("unexpected: {other:?}"),
                });
                (events, end)
            }
        };
        assert_eq!(end, JobEnd::Finished, "{read}");
        // Not one event is lost, and they come in the order of the log.
        assert_eq!(events, log.events, "{read}");
        // After the end nothing more comes.
        assert!(job.poll().is_empty(), "{read}");
    }
}

/// How many runs [`cancel_during_check`] starts at most.
const CANCELLED_RUNS: u32 = 5;

fn cancel_during_check() {
    let lab = Lab::new("cancel-check");
    let core = lab.core("huge-checkpoint");
    for attempt in 1..=CANCELLED_RUNS {
        let job = lab.start(&core, None);
        loop {
            match job.next(Duration::from_secs(20)) {
                Some(JobMessage::Event(Event::Step { step: 1, .. })) => break,
                Some(JobMessage::Event(_)) => {}
                other => panic!("{other:?}"),
            }
        }
        // The checkpoint of step 1 is a file of 512 MiB with a wrong checksum: a check that
        // reads it to its end refuses it and fails the run. A cancel while it is read ends
        // the check and the run is cancelled.
        job.cancel();
        let (events, end) = finish_within(&job, Duration::from_secs(120));
        // On a busy computer the check may be over before the cancel is asked for. Such a run
        // says nothing, so there is another one.
        let was_refused = matches!(&end, JobEnd::Failed(failure) if failure.code == "EL-CORE-015");
        if was_refused && attempt < CANCELLED_RUNS {
            continue;
        }
        assert_eq!(end, JobEnd::Cancelled, "{events:?}");
        let log = lab.log(job.run_id());
        assert_eq!(log.events.last(), Some(&Event::Cancelled { step: 1 }));
        assert!(
            !log.events
                .iter()
                .any(|event| matches!(event, Event::Checkpoint { .. })),
            "{:?}",
            log.events
        );
        break;
    }
}

fn cancel_during_last_check() {
    // At the end of the run, and at the step the user wants it to stop after.
    for (name, stop_after) in [("cancel-last-check", None), ("cancel-stop-check", Some(2))] {
        cancel_during_check_of_last(name, stop_after);
    }
}

fn cancel_during_check_of_last(name: &str, stop_after: Option<u64>) {
    let lab = Lab::new(name);
    let core = lab.core_with("large-at-the-end", |config| {
        config.times.cancel = Duration::from_secs(60);
    });
    let job = lab.start(&core, stop_after);
    let reported = lab.project.folder.join("checkpoint.reported");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !reported.exists() {
        assert!(Instant::now() < deadline, "no checkpoint was reported");
        std::thread::sleep(Duration::from_millis(1));
    }
    // The core reads the only checkpoint of the run now, and the worker is through with its work.
    job.cancel();
    let (events, end) = finish_within(&job, Duration::from_secs(120));
    assert!(
        matches!(end, JobEnd::Finished | JobEnd::Cancelled),
        "{end:?}"
    );
    let steps = stop_after.unwrap_or(lab.recipe.steps);
    let log = lab.log(job.run_id());
    assert!(
        log.events
            .iter()
            .any(|event| matches!(event, Event::Checkpoint { step, .. } if *step == steps)),
        "{events:?}"
    );
    let summary = listed(&lab, &core, job.run_id());
    assert_eq!(summary.checkpoint_step, Some(steps), "{summary:?}");
}

/// Whether a run could be repeated, the core knows once it has read the text the run learned from
/// and the weights it started from. A cancel ends that at every piece of them, and a file that was
/// not read to its end is not said to have changed.
fn cancel_while_looking_for_changes() {
    let lab = Lab::new("cancel-changes");
    let core = lab.core("good");
    let first = finished_run(&lab, &core);
    let data = lab.project.folder.join(&lab.recipe.data);
    let mut dataset = DatasetManifest::from_json(&fs::read(&data).unwrap()).unwrap();
    let mut splits = dataset.splits.iter_mut();
    let learned = splits.find(|split| split.name == "train").unwrap();
    let text = "a line of a long text\n".repeat(200_000);
    learned.bytes = text.len() as u64;
    learned.sha256 = easylabs_ir::fingerprint(text.as_bytes());
    fs::write(lab.project.folder.join(&learned.file), text).unwrap();
    fs::write(&data, dataset.to_json().unwrap()).unwrap();
    let recipe = starting_from(&lab, &first, None);
    let job = core
        .start_run(&lab.project, &recipe, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);

    // What the core answers when it is cancelled at the question `at`, and how often it asks.
    let look = |at: u32| {
        let asked = Cell::new(0);
        let answer = core.changed_since(&lab.project, job.run_id(), &|| {
            asked.set(asked.get() + 1);
            asked.get() >= at
        });
        (answer, asked.get())
    };
    let (answer, questions) = look(u32::MAX);
    assert_eq!(answer.unwrap(), None);
    // Before the five pieces of the text and its end, before the one of the weights and its end.
    assert!(questions >= 8, "{questions}");
    for at in 1..=questions {
        let (answer, asked) = look(at);
        let error = answer.unwrap_err();
        assert_eq!(error.code(), "EL-DATA-003", "at question {at}: {error}");
        assert!(asked <= at + 1, "it went on after question {at}: {asked}");
    }

    // A check of the recipe reads the weights before it asks a worker.
    let cancelled = core.check_cancellable(&lab.project, &recipe, &|| true);
    let error = cancelled.unwrap_err();
    assert_eq!(error.code(), "EL-DATA-003", "{error}");
}

/// Holds the lock of `run` as another program would, until the returned file is dropped.
fn hold_lock(lab: &Lab, run: &str) -> fs::File {
    let lock = fs::OpenOptions::new()
        .write(true)
        .open(lab.run_path(run).join("run.lock"))
        .unwrap();
    lock.lock().unwrap();
    lock
}

/// The line of `run` in the list of `core`.
fn listed(lab: &Lab, core: &Core, run: &str) -> easylabs_core::RunSummary {
    core.runs(&lab.project)
        .unwrap()
        .into_iter()
        .find(|summary| summary.run_id == run)
        .unwrap()
}

fn lock_hides_nothing() {
    let lab = Lab::new("lock-hides");
    let core = lab.core("good");
    // A finished run stays finished while someone holds its lock: its log has ended.
    let finished = finished_run(&lab, &core);
    let lock = hold_lock(&lab, &finished);
    let summary = listed(&lab, &core, &finished);
    assert_eq!(summary.state, RunState::Finished, "{summary:?}");
    let detail = core.run_detail(&lab.project, &finished).unwrap();
    assert_eq!(detail.summary.state, RunState::Finished);
    // Without its manifest, it is damaged, lock or not: its log proves it began long ago.
    fs::remove_file(lab.run_path(&finished).join("manifest.json")).unwrap();
    let summary = listed(&lab, &core, &finished);
    assert_eq!(summary.state, RunState::Damaged, "{summary:?}");
    assert!(summary.problem.is_some(), "{summary:?}");
    drop(lock);
    // A stopped run stays stopped under a lock.
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let stopped = job.run_id().to_owned();
    let lock = hold_lock(&lab, &stopped);
    let summary = listed(&lab, &core, &stopped);
    assert_eq!(summary.state, RunState::Cancelled, "{summary:?}");
    // A run without a final event may be computed by the job that holds its lock.
    let mut events = read_events(&lab, &stopped);
    events.pop();
    write_events(&lab, &stopped, &events);
    let summary = listed(&lab, &core, &stopped);
    assert_eq!(summary.state, RunState::Running, "{summary:?}");
    drop(lock);
    let summary = listed(&lab, &core, &stopped);
    assert_eq!(summary.state, RunState::Interrupted, "{summary:?}");
}

/// The core refuses `run` as damaged with `code` everywhere, and an attempt to continue it
/// changes nothing in its folder: no torn tail is kept aside, no segment folder is made.
fn assert_damaged_untouched(lab: &Lab, core: &Core, run: &str, code: &str, what: &str) {
    let before = folder_listing(&lab.run_path(run));
    assert_damaged(lab, core, run, code, what);
    let error = core
        .run_events(&lab.project, run, &mut |event| {
            panic!("{what}: an event was shown: {event:?}")
        })
        .unwrap_err();
    assert_eq!(error.code(), code, "{what}: {error}");
    assert_eq!(folder_listing(&lab.run_path(run)), before, "{what}");
}

/// Every path below `folder`, relative to it, with the size of each file.
fn folder_listing(folder: &std::path::Path) -> Vec<(String, u64)> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(folder).unwrap().display().to_string();
            if entry.file_type().unwrap().is_dir() {
                found.push((relative, 0));
                open.push(path);
            } else if relative != "run.lock" {
                found.push((relative, entry.metadata().unwrap().len()));
            }
        }
    }
    found.sort();
    found
}

fn unproven_position() {
    let lab = Lab::new("unproven-position");
    let core = lab.core("good");
    // A run that worked: stopped after 10 steps with a checkpoint.
    let stopped = |lab: &Lab| {
        let job = lab.start(&core, Some(10));
        assert_eq!(finish(&job).1, JobEnd::Cancelled);
        job.run_id().to_owned()
    };
    // Its log emptied and its checkpoints gone: nothing proves where it stands.
    let run = stopped(&lab);
    let path = lab.run_path(&run);
    fs::write(path.join("events.jsonl"), b"").unwrap();
    fs::remove_dir_all(path.join("checkpoints")).unwrap();
    let what = "an empty log without a checkpoint file";
    assert_damaged_untouched(&lab, &core, &run, "EL-CORE-017", what);
    // Its first line damaged, without a line break, and its checkpoints gone.
    let run = stopped(&lab);
    let path = lab.run_path(&run);
    fs::write(path.join("events.jsonl"), b"CORRUPTED_NOT_JSON").unwrap();
    fs::remove_dir_all(path.join("checkpoints")).unwrap();
    let what = "a damaged first line without a checkpoint file";
    assert_damaged_untouched(&lab, &core, &run, "EL-CORE-017", what);
    // The first line cut in the middle, the checkpoints kept.
    let run = stopped(&lab);
    let log = lab.run_path(&run).join("events.jsonl");
    let bytes = fs::read(&log).unwrap();
    fs::write(&log, &bytes[..20]).unwrap();
    let what = "a first line cut in the middle";
    assert_damaged_untouched(&lab, &core, &run, "EL-CORE-017", what);
    // An empty log beside the empty folders of two segments.
    let run = stopped(&lab);
    let path = lab.run_path(&run);
    fs::write(path.join("events.jsonl"), b"").unwrap();
    fs::remove_dir_all(path.join("checkpoints")).unwrap();
    for part in ["part1", "part2"] {
        fs::create_dir_all(path.join("checkpoints").join(part)).unwrap();
    }
    let what = "an empty log beside empty segment folders";
    assert_damaged_untouched(&lab, &core, &run, "EL-CORE-017", what);
    // A run that never made a step, as its job leaves it when the program stops right
    // after the start: its log holds the start and nothing else. It continues from step 0.
    let run = stopped(&lab);
    let path = lab.run_path(&run);
    let start = read_events(&lab, &run)[0].clone();
    assert!(matches!(start, Event::Started { step: 0, .. }), "{start:?}");
    write_events(&lab, &run, &[start]);
    fs::remove_dir_all(path.join("checkpoints")).unwrap();
    fs::create_dir_all(path.join("checkpoints").join("part1")).unwrap();
    let summary = listed(&lab, &core, &run);
    assert_eq!(summary.state, RunState::Interrupted, "{summary:?}");
    let resumed = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    let (events, end) = finish(&resumed);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    assert!(
        matches!(events[0], Event::Started { step: 0, .. }),
        "{events:?}"
    );
    // A job writes the start of a new run before its manifest. While it makes the files of
    // the run under its lock, a folder without a manifest whose log holds only that start is
    // a run being made; without the lock its job ended before it made the record, and the
    // folder holds no run: it is not listed, and it is not continued.
    let run = stopped(&lab);
    let path = lab.run_path(&run);
    let start = read_events(&lab, &run)[0].clone();
    write_events(&lab, &run, std::slice::from_ref(&start));
    fs::remove_file(path.join("manifest.json")).unwrap();
    fs::remove_dir_all(path.join("checkpoints")).unwrap();
    fs::create_dir_all(path.join("checkpoints").join("part1")).unwrap();
    let lock = hold_lock(&lab, &run);
    let summary = listed(&lab, &core, &run);
    assert_eq!(summary.state, RunState::Running, "{summary:?}");
    drop(lock);
    let runs = core.runs(&lab.project).unwrap();
    assert!(runs.iter().all(|summary| summary.run_id != run), "{runs:?}");
    let refused = core.resume_run(&lab.project, &run, RunOptions::default());
    assert_eq!(refused.map(drop).unwrap_err().code(), "EL-CORE-006");
    // With anything of the work in it, a folder without a manifest lost its record.
    let step = Event::Step {
        step: 1,
        loss: 0.5,
        learning_rate: 0.1,
    };
    write_events(&lab, &run, &[start, step]);
    let summary = listed(&lab, &core, &run);
    assert_eq!(summary.state, RunState::Damaged, "{summary:?}");
}

fn cancel_again() {
    let lab = Lab::new("cancel-again");
    // After the cancel the worker writes a checkpoint of 16 MiB, which the core reads in
    // pieces; the caller asks to cancel again and again meanwhile.
    let core = lab.core("until-cancel-large");
    let job = lab.start(&core, None);
    loop {
        match job.next(Duration::from_secs(60)) {
            Some(JobMessage::Event(Event::Step { step: 1, .. })) => break,
            Some(JobMessage::Event(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    let ended = std::sync::atomic::AtomicBool::new(false);
    let (events, end) = std::thread::scope(|scope| {
        scope.spawn(|| {
            while !ended.load(std::sync::atomic::Ordering::SeqCst) {
                job.cancel();
                core.cancel_job(job.job()).unwrap();
                std::thread::yield_now();
            }
        });
        let finished = finish(&job);
        ended.store(true, std::sync::atomic::Ordering::SeqCst);
        finished
    });
    // Each further request changes nothing: the stop keeps the checkpoint it wrote.
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    let log = lab.log(job.run_id());
    let tail: Vec<&Event> = log.events.iter().rev().take(2).rev().collect();
    assert!(
        matches!(
            tail.as_slice(),
            [
                Event::Checkpoint { step: 1, .. },
                Event::Cancelled { step: 1 }
            ]
        ),
        "{:?}",
        log.events
    );
    assert_eq!(log.events[log.events.len() - 2..], events[..], "{events:?}");
    let summary = listed(&lab, &core, job.run_id());
    assert_eq!(summary.checkpoint_step, Some(1), "{summary:?}");
}

/// The most bytes of one text the core passes on, and of a code.
const SHOWN_BYTES: usize = 8_192;
const CODE_BYTES: usize = 64;

/// Fails if `text` is longer than the core passes on or holds a control character other
/// than a line break or a tab.
fn assert_shown(what: &str, text: &str) {
    assert!(
        text.len() <= SHOWN_BYTES,
        "{what}: {} bytes, more than {SHOWN_BYTES}",
        text.len()
    );
    let control = text
        .chars()
        .find(|character| character.is_control() && !matches!(character, '\n' | '\t'));
    assert!(
        control.is_none(),
        "{what}: the control character {control:?} passed"
    );
}

fn assert_code(what: &str, code: &str) {
    assert!(
        code.len() <= CODE_BYTES,
        "{what}: a code of {} bytes",
        code.len()
    );
    assert!(
        !code.contains(['\n', '\t']),
        "{what}: a code of more than one line"
    );
    assert_shown(what, code);
}

fn assert_error_shown(what: &str, error: &easylabs_core::CoreError) {
    assert_code(what, error.code());
    assert_shown(what, &error.to_string());
}

fn assert_failure_shown(what: &str, failure: &easylabs_core::Failure) {
    assert_code(what, &failure.code);
    assert_shown(what, &failure.to_string());
}

fn assert_event_shown(what: &str, event: &Event) {
    match event {
        Event::Started { run_id, device, .. } => {
            assert_shown(what, run_id);
            assert_shown(what, device);
        }
        Event::Checkpoint { file, sha256, .. } | Event::File { file, sha256, .. } => {
            assert_shown(what, file);
            assert_shown(what, sha256);
        }
        Event::Measures { values, .. } => {
            for measure in values {
                assert_shown(what, &measure.name);
            }
        }
        Event::Failed { code, message, .. } => {
            assert_code(what, code);
            assert_shown(what, &format!("{code}: {message}"));
        }
        Event::Parameters { .. }
        | Event::Step { .. }
        | Event::Finished { .. }
        | Event::Cancelled { .. } => {}
    }
}

fn assert_log_shown(what: &str, log: &easylabs_core::LogSummary) {
    if let Some(record) = &log.last_checkpoint {
        assert_shown(what, &record.file);
        assert_shown(what, &record.sha256);
    }
    if let Some((code, message)) = &log.last_failure {
        assert_code(what, code);
        assert_shown(what, &format!("{code}: {message}"));
    }
}

fn assert_summary_shown(what: &str, summary: &easylabs_core::RunSummary) {
    assert_shown(what, &summary.run_id);
    assert_shown(what, summary.created_utc.as_deref().unwrap_or_default());
    for failure in [&summary.last_failure, &summary.problem]
        .into_iter()
        .flatten()
    {
        assert_failure_shown(what, failure);
    }
}

fn assert_detail_shown(what: &str, detail: &easylabs_core::RunDetail) {
    assert_summary_shown(what, &detail.summary);
    assert_log_shown(what, &detail.log);
    let manifest = &detail.manifest;
    for text in [
        &manifest.run_id,
        &manifest.created_utc,
        &manifest.recipe_sha256,
        &manifest.graph_sha256,
        &manifest.dataset_sha256,
        &manifest.engine.name,
        &manifest.engine.version,
        &manifest.device,
    ] {
        assert_shown(what, text);
    }
    for block in &manifest.blocks {
        assert_shown(what, block.id.as_str());
        assert_shown(what, &block.file);
        assert_shown(what, &block.sha256);
    }
    let recipe = &detail.recipe;
    assert_shown(what, &recipe.graph);
    assert_shown(what, &recipe.data);
    for used in [&recipe.loss, &recipe.optimizer, &recipe.schedule] {
        assert_shown(what, used.id.as_str());
        for (key, value) in &used.params {
            assert_shown(what, key);
            if let easylabs_ir::ParamValue::Text(text) = value {
                assert_shown(what, text);
            }
        }
    }
}

/// Every message of `job` until it ends, each checked.
fn assert_job_shown(what: &str, job: &JobHandle) -> JobEnd {
    assert_shown(what, job.run_id());
    assert_shown(what, job.recorded_device().unwrap_or_default());
    let mut events = Vec::new();
    let end = job.wait_with(&mut |message| match message {
        JobMessage::Event(event) => events.push(event.clone()),
        JobMessage::LeftOver(left) => {
            assert_shown(what, &left.shown);
            assert_shown(what, &left.reason);
        }
        JobMessage::Output(output) => panic!("a run sent an answer: {output:?}"),
        JobMessage::Machine(report) => panic!("no machine computes it: {report:?}"),
        JobMessage::Ended(_) => {}
    });
    for event in &events {
        assert_event_shown(what, event);
    }
    if let JobEnd::Failed(failure) = &end {
        assert_failure_shown(what, failure);
    }
    end
}

/// A text of about 1 MB, with control characters all through it.
fn megabyte() -> String {
    "\u{1b}[2J\r\u{7}x".repeat(150_000)
}

/// What a project shows of itself: its name, its lists.
fn assert_project_shown(what: &str, project: &Project) {
    assert_shown(what, &project.file.name);
    for list in [
        &project.graphs,
        &project.recipes,
        &project.datasets,
        &project.blocks,
    ] {
        for name in list {
            assert_shown(what, name);
        }
    }
}

fn every_text_bounded() {
    use easylabs_ir::{ParamValue, SafetyProfile};
    let mut lab = Lab::new("every-text");
    // The standard profile: its text limit is far above what the core passes on.
    lab.allow(SafetyProfile::Standard);
    let mega = megabyte();
    let good = lab.core("good");
    assert_project_shown("the project", &lab.project);

    // What a caller asks for.
    let ask = |what: &str, result: Result<(), easylabs_core::CoreError>| {
        if let Err(error) = result {
            assert_error_shown(what, &error);
        }
    };
    let new = lab.scratch.path("new");
    ask(
        "the name of a new project",
        good.create_project(&new, &mega, "tiny-bytes").map(drop),
    );
    let other = lab.scratch.path("other");
    ask(
        "the template of a new project",
        good.create_project(&other, "", &mega).map(drop),
    );
    let far = std::path::Path::new(&mega);
    ask("a project folder", good.open_project(far).map(drop));
    ask(
        "a project folder to allow",
        good.trust_project(far, SafetyProfile::Learning).map(drop),
    );
    ask(
        "a recipe file",
        good.load_recipe(&lab.project, &mega).map(drop),
    );
    ask(
        "a run to continue",
        good.resume_run(&lab.project, &mega, RunOptions::default())
            .map(drop),
    );
    ask(
        "a run to show",
        good.run_detail(&lab.project, &mega).map(drop),
    );
    ask(
        "the events of a run",
        good.run_events(&lab.project, &mega, &mut |event| {
            assert_event_shown("an event of an unknown run", event);
        })
        .map(drop),
    );
    let legacy = lab.scratch.path("old.json");
    let dirty = crate::worker::dirty_text();
    let quoted = serde_json::to_string(&dirty).unwrap();
    fs::write(
        &legacy,
        format!(
            r#"{{
  "schema": "easy-labs-tensor-graph-v1",
  "batch": {quoted},
  "mode": {quoted},
  "training": {{ {quoted}: {quoted} }},
  "context": 16,
  "vocab": 16,
  "nodes": [
    {{ "id": "tokens", "op": "input_ids", "inputs": [], "options": {{}} }},
    {{ "id": "layer_01", "op": "embedding", "inputs": ["tokens"], "options": {{ "width": 8 }} }},
    {{ "id": "layer_02", "op": "head", "inputs": ["layer_01"], "options": {{}} }}
  ],
  "output": "layer_02"
}}"#
        ),
    )
    .unwrap();
    ask(
        "a file to import",
        good.import_graph(&lab.project, far, "old").map(drop),
    );
    ask(
        "the name of an imported graph",
        good.import_graph(&lab.project, &legacy, &mega).map(drop),
    );
    match good.import_graph(&lab.project, &legacy, "old") {
        Ok(report) => {
            assert_shown("an imported graph", &report.graph);
            for setting in &report.dropped {
                assert_shown("a setting an import dropped", setting);
            }
        }
        Err(error) => assert_error_shown("an import", &error),
    }

    // What a worker answers to a short order.
    let dirty_core = lab.core("dirty");
    for device in dirty_core.devices().unwrap() {
        assert_shown("a device", &device.name);
    }
    for project in [None, Some(&lab.project)] {
        for block in dirty_core.blocks(project).unwrap() {
            assert_shown("a block", block.id.as_str());
            for text in [&block.kind, &block.title, &block.summary, &block.source] {
                assert_shown("a block", text);
            }
            assert_shown("a block", block.file.as_deref().unwrap_or_default());
            assert_shown("an origin", block.origin.as_ref().unwrap().as_str());
            for port in block.inputs.iter().chain(&block.outputs) {
                assert_shown("a port", &port.name);
                assert_shown("a port", &port.summary);
            }
            let BlockVerdict::Rejected { file, .. } = &block.verdict else {
                panic!("{:?}", block.verdict);
            };
            assert_shown("the place of a fault", file.as_deref().unwrap());
            for param in &block.params {
                for text in [&param.name, &param.kind, &param.summary] {
                    assert_shown("a parameter", text);
                }
                if let Some(ParamValue::Text(text)) = &param.default {
                    assert_shown("the default of a parameter", text);
                }
            }
            assert_failure_shown("the problem of a block", block.problem.as_ref().unwrap());
            // A name of a value that is no name has no place in an explanation.
            let fault = block.fault.as_ref().unwrap();
            assert_eq!(fault.code, "EL-FORMULA-008");
            assert_eq!(fault.values.keys().collect::<Vec<_>>(), ["name"]);
            assert_shown("a value of a fault", &fault.values["name"]);
        }
    }
    let graph = easylabs_ir::Graph::from_json(
        &fs::read(lab.project.folder.join("graphs/main.json")).unwrap(),
    )
    .unwrap();
    for checked in [
        dirty_core.check(&lab.project, &lab.recipe),
        dirty_core.check_graph(&lab.project, &graph),
    ] {
        let report = checked.unwrap();
        for output in &report.outputs {
            assert_shown("an output of a check", output);
        }
        assert_shown(
            "the device of a check",
            report.device.as_deref().unwrap_or_default(),
        );
    }

    // What a worker reports while it trains: a device with a long name.
    let huge = lab.core("huge-device");
    let job = lab.start(&huge, None);
    let end = assert_job_shown("a run on a device with a long name", &job);
    assert!(matches!(end, JobEnd::Failed(_)), "{end:?}");

    // What the files of a run say.
    let finished = finished_run(&lab, &good);
    let path = lab.run_path(&finished);
    let mut recipe = Recipe::from_json(&fs::read(path.join("recipe.json")).unwrap()).unwrap();
    recipe
        .loss
        .params
        .insert("note".to_owned(), ParamValue::Text(dirty.clone()));
    fs::write(path.join("recipe.json"), recipe.to_json().unwrap()).unwrap();
    let mut manifest =
        RunManifest::from_json(&fs::read(path.join("manifest.json")).unwrap()).unwrap();
    let long = "z".repeat(200_000);
    manifest.limits.graph.max_text_bytes = 1 << 20;
    manifest.recipe_sha256 = recipe.fingerprint().unwrap();
    manifest.created_utc.clone_from(&long);
    manifest.engine.name.clone_from(&long);
    manifest.engine.version.clone_from(&long);
    manifest.device.clone_from(&long);
    fs::write(path.join("manifest.json"), manifest.to_json().unwrap()).unwrap();
    // The log is bound to the copies of the run: it is written anew with the new recipe, so
    // that the run is whole and its long texts are shown.
    rebind(&lab, &finished, &manifest);
    // A failure with a long message, and one with a long code.
    let mut failed_runs = Vec::new();
    for (code, message) in [
        ("EL-API-232".to_owned(), "m\n".repeat(300_000)),
        (
            format!("EL-{}-232", "C".repeat(400_000)),
            "short".to_owned(),
        ),
    ] {
        let job = lab.start(&good, Some(5));
        assert_eq!(finish(&job).1, JobEnd::Cancelled);
        let run = job.run_id().to_owned();
        let mut events = read_events(&lab, &run);
        let Some(Event::Cancelled { step }) = events.pop() else {
            panic!("the run did not end with its stop: {events:?}");
        };
        events.push(Event::Failed {
            step,
            code,
            message,
        });
        write_events(&lab, &run, &events);
        failed_runs.push(run);
    }
    // A line whose kind of event is not one, its name 900 kB long.
    let unknown = finished_run(&lab, &good);
    let events = lab.run_path(&unknown).join("events.jsonl");
    let mut bytes = fs::read(&events).unwrap();
    bytes.extend_from_slice(format!("{{\"event\":\"{}\"}}\n", "u".repeat(900_000)).as_bytes());
    fs::write(&events, &bytes).unwrap();

    for summary in good.runs(&lab.project).unwrap() {
        assert_summary_shown("a run in the list", &summary);
    }
    for run in [&finished, &failed_runs[0], &failed_runs[1], &unknown] {
        match good.run_detail(&lab.project, run) {
            Ok(detail) => assert_detail_shown("a run", &detail),
            Err(error) => {
                assert_eq!(
                    run, &unknown,
                    "only the run with the unknown event is damaged: {error}"
                );
                assert_error_shown("a run", &error);
            }
        }
        let read = good.run_events(&lab.project, run, &mut |event| {
            assert_event_shown("an event of a run", event);
        });
        match read {
            Ok(log) => assert_log_shown("the log of a run", &log),
            Err(error) => assert_error_shown("the log of a run", &error),
        }
        let scanned = easylabs_core::scan_log(
            &lab.run_path(run).join("events.jsonl"),
            run,
            None,
            1 << 26,
            &mut |event| assert_event_shown("a scanned event", event),
        );
        match scanned {
            Ok(log) => assert_log_shown("a scanned log", &log),
            Err(error) => {
                assert_code("a scanned log", error.code());
                assert_shown("a scanned log", &error.to_string());
            }
        }
        if let Ok(job) = good.resume_run(&lab.project, run, RunOptions::default()) {
            assert_job_shown("a continued run", &job);
        }
    }
}

fn lost_logs() {
    let lab = Lab::new("lost-logs");
    let core = lab.core("good");
    let job = lab.start(&core, Some(10));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let events_path = lab.run_path(&run).join("events.jsonl");
    let mut events = read_events(&lab, &run);
    assert_eq!(events.pop(), Some(Event::Cancelled { step: 10 }));
    let honest: String = events
        .iter()
        .map(|event| event.to_line().unwrap())
        .collect();

    // A run with a record and no log has lost its history; it never starts again from 0.
    fs::remove_file(&events_path).unwrap();
    assert_damaged(&lab, &core, &run, "EL-CORE-017", "a log that is lost");

    // Bytes without a line break are the rest of an event the worker did not finish only
    // if they can begin one. A log of nothing but such bytes records no start: beside a
    // manifest that is a run that lost its history.
    for (what, tail, code) in [
        ("a log of nothing but other bytes", "", "EL-CORE-017"),
        ("other bytes after the events", honest.as_str(), "EL-IR-231"),
    ] {
        let mut bytes = tail.as_bytes().to_vec();
        bytes.extend_from_slice(b"not an event, and no line break");
        fs::write(&events_path, &bytes).unwrap();
        assert_damaged(&lab, &core, &run, code, what);
    }

    // The beginning of an event after the events is a run that stopped while it wrote.
    let mut bytes = honest.into_bytes();
    bytes.extend_from_slice(b"{\"event\":\"st");
    fs::write(&events_path, &bytes).unwrap();
    let summary = &core.runs(&lab.project).unwrap()[0];
    assert_eq!(summary.state, RunState::Interrupted, "{summary:?}");
    assert_eq!(summary.problem, None);
    let resumed = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    let (events, end) = finish(&resumed);
    assert_eq!(end, JobEnd::Finished, "{events:?}");
}

/// How many parts the combinations of one kind of lock are tested in, so that each part
/// ends well within the time of one scenario.
const TABLE_PARTS: usize = 8;

/// Every combination of the files of a run ([`crate::run_cases`]), each as a run of its own,
/// read through every public way of the core: the list, the details, the events and the
/// continuation. Each must give the state of the one table; a run that is refused stays as
/// it was, and a run that continues starts from the step the table names. The combinations
/// with a free lock and those with a held one are tested in parts, each within its time.
///
/// The combinations of the files of a run with `lock` whose number is `part` modulo
/// [`TABLE_PARTS`]: each listed in the state of the one table, its details and events
/// there only when the files prove the run, and continued only from where they prove.
fn state_table(lock: crate::run_cases::Lock, part: usize) {
    use crate::run_cases::{
        Case, Expected, Lock, Log, Manifest, RecipeCopy, Source, copy_folder, every_case, hold,
        make, named, snapshot,
    };
    let lab = Lab::new(&format!("table-{lock:?}-{part}"));
    let core = lab.core("good");
    let stop_at = |step| RunOptions {
        stop_after: Some(step),
        ..RunOptions::default()
    };
    let first = lab.start(&core, Some(10));
    assert_eq!(finish(&first).1, JobEnd::Cancelled);
    let run = first.run_id().to_owned();
    let second = core.resume_run(&lab.project, &run, stop_at(20)).unwrap();
    assert_eq!(finish(&second).1, JobEnd::Cancelled);
    let source = Source {
        stopped: lab.scratch.path("source/stopped"),
        finished: lab.scratch.path("source/finished"),
    };
    copy_folder(&lab.run_path(&run), &source.stopped);
    let third = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&third).1, JobEnd::Finished);
    copy_folder(&lab.run_path(&run), &source.finished);

    let cases: Vec<Case> = every_case()
        .into_iter()
        .filter(|case| case.lock == lock)
        .enumerate()
        .filter(|(number, _)| number % TABLE_PARTS == part)
        .map(|(_, case)| case)
        .collect();
    let mut tally = std::collections::BTreeMap::<String, usize>::new();
    for (number, chunk) in cases.chunks(48).enumerate() {
        let project = core
            .create_project(
                &lab.scratch.path(&format!("table-{number}")),
                "lab",
                "tiny-bytes",
            )
            .unwrap();
        let mut made: Vec<(String, Case, Expected)> = Vec::new();
        let mut locks = Vec::new();
        for (index, case) in chunk.iter().enumerate() {
            let name = format!("run-c{number:02}-{index:02}");
            let expected = make(*case, &source, &project.folder, &name);
            if case.lock == Lock::Held {
                locks.push(hold(&project.folder.join("runs").join(&name)));
            }
            *tally
                .entry(
                    format!("{expected:?}")
                        .split(' ')
                        .next()
                        .unwrap_or("")
                        .to_owned(),
                )
                .or_default() += 1;
            made.push((name, *case, expected));
        }
        let listed = core.runs(&project).unwrap();
        let unlisted = made
            .iter()
            .filter(|(_, _, expected)| *expected == Expected::Unlisted)
            .count();
        assert_eq!(listed.len(), made.len() - unlisted);
        for (name, case, expected) in &made {
            let what = named(*case);
            let summary = listed.iter().find(|summary| summary.run_id == *name);
            // A folder that holds no run is not listed and has neither details nor events.
            if *expected == Expected::Unlisted {
                assert!(summary.is_none(), "{what}: listed as {summary:?}");
                let detail = core.run_detail(&project, name);
                assert_eq!(
                    detail.map(drop).map_err(|error| error.code().to_owned()),
                    Err("EL-CORE-006".to_owned()),
                    "{what}"
                );
                let read = core.run_events(&project, name, &mut |_| {});
                assert_eq!(
                    read.map(drop).map_err(|error| error.code().to_owned()),
                    Err("EL-CORE-006".to_owned())
                );
                continue;
            }
            let summary = summary.unwrap_or_else(|| panic!("{what}: not listed"));
            let state = match expected {
                Expected::Unlisted => unreachable!(),
                Expected::Running => RunState::Running,
                Expected::Interrupted { .. } => RunState::Interrupted,
                Expected::Cancelled { .. } => RunState::Cancelled,
                Expected::Finished => RunState::Finished,
                Expected::Damaged => RunState::Damaged,
            };
            assert_eq!(summary.state, state, "{what}: {:?}", summary.problem);
            assert_eq!(
                summary.problem.is_some(),
                state == RunState::Damaged,
                "{what}: {:?}",
                summary.problem
            );
            let free = case.lock == Lock::Free;
            assert_eq!(
                summary.resumable,
                expected.resumes_from().is_some() && free,
                "{what}"
            );
            if let Some(from) = expected.resumes_from() {
                assert_eq!(summary.checkpoint_step.unwrap_or(0), from, "{what}");
            }
            // A run an earlier version wrote says so, and what to do.
            if case.log == Log::OldStart
                && case.manifest == Manifest::Valid
                && case.recipe == RecipeCopy::Pinned
            {
                let problem = summary.problem.as_ref().unwrap();
                assert!(
                    problem.message.contains("earlier version of EasyLabs")
                        && problem.message.contains("Start the run again"),
                    "{what}: {problem}"
                );
            }

            // The details and the events exist only for a run the files prove.
            let readable =
                !matches!(expected, Expected::Damaged) && !(case.manifest == Manifest::Missing);
            let detail = core.run_detail(&project, name);
            assert_eq!(detail.is_ok(), readable, "{what}: {detail:?}");
            if let Ok(detail) = &detail {
                assert_eq!(detail.summary.state, state, "{what}");
                assert_eq!(detail.summary.resumable, summary.resumable, "{what}");
            }
            let mut events = Vec::new();
            let read = core.run_events(&project, name, &mut |event| events.push(event.clone()));
            assert_eq!(read.is_ok(), readable, "{what}: {read:?}");
            if readable {
                assert_eq!(
                    matches!(events.last(), Some(Event::Finished { .. })),
                    *expected == Expected::Finished,
                    "{what}"
                );
            }
        }
        drop(locks);

        // The continuation, with the lock held again where the case holds it.
        let mut locks = Vec::new();
        for (name, case, _) in &made {
            if case.lock == Lock::Held {
                locks.push(hold(&project.folder.join("runs").join(name)));
            }
        }
        for (name, case, expected) in &made {
            let what = named(*case);
            let folder = project.folder.join("runs").join(name);
            let before = snapshot(&folder);
            let resumed = core.resume_run(&project, name, RunOptions::default());
            match (expected.resumes_from(), case.lock) {
                (Some(from), Lock::Free) => {
                    let job = resumed.unwrap_or_else(|error| panic!("{what}: {error}"));
                    let (seen, end) = finish(&job);
                    assert_eq!(end, JobEnd::Finished, "{what}: {seen:?}");
                    assert!(
                        matches!(seen.first(), Some(Event::Started { step, .. }) if *step == from),
                        "{what}: continued from {:?}",
                        seen.first()
                    );
                    let after = core.run_detail(&project, name).unwrap();
                    assert_eq!(after.summary.state, RunState::Finished, "{what}");
                }
                _ => {
                    let error = match resumed {
                        Err(error) => error,
                        Ok(job) => panic!("{what}: continued, ending {:?}", finish(&job)),
                    };
                    let code = error.code();
                    match (case.lock, expected) {
                        (Lock::Held, _) => assert_eq!(code, "EL-CORE-005", "{what}: {error}"),
                        (Lock::Free, Expected::Finished) => {
                            assert_eq!(code, "EL-CORE-007", "{what}: {error}");
                        }
                        _ => assert!(code.starts_with("EL-"), "{what}: {error}"),
                    }
                    assert!(
                        snapshot(&folder) == before,
                        "{what}: the refusal changed the run"
                    );
                }
            }
        }
        drop(locks);
    }
    println!(
        "    {} combinations, lock {lock:?}, part {} of {TABLE_PARTS}: {tally:?}",
        cases.len(),
        part + 1
    );
}

/// A run made under the standard profile, then the project allowed only the learning
/// profile: the run keeps the state its files prove, but it is not offered to continue and
/// a continuation is refused without a change to its folder; under the standard profile
/// again it continues.
fn stricter_profile() {
    use easylabs_ir::SafetyProfile;
    let mut lab = Lab::new("stricter");
    lab.allow(SafetyProfile::Standard);
    // More steps than the learning profile allows, few enough for the standard one.
    let mut long = lab.recipe.clone();
    long.steps = 3_000;
    fs::write(
        lab.project.folder.join("recipes/long.json"),
        long.to_json().unwrap(),
    )
    .unwrap();
    let core = lab.core("good");
    let recipe = core.load_recipe(&lab.project, "recipes/long.json").unwrap();
    let options = |stop_after| RunOptions {
        stop_after,
        ..RunOptions::default()
    };
    let job = core
        .start_run(&lab.project, &recipe, options(Some(10)))
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    assert!(listed(&lab, &core, &run).resumable);

    lab.allow(SafetyProfile::Learning);
    let core = lab.core("good");
    let summary = listed(&lab, &core, &run);
    assert_eq!(summary.state, RunState::Cancelled, "{summary:?}");
    assert_eq!(summary.problem, None);
    assert!(!summary.resumable, "{summary:?}");
    let detail = core.run_detail(&lab.project, &run).unwrap();
    assert_eq!(detail.summary.state, RunState::Cancelled);
    assert!(!detail.summary.resumable);
    let before = folder_listing(&lab.run_path(&run));
    let refused = core.resume_run(&lab.project, &run, options(Some(20)));
    let error = match refused {
        Err(error) => error,
        Ok(job) => panic!("continued under stricter limits: {:?}", finish(&job)),
    };
    assert!(error.code().starts_with("EL-"), "{error}");
    assert_eq!(folder_listing(&lab.run_path(&run)), before);

    lab.allow(SafetyProfile::Standard);
    let core = lab.core("good");
    assert!(listed(&lab, &core, &run).resumable);
    let job = core
        .resume_run(&lab.project, &run, options(Some(20)))
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
}

/// Writes a copy of the recipe of `lab` with `steps` steps and a checkpoint every `every`
/// steps to the project and returns its name.
fn short_recipe(lab: &Lab, steps: u64, every: u64) -> String {
    let mut recipe = lab.recipe.clone();
    recipe.steps = steps;
    recipe.checkpoint_every = every;
    fs::write(
        lab.project.folder.join("recipes/short.json"),
        recipe.to_json().unwrap(),
    )
    .unwrap();
    "recipes/short.json".to_owned()
}

/// The names of the folders under `runs/` of the project of `lab`.
fn run_folders(lab: &Lab) -> std::collections::BTreeSet<String> {
    fs::read_dir(lab.project.folder.join("runs"))
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Starts the core of `lab` as a program of its own with the crash point `point` armed,
/// for a new run of `recipe` (`run` = `new`) or the run `run`. Returns whether it ended at
/// the point, and what it wrote; a core that passed every point ended with its job.
fn crash_core(lab: &Lab, point: u64, recipe: &str, run: &str) -> (bool, String) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--crash-core")
        .arg(point.to_string())
        .arg(lab.scratch.path("settings"))
        .arg(&lab.project.folder)
        .arg(recipe)
        .arg(run)
        .output()
        .unwrap();
    let said = format!(
        "{} {}",
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    )
    .trim()
    .to_owned();
    match output.status.code() {
        Some(easylabs_core::crash_points::CRASHED) => (true, said),
        Some(0) => (false, said),
        other => panic!("the core ended with {other:?}: {said}"),
    }
}

/// Checks that the run `run`, whose core or worker ended hard (`what` says where), is
/// listed as interrupted or as its log ended, never as damaged, that it can be continued,
/// and that it continues to its finish. Says what went wrong instead, so that a test can
/// report every point at which a run was left wrong, not just the first.
fn continues_after_crash(lab: &Lab, run: &str, what: &str) -> Result<(), String> {
    let core = lab.core("good");
    let runs = core
        .runs(&lab.project)
        .map_err(|e| format!("{what}: {e}"))?;
    let Some(summary) = runs.into_iter().find(|summary| summary.run_id == run) else {
        return Err(format!("{what}: the run is not listed"));
    };
    // A stop after the log recorded the finish leaves a finished run: nothing is continued.
    if summary.state == RunState::Finished && summary.problem.is_none() {
        let detail = core
            .run_detail(&lab.project, run)
            .map_err(|e| format!("{what}: finished without details: {e}"))?;
        return if detail.log.status == RunStatus::Finished && !detail.summary.resumable {
            Ok(())
        } else {
            Err(format!("{what}: finished, but {detail:?}"))
        };
    }
    if !matches!(
        summary.state,
        RunState::Interrupted | RunState::Failed | RunState::Cancelled
    ) || !summary.resumable
    {
        return Err(format!(
            "{what}: {:?} {} {:?}",
            summary.state, summary.resumable, summary.problem
        ));
    }
    let job = core
        .resume_run(&lab.project, run, RunOptions::default())
        .map_err(|e| format!("{what}: it does not continue: {e}"))?;
    let (events, end) = finish(&job);
    if end != JobEnd::Finished {
        return Err(format!("{what}: it ends {end:?} after {events:?}"));
    }
    let summary = listed(lab, &core, run);
    if summary.state != RunState::Finished {
        return Err(format!("{what}: once finished it is {:?}", summary.state));
    }
    Ok(())
}

/// Fails with every problem in `problems`, one per line.
fn none_of(problems: Vec<String>) {
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// A new run whose core ends hard at each point where it writes to the folder of the run,
/// one after the other, every point and not a sample: a run that was made (it has its
/// record) is interrupted and continues to its finish; a run ended before it was made
/// holds no work and is not listed as a run.
fn crash_new_run() {
    let lab = Lab::new("crash-new");
    let recipe = short_recipe(&lab, 4, 2);
    let mut problems = Vec::new();
    let mut point = 1;
    loop {
        let before = run_folders(&lab);
        let (crashed, said) = crash_core(&lab, point, &recipe, "new");
        let made: Vec<String> = run_folders(&lab).difference(&before).cloned().collect();
        let core = lab.core("good");
        if !crashed {
            assert!(point > 20, "only {point} crash points: {said}");
            assert_eq!(made.len(), 1, "{said}");
            assert_eq!(listed(&lab, &core, &made[0]).state, RunState::Finished);
            break;
        }
        assert!(made.len() <= 1, "{said}");
        if let Some(run) = made.first() {
            if lab.run_path(run).join("manifest.json").exists() {
                problems.extend(continues_after_crash(&lab, run, &said).err());
            } else {
                let runs = core.runs(&lab.project).unwrap();
                if let Some(summary) = runs.iter().find(|summary| summary.run_id == *run) {
                    problems.push(format!(
                        "{said}: a run that was never made is listed as {:?} {:?}",
                        summary.state, summary.problem
                    ));
                }
            }
            // The next point starts from the same runs folder, so that it counts the same
            // points.
            fs::remove_dir_all(lab.run_path(run)).unwrap();
        }
        point += 1;
    }
    none_of(problems);
}

/// Copies the files of the folder `from` into the new folder `to`, folders inside too.
fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// A run that stopped with a torn line at the end of its log, continued by a core that
/// ends hard at each point where it writes to the folder of the run, every point and not a
/// sample, each time from the same files: the run is interrupted or stopped as its log
/// says, and continues to its finish.
fn crash_resumed_run() {
    let lab = Lab::new("crash-resume");
    let recipe = short_recipe(&lab, 6, 2);
    crash_continued(&lab, &recipe);
}

/// As [`crash_resumed_run`], for a run that trains an adapter: also a stop around its file
/// leaves a run that continues to its finish.
fn crash_adapter_run() {
    let lab = Lab::new("crash-adapter");
    let first = finished_run(&lab, &lab.core("good"));
    let path = short_recipe(&lab, 6, 2);
    let short = lab.core("good").load_recipe(&lab.project, &path).unwrap();
    let recipe = Recipe {
        start: adapting(&lab, &first).start,
        adapter: adapting(&lab, &first).adapter,
        ..short
    };
    fs::write(lab.project.folder.join(&path), recipe.to_json().unwrap()).unwrap();
    crash_continued(&lab, &path);
}

/// Stops a run of the recipe file `recipe` after its third step, tears the end of its log
/// and continues it with a core that ends at each crash point in turn.
fn crash_continued(lab: &Lab, recipe: &str) {
    let core = lab.core("good");
    let short = core.load_recipe(&lab.project, recipe).unwrap();
    let options = RunOptions {
        stop_after: Some(3),
        ..RunOptions::default()
    };
    let job = core.start_run(&lab.project, &short, options).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    drop(core);
    let events = lab.run_path(&run).join("events.jsonl");
    let mut log = fs::OpenOptions::new().append(true).open(&events).unwrap();
    std::io::Write::write_all(&mut log, b"{\"event\":\"st").unwrap();
    drop(log);
    let kept = lab.scratch.path("kept-run");
    copy_folder(&lab.run_path(&run), &kept);
    let mut problems = Vec::new();
    let mut point = 1;
    loop {
        fs::remove_dir_all(lab.run_path(&run)).unwrap();
        copy_folder(&kept, &lab.run_path(&run));
        let (crashed, said) = crash_core(lab, point, recipe, &run);
        if !crashed {
            assert!(point > 10, "only {point} crash points: {said}");
            let core = lab.core("good");
            assert_eq!(listed(lab, &core, &run).state, RunState::Finished);
            break;
        }
        problems.extend(continues_after_crash(lab, &run, &said).err());
        point += 1;
    }
    none_of(problems);
}

/// A worker that ends in the middle of writing a checkpoint, at each point of its write,
/// or after it wrote a checkpoint ahead of the core, leaves a run that failed and
/// continues to its finish.
fn worker_ended_while_writing() {
    let lab = Lab::new("worker-ended");
    let recipe = short_recipe(&lab, 6, 2);
    let mut problems = Vec::new();
    for mode in ["die-writing-1", "die-writing-2", "die-writing-3", "ahead"] {
        let core = lab.core(mode);
        let short = core.load_recipe(&lab.project, &recipe).unwrap();
        let job = core
            .start_run(&lab.project, &short, RunOptions::default())
            .unwrap();
        let (_, end) = finish(&job);
        assert!(matches!(end, JobEnd::Failed(_)), "{mode}: {end:?}");
        problems.extend(continues_after_crash(&lab, job.run_id(), mode).err());
    }
    none_of(problems);
}

/// A run of the standard profile with more checkpoints in one segment than a folder of a
/// project may list entries is finished, not damaged: a limit the writing of a run does not
/// keep cannot make the run damaged when it is read.
fn many_checkpoints() {
    use easylabs_ir::SafetyProfile;
    let mut lab = Lab::new("many-checkpoints");
    lab.allow(SafetyProfile::Standard);
    let entries = SafetyProfile::Standard
        .limits(&crate::common::hardware())
        .files
        .max_entries;
    let mut recipe = lab.recipe.clone();
    recipe.steps = u64::try_from(entries).unwrap() + 4;
    recipe.checkpoint_every = 1;
    let core = lab.core("good");
    let job = core
        .start_run(&lab.project, &recipe, RunOptions::default())
        .unwrap();
    let (_, end) = finish_within(&job, Duration::from_secs(200));
    assert_eq!(end, JobEnd::Finished);
    let summary = listed(&lab, &core, job.run_id());
    assert_eq!(summary.state, RunState::Finished, "{summary:?}");
    assert!(core.run_detail(&lab.project, job.run_id()).is_ok());
}

/// A run looked at again and again while it computes, with a checkpoint after every step, is
/// running every time, never damaged: what a reader sees of a run that goes on is a state
/// the run passed through.
fn listed_while_computing() {
    let lab = Lab::new("listed-while-computing");
    let recipe = short_recipe(&lab, 1_500, 1);
    let core = lab.core("good");
    let short = core.load_recipe(&lab.project, &recipe).unwrap();
    let job = core
        .start_run(&lab.project, &short, RunOptions::default())
        .unwrap();
    let run = job.run_id().to_owned();
    let mut looks = 0;
    let mut wrong = Vec::new();
    let mut stepped = false;
    let mut end = None;
    while end.is_none() {
        for message in job.poll() {
            match message {
                JobMessage::Event(Event::Step { .. }) => stepped = true,
                JobMessage::Ended(ended) => end = Some(ended),
                JobMessage::Event(_) => {}
                other @ (JobMessage::LeftOver(_)
                | JobMessage::Output(_)
                | JobMessage::Machine(_)) => {
                    panic!("unexpected: {other:?}")
                }
            }
        }
        // Once the run made a step, it has its record and its details.
        if !stepped || end.is_some() {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        if let Some(summary) = core
            .runs(&lab.project)
            .unwrap()
            .into_iter()
            .find(|summary| summary.run_id == run)
        {
            looks += 1;
            // A run whose log records its finish says so while its job still ends.
            if !matches!(summary.state, RunState::Running | RunState::Finished) {
                wrong.push(format!("{:?} {:?}", summary.state, summary.problem));
            }
        }
        if let Err(error) = core.run_detail(&lab.project, &run) {
            wrong.push(format!("details: {error}"));
        }
    }
    assert_eq!(end, Some(JobEnd::Finished));
    assert!(
        looks > 20,
        "only {looks} looks at the run while it computed"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong answers of the list or the details in {looks} looks: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(5)]
    );
}

/// A finished run whose record was changed in one field, any field, is damaged: the log
/// pins the whole record, the engine, the device, the profile and the limits as much as the
/// copies. So is one whose first start names another device than its record. Each is
/// changed alone, with every other file as the run left it.
fn changed_record() {
    let lab = Lab::new("changed-record");
    let recipe = short_recipe(&lab, 4, 2);
    let core = lab.core("good");
    let short = core.load_recipe(&lab.project, &recipe).unwrap();
    let job = core
        .start_run(&lab.project, &short, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let run = job.run_id().to_owned();
    let path = lab.run_path(&run).join("manifest.json");
    let kept = fs::read(&path).unwrap();
    let record = RunManifest::from_json(&kept).unwrap();
    assert_eq!(listed(&lab, &core, &run).state, RunState::Finished);
    // One change of the record, by its name.
    type Change = Box<dyn Fn(&mut RunManifest)>;
    let changes: Vec<(&str, Change)> = vec![
        ("engine name", Box::new(|m| m.engine.name.push('x'))),
        ("engine version", Box::new(|m| m.engine.version.push('x'))),
        ("device", Box::new(|m| m.device.push('x'))),
        (
            "stricter memory",
            Box::new(|m| m.limits.worker.memory_mib /= 2),
        ),
        (
            "looser steps",
            Box::new(|m| m.limits.training.max_steps += 1_000),
        ),
        (
            "profile",
            Box::new(|m| m.profile = easylabs_ir::SafetyProfile::Standard),
        ),
        ("time", Box::new(|m| m.created_utc.push('x'))),
        (
            "confirmation",
            Box::new(|m| m.free_profile_confirmed = !m.free_profile_confirmed),
        ),
    ];
    let mut wrong = Vec::new();
    for (what, change) in &changes {
        let mut changed = record.clone();
        change(&mut changed);
        assert_ne!(changed, record, "{what}");
        fs::write(&path, changed.to_json().unwrap()).unwrap();
        let summary = listed(&lab, &core, &run);
        if summary.state != RunState::Damaged || core.run_detail(&lab.project, &run).is_ok() {
            wrong.push(format!("{what}: {:?}", summary.state));
        }
        fs::write(&path, &kept).unwrap();
    }
    assert_eq!(listed(&lab, &core, &run).state, RunState::Finished);

    let events = read_events(&lab, &run);
    let moved: Vec<Event> = events
        .iter()
        .map(|event| match event {
            Event::Started {
                schema_version,
                run_id,
                step,
                device,
                inputs_sha256,
            } => Event::Started {
                schema_version: *schema_version,
                run_id: run_id.clone(),
                step: *step,
                device: format!("{device}x"),
                inputs_sha256: inputs_sha256.clone(),
            },
            other => other.clone(),
        })
        .collect();
    write_events(&lab, &run, &moved);
    let summary = listed(&lab, &core, &run);
    if summary.state != RunState::Damaged {
        wrong.push(format!("device of the first start: {:?}", summary.state));
    }
    write_events(&lab, &run, &events);
    assert!(wrong.is_empty(), "still taken as the record: {wrong:?}");
}

/// A run made in the learning profile and continued after the project moved to the
/// standard profile computes its second segment under the limits its record names, not
/// under those in effect now: the record holds for every segment.
fn continued_under_the_record() {
    use easylabs_ir::{Limits, SafetyProfile};
    let mut lab = Lab::new("continued-under-record");
    let recipe = short_recipe(&lab, 20, 5);
    let core = lab.core("record-limits");
    let short = core.load_recipe(&lab.project, &recipe).unwrap();
    let options = RunOptions {
        stop_after: Some(10),
        ..RunOptions::default()
    };
    let job = core.start_run(&lab.project, &short, options).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    lab.allow(SafetyProfile::Standard);
    let core = lab.core("record-limits");
    let job = core
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
    let record =
        RunManifest::from_json(&fs::read(lab.run_path(&run).join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(record.profile, SafetyProfile::Learning);
    let seen: Vec<Limits> = fs::read_to_string(lab.project.folder.join("worker-limits.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(seen.len(), 2, "{seen:?}");
    for (segment, limits) in seen.iter().enumerate() {
        assert_eq!(
            *limits,
            record.limits,
            "segment {} computed under other limits than the record names",
            segment + 1
        );
    }
    assert_eq!(listed(&lab, &core, &run).state, RunState::Finished);
}

/// A project goes from one computer to another. A run begun where there is much memory can be
/// continued where there is less, with what there is; its record stays as it was made.
fn continued_with_less_memory() {
    use easylabs_ir::{Limits, SafetyProfile};
    let lab = Lab::new("continued-with-less-memory");
    let recipe = short_recipe(&lab, 20, 5);
    let core = lab.core("record-limits");
    let short = core.load_recipe(&lab.project, &recipe).unwrap();
    let options = RunOptions {
        stop_after: Some(10),
        ..RunOptions::default()
    };
    let job = core.start_run(&lab.project, &short, options).unwrap();
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let record = || fs::read(lab.run_path(&run).join("manifest.json")).unwrap();
    let begun = record();

    let hardware = Hardware { memory_mib: 4_096 };
    let small = lab.core_with("record-limits", |config| config.hardware = hardware);
    assert!(listed(&lab, &small, &run).resumable);
    let job = small
        .resume_run(&lab.project, &run, RunOptions::default())
        .unwrap();
    assert_eq!(finish(&job).1, JobEnd::Finished);
    assert_eq!(record(), begun);

    let large = RunManifest::from_json(&begun).unwrap().limits;
    let mut there = large;
    there.worker.memory_mib = SafetyProfile::Learning.limits(&hardware).worker.memory_mib;
    assert!(there.worker.memory_mib < large.worker.memory_mib);
    let seen: Vec<Limits> = fs::read_to_string(lab.project.folder.join("worker-limits.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(seen, [large, there]);
    assert_eq!(listed(&lab, &core, &run).state, RunState::Finished);
}

/// A run whose lock cannot be opened is not offered to continue: only a lock the core could
/// try proves that no job holds it. A run whose log ended keeps the state its log says; one
/// whose log did not end counts as running. A continuation is refused and changes nothing.
fn lock_not_looked_at() {
    let lab = Lab::new("lock-not-looked-at");
    let core = lab.core("good");
    let job = lab.start(&core, Some(5));
    assert_eq!(finish(&job).1, JobEnd::Cancelled);
    let run = job.run_id().to_owned();
    let lock = lab.run_path(&run).join("run.lock");
    fs::remove_file(&lock).unwrap();
    // A folder under the name of the lock: it cannot be opened as a file.
    fs::create_dir(&lock).unwrap();
    let summary = listed(&lab, &core, &run);
    assert_eq!(summary.state, RunState::Cancelled, "{summary:?}");
    assert!(!summary.resumable, "{summary:?}");
    let mut events = read_events(&lab, &run);
    assert!(matches!(events.pop(), Some(Event::Cancelled { .. })));
    write_events(&lab, &run, &events);
    let summary = listed(&lab, &core, &run);
    assert_eq!(summary.state, RunState::Running, "{summary:?}");
    assert!(!summary.resumable, "{summary:?}");
    let before = folder_listing(&lab.run_path(&run));
    let refused = core.resume_run(&lab.project, &run, RunOptions::default());
    assert!(refused.is_err(), "continued");
    assert_eq!(folder_listing(&lab.run_path(&run)), before);
}
