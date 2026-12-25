//! The Colab API part of the fake server (`/v1beta/...`).

use super::{
    fake::{Operation, Pages, State, google_error, lock, new_runtime, refresh_proxy_token},
    http::{Reply, Request},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub fn api(shared: &Arc<Mutex<State>>, request: &Request, rest: &str) -> Reply {
    let mut state = lock(shared);
    match (request.method.as_str(), rest) {
        ("GET", "runtimespecs") => Reply::json(200, &json!({"runtimeSpecs": state.specs})),
        ("GET", "subscription") => {
            Reply::json(200, &json!({"name": "subscription", "tier": state.tier}))
        }
        ("GET", "runtimes") => list(&mut state, request),
        ("POST", "runtimes") => create(&mut state, request),
        ("GET", path) if path.starts_with("runtimes/") => {
            let id = &path["runtimes/".len()..];
            state.runtime_gets += 1;
            if !state.runtimes.contains_key(id) {
                return Reply::json(
                    404,
                    &google_error(404, "NOT_FOUND", "Runtime not found.", None),
                );
            }
            refresh_proxy_token(&mut state, id);
            Reply::json(200, &state.runtime_json(id))
        }
        ("DELETE", path) if path.starts_with("runtimes/") => {
            let id = &path["runtimes/".len()..];
            state.deletes.push(id.to_owned());
            if state.fail_deletes > 0 {
                state.fail_deletes -= 1;
                return Reply::json(
                    503,
                    &google_error(503, "UNAVAILABLE", "Try again later.", None),
                );
            }
            let missing_ok = request.query.get("allowMissing").map(String::as_str) == Some("true");
            if state.runtimes.remove(id).is_none() && !missing_ok {
                return Reply::json(
                    404,
                    &google_error(404, "NOT_FOUND", "Runtime not found.", None),
                );
            }
            Reply::json(200, &json!({}))
        }
        ("GET", path) if path.starts_with("operations/") && path.ends_with(":wait") => {
            let name = path.trim_end_matches(":wait").to_owned();
            if request
                .query
                .get("timeout")
                .is_none_or(|timeout| !timeout.ends_with('s'))
            {
                state.log.push(format!("wait without timeout: {name}"));
            }
            wait(&mut state, &name)
        }
        _ => Reply::json(
            404,
            &google_error(404, "NOT_FOUND", "No such method.", None),
        ),
    }
}

/// A machine of the list that exists only there, named `name`.
fn listed_only(state: &State, name: &str) -> Value {
    json!({
        "name": format!("runtimes/{name}"),
        "runtimeSpec": {"variant": "VARIANT_CPU", "accelerator": "NONE", "shape": "SHAPE_STANDARD"},
        "connectionInfo": {
            "url": format!("{}/rt/{name}", state.base),
            "token": format!("proxy-{name}"),
            "expireTime": "2099-01-01T00:00:00Z",
        }
    })
}

fn list(state: &mut State, request: &Request) -> Reply {
    state.list_requests += 1;
    let ids: Vec<String> = state.runtimes.keys().cloned().collect();
    let mut list: Vec<Value> = ids.iter().map(|id| state.runtime_json(id)).collect();
    let page = request.query.get("pageToken").cloned().unwrap_or_default();
    let next = match state.pages {
        Pages::One => None,
        Pages::Cycle => Some(if page == "page-a" { "page-b" } else { "page-a" }.to_owned()),
        Pages::Endless => Some(format!("page-{}", state.next())),
        Pages::FreshNames => {
            for _ in 0..5 {
                let name = format!("fresh-{}", state.next());
                list.push(listed_only(state, &name));
            }
            None
        }
    };
    if matches!(state.pages, Pages::Cycle | Pages::Endless) {
        // Every page brings one machine of a new name.
        let name = format!("paged-{}", state.next());
        list = vec![listed_only(state, &name)];
    }
    let mut body = json!({"runtimes": list});
    if let Some(next) = next {
        body["nextPageToken"] = json!(next);
    }
    Reply::json(200, &body)
}

fn create(state: &mut State, request: &Request) -> Reply {
    let request_id = request.query.get("requestId").cloned().unwrap_or_default();
    state.create_request_ids.push(request_id.clone());
    if let Some((status, body)) = state.create_http_failures.pop_front() {
        return Reply::json(status, &body);
    }
    if !is_uuid4(&request_id) {
        return Reply::json(
            400,
            &google_error(400, "INVALID_ARGUMENT", "request_id must be a UUID4.", None),
        );
    }
    if let Some(name) = state.request_ids.get(&request_id).cloned() {
        if state.lose_create_answers > 0 {
            state.lose_create_answers -= 1;
            return Reply::Cut {
                status: 200,
                headers: Vec::new(),
                announced: 100,
                body: Vec::new(),
            };
        }
        return Reply::json(200, &json!({"name": name, "done": false}));
    }
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    let spec = body["runtimeSpec"].clone();
    let known = state.specs.iter().any(|offer| offer["key"] == spec);
    if !known {
        return Reply::json(
            400,
            &google_error(400, "INVALID_ARGUMENT", "Unknown runtime spec.", None),
        );
    }
    let runtime_id = match request.query.get("runtimeId") {
        Some(id) => id.clone(),
        None => format!("rt{}", state.next()),
    };
    let name = format!("operations/op-{}", state.next());
    let polls_left = state.polls_before_done;
    state.operations.insert(
        name.clone(),
        Operation {
            runtime_id,
            spec,
            version: body["version"].as_str().map(str::to_owned),
            polls_left,
        },
    );
    if let Some(error) = state.create_operation_error.clone() {
        state.operation_errors.insert(name.clone(), error);
    }
    state.request_ids.insert(request_id, name.clone());
    if state.lose_create_answers > 0 {
        // The machine is made, but the answer never arrives.
        state.lose_create_answers -= 1;
        if let Some(operation) = state.operations.get(&name).cloned()
            && !state.runtimes.contains_key(&operation.runtime_id)
        {
            new_runtime(
                state,
                &operation.runtime_id,
                operation.spec,
                operation.version,
            );
        }
        return Reply::Cut {
            status: 200,
            headers: Vec::new(),
            announced: 100,
            body: Vec::new(),
        };
    }
    Reply::json(200, &json!({"name": name, "done": false, "metadata": {}}))
}

fn wait(state: &mut State, name: &str) -> Reply {
    let Some(operation) = state.operations.get_mut(name) else {
        return Reply::json(
            404,
            &google_error(404, "NOT_FOUND", "No such operation.", None),
        );
    };
    if operation.polls_left > 0 {
        operation.polls_left -= 1;
        return Reply::json(200, &json!({"name": name, "done": false}));
    }
    let operation = operation.clone();
    if let Some(error) = state.operation_errors.get(name) {
        return Reply::json(200, &json!({"name": name, "done": true, "error": error}));
    }
    if !state.runtimes.contains_key(&operation.runtime_id) {
        new_runtime(
            state,
            &operation.runtime_id,
            operation.spec,
            operation.version,
        );
    }
    let mut runtime = state.runtime_json(&operation.runtime_id);
    runtime["@type"] = json!("type.googleapis.com/google.colab.v1beta.Runtime");
    Reply::json(
        200,
        &json!({"name": name, "done": true, "response": runtime}),
    )
}

fn is_uuid4(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && text.char_indices().all(|(index, character)| match index {
            8 | 13 | 18 | 23 => character == '-',
            14 => character == '4',
            19 => matches!(character, '8' | '9' | 'a' | 'b'),
            _ => character.is_ascii_hexdigit() && !character.is_ascii_uppercase(),
        })
}
