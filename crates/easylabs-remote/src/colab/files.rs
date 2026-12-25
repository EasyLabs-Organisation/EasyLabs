//! Uploads of a [`ColabRuntime`]: in pieces through the Jupyter contents API, as Colab
//! documents them. Downloads are in `download.rs`.

use super::{ColabRuntime, api::machine_request};
use crate::{
    Cancel, MachineId, RemoteError, RemotePath, Transfer,
    cancel::pause,
    checksum,
    http::{Answer, Method},
};
use base64::Engine;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, path::Path};

/// Whether a failed upload may be sent again from the start.
fn is_passing(error: &RemoteError) -> bool {
    error.is_connection_problem() || matches!(error, RemoteError::Unavailable { .. })
}

/// What a refusal of the machine means for a transfer. The message of the machine is not
/// read: it is free text.
pub(super) fn refused(answer: &Answer) -> RemoteError {
    if matches!(answer.status, 429 | 500 | 502 | 503 | 504) {
        return RemoteError::Unavailable { reason: None };
    }
    RemoteError::Transfer {
        reason: "the machine refused the transfer",
    }
}

impl ColabRuntime {
    /// Creates the folders of `to` that this runtime has not seen yet, one level per
    /// request as Colab asks.
    fn ensure_folders(
        &mut self,
        machine: &MachineId,
        to: &RemotePath,
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        for folder in to.ancestors() {
            let key = folder.relative().to_owned();
            let known = self
                .machines
                .get(machine)
                .is_some_and(|state| state.dirs.contains(&key));
            if known {
                continue;
            }
            let path = format!("api/contents/{key}");
            let body = json!({"type": "directory"});
            // Making a folder that is there already is allowed: the request may be repeated.
            let answer = self.on_machine_repeating(
                machine,
                cancel,
                |http, url, token| {
                    http.send(machine_request(Method::Put, url.join(&path), token).json(&body))
                },
                |answer| answer.status,
            )?;
            if !answer.is_success() {
                return Err(refused(&answer));
            }
            if let Some(state) = self.machines.get_mut(machine) {
                state.dirs.insert(key);
            }
        }
        Ok(())
    }

    pub(super) fn upload_file(
        &mut self,
        machine: &MachineId,
        from: &Path,
        to: &RemotePath,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        let total = std::fs::metadata(from)
            .map_err(|error| RemoteError::local("the local file could not be read", &error))?
            .len();
        if total > self.limits.max_transfer_bytes {
            return Err(super::download::too_large());
        }
        self.ensure_folders(machine, to, cancel)?;
        let retry = self.limits.retry;
        let mut attempt = 1;
        loop {
            match self.send_pieces(machine, from, to, total, progress, cancel) {
                Err(error) if is_passing(&error) && attempt < retry.attempts => {
                    pause(retry.delay(attempt), self.limits.poll_interval, cancel)?;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    /// Sends the file from its first piece on. A single piece goes without a `chunk`
    /// field; more pieces are numbered from 1, the last one -1.
    fn send_pieces(
        &mut self,
        machine: &MachineId,
        from: &Path,
        to: &RemotePath,
        total: u64,
        progress: &mut dyn FnMut(&Transfer),
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        let piece = u64::try_from(self.limits.upload_chunk_bytes).unwrap_or(u64::MAX);
        let pieces = total.div_ceil(piece).max(1);
        let mut file = File::open(from)
            .map_err(|error| RemoteError::local("the local file could not be read", &error))?;
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        let path = format!("api/contents/{}", to.relative());
        let report = |done| Transfer {
            done,
            total: Some(total),
        };
        progress(&report(0));
        for index in 1..=pieces {
            cancel.check()?;
            let length = usize::try_from(piece.min(total - done)).unwrap_or(usize::MAX);
            let mut buffer = vec![0u8; length];
            file.read_exact(&mut buffer)
                .map_err(|error| RemoteError::local("the local file could not be read", &error))?;
            hasher.update(&buffer);
            let mut body = json!({
                "type": "file",
                "format": "base64",
                "content": base64::engine::general_purpose::STANDARD.encode(&buffer),
            });
            if pieces > 1 {
                let number = if index == pieces {
                    -1
                } else {
                    i64::try_from(index).unwrap_or(i64::MAX)
                };
                body["chunk"] = json!(number);
            }
            let answer = self.on_machine(
                machine,
                cancel,
                |http, url, token| {
                    http.send_piece(
                        machine_request(Method::Put, url.join(&path), token).json(&body),
                    )
                },
                |answer| answer.status,
            )?;
            if !answer.is_success() {
                return Err(refused(&answer));
            }
            done += piece.min(total - done);
            progress(&report(done));
        }
        Ok(checksum::hex(&hasher.finalize()))
    }
}
