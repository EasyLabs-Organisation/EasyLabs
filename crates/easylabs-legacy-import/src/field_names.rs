//! The names of the fields of old files: fixed ones, which the earlier application gave.
//!
//! They are the same on every machine, so none of them says anything about the person whose
//! files these are, also where a word of one is the name of that person or of the computer:
//! `runner_sha256` for the user `runner`. A report that showed `<user>_sha256` would hide
//! nothing, and tell the name to everyone who knows the format. So the module `redact` leaves
//! these names as they are where a field is named, and cleans every other key as any text:
//! somebody gave it.

use std::{collections::HashSet, sync::LazyLock};

/// Every fixed name, in order, with white space between them: the fields of all formats of the
/// catalog, those of the files a migration makes of them, and the words that stand for a whole
/// file or a missing field in a report (`(split)`). The ending of a file name (`json`) is none of
/// them: so the module `redact` tells the file `graph.json` from the place of a field.
const FIELD_NAMES: &str = "
    __metadata__ a accepted accepted_assignments access_controlled accuracy action adapter
    adapter_manifest_sha256 adapter_methods adapter_minus_base adapter_parameters
    adapter_safetensors_sha256 adapter_top1_token_id adapters after aliases allow_cpu_fallback alpha
    alpha_bits answer answers architectural_ceiling architecture architecture_sha256 args artifact
    artifact_manifest_sha256 artifact_metadata artifact_verified asset assignments attempted
    attention automatic_result_retrieval automatic_upload b b_lost_case_ids b_minus_a_exact_answers
    b_minus_a_nats_per_target b_won_case_ids backend backend_bound backward_hardware_verified bandit
    base base_after_sha256 base_before_sha256 base_checkpoint_sha256 base_frozen base_job_sha256
    base_parameters base_recipe_sha256 base_sha256 base_top1_token_id base_updated
    base_weights_sha256 baseline baseline_weights_sha256 basis batch batch_pairs batch_preview
    before before_checkpoint_sha256 beta beta1 beta2 bias bias_report binding_sha256 block blocks
    bos both both_correct both_incorrect bytes bytes_hashed_across_references bytes_per_input cached
    cached_nodes can_start_jobs_via_mcp candidate candidate_count candidate_manifest_sha256
    candidate_safetensors_sha256 candidate_sha256 candidate_weights_sha256 capabilities
    capacity_per_expert capacity_policy caps_applied case_outcomes cases causal_documents cell_type
    cells center_width changed_cases channels check checkpoint checkpoint_every checkpoint_file
    checkpoint_format checkpoint_kind checkpoint_manifest_sha256 checkpoint_no_overwrite
    checkpoint_scope checkpoint_sha256 checks child_initial_weights_sha256 chosen claimed_backend
    claimed_committed_memory_mib claimed_cpu_percent_of_host claimed_elapsed_ms claimed_run_sha256
    claimed_trainer_threads classes cloud_compatible code code_language code_roundtrip command
    commit committed_memory_mib_readback complete complete_pairs component components compute config
    config_sha256 connection_opened contains_source_datasets contains_workspace_data content context
    context_tokens context_window controller conversion corpus_sha256 correct
    counted_activation_bytes counted_aux_bytes counted_buffer_bytes counts_by_declared_kind
    counts_by_split cpu cpu_budget_enforced cpu_fallback cpu_hard_percent_readback
    cpu_logical_budget cpu_percent cpu_plan cpu_plan_sha256 cpu_readback
    cross_split_independence_checked cuda cuda_api_devices cuda_build cursor_before
    custom_activation custom_code_draft data data_binding data_coverage data_fingerprints_enforced
    data_offsets data_type dataset dataset_binding datasets datasets_bound decode decoded_bytes
    decoded_format decoded_sha256 description descriptor_valid detected_npu_devices
    detected_xpu_devices dev_bytes dev_eval_updates dev_examples dev_pairs dev_sha256
    development_loss_after development_loss_before device device_actual device_budget_enforced
    device_count device_index device_requested dispatch_allowed display_name distinct_after_window
    distinct_in_window domain dpo_completed dpo_job_sha256 dropped dropped_assignments dtype
    duplicate_link_rejected duration_seconds edges effective_recipe elapsed_ms eligible_examples
    embedding engine english entries eos eos_count error errors eval_rows eval_sha256 eval_updates
    eval_used_for_updates evaluated_split evaluation evaluation_rerun evaluation_rows
    evaluation_started event exact exact_answers exact_resume examples examples_requiring_windows
    execution execution_count execution_device_verified execution_devices execution_enabled
    execution_ready expected_after expected_before expected_sha256 experiment expert expert_count
    expert_counts expert_l2_change expert_load expert_load_context_minus expert_load_context_plus
    expert_parameters experts expression extra extra_output f_at_2 factor_bytes factor_tensors
    fallback fallback_allowed family features file file_extension file_hashes_verified files
    files_copied final_checkpoint_sha256 final_holdout final_holdout_commitment_present
    final_holdout_verified final_protocol final_training_pair_loss fixed_dev_sha256 fixture format
    formula frame frames framework from frozen full_passes_after_window gain gained gate_l2_change
    gate_parameters generated_tokens gpu gpu_names gpu_or_npu_used gpu_percent_requested gradient
    graph graph_nodes graph_sha256 group groups guard hard_caps_enforced hard_limits_applied
    has_base_weights head header_check heads height hip hip_build holdout_bytes holdout_pairs
    holdout_sha256 holdout_used_for_updates host hosted_connection_established id identity ids image
    imported_report improved in included includes_dataset_copies includes_raw_data
    independent_of_all_prior_model_data_verified index inference inference_started input input_bytes
    input_elements input_sha256 input_shape input_tokens inputs inputs_sha256 instruction_pairs
    integrity_verified interface inventory ir_compatibility_verified job_bytes job_id job_inspection
    job_revision job_schema job_sha256 job_worker_mutex kb_job kb_portable_text kept_records
    kernel_contract kernelspec ki-baukasten-native kind l2 label language language_info last_loss
    last_position_top1 last_sft_loss layers leakage_check learning learning_rate left license
    license_status limits limits_claim limits_file_sha256 limits_verified_locally links list
    logical_threads login logit logit_shape lora_recipe_sha256 loss loss_after loss_before
    loss_units losses lost lr lr_bits manifest manifest_sha256 manual_transfer_required
    margin_orientation matches_reported_candidate_hash max_finite_difference_error max_input_tokens
    max_new_tokens max_updates mcp mcpServers mean_binary_nll mean_dpo_loss mean_margin mean_nll
    memory_mib memory_scope message metadata metadata_sha256 method methods metric_contract metrics
    midtraining_cursor midtraining_origin midtraining_preflight midtraining_updates min_p
    minimum_context_for_first_answer mode model model_bin_sha256 model_label model_loaded
    model_sha256 model_started model_type model_worker_enabled model_xml_sha256 models
    models_started module momentum name native_checkpoint_compatible native_operation nats
    nats_per_target navigation nbformat nbformat_minor neither next_index_after_window node
    node_count nodes nonce not_yet_seen_after_window note notebook notebook_job npu npu_candidates
    npu_devices npu_percent_requested objective observed observed_device observed_dtype off ok on op
    openvino_devices openvino_version operation optimizer optimizer_state options order order_sha256
    origin original_source_verified ort_providers out output output_bytes output_dtype
    output_elements output_shape output_tokens output_values outputs overlapping_context_slots
    padding_is_training_target padding_slots pair_weighting paired paired_final_outcomes pairs
    pairs_per_split parameter_bytes parameter_delta_l1 parameter_edit parameter_scope
    parameter_updated parameters params params_f32 parent parent_overlap_scope parent_payload_sha256
    parent_pre_updates parent_sha256 parent_train_sha256 parent_weights_sha256 passed path payload
    payload_sha256 peak_cuda_bytes phases physical_cores plan plan_check plan_sha256 planned_updates
    platform policy policy_initialization port position positions pre_completed pre_lr pre_lr_bits
    pre_lr_decimal pre_rows pre_steps pre_updates pre_updates_done preference
    preference_manifest_sha256 preference_outcome_movement pretrain pretrain_rows
    pretraining_updates prior_holdout_overlap_scope private_embedding probabilities probability
    probe_error profile profile_enforced profile_requested project project_sha256 prompt provenance
    provider python quality_scope qwen35_text qwen35_vision qwen_revision
    qwen_vision_processor_files rail ram_budget_mib ram_is_os_limit ram_mib_budget rank ratio
    raw_media_exported raw_records raw_sha256 recipe recipe_sha256 records reference
    reference_adjusted reference_manifest_sha256 reference_mean_dpo_loss
    reference_safetensors_sha256 reference_updated reference_weights_sha256 references
    registry_panes regressed rejected reload_verified remote_command remote_enforcement_verified
    remote_execution_verified remote_limits_verified remote_signature_verified
    remote_worker_build_attested remote_worker_file report report_sha256 reported reported_final
    requested requested_assignments requested_backend requested_caps_match_verified
    requested_cpu_percent requested_ram_mib required required_device required_vocab result
    result_fingerprints_verified results results_retrieved resume_identical resume_supported resumed
    retained_count revision revision_sha256 reward right rocm role rotation routed_assignments
    routes routing rows run run_id run_sha256 runner_sha runner_sha256 runs runtime runtime_build
    runtime_environment runtime_gate runtime_location runtime_probe safetensors_bytes
    safetensors_sha256 same_pairs_for_both same_recipe_and_mode same_report
    same_split_duplicates_dropped same_suffix_control same_tokens_and_masks_for_both
    same_training_inputs sample_rate_hz sampled_mean sampling scale_percent schedule schema
    schema_version scope scored_position scored_targets_in_window scored_tokens scored_windows
    seconds secret_input seed selected selected_npu_visible selection sep separator
    sequence_bytes_with_special_tokens sequence_limit sequence_tokens server_job_directory
    server_verified servers settings sft sft_completed sft_lr sft_lr_bits sft_lr_decimal
    sft_reference_manifest_sha256 sft_rows sft_sha256 sft_steps sft_updates sft_updates_done sha256
    shape shell sidebar_width signature_verified slope_at_2 slot smollm2_repo smollm2_revision
    smollm2_text source source_bit_depth source_bytes source_channels source_color_type
    source_included source_job_schema source_job_sha256 source_manifest_sha256 source_sha256 sources
    sparse split split_policy split_sha256 splits stage stage_complete_job_directory staged_bytes
    staged_job_sha256 staged_order_sha256 staged_package_verified start start_authorized state
    state_transfer status step steps strict_known_host_required summary supervised_targets
    supported_signatures target target_hits targets task temperature template tensor_check_started
    test_examples text theme threads ties to token token_count token_id token_ids token_text
    tokenizer tokenizer_sha256 tokenizers tokens tools top1_changed top_k top_p torch
    torch_cpu_threads torch_probe_failed torch_version total total_ram_bytes trace train train_after
    train_bytes train_examples train_loss_first train_loss_last train_pairs train_rows train_sha256
    train_tokens train_trace trainable_parameters trainer_threads training training_seconds
    training_sha256 training_started training_supported training_worker transformer transformers
    type unchanged unexpected unexpected_worker_text units unseen_dev_contexts
    unseen_dev_transitions unserved_tokens updates updates_this_invocation uploaded url valid
    valid_differentiable value values verification verified_checkpoint_bytes version view
    vision_draft vocab vocab_size vocabulary vram_mib_requested weight_bytes weight_decay
    weight_dtype weight_file weight_shapes_f32 weight_tensors weight_updates_allowed weights
    weights_sha256 weights_updated whole_plan_executable width window wins
    within_staged_memory_budget worker_architecture worker_file worker_gate worker_threads x xpu
    xpu_build xpu_devices zero_adapter_identity zero_target_windows_skipped
";

/// Whether `name` is a fixed name of a field.
pub(crate) fn is_field(name: &str) -> bool {
    static KNOWN: LazyLock<HashSet<&str>> =
        LazyLock::new(|| FIELD_NAMES.split_whitespace().collect());
    KNOWN.contains(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::path::Path;

    #[test]
    fn the_names_are_listed_once_in_order_and_are_plain() {
        let names: Vec<&str> = FIELD_NAMES.split_whitespace().collect();
        for pair in names.windows(2) {
            assert!(pair[0] < pair[1], "{} before {}", pair[0], pair[1]);
        }
        for name in names {
            assert!(crate::path::is_plain(name), "{name}");
        }
        for ending in [
            "json",
            "jsonl",
            "ipynb",
            "txt",
            "safetensors",
            "sqlite",
            "toml",
        ] {
            assert!(!is_field(ending), "{ending}");
        }
    }

    /// Every key of `value` that is not in the list, with those of the values inside it.
    fn unknown(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for (key, inner) in map {
                    if !is_field(key) {
                        found.push(key.clone());
                    }
                    unknown(inner, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| unknown(item, found)),
            _ => {}
        }
    }

    #[test]
    fn every_field_of_the_samples_is_listed() {
        let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")];
        let mut files = 0;
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).expect("folder") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    folders.push(path);
                } else if path
                    .extension()
                    .is_some_and(|extension| extension == "json")
                {
                    files += 1;
                    let bytes = std::fs::read(&path).expect("file");
                    let value = serde_json::from_slice(&bytes).expect("json");
                    let mut found = Vec::new();
                    unknown(&value, &mut found);
                    assert!(found.is_empty(), "{}: {found:?}", path.display());
                }
            }
        }
        assert!(files > 10, "only {files} samples were read");
    }
}
