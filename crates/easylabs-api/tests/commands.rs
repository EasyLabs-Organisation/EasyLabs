//! The command registry and the rule who may run what.

use easylabs_api::{
    ArgumentKind, ArgumentSpec, Caller, CommandError, CommandLevel, CommandRegistry, CommandSpec,
};

fn command(id: &str, level: CommandLevel) -> CommandSpec {
    CommandSpec {
        id: id.to_owned(),
        level,
        title: format!("Title of {id}"),
        summary: format!("What {id} does."),
        arguments: vec![ArgumentSpec {
            name: "project".to_owned(),
            kind: ArgumentKind::Path,
            required: true,
            summary: "The project folder.".to_owned(),
        }],
    }
}

/// A registry with one command per level; the handler is the name of a function.
fn registry() -> CommandRegistry<&'static str> {
    let mut registry = CommandRegistry::new();
    registry
        .register(command("runs", CommandLevel::Read), "list_runs")
        .unwrap();
    registry
        .register(command("suggest", CommandLevel::Propose), "suggest_change")
        .unwrap();
    registry
        .register(command("run", CommandLevel::Execute), "start_run")
        .unwrap();
    registry
}

#[test]
fn commands_are_found_and_listed_by_id() {
    let registry = registry();
    assert_eq!(registry.len(), 3);
    assert!(!registry.is_empty());
    assert!(CommandRegistry::<()>::new().is_empty());
    let run = registry.get("run").unwrap();
    assert_eq!(run.level, CommandLevel::Execute);
    assert_eq!(
        *registry.authorize("run", Caller::Person).unwrap().handler(),
        "start_run"
    );
    assert!(registry.get("missing").is_none());
    let ids: Vec<&str> = registry.specs().map(|spec| spec.id.as_str()).collect();
    assert_eq!(ids, ["run", "runs", "suggest"]);
}

#[test]
fn a_second_command_with_the_same_id_is_refused() {
    let mut registry = registry();
    let error = registry
        .register(command("run", CommandLevel::Read), "other")
        .unwrap_err();
    assert_eq!(
        error,
        CommandError::Duplicate {
            command: "run".to_owned()
        }
    );
    assert_eq!(error.code(), "EL-API-501");
    assert_eq!(registry.len(), 3);
    assert_eq!(
        *registry.authorize("run", Caller::Person).unwrap().handler(),
        "start_run"
    );
}

#[test]
fn a_description_that_breaks_a_rule_is_refused() {
    let refused = |change: fn(&mut CommandSpec)| {
        let mut spec = command("check", CommandLevel::Read);
        change(&mut spec);
        let error = CommandRegistry::new().register(spec, ()).unwrap_err();
        assert_eq!(error.code(), "EL-API-502");
        error.to_string()
    };

    assert!(refused(|spec| spec.id = "check all".to_owned()).contains("is not an identifier"));
    assert!(refused(|spec| spec.title = String::new()).ends_with("the title is empty"));
    assert!(refused(|spec| spec.summary = " ".to_owned()).ends_with("the summary is empty"));
    assert!(
        refused(|spec| spec.arguments[0].name = "--project".to_owned())
            .contains("the argument name \"--project\" is not an identifier")
    );
    assert!(
        refused(|spec| spec.arguments.push(spec.arguments[0].clone()))
            .ends_with("the argument \"project\" is listed twice")
    );
    assert!(
        refused(|spec| spec.arguments[0].kind = ArgumentKind::Switch)
            .ends_with("the argument \"project\" is a switch and cannot be required")
    );
    let with_more: fn(&mut CommandSpec) = |spec| {
        let mut input = spec.arguments[0].clone();
        input.name = "input".to_owned();
        input.kind = ArgumentKind::Input;
        // First on its own, which is allowed, then with an argument behind it.
        spec.arguments.insert(0, input);
    };
    assert!(
        refused(with_more)
            .ends_with("the argument \"input\" is an input and has to be the last one")
    );
    let mut asked = command("try", CommandLevel::Read);
    with_more(&mut asked);
    asked.arguments.reverse();
    assert!(CommandRegistry::new().register(asked, ()).is_ok());
}

#[test]
fn a_person_may_run_every_command() {
    let registry = registry();
    for id in ["runs", "suggest", "run"] {
        assert!(registry.authorize(id, Caller::Person).is_ok(), "{id}");
    }
    assert_eq!(registry.permitted(Caller::Person).count(), 3);
}

#[test]
fn an_agent_may_read_and_propose_but_not_execute() {
    let registry = registry();
    let agent = Caller::Agent { may_execute: false };
    assert_eq!(
        *registry.authorize("runs", agent).unwrap().handler(),
        "list_runs"
    );
    assert!(registry.authorize("suggest", agent).is_ok());

    let error = registry.authorize("run", agent).unwrap_err();
    assert_eq!(
        error,
        CommandError::NotPermitted {
            command: "run".to_owned(),
            level: CommandLevel::Execute,
            caller: agent,
        }
    );
    assert_eq!(error.code(), "EL-API-504");
    assert_eq!(
        error.to_string(),
        "the command \"run\" needs the right to execute, which an agent does not have in this \
         project"
    );
    let listed: Vec<&str> = registry
        .permitted(agent)
        .map(|spec| spec.id.as_str())
        .collect();
    assert_eq!(listed, ["runs", "suggest"]);
}

#[test]
fn an_agent_may_execute_where_the_project_allows_it() {
    let registry = registry();
    let agent = Caller::Agent { may_execute: true };
    assert_eq!(
        *registry.authorize("run", agent).unwrap().handler(),
        "start_run"
    );
    assert_eq!(registry.permitted(agent).count(), 3);
}

#[test]
fn a_caller_that_may_not_execute_reaches_no_execute_handler_on_any_public_way() {
    let registry = registry();
    let agent = Caller::Agent { may_execute: false };

    // Looking a command up, listing all and listing the permitted ones describe commands;
    // none of them hands out a handler.
    let described: Option<&CommandSpec> = registry.get("run");
    assert_eq!(
        described.map(|spec| spec.level),
        Some(CommandLevel::Execute)
    );
    let all: Vec<&CommandSpec> = registry.specs().collect();
    assert_eq!(all.len(), 3);
    assert!(
        registry
            .permitted(agent)
            .all(|spec| spec.level < CommandLevel::Execute)
    );

    // The one way to a handler checks the right, for every command that executes.
    let executing: Vec<&str> = all
        .iter()
        .filter(|spec| spec.level == CommandLevel::Execute)
        .map(|spec| spec.id.as_str())
        .collect();
    assert_eq!(executing, ["run"]);
    for id in executing {
        assert_eq!(
            registry.authorize(id, agent).unwrap_err().code(),
            "EL-API-504"
        );
    }
    let reached: Vec<&str> = ["runs", "suggest"]
        .iter()
        .map(|id| *registry.authorize(id, agent).unwrap().handler())
        .collect();
    assert_eq!(reached, ["list_runs", "suggest_change"]);
}

#[test]
fn an_unknown_command_is_reported_by_id() {
    let error = registry().authorize("delete", Caller::Person).unwrap_err();
    assert_eq!(
        error,
        CommandError::Unknown {
            command: "delete".to_owned()
        }
    );
    assert_eq!(error.code(), "EL-API-503");
    assert_eq!(error.to_string(), "the command \"delete\" is not known");
}

#[test]
fn the_levels_rise_from_read_to_execute() {
    assert!(CommandLevel::Read < CommandLevel::Propose);
    assert!(CommandLevel::Propose < CommandLevel::Execute);
    assert!(Caller::Agent { may_execute: false }.permits(CommandLevel::Propose));
    assert!(!Caller::Agent { may_execute: false }.permits(CommandLevel::Execute));
    assert!(Caller::Person.permits(CommandLevel::Execute));
}
