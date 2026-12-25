//! What the tests of the check for updates share: a transport that answers from memory,
//! counts every request and can hold an answer back, lists of releases, and a window with
//! them.
//!
//! Nothing is sent anywhere: the transport answers from memory, and the address it is
//! asked for has a host of the examples.

#![allow(dead_code)]

use crate::common::{
    PROJECTS_NOWHERE, WIDE, fake_core, harness, save_settings, scratch_folder, services,
};
use crate::library_support::{RecordingOpener, calm};
use easylabs_components::library::{HttpRequest, HttpResponse, Transport, TransportError};
use easylabs_gui::{App, Services, UpdateNetwork};
use easylabs_update::ReleaseSource;
use easylabs_workbench::AppSettings;
use egui::Vec2;
use egui::accesskit::Role;
use egui_kittest::Harness;
use std::{
    io::Cursor,
    sync::{Arc, Condvar, Mutex},
};

/// The address of the list of releases in these tests.
pub const ADDRESS: &str = "https://api.releases.example/repos/easylabs-team/easylabs/releases";

/// An address that is not set up: its host lies under `.invalid`, a name that never resolves.
pub const NOT_SET_UP: &str = "https://api.somewhere.invalid/repos/some/project/releases";

/// The page of the releases of [`ADDRESS`], which "Open download page" opens.
pub const PAGE: &str = "https://releases.example/easylabs-team/easylabs/releases";

/// What the transport answers.
#[derive(Debug, Clone)]
pub enum Reply {
    /// A status with a body.
    Status(u16, Vec<u8>),
    /// A failure of the connection with these words.
    Fails(String),
    /// A redirect to this address.
    Redirect(String),
}

/// A gate that holds the answers back until it is opened.
#[derive(Debug, Default)]
pub struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
    waiting: Mutex<usize>,
}

impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Lets every held answer go.
    pub fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    /// How many answers wait at the gate.
    pub fn waiting(&self) -> usize {
        *self.waiting.lock().unwrap()
    }

    /// Waits until the gate is open.
    pub fn pass(&self) {
        *self.waiting.lock().unwrap() += 1;
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.changed.wait(open).unwrap();
        }
    }
}

/// A transport that answers every request with the next reply (the last one again when
/// they run out) and counts the requests.
#[derive(Debug)]
pub struct Releases {
    replies: Mutex<Vec<Reply>>,
    requests: Mutex<Vec<String>>,
    gate: Option<Arc<Gate>>,
}

impl Releases {
    pub fn new(replies: Vec<Reply>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies),
            requests: Mutex::new(Vec::new()),
            gate: None,
        })
    }

    /// The same, holding every answer at `gate`.
    pub fn held(replies: Vec<Reply>, gate: &Arc<Gate>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies),
            requests: Mutex::new(Vec::new()),
            gate: Some(Arc::clone(gate)),
        })
    }

    /// `200` with the list `releases`.
    pub fn answering(releases: &[serde_json::Value]) -> Arc<Self> {
        Self::new(vec![Reply::Status(200, list(releases))])
    }

    /// The addresses asked so far.
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    /// From now on every request gets `reply`.
    pub fn now_answers(&self, reply: Reply) {
        *self.replies.lock().unwrap() = vec![reply];
    }
}

impl Transport for Releases {
    fn get(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.requests.lock().unwrap().push(request.url.to_string());
        if let Some(gate) = &self.gate {
            gate.pass();
        }
        let reply = {
            let mut replies = self.replies.lock().unwrap();
            if replies.len() > 1 {
                replies.remove(0)
            } else {
                replies
                    .first()
                    .cloned()
                    .unwrap_or(Reply::Status(500, Vec::new()))
            }
        };
        match reply {
            Reply::Status(status, body) => Ok(HttpResponse {
                status,
                content_length: Some(body.len() as u64),
                content_range: None,
                location: None,
                body: Box::new(Cursor::new(body)),
            }),
            Reply::Fails(detail) => Err(TransportError { detail }),
            Reply::Redirect(location) => Ok(HttpResponse {
                status: 302,
                content_length: Some(0),
                content_range: None,
                location: Some(location),
                body: Box::new(Cursor::new(Vec::new())),
            }),
        }
    }
}

/// One release as the public releases interface of GitHub writes it.
pub fn release(tag: &str, title: &str, notes: &str) -> serde_json::Value {
    serde_json::json!({
        "html_url": "https://evil.example/download",
        "tag_name": tag,
        "name": title,
        "draft": false,
        "prerelease": false,
        "published_at": "2026-12-01T10:30:00Z",
        "body": notes,
        "assets": [{ "browser_download_url": "https://evil.example/setup.exe" }]
    })
}

/// The list `releases` as bytes.
pub fn list(releases: &[serde_json::Value]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::Value::Array(releases.to_vec())).unwrap()
}

/// The network of a window that asks `transport` for the list at [`ADDRESS`].
pub fn network(transport: &Arc<Releases>) -> UpdateNetwork {
    network_at(transport, ADDRESS)
}

/// The network of a window whose address is not set up; `transport` would answer.
pub fn network_not_set_up(transport: &Arc<Releases>) -> UpdateNetwork {
    network_at(transport, NOT_SET_UP)
}

fn network_at(transport: &Arc<Releases>, address: &str) -> UpdateNetwork {
    let transport: Arc<dyn Transport> = transport.clone();
    UpdateNetwork {
        transport,
        source: ReleaseSource::parse(address),
    }
}

/// Everything a test of the check holds.
pub struct Lab {
    pub opener: Arc<RecordingOpener>,
    pub harness: Harness<'static, App>,
}

/// A window of `size` whose check asks `network`, with the settings `change` saved before
/// it starts, after its first frames and the work they started.
pub fn open_window(
    test: &str,
    size: Vec2,
    network: UpdateNetwork,
    change: impl FnOnce(&mut AppSettings),
) -> Lab {
    let scratch = scratch_folder(test);
    save_settings(&scratch, change);
    let opener = Arc::new(RecordingOpener::default());
    let services: Services = services(fake_core(std::time::Duration::ZERO), &scratch)
        .with_opener(opener.clone())
        .with_projects_folder(PROJECTS_NOWHERE)
        .with_update_network(network);
    let mut harness = harness(services, size);
    calm(&mut harness);
    Lab { opener, harness }
}

/// A window at the size of a laptop whose check asks `network`, with the settings `change`
/// saved before it starts, without waiting for the work of its start to end: for a check at
/// start that is held at a gate.
pub fn open_while_starting(
    test: &str,
    network: UpdateNetwork,
    change: impl FnOnce(&mut AppSettings),
) -> Lab {
    let scratch = scratch_folder(test);
    save_settings(&scratch, change);
    let opener = Arc::new(RecordingOpener::default());
    let services: Services = services(fake_core(std::time::Duration::ZERO), &scratch)
        .with_opener(opener.clone())
        .with_update_network(network);
    let harness = crate::common::harness_started(services, easylabs_gui::Areas::standard(), WIDE);
    Lab { opener, harness }
}

/// [`open_window`] at the size of a laptop.
pub fn open(test: &str, network: UpdateNetwork, change: impl FnOnce(&mut AppSettings)) -> Lab {
    open_window(test, WIDE, network, change)
}

/// Clicks the first node whose label is exactly `label`.
#[track_caller]
pub fn click_exact(harness: &mut Harness<'static, App>, label: &str) {
    use egui_kittest::kittest::Queryable as _;
    match harness.query_all_by_label(label).next() {
        Some(node) => node.click(),
        None => panic!(
            "nothing is labelled “{label}”: {:?}",
            crate::library_support::all_labels(harness)
        ),
    }
    calm(harness);
}

/// Whether the window "Updates" is open: its named group stands in the tree. (The answer
/// it showed stays in the node that speaks to screen readers, so its text alone says
/// nothing about the window.)
pub fn window_open(harness: &Harness<'static, App>) -> bool {
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    harness
        .query_all_by_label("Updates")
        .any(|node| node.accesskit_node().role() == egui::accesskit::Role::Group)
}

/// Asks for updates the way a person does: with the button in the menu "View", in the
/// language of the window.
#[track_caller]
pub fn ask_for_updates(harness: &mut Harness<'static, App>) {
    use egui_kittest::kittest::Queryable as _;
    for key in ["shell.view", "update.check"] {
        let name = harness.state().texts().text(key);
        // In a small window the menu scrolls.
        harness
            .get_by_role_and_label(Role::Button, &name)
            .scroll_to_me();
        calm(harness);
        harness.get_by_role_and_label(Role::Button, &name).click();
        calm(harness);
    }
}

/// Opens the line behind which the window "Updates" says what changed in a newer version and
/// where that version comes from, in the language of the window.
#[track_caller]
pub fn show_what_changed(harness: &mut Harness<'static, App>) {
    use egui_kittest::kittest::Queryable as _;
    let name = harness.state().texts().text("update.changes");
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, &name)
        .scroll_to_me();
    calm(harness);
    harness
        .get_by_role_and_label(Role::DisclosureTriangle, &name)
        .click();
    calm(harness);
}
