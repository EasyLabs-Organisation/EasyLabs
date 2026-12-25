//! Requests of a [`ColabRuntime`]: to the API with the access token, to a machine with its
//! own token, each repeated where that is safe.

use super::{ColabRuntime, Connection};
use crate::{
    Cancel, Endpoint, MachineId, RemoteError, Secret,
    cancel::pause,
    clock,
    google_error::is_passing,
    http::{Answer, Http, Method, Request},
};

impl ColabRuntime {
    /// Sends a request to the Colab API (`path` below its address) and returns the answer,
    /// whatever its status.
    ///
    /// A refused access token (401) is renewed once and the request sent again. Answers
    /// that ask to slow down or report a busy server, and broken connections, are repeated
    /// as [`RemoteLimits::retry`](crate::RemoteLimits::retry) allows; the last answer is
    /// returned. Every request of the API that EasyLabs sends may be repeated: reading
    /// does not change anything, deleting a deleted machine is allowed, and a new machine
    /// is asked for with a fixed request id.
    pub(super) fn api(
        &mut self,
        method: Method,
        path: &str,
        body: Option<&serde_json::Value>,
        cancel: &Cancel,
    ) -> Result<Answer, RemoteError> {
        let url = self.config.api.join(path);
        let retry = self.limits.retry;
        let mut renewed = false;
        let mut attempt = 1;
        loop {
            cancel.check()?;
            let result = self.bearer().and_then(|token| {
                let header = zeroize::Zeroizing::new(format!("Bearer {}", token.expose()));
                let mut request =
                    Request::new(method, url.clone()).header("authorization", &header);
                if let Some(body) = body {
                    request = request.json(body);
                }
                self.http.send(request)
            });
            let pause_for = match result {
                Ok(answer) if answer.status == 401 && !renewed => {
                    renewed = true;
                    self.session.access = None;
                    continue;
                }
                Ok(answer) if is_passing(&answer) && attempt < retry.attempts => {
                    let asked = answer.retry_after.unwrap_or_default().min(retry.max_delay);
                    retry.delay(attempt).max(asked)
                }
                Err(error) if error.is_connection_problem() && attempt < retry.attempts => {
                    retry.delay(attempt)
                }
                other => return other,
            };
            pause(pause_for, self.limits.poll_interval, cancel)?;
            attempt += 1;
        }
    }

    /// The address and token of a machine, renewed if the token runs out within
    /// `token_refresh_margin`.
    fn connection(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<Connection, RemoteError> {
        let margin = i64::try_from(self.limits.token_refresh_margin.as_secs()).unwrap_or(i64::MAX);
        let fresh = self.machines.get(machine).is_some_and(|state| {
            state.connection.expires_unix.saturating_sub(margin) > clock::now_unix()
        });
        if !fresh {
            self.renew_connection(machine, cancel)?;
        }
        self.cached_connection(machine)
    }

    pub(super) fn cached_connection(&self, machine: &MachineId) -> Result<Connection, RemoteError> {
        self.machines
            .get(machine)
            .map(|state| state.connection.clone())
            .ok_or(RemoteError::MachineGone)
    }

    /// [`ColabRuntime::on_machine`] for a call that may be sent again: a broken connection
    /// is repeated as [`RemoteLimits::retry`](crate::RemoteLimits::retry) allows, like a
    /// request of the API. For starting and interrupting a kernel, connecting to one and
    /// making a folder; not for a piece of an upload, which the machine appends (an
    /// upload starts again from its first piece instead). A repeated start of a kernel may
    /// leave one unused kernel on the machine, which goes with the machine.
    pub(super) fn on_machine_repeating<T>(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
        mut call: impl FnMut(&Http, &Endpoint, &Secret) -> Result<T, RemoteError>,
        status: impl Fn(&T) -> u16,
    ) -> Result<T, RemoteError> {
        let retry = self.limits.retry;
        let mut attempt = 1;
        loop {
            match self.on_machine(machine, cancel, &mut call, &status) {
                Err(error) if error.is_connection_problem() && attempt < retry.attempts => {
                    pause(retry.delay(attempt), self.limits.poll_interval, cancel)?;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    /// Sends something to a machine. If the machine answers 404, which Colab documents for
    /// a missing or expired token, the token is renewed once and the call repeated; a
    /// second 404 is the answer of the machine and goes to the caller.
    pub(super) fn on_machine<T>(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
        mut call: impl FnMut(&Http, &Endpoint, &Secret) -> Result<T, RemoteError>,
        status: impl Fn(&T) -> u16,
    ) -> Result<T, RemoteError> {
        cancel.check()?;
        let connection = self.connection(machine, cancel)?;
        let first = call(&self.http, &connection.url, &connection.token)?;
        if status(&first) != 404 {
            return Ok(first);
        }
        drop(first);
        self.renew_connection(machine, cancel)?;
        let connection = self.cached_connection(machine)?;
        call(&self.http, &connection.url, &connection.token)
    }
}

/// A request to a machine with its token in the header Colab names.
pub(super) fn machine_request<'a>(method: Method, url: String, token: &'a Secret) -> Request<'a> {
    Request::new(method, url).header("x-colab-runtime-proxy-token", token.expose())
}
