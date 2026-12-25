//! A stand-in for Google's sign-in, the Colab API and a Colab runtime, on 127.0.0.1.
//!
//! It follows the public documentation as far as it goes, simplified where the tests need
//! no more, and checks what the client sends: tokens in the right header
//! and only to the right place, PKCE, request ids, chunk order, interrupts before reuse.

use super::{
    http::{Reply, Request, Server, parse_query},
    kernel,
    time::{now_unix, rfc3339},
};
use base64::Engine;
use easylabs_remote::ManualClock;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

pub const CLIENT_ID: &str = "placeholder-client-id.apps.example.invalid";
pub const CLIENT_SECRET: &str = "placeholder-client-secret";

/// A Google error body.
pub fn google_error(http: u16, status: &str, message: &str, reason: Option<&str>) -> Value {
    let details: Vec<Value> = reason
        .map(|reason| {
            vec![json!({
                "@type": "type.googleapis.com/google.rpc.ErrorInfo",
                "reason": reason,
                "domain": "colaboratory.googleapis.com",
                "metadata": {}
            })]
        })
        .unwrap_or_default();
    json!({"error": {"code": http, "message": message, "status": status, "details": details}})
}

#[derive(Debug, Clone)]
pub struct PendingCode {
    pub challenge: String,
    pub redirect_uri: String,
}

#[derive(Debug, Clone)]
pub struct Operation {
    pub runtime_id: String,
    pub spec: Value,
    pub version: Option<String>,
    pub polls_left: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Kernel {
    /// The execution that is running, if any.
    pub running: Option<u64>,
    pub interrupts: u32,
    pub codes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Runtime {
    pub spec: Value,
    pub version: Option<String>,
    pub proxy_token: String,
    pub expire_unix: i64,
    pub files: BTreeMap<String, Vec<u8>>,
    pub executable: BTreeSet<String>,
    pub dirs: BTreeSet<String>,
    pub kernels: BTreeMap<String, Kernel>,
    pub runs: BTreeMap<String, kernel::SimRun>,
    /// The chunks of uploads in progress: path to the last chunk number.
    pub chunks: BTreeMap<String, i64>,
}

/// How the simulated worker runs.
#[derive(Debug, Clone)]
pub struct RunScript {
    pub steps: u64,
    pub checkpoint_every: u64,
    pub step_interval: Duration,
    pub checkpoint_bytes: usize,
    /// If set, the run writes exactly these events instead (a checkpoint gets the bytes
    /// of its step and their real checksum).
    pub events: Option<Vec<easylabs_ir::Event>>,
}

pub struct State {
    pub base: String,
    pub codes: BTreeMap<String, PendingCode>,
    pub refresh_tokens: BTreeSet<String>,
    pub revoked: Vec<String>,
    /// If set, the revoke endpoint answers this and withdraws nothing.
    pub revoke_reply: Option<(u16, Value)>,
    pub access_tokens: BTreeMap<String, Instant>,
    pub access_ttl: Duration,
    pub tier: &'static str,
    pub specs: Vec<Value>,
    pub runtimes: BTreeMap<String, Runtime>,
    pub operations: BTreeMap<String, Operation>,
    pub operation_errors: BTreeMap<String, Value>,
    pub request_ids: BTreeMap<String, String>,
    pub counter: u64,
    // Knobs.
    pub create_http_failures: VecDeque<(u16, Value)>,
    pub create_operation_error: Option<Value>,
    pub polls_before_done: u32,
    pub proxy_ttl_s: i64,
    pub invalidate_proxy_after: Option<u32>,
    pub truncate_downloads: u32,
    pub corrupt_downloads: bool,
    /// Every answer is a refusal that repeats every header and form value the request
    /// carried: tokens, codes, the client secret.
    pub echo_secrets: bool,
    /// What the echo repeated: the name of each header, form field or query field, and
    /// its value.
    pub echoed: Vec<(String, String)>,
    /// Downloads name no length: `Some(true)` chunked, `Some(false)` ended by closing.
    pub unsized_downloads: Option<bool>,
    /// How many answers to a machine request are lost after the machine was created.
    pub lose_create_answers: u32,
    /// How many requests to release a machine fail with 503.
    pub fail_deletes: u32,
    /// The machines a release was asked for, in order.
    pub deletes: Vec<String>,
    pub drop_follow_after_events: Option<usize>,
    pub follow_drops_left: u32,
    pub script: RunScript,
    // Records.
    pub log: Vec<String>,
    pub refreshes: u32,
    pub runtime_gets: u32,
    pub runtime_requests: u32,
    pub violations: Vec<String>,
    pub follow_from: Vec<u64>,
    pub create_request_ids: Vec<String>,
    // Knobs of hostile or broken servers.
    /// The echo repeats every value in every form of `encodings::variants`.
    pub echo_encoded: bool,
    /// Tokens hold the characters real ones hold too: `/`, `+`, `=`, `~`, `.`, `_`.
    pub fancy_tokens: bool,
    /// How the list of machines is paged.
    pub pages: Pages,
    /// How many lists of machines were asked for.
    pub list_requests: u32,
    /// The program `vanish` gives this signal and then cuts the connection.
    pub vanish_cancel: Option<easylabs_remote::Cancel>,
    /// How many starts of a kernel are answered by a connection that breaks.
    pub reset_kernel_starts: u32,
    /// `sha256sum` prints lines without end.
    pub checksum_flood: bool,
    /// The next `sha256sum` lets this step pass on this clock so many times before it answers.
    pub checksum_takes: Option<(Arc<ManualClock>, Duration, u32)>,
    /// The run folders a cancel has left its mark in.
    pub cancelled_folders: BTreeSet<String>,
    // The moment of a cancel.
    /// How many requests arrived so far, of every kind.
    pub requests: u32,
    /// Gives a cancel when a given request arrives; see [`CancelAt`].
    pub cancel_at: Option<CancelAt>,
    /// The next program of the machine gives this signal before it starts; see
    /// [`ProgramCancel`].
    pub program_cancel: Option<ProgramCancel>,
}

/// A program that gives `cancel` when it starts. With `cut` the connection to the kernel
/// then breaks; else the program runs as if nothing had happened.
#[derive(Debug, Clone)]
pub struct ProgramCancel {
    pub cancel: easylabs_remote::Cancel,
    pub cut: bool,
}

/// Gives `cancel` when request number `at` arrives (counted in [`State::requests`]). With
/// `cut`, that request is answered by a connection that breaks; else it gets its answer,
/// which so arrives after the cancel.
#[derive(Debug, Clone)]
pub struct CancelAt {
    pub at: u32,
    pub cancel: easylabs_remote::Cancel,
    pub cut: bool,
}

/// How the fake pages the list of machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pages {
    /// One page with every machine.
    One,
    /// Pages `a` and `b` name each other as the next page, without end.
    Cycle,
    /// Every page names a new next page.
    Endless,
    /// One page with five machines of new names each time.
    FreshNames,
}

impl State {
    pub fn next(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// A new token of the kind `kind` (`access`, `refresh`, `proxy-<id>`). With
    /// `fancy_tokens` it holds the characters Google's tokens hold too.
    pub fn new_token(&mut self, kind: &str) -> String {
        let number = self.next();
        if self.fancy_tokens {
            // In two parts, so that this file does not hold the start of a real one.
            let start = concat!("1/", "/0");
            format!("{start}{kind}.{number}/Ab+Cd=Ef~Gh_Ij-Kl/Mn")
        } else {
            format!("{kind}-{number}")
        }
    }

    /// Registers a refresh token as if a sign-in had happened before.
    pub fn grant_refresh_token(&mut self) -> String {
        let token = self.new_token("refresh");
        self.refresh_tokens.insert(token.clone());
        token
    }

    pub fn runtime_json(&self, id: &str) -> Value {
        let runtime = &self.runtimes[id];
        let mut value = json!({
            "name": format!("runtimes/{id}"),
            "runtimeSpec": runtime.spec,
            "connectionInfo": {
                "url": format!("{}/rt/{id}", self.base),
                "token": runtime.proxy_token,
                "expireTime": rfc3339(runtime.expire_unix),
            }
        });
        if let Some(version) = &runtime.version {
            value["version"] = json!(version);
        }
        value
    }

    fn new_proxy_token(&mut self, id: &str) {
        let token = self.new_token(&format!("proxy-{id}"));
        let expire = now_unix() + self.proxy_ttl_s;
        if let Some(runtime) = self.runtimes.get_mut(id) {
            runtime.proxy_token = token;
            runtime.expire_unix = expire;
        }
    }
}

pub struct Fake {
    pub server: Server,
    pub state: Arc<Mutex<State>>,
}

impl Fake {
    pub fn start() -> Self {
        let state = Arc::new(Mutex::new(State {
            base: String::new(),
            codes: BTreeMap::new(),
            refresh_tokens: BTreeSet::new(),
            revoked: Vec::new(),
            revoke_reply: None,
            access_tokens: BTreeMap::new(),
            access_ttl: Duration::from_secs(3600),
            tier: "SUBSCRIPTION_TIER_FREE",
            specs: vec![
                json!({"key": {"variant": "VARIANT_CPU", "accelerator": "NONE", "shape": "SHAPE_STANDARD"}, "eligible": true}),
                json!({"key": {"variant": "VARIANT_GPU", "accelerator": "T4", "shape": "SHAPE_STANDARD"}, "eligible": true}),
                json!({"key": {"variant": "VARIANT_GPU", "accelerator": "A100", "shape": "SHAPE_HIGHMEM"}, "eligible": false}),
                json!({"key": {"variant": "VARIANT_TPU", "accelerator": "V6E1", "shape": "SHAPE_STANDARD"}, "eligible": false}),
            ],
            runtimes: BTreeMap::new(),
            operations: BTreeMap::new(),
            operation_errors: BTreeMap::new(),
            request_ids: BTreeMap::new(),
            counter: 0,
            create_http_failures: VecDeque::new(),
            create_operation_error: None,
            polls_before_done: 1,
            proxy_ttl_s: 3600,
            invalidate_proxy_after: None,
            truncate_downloads: 0,
            corrupt_downloads: false,
            echo_secrets: false,
            echoed: Vec::new(),
            unsized_downloads: None,
            lose_create_answers: 0,
            fail_deletes: 0,
            deletes: Vec::new(),
            drop_follow_after_events: None,
            follow_drops_left: 0,
            script: RunScript {
                steps: 6,
                checkpoint_every: 3,
                step_interval: Duration::from_millis(30),
                checkpoint_bytes: 40_000,
                events: None,
            },
            log: Vec::new(),
            refreshes: 0,
            runtime_gets: 0,
            runtime_requests: 0,
            violations: Vec::new(),
            follow_from: Vec::new(),
            create_request_ids: Vec::new(),
            echo_encoded: false,
            fancy_tokens: false,
            pages: Pages::One,
            list_requests: 0,
            vanish_cancel: None,
            reset_kernel_starts: 0,
            checksum_flood: false,
            checksum_takes: None,
            cancelled_folders: BTreeSet::new(),
            requests: 0,
            cancel_at: None,
            program_cancel: None,
        }));
        let shared = Arc::clone(&state);
        let server = Server::start(Arc::new(move |request| route(&shared, request)));
        lock(&state).base = server.base();
        Self { server, state }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn base(&self) -> String {
        self.server.base()
    }

    /// The Google desktop client file as the console offers it, pointing at this server.
    pub fn client_file(&self) -> Vec<u8> {
        serde_json::to_vec(&json!({"installed": {
            "client_id": CLIENT_ID,
            "project_id": "placeholder-project",
            "auth_uri": format!("{}/o/oauth2/auth", self.base()),
            "token_uri": format!("{}/token", self.base()),
            "auth_provider_x509_cert_url": "https://www.googleapis.com/oauth2/v1/certs",
            "client_secret": CLIENT_SECRET,
            "redirect_uris": ["http://localhost"]
        }}))
        .unwrap_or_default()
    }

    /// Plays Google's consent page: checks the address and returns where the browser goes.
    pub fn approve(&self, address: &str) -> String {
        let (_, query) = address
            .split_once('?')
            .expect("query in the sign-in address");
        let query = parse_query(query);
        assert_eq!(query.get("client_id").map(String::as_str), Some(CLIENT_ID));
        assert_eq!(query.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            query.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(
            query.get("scope").map(String::as_str),
            Some("https://www.googleapis.com/auth/colaboratory")
        );
        let redirect = query["redirect_uri"].clone();
        assert!(redirect.starts_with("http://127.0.0.1:"), "{redirect}");
        let mut state = self.state();
        let code = format!("code-{}", state.next());
        state.codes.insert(
            code.clone(),
            PendingCode {
                challenge: query["code_challenge"].clone(),
                redirect_uri: redirect.clone(),
            },
        );
        format!("{redirect}/?state={}&code={code}&scope=x", query["state"])
    }

    pub fn runtime_ids(&self) -> Vec<String> {
        self.state().runtimes.keys().cloned().collect()
    }
}

pub fn lock(state: &Arc<Mutex<State>>) -> MutexGuard<'_, State> {
    match state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn route(shared: &Arc<Mutex<State>>, request: Request) -> Reply {
    {
        let mut state = lock(shared);
        state
            .log
            .push(format!("{} {}", request.method, request.path));
        state.requests += 1;
        let number = state.requests;
        if let Some(hook) = state.cancel_at.clone()
            && hook.at == number
        {
            hook.cancel.cancel();
            if hook.cut {
                return Reply::Cut {
                    status: 200,
                    headers: vec![("Content-Type".into(), "application/json".into())],
                    announced: 4096,
                    body: b"{\"na".to_vec(),
                };
            }
        }
    }
    let path = request.path.clone();
    if lock(shared).echo_secrets {
        let mut said: Vec<(String, String)> = request
            .headers
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        said.extend(request.form());
        said.extend(request.query.clone());
        let encoded = lock(shared).echo_encoded;
        let text = said
            .iter()
            .flat_map(|(_, value)| {
                if encoded {
                    super::encodings::variants(value)
                } else {
                    vec![value.clone()]
                }
            })
            .collect::<Vec<_>>()
            .join(" | ");
        lock(shared).echoed.extend(said);
        if path == "/token" || path == "/revoke" {
            return Reply::json(400, &json!({"error": text, "error_description": text}));
        }
        if path.starts_with("/rt/") {
            // The error form of the Jupyter server.
            return Reply::json(400, &json!({"message": text, "reason": text}));
        }
        return Reply::json(
            400,
            &google_error(400, "FAILED_PRECONDITION", &text, Some(&text)),
        );
    }
    if path == "/token" {
        return token(shared, &request);
    }
    if path == "/revoke" {
        let token = request.form().get("token").cloned().unwrap_or_default();
        let mut state = lock(shared);
        if let Some((status, body)) = state.revoke_reply.clone() {
            return Reply::json(status, &body);
        }
        state.refresh_tokens.remove(&token);
        state.revoked.push(token);
        return Reply::empty(200);
    }
    if let Some(rest) = path.strip_prefix("/v1beta/") {
        if request.header("x-colab-runtime-proxy-token").is_some() {
            lock(shared)
                .violations
                .push(format!("proxy token sent to {path}"));
        }
        let bearer = request
            .header("authorization")
            .and_then(|value| value.strip_prefix("Bearer "))
            .unwrap_or("")
            .to_owned();
        let valid = lock(shared)
            .access_tokens
            .get(&bearer)
            .is_some_and(|expiry| *expiry > Instant::now());
        if !valid {
            lock(shared).log.push(format!("refused 401 {path}"));
            return Reply::json(
                401,
                &google_error(
                    401,
                    "UNAUTHENTICATED",
                    "Request had invalid authentication credentials.",
                    None,
                ),
            );
        }
        return super::fake_api::api(shared, &request, rest);
    }
    if let Some(rest) = path.strip_prefix("/rt/") {
        if request.header("authorization").is_some() {
            lock(shared)
                .violations
                .push(format!("bearer token sent to {path}"));
        }
        if request.query.keys().any(|name| name.contains("token")) {
            lock(shared)
                .violations
                .push(format!("token in the address of {path}"));
        }
        let (id, inner) = rest.split_once('/').unwrap_or((rest, ""));
        let id = id.to_owned();
        let offered = request
            .header("x-colab-runtime-proxy-token")
            .unwrap_or("")
            .to_owned();
        {
            let mut state = lock(shared);
            state.runtime_requests += 1;
            let Some(runtime) = state.runtimes.get(&id) else {
                return Reply::empty(404);
            };
            if runtime.proxy_token != offered || runtime.expire_unix <= now_unix() {
                return Reply::empty(404);
            }
            if let Some(left) = state.invalidate_proxy_after {
                if left == 0 {
                    state.invalidate_proxy_after = None;
                    if let Some(runtime) = state.runtimes.get_mut(&id) {
                        runtime.proxy_token = format!("expired-{}", runtime.proxy_token);
                    }
                    return Reply::empty(404);
                }
                state.invalidate_proxy_after = Some(left - 1);
            }
        }
        return super::fake_runtime::runtime(shared, &request, &id, inner);
    }
    Reply::empty(404)
}

fn token(shared: &Arc<Mutex<State>>, request: &Request) -> Reply {
    let form = request.form();
    let mut state = lock(shared);
    let field = |name: &str| form.get(name).cloned().unwrap_or_default();
    if field("client_id") != CLIENT_ID || field("client_secret") != CLIENT_SECRET {
        return Reply::json(401, &json!({"error": "invalid_client"}));
    }
    let issue = |state: &mut State, refresh: Option<String>| {
        let access = state.new_token("access");
        let ttl = state.access_ttl;
        state
            .access_tokens
            .insert(access.clone(), Instant::now() + ttl);
        let mut body = json!({
            "access_token": access,
            "expires_in": ttl.as_secs(),
            "token_type": "Bearer",
            "scope": "https://www.googleapis.com/auth/colaboratory",
        });
        if let Some(refresh) = refresh {
            body["refresh_token"] = json!(refresh);
        }
        Reply::json(200, &body)
    };
    match field("grant_type").as_str() {
        "authorization_code" => {
            let Some(pending) = state.codes.remove(&field("code")) else {
                return Reply::json(400, &json!({"error": "invalid_grant"}));
            };
            let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(Sha256::digest(field("code_verifier").as_bytes()));
            if challenge != pending.challenge || field("redirect_uri") != pending.redirect_uri {
                return Reply::json(400, &json!({"error": "invalid_grant"}));
            }
            let refresh = state.grant_refresh_token();
            issue(&mut state, Some(refresh))
        }
        "refresh_token" => {
            if !state.refresh_tokens.contains(&field("refresh_token")) {
                return Reply::json(
                    400,
                    &json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."}),
                );
            }
            state.refreshes += 1;
            issue(&mut state, None)
        }
        _ => Reply::json(400, &json!({"error": "unsupported_grant_type"})),
    }
}

pub fn new_runtime(state: &mut State, id: &str, spec: Value, version: Option<String>) {
    state.runtimes.insert(
        id.to_owned(),
        Runtime {
            spec,
            version,
            proxy_token: String::new(),
            expire_unix: 0,
            files: BTreeMap::new(),
            executable: BTreeSet::new(),
            // The root of the contents API ("") and /content exist on every machine.
            dirs: [String::new(), "content".to_owned()].into_iter().collect(),
            kernels: BTreeMap::new(),
            runs: BTreeMap::new(),
            chunks: BTreeMap::new(),
        },
    );
    state.new_proxy_token(id);
}

pub fn refresh_proxy_token(state: &mut State, id: &str) {
    state.new_proxy_token(id);
}
