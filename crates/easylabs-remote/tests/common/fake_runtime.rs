//! The runtime part of the fake server: Jupyter kernels, contents and files.

use super::{
    fake::{Kernel, State, lock},
    http::{Reply, Request},
    kernel,
};
use base64::Engine;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub fn runtime(shared: &Arc<Mutex<State>>, request: &Request, id: &str, inner: &str) -> Reply {
    let method = request.method.as_str();
    if let Some(path) = inner.strip_prefix("api/contents/") {
        return match method {
            "PUT" => contents_put(shared, id, path, request),
            _ => Reply::empty(405),
        };
    }
    if let Some(path) = inner.strip_prefix("files/") {
        return files_get(shared, id, path, request);
    }
    if inner == "api/kernels" && method == "POST" {
        let mut state = lock(shared);
        if state.reset_kernel_starts > 0 {
            // The connection breaks before the answer: no kernel was started.
            state.reset_kernel_starts -= 1;
            return Reply::Cut {
                status: 201,
                headers: Vec::new(),
                announced: 100,
                body: Vec::new(),
            };
        }
        let kernel_id = format!("k{}", state.next());
        if let Some(runtime) = state.runtimes.get_mut(id) {
            runtime.kernels.insert(kernel_id.clone(), Kernel::default());
        }
        return Reply::json(201, &json!({"id": kernel_id, "name": "python3"}));
    }
    if let Some(rest) = inner.strip_prefix("api/kernels/") {
        let (kernel_id, action) = rest.split_once('/').unwrap_or((rest, ""));
        let mut state = lock(shared);
        let Some(kernel) = state
            .runtimes
            .get_mut(id)
            .and_then(|runtime| runtime.kernels.get_mut(kernel_id))
        else {
            return Reply::empty(404);
        };
        return match (method, action) {
            ("POST", "interrupt") => {
                kernel.running = None;
                kernel.interrupts += 1;
                Reply::empty(204)
            }
            ("GET", "channels") => {
                if request.query.get("session_id").is_none_or(String::is_empty) {
                    return Reply::empty(400);
                }
                drop(state);
                let shared = Arc::clone(shared);
                let id = id.to_owned();
                let kernel_id = kernel_id.to_owned();
                Reply::Upgrade(Box::new(move |socket| {
                    kernel::serve(&shared, &id, &kernel_id, socket);
                }))
            }
            _ => Reply::empty(405),
        };
    }
    Reply::empty(404)
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn contents_put(shared: &Arc<Mutex<State>>, id: &str, path: &str, request: &Request) -> Reply {
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    let mut state = lock(shared);
    let Some(runtime) = state.runtimes.get_mut(id) else {
        return Reply::empty(404);
    };
    if !runtime.dirs.contains(parent(path)) {
        return Reply::json(
            404,
            &json!({"message": format!("No such directory: {}", parent(path)), "reason": null}),
        );
    }
    match body["type"].as_str() {
        Some("directory") => {
            runtime.dirs.insert(path.to_owned());
            Reply::json(
                201,
                &json!({"name": path, "path": path, "type": "directory"}),
            )
        }
        Some("file") => {
            if body["format"] != "base64" {
                return Reply::json(400, &json!({"message": "expected base64"}));
            }
            let Ok(bytes) = base64::engine::general_purpose::STANDARD
                .decode(body["content"].as_str().unwrap_or(""))
            else {
                return Reply::json(400, &json!({"message": "bad base64"}));
            };
            match body.get("chunk").and_then(Value::as_i64) {
                None => {
                    runtime.files.insert(path.to_owned(), bytes);
                }
                Some(1) => {
                    runtime.files.insert(path.to_owned(), bytes);
                    runtime.chunks.insert(path.to_owned(), 1);
                }
                Some(chunk) => {
                    let Some(last) = runtime.chunks.get(path).copied() else {
                        return Reply::json(
                            400,
                            &json!({"message": "chunk without a first chunk"}),
                        );
                    };
                    if chunk != -1 && chunk != last + 1 {
                        return Reply::json(400, &json!({"message": "chunk out of order"}));
                    }
                    runtime
                        .files
                        .entry(path.to_owned())
                        .or_default()
                        .extend(bytes);
                    if chunk == -1 {
                        runtime.chunks.remove(path);
                    } else {
                        runtime.chunks.insert(path.to_owned(), chunk);
                    }
                }
            }
            runtime.executable.remove(path);
            Reply::json(200, &json!({"name": path, "path": path, "type": "file"}))
        }
        _ => Reply::json(400, &json!({"message": "unknown type"})),
    }
}

fn files_get(shared: &Arc<Mutex<State>>, id: &str, path: &str, request: &Request) -> Reply {
    let mut state = lock(shared);
    let corrupt = state.corrupt_downloads;
    let without_length = state.unsized_downloads;
    let cut = if state.truncate_downloads > 0 {
        state.truncate_downloads -= 1;
        true
    } else {
        false
    };
    let Some(mut bytes) = state
        .runtimes
        .get(id)
        .and_then(|runtime| runtime.files.get(path))
        .cloned()
    else {
        return Reply::empty(404);
    };
    if corrupt && !bytes.is_empty() {
        bytes[0] ^= 0xff;
    }
    let total = bytes.len();
    let start = request
        .header("range")
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.strip_suffix('-'))
        .and_then(|start| start.parse::<usize>().ok());
    let (status, headers, body) = match start {
        Some(start) if start >= total && total > 0 => {
            return Reply::Full {
                status: 416,
                headers: vec![("Content-Range".into(), format!("bytes */{total}"))],
                body: Vec::new(),
            };
        }
        Some(start) => (
            206,
            vec![(
                "Content-Range".to_owned(),
                format!("bytes {start}-{}/{total}", total.saturating_sub(1)),
            )],
            bytes[start..].to_vec(),
        ),
        None => (200, Vec::new(), bytes),
    };
    if let Some(chunked) = without_length {
        return Reply::Unsized {
            status,
            headers,
            body,
            chunked,
            cut,
        };
    }
    if cut {
        let half = body.len() / 2;
        return Reply::Cut {
            status,
            headers,
            announced: body.len(),
            body: body[..half].to_vec(),
        };
    }
    Reply::Full {
        status,
        headers,
        body,
    }
}
