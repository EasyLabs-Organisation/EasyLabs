//! What a failure says: what happened, why, what to do, and what a click can do about it.

use crate::common::{BOTH, assert_whole, engine_errors, node, plan_errors, render, typed_failures};
use easylabs_api::{EngineError, PlanError};
use easylabs_graph_model::{EditError, PortAddr};
use easylabs_i18n::Language;
use easylabs_ir::{DeviceChoice, GraphError};
use easylabs_workbench::{
    CoreFailure, FixAction, Place, Presentation, RunId, SettingsPage, WbError, place_of, present,
    present_edit_error,
};
use std::path::PathBuf;

fn parts(presentation: &Presentation, language: Language) -> [String; 3] {
    [
        render(&presentation.what, language),
        render(&presentation.why, language),
        render(&presentation.fix, language),
    ]
}

#[test]
fn every_kind_of_error_is_explained_in_three_whole_parts_in_both_languages() {
    for failure in typed_failures() {
        let presentation = present(&failure);
        assert_eq!(presentation.code, failure.code);
        let [en_what, ..] = parts(&presentation, Language::En);
        let [de_what, ..] = parts(&presentation, Language::De);
        assert_ne!(en_what, de_what, "{}", failure.code);
        for language in BOTH {
            for (part, text) in ["what", "why", "fix"]
                .into_iter()
                .zip(parts(&presentation, language))
            {
                assert_whole(&text, &format!("{} {part} {language:?}", failure.code));
            }
        }
    }
}

#[test]
fn every_kind_of_error_is_explained_by_its_own_text_not_by_the_general_one() {
    for failure in typed_failures() {
        let presentation = present(&failure);
        let expected = format!("error.{}.what", failure.code);
        assert_eq!(presentation.what.key(), expected, "{}", failure.code);
    }
}

#[test]
fn the_technical_details_hold_code_message_and_place_for_copying() {
    for failure in typed_failures() {
        let technical = present(&failure).technical;
        assert!(technical.contains(&failure.code), "{technical}");
        assert!(technical.contains(&failure.message), "{technical}");
        assert!(technical.contains("place: "), "{technical}");
    }
}

#[test]
fn the_values_of_the_error_are_put_into_the_text() {
    let failure: CoreFailure = PlanError::MissingInput {
        node: node("linear_1"),
        block: "std.linear".to_owned(),
        input: "x".to_owned(),
    }
    .into();
    let presentation = present(&failure);
    for language in BOTH {
        let what = render(&presentation.what, language);
        assert!(what.contains("linear_1") && what.contains('x'), "{what}");
    }
    let cycle: CoreFailure = GraphError::Cycle {
        nodes: vec![node("a"), node("b"), node("c")],
    }
    .into();
    assert!(render(&present(&cycle).what, Language::En).contains("a → b → c → a"));
    let limits: CoreFailure = GraphError::TooLarge {
        what: easylabs_ir::LimitKind::Nodes,
        found: 300,
        maximum: 256,
    }
    .into();
    let german = render(&present(&limits).what, Language::De);
    assert!(
        german.contains("300") && german.contains("256") && german.contains("Bausteine"),
        "{german}"
    );
}

#[test]
fn a_missing_input_offers_to_jump_to_the_input_first() {
    let failure: CoreFailure = PlanError::MissingInput {
        node: node("linear_1"),
        block: "std.linear".to_owned(),
        input: "x".to_owned(),
    }
    .into();
    let actions = present(&failure).actions;
    assert_eq!(
        actions[0],
        FixAction::FocusPort(PortAddr::Input {
            node: node("linear_1"),
            input: "x".to_owned()
        })
    );
    assert!(actions.contains(&FixAction::FocusNode(node("linear_1"))));
}

#[test]
fn a_missing_graphics_card_offers_the_processor_first() {
    let gpu: CoreFailure = EngineError::DeviceUnavailable {
        requested: DeviceChoice::Gpu,
        reason: "none".to_owned(),
    }
    .into();
    assert_eq!(
        present(&gpu).actions,
        vec![FixAction::UseCpu, FixAction::Retry]
    );
    let cpu: CoreFailure = EngineError::DeviceUnavailable {
        requested: DeviceChoice::Cpu,
        reason: "none".to_owned(),
    }
    .into();
    assert_eq!(present(&cpu).actions, vec![FixAction::Retry]);
}

#[test]
fn a_loss_that_ran_off_offers_a_lower_learning_rate() {
    let failure: CoreFailure = EngineError::NonFiniteLoss {
        step: 120,
        loss: f32::NAN,
    }
    .into();
    let presentation = present(&failure);
    assert_eq!(
        presentation.actions,
        vec![FixAction::LowerLearningRate { factor: 0.1 }]
    );
    let label = render(&presentation.actions[0].label(), Language::De);
    assert!(label.contains("10 %"), "{label}");
    let what = render(&presentation.what, Language::En);
    assert!(what.contains("120") && what.contains("NaN"), "{what}");
}

#[test]
fn the_caller_can_add_what_the_failure_does_not_carry() {
    let failure: CoreFailure = EngineError::NonFiniteLoss {
        step: 1,
        loss: f32::INFINITY,
    }
    .into();
    let run = RunId::new("run-7");
    let path = PathBuf::from("runs/run-7/events.jsonl");
    let presentation = present(&failure).with_run(&run).with_file(path.clone());
    let actions = presentation.actions;
    assert_eq!(actions[1], FixAction::ResumeRun(run));
    assert_eq!(actions[2], FixAction::OpenFile(path));
}

#[test]
fn an_error_of_the_worker_offers_the_node_it_names() {
    let failure = CoreFailure::worker("EL-API-403", "the block failed", Some(node("linear_1")));
    let presentation = present(&failure);
    assert_eq!(
        presentation.actions,
        vec![FixAction::FocusNode(node("linear_1"))]
    );
    for language in BOTH {
        for text in parts(&presentation, language) {
            assert_whole(&text, "worker failure");
        }
    }
}

#[test]
fn a_code_nobody_explains_gets_the_general_message_with_the_code() {
    let failure = CoreFailure::other("EL-NOPE-999", "something odd");
    let presentation = present(&failure);
    for language in BOTH {
        let [what, why, fix] = parts(&presentation, language);
        assert!(what.contains("EL-NOPE-999"), "{what}");
        assert_whole(&why, "why");
        assert_whole(&fix, "fix");
    }
    assert!(presentation.technical.contains("something odd"));
}

#[test]
fn a_known_code_without_the_values_its_explanation_needs_gets_the_general_message() {
    let failure = CoreFailure::other("EL-API-232", "node \"x\": the input is not wired");
    let presentation = present(&failure);
    assert_eq!(presentation.what.key(), "diag.general.what");
    for language in BOTH {
        let [what, why, fix] = parts(&presentation, language);
        assert!(what.contains("EL-API-232"), "{what}");
        assert_whole(&why, "why");
        assert_whole(&fix, "fix");
    }
    assert!(presentation.technical.contains("the input is not wired"));
}

#[test]
fn answers_the_gateway_gives_itself_are_explained_from_their_code() {
    for code in [
        "EL-WB-101",
        "EL-WB-102",
        "EL-WB-103",
        "EL-WB-104",
        "EL-WB-105",
        "EL-WB-106",
        "EL-WB-107",
        "EL-WB-001",
        "EL-WB-010",
        "EL-COMP-309",
        "EL-COMP-310",
    ] {
        let presentation = present(&CoreFailure::other(code, "x"));
        assert_eq!(presentation.what.key(), format!("error.{code}.what"));
        for language in BOTH {
            for text in parts(&presentation, language) {
                assert_whole(&text, code);
            }
        }
    }
}

/// Nobody guesses that a folder belongs to the administrator since EasyLabs was started with `sudo`
/// once. The person reads it, with the one command that helps at the end of the text.
#[test]
fn a_folder_of_another_account_is_explained_with_the_command_that_gives_it_back() {
    let command = "sudo chown -R \"$USER\" \"$HOME/.local/share/EasyLabs\"";
    let failure = CoreFailure::from(WbError::SettingsOfAnotherAccount {
        command: command.to_owned(),
    });
    assert_eq!(failure.code, "EL-WB-031");
    assert!(failure.message.ends_with(command), "{failure}");
    assert_eq!(
        failure.values(),
        [("command".to_owned(), command.to_owned())]
    );
    assert_eq!(place_of(&failure), Place::Settings);
    let presentation = present(&failure);
    for language in BOTH {
        let [what, why, fix] = parts(&presentation, language);
        assert_whole(&what, "what");
        assert!(why.contains("sudo"), "{language:?}: {why}");
        assert!(fix.ends_with(command), "{language:?}: {fix}");
    }
}

#[test]
fn a_component_that_failed_to_load_can_be_tried_again() {
    let failure = CoreFailure::other("EL-COMP-309", "checksum");
    assert_eq!(present(&failure).actions, vec![FixAction::Retry]);
    let unknown = CoreFailure::other("EL-COMP-301", "not listed");
    assert_eq!(
        present(&unknown).actions,
        vec![FixAction::OpenSettings(SettingsPage::Components)]
    );
}

#[test]
fn an_edit_that_was_refused_is_explained_with_its_values() {
    for error in [
        EditError::UnknownNode {
            node: node("ghost"),
        },
        EditError::NodeExists {
            node: node("linear_1"),
        },
        EditError::InvalidName {
            name: "a b".to_owned(),
            fault: easylabs_ir::IdentifierFault::InvalidCharacter { character: ' ' },
        },
        EditError::TooManyNodes { maximum: 256 },
        EditError::Stale {
            detail: "x".to_owned(),
        },
        EditError::NotFinite {
            what: "the position".to_owned(),
        },
        EditError::TooManyOutputs { maximum: 4 },
    ] {
        let presentation = present_edit_error(&error);
        assert_eq!(presentation.code, error.code());
        assert_eq!(
            presentation.what.key(),
            format!("error.{}.what", error.code())
        );
        for language in BOTH {
            for text in parts(&presentation, language) {
                assert_whole(&text, error.code());
            }
        }
        assert!(presentation.technical.contains(&error.to_string()));
    }
    let named = present_edit_error(&EditError::TooManyNodes { maximum: 256 });
    assert!(render(&named.what, Language::En).contains("256"));
}

#[test]
fn every_action_has_a_label_in_both_languages() {
    let actions = [
        FixAction::FocusNode(node("a")),
        FixAction::FocusPort(PortAddr::Output {
            node: node("a"),
            port: "out".to_owned(),
        }),
        FixAction::UseCpu,
        FixAction::LowerLearningRate { factor: 0.5 },
        FixAction::OpenSettings(SettingsPage::Language),
        FixAction::OpenSettings(SettingsPage::Appearance),
        FixAction::OpenSettings(SettingsPage::Arrangement),
        FixAction::OpenSettings(SettingsPage::Components),
        FixAction::OpenSettings(SettingsPage::About),
        FixAction::ResumeRun(RunId::new("r1")),
        FixAction::Retry,
        FixAction::ShowBlock("std.linear".into()),
        FixAction::CreateVariant("std.linear".into()),
        FixAction::OpenFile(PathBuf::from("x.json")),
    ];
    for action in &actions {
        for language in BOTH {
            assert_whole(&render(&action.label(), language), &format!("{action:?}"));
        }
    }
}

#[test]
fn plan_and_engine_errors_each_give_a_different_message() {
    let mut seen = std::collections::BTreeSet::new();
    for error in plan_errors() {
        seen.insert(render(&present(&error.into()).what, Language::En));
    }
    for error in engine_errors() {
        seen.insert(render(&present(&error.into()).what, Language::En));
    }
    assert!(seen.len() >= 15, "only {} different messages", seen.len());
}
