//! Google Colab through its documented API (`colaboratory.googleapis.com`, `v1beta`) and
//! the Jupyter server every Colab machine runs.

mod api;
mod download;
mod files;
mod kernel;
mod machines;
mod session;
mod setup;

pub use setup::ColabSetup;

use crate::{
    AccountStatus, Cancel, Clock, CommandEnd, Endpoint, Flow, Lane, Machine, MachineId,
    MachineOffer, MachineRequest, MachineStatus, OAuthClient, OutputLine, ProviderInfo,
    RemoteCommand, RemoteError, RemoteLimits, RemotePath, RemoteRuntime, Secret, SignInUi,
    SystemClock, TokenStore, Transfer, http::Http,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::Path,
    sync::Arc,
};

/// The address of the Colab API.
pub const COLAB_API: &str = "https://colaboratory.googleapis.com";

/// The permission EasyLabs asks for: "Read, write, and delete your Colab resources". No
/// other scope is needed; EasyLabs does not read the e-mail address or Drive.
pub const COLAB_SCOPE: &str = "https://www.googleapis.com/auth/colaboratory";

/// What a [`ColabRuntime`] talks to and with which identity. Its debug output leaves out
/// the key of the sign-in, which is normally the client id.
#[derive(Clone)]
pub struct ColabConfig {
    /// The sign-in client of the person (see [`OAuthClient::from_google_json`]).
    pub client: OAuthClient,
    /// The address of the Colab API, normally [`COLAB_API`].
    pub api: Endpoint,
    /// The permissions asked for at sign-in, normally only [`COLAB_SCOPE`].
    pub scopes: Vec<String>,
    /// The key of the sign-in in the token store. Normally the client id, so that a new
    /// client never uses the sign-in of an old one.
    pub store_key: String,
}

impl fmt::Debug for ColabConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ColabConfig")
            .field("client", &self.client)
            .field("api", &self.api)
            .field("scopes", &self.scopes)
            .field("store_key", &"<hidden>")
            .finish()
    }
}

impl ColabConfig {
    /// The configuration for Google's own addresses.
    pub fn google(client: OAuthClient) -> Result<Self, RemoteError> {
        Ok(Self {
            store_key: client.client_id.clone(),
            client,
            api: Endpoint::parse(COLAB_API)?,
            scopes: vec![COLAB_SCOPE.to_owned()],
        })
    }
}

/// A kernel of a machine, for one [`Lane`].
#[derive(Debug, Clone)]
pub(crate) struct KernelState {
    pub(crate) id: String,
    /// The last command did not end by itself, so the kernel may still run it.
    pub(crate) needs_interrupt: bool,
}

/// How to reach a machine.
#[derive(Clone)]
pub(crate) struct Connection {
    pub(crate) url: Endpoint,
    pub(crate) token: Secret,
    /// Seconds since 1970 at which the token runs out.
    pub(crate) expires_unix: i64,
}

/// What the runtime knows about a machine.
pub(crate) struct MachineState {
    pub(crate) connection: Connection,
    pub(crate) kernels: BTreeMap<Lane, KernelState>,
    /// Folders known to exist, as paths without their leading `/`.
    pub(crate) dirs: BTreeSet<String>,
}

/// Google Colab as [`RemoteRuntime`].
///
/// It keeps the access token in memory, the refresh token in its [`TokenStore`], and for
/// each machine its address, its token (renewed before it runs out, and once more when
/// the machine refuses it), its kernels and the folders it created.
pub struct ColabRuntime {
    config: ColabConfig,
    limits: RemoteLimits,
    http: Http,
    session: session::Session,
    machines: BTreeMap<MachineId, MachineState>,
    clock: Arc<dyn Clock>,
}

impl ColabRuntime {
    /// A runtime with the given configuration, limits and token store. Makes no request.
    pub fn new(
        config: ColabConfig,
        limits: RemoteLimits,
        store: Box<dyn TokenStore>,
    ) -> Result<Self, RemoteError> {
        limits.check()?;
        if config.client.client_id.trim().is_empty() {
            return Err(RemoteError::ClientNotConfigured {
                reason: "the client id is empty",
            });
        }
        Ok(Self {
            http: Http::new(&limits),
            config,
            limits,
            session: session::Session::new(store),
            machines: BTreeMap::new(),
            clock: Arc::new(SystemClock),
        })
    }

    /// The same runtime, measuring its time limits (the sign-in, a new machine, a quiet
    /// command, the life of an access token, the stop of a run) on `clock` instead of the
    /// clock of the system. The waits of the network itself stay on the system clock.
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }
}

impl fmt::Debug for ColabRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ColabRuntime")
            .field("api", &self.config.api)
            .field("machines", &self.machines.len())
            .finish_non_exhaustive()
    }
}

impl RemoteRuntime for ColabRuntime {
    fn provider(&self) -> ProviderInfo {
        ProviderInfo {
            id: "colab",
            name: "Google Colab",
            help_url: "https://research.google.com/colaboratory/faq.html",
        }
    }

    fn limits(&self) -> &RemoteLimits {
        &self.limits
    }

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    // Every method ends through `Cancel::finish`, its one exit: after a cancel it ends as a
    // cancel. A machine made or a sign-in stored in the moment of the cancel is undone
    // first (`Cancel::finish_undoing`).

    fn account(&mut self, cancel: &Cancel) -> Result<AccountStatus, RemoteError> {
        cancel.finish(self.account_status(cancel))
    }

    /// After a cancel, a sign-in this call stored is forgotten again (here and in the
    /// store; it is not withdrawn at Google, which would need a request of its own).
    fn sign_in(
        &mut self,
        ui: &mut dyn SignInUi,
        cancel: &Cancel,
    ) -> Result<AccountStatus, RemoteError> {
        let mut saved = None;
        let result = self.sign_in_with(ui, &mut saved, cancel);
        cancel.finish_undoing(result, |result| {
            if let Some(stored) = saved.take() {
                // Failing to forget leaves a sign-in that `account` shows; the call still
                // ends as a cancel.
                let _ = self.forget(&stored);
            }
            result.err().unwrap_or(RemoteError::Cancelled)
        })
    }

    fn sign_out(&mut self, cancel: &Cancel) -> Result<(), RemoteError> {
        cancel.finish(self.sign_out_now(cancel))
    }

    fn offers(&mut self, cancel: &Cancel) -> Result<Vec<MachineOffer>, RemoteError> {
        cancel.finish(self.list_offers(cancel))
    }

    /// After a cancel, a machine that was made in the same moment is released again; the
    /// error says whether that worked ([`RemoteError::MachineRequestWithdrawn`]) or not
    /// ([`RemoteError::MachineMayExist`]).
    fn acquire(
        &mut self,
        request: &MachineRequest,
        cancel: &Cancel,
    ) -> Result<Machine, RemoteError> {
        let result = self.create_machine(request, cancel);
        cancel.finish_undoing(result, |result| match result {
            Ok(machine) => self.withdraw(&machine),
            Err(error) => error,
        })
    }

    fn machines(&mut self, cancel: &Cancel) -> Result<Vec<Machine>, RemoteError> {
        cancel.finish(self.list_machines(cancel))
    }

    fn status(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<MachineStatus, RemoteError> {
        cancel.finish(self.machine_status(machine, cancel))
    }

    fn release(&mut self, machine: &MachineId, cancel: &Cancel) -> Result<(), RemoteError> {
        cancel.finish(self.delete_machine(machine, cancel))
    }

    fn upload(
        &mut self,
        machine: &MachineId,
        from: &Path,
        to: &RemotePath,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        cancel.finish(self.upload_file(machine, from, to, progress, cancel))
    }

    fn download(
        &mut self,
        machine: &MachineId,
        from: &RemotePath,
        to: &Path,
        expected_sha256: Option<&str>,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        cancel.finish(self.download_file(machine, from, to, expected_sha256, progress, cancel))
    }

    fn checksum(
        &mut self,
        machine: &MachineId,
        path: &RemotePath,
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        cancel.finish(self.remote_checksum(machine, path, cancel))
    }

    fn execute(
        &mut self,
        machine: &MachineId,
        command: &RemoteCommand,
        output: &mut dyn FnMut(OutputLine) -> Flow,
        cancel: &Cancel,
    ) -> Result<CommandEnd, RemoteError> {
        cancel.finish(self.execute_command(machine, command, output, cancel))
    }
}
