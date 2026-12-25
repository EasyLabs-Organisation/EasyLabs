//! Machines of a [`ColabRuntime`]: offers, creating with a long-running operation, the
//! list, the state, releasing, and the address and token of each machine.

use super::{ColabRuntime, Connection, MachineState};
use crate::{
    Accelerator, Cancel, Endpoint, Machine, MachineId, MachineOffer, MachineRequest, MachineStatus,
    PlainCode, RemoteError, Secret, Shape,
    cancel::pause,
    clock,
    endpoint::encode_form,
    google_error::{GoogleStatus, classify, refusal},
    http::{Answer, Method},
    limits::{MAX_LIST_PAGES, MAX_LISTED_MACHINES, MAX_REMOTE_NAME_BYTES},
    random,
    remote_text::check_plain_name,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

/// The prefix of the names of machines EasyLabs creates.
const OWN_PREFIX: &str = "easylabs-";

/// The kind of a machine; `None` for a kind this build does not know, also for a device
/// name that is not a plain name (see `remote_text.rs`).
fn accelerator_from(spec: &Value) -> Option<Accelerator> {
    let name = spec["accelerator"].as_str().unwrap_or("");
    match spec["variant"].as_str()? {
        "VARIANT_CPU" => Some(Accelerator::Cpu),
        "VARIANT_GPU" => PlainCode::new(name).map(Accelerator::Gpu),
        "VARIANT_TPU" => PlainCode::new(name).map(Accelerator::Tpu),
        _ => None,
    }
}

fn shape_from(spec: &Value) -> Option<Shape> {
    match spec["shape"].as_str()? {
        "SHAPE_STANDARD" => Some(Shape::Standard),
        "SHAPE_HIGHMEM" => Some(Shape::HighMemory),
        _ => None,
    }
}

fn spec_of(accelerator: &Accelerator, shape: Shape) -> Value {
    let (variant, name) = match accelerator {
        Accelerator::Cpu => ("VARIANT_CPU", "NONE"),
        Accelerator::Gpu(name) => ("VARIANT_GPU", name.as_str()),
        Accelerator::Tpu(name) => ("VARIANT_TPU", name.as_str()),
    };
    let shape = match shape {
        Shape::Standard => "SHAPE_STANDARD",
        Shape::HighMemory => "SHAPE_HIGHMEM",
    };
    json!({"variant": variant, "accelerator": name, "shape": shape})
}

/// Reads a `Runtime` of the API: the machine and, if it has one, how to reach it. Its
/// name goes into addresses, so it has to be a plain name; its version is shown, so it
/// may hold nothing that changes other text.
fn parse_runtime(value: &Value) -> Result<(Machine, Option<Connection>), RemoteError> {
    let name = value["name"].as_str().unwrap_or("");
    let id = name
        .strip_prefix("runtimes/")
        .filter(|id| check_plain_name(id, MAX_REMOTE_NAME_BYTES).is_ok())
        .ok_or_else(|| RemoteError::protocol("a runtime without a valid name"))?;
    let spec = &value["runtimeSpec"];
    let (Some(accelerator), Some(shape)) = (accelerator_from(spec), shape_from(spec)) else {
        return Err(RemoteError::protocol("a runtime has an unknown kind"));
    };
    let image_version = match value["version"].as_str() {
        Some(version) => Some(PlainCode::new(version).ok_or_else(|| {
            RemoteError::protocol("a runtime names its version with other than a plain code")
        })?),
        None => None,
    };
    let machine = Machine {
        id: MachineId::new(id),
        accelerator,
        shape,
        image_version,
        created_by_easylabs: id.starts_with(OWN_PREFIX),
    };
    let info = &value["connectionInfo"];
    let connection = match (info["url"].as_str(), info["token"].as_str()) {
        (Some(url), Some(token)) if !token.is_empty() => Some(Connection {
            url: Endpoint::parse(url)?,
            token: Secret::new(token),
            expires_unix: info["expireTime"]
                .as_str()
                .and_then(clock::parse_rfc3339)
                .unwrap_or(0),
        }),
        _ => None,
    };
    Ok((machine, connection))
}

/// How waiting for a machine failed.
enum Waited {
    /// Colab refused: no machine was made.
    Refused(RemoteError),
    /// Anything else: a machine may have been made.
    Unclear(RemoteError),
}

/// Checks the name of an operation before it goes into an address.
fn check_operation(name: &str) -> Result<(), RemoteError> {
    let plain = name.starts_with("operations/")
        && !name.contains("..")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/_.-".contains(&byte));
    if plain {
        Ok(())
    } else {
        Err(RemoteError::protocol(
            "an operation with an unexpected name",
        ))
    }
}

impl ColabRuntime {
    /// Keeps how to reach `machine`. What is kept is only a cache, read again from Colab
    /// when needed; it holds at most [`MAX_LISTED_MACHINES`] machines, so that a caller
    /// who asks for ever new machines without listing them cannot fill the memory. When it
    /// is full, a machine without a kernel of this runtime is forgotten first.
    fn remember(&mut self, machine: &Machine, connection: Option<Connection>) {
        let Some(connection) = connection else {
            return;
        };
        match self.machines.get_mut(&machine.id) {
            Some(state) => state.connection = connection,
            None => {
                if self.machines.len() >= MAX_LISTED_MACHINES {
                    let idle = self
                        .machines
                        .iter()
                        .find(|(_, state)| state.kernels.is_empty())
                        .or_else(|| self.machines.iter().next())
                        .map(|(id, _)| id.clone());
                    if let Some(idle) = idle {
                        self.machines.remove(&idle);
                    }
                }
                self.machines.insert(
                    machine.id.clone(),
                    MachineState {
                        connection,
                        kernels: BTreeMap::new(),
                        dirs: Default::default(),
                    },
                );
            }
        }
    }

    pub(super) fn list_offers(
        &mut self,
        cancel: &Cancel,
    ) -> Result<Vec<MachineOffer>, RemoteError> {
        let answer = self.api(Method::Get, "v1beta/runtimespecs", None, cancel)?;
        if !answer.is_success() {
            return Err(classify(&answer));
        }
        let value = answer.json()?;
        Ok(value["runtimeSpecs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|offer| {
                let key = &offer["key"];
                Some(MachineOffer {
                    accelerator: accelerator_from(key)?,
                    shape: shape_from(key)?,
                    eligible: offer["eligible"].as_bool().unwrap_or(false),
                })
            })
            .collect())
    }

    pub(super) fn create_machine(
        &mut self,
        request: &MachineRequest,
        cancel: &Cancel,
    ) -> Result<Machine, RemoteError> {
        let offered = self.list_offers(cancel)?.into_iter().any(|offer| {
            offer.accelerator == request.accelerator
                && offer.shape == request.shape
                && offer.eligible
        });
        if !offered {
            return Err(RemoteError::NotEligible);
        }
        let runtime_id = PlainCode::new(&format!("{OWN_PREFIX}{}", hex(&random::bytes(8)?)))
            .ok_or_else(|| RemoteError::protocol("the name for a new machine is not plain"))?;
        let request_id = random::uuid4()?;
        let mut body = json!({"runtimeSpec": spec_of(&request.accelerator, request.shape)});
        if let Some(version) = &request.image_version {
            body["version"] = json!(version);
        }
        let path = format!(
            "v1beta/runtimes?{}",
            encode_form(&[
                ("runtimeId", runtime_id.as_str()),
                ("requestId", request_id.as_str())
            ])
        );
        // A cancel that came with the list of offers asks for nothing, and so has nothing
        // to release.
        cancel.check()?;
        // From here on Colab may make the machine, whatever happens here: a request given up
        // without a clear refusal releases it (see `give_up`).
        let answer = match self.api(Method::Post, &path, Some(&body), cancel) {
            Ok(answer) => answer,
            Err(error) => return Err(self.give_up(&runtime_id, error)),
        };
        if !answer.is_success() {
            return Err(classify(&answer));
        }
        match self.await_machine(answer, &runtime_id, cancel) {
            Ok(machine) => Ok(machine),
            Err(Waited::Refused(error)) => Err(error),
            Err(Waited::Unclear(error)) => Err(self.give_up(&runtime_id, error)),
        }
    }

    /// Releases a machine this runtime made after the request was cancelled (see
    /// [`RemoteRuntime::acquire`](crate::RemoteRuntime::acquire)).
    pub(super) fn withdraw(&mut self, machine: &Machine) -> RemoteError {
        match PlainCode::new(machine.id.as_str()) {
            Some(runtime_id) => self.give_up(&runtime_id, RemoteError::Cancelled),
            // Not reached: a new machine has the plain name it was asked for (see
            // `await_machine`).
            None => RemoteError::Cancelled,
        }
    }

    /// After a machine request without a clear answer: asks Colab to release the machine
    /// `runtime_id`, with a time of its own, and says whether that was accepted.
    pub(super) fn give_up(&mut self, runtime_id: &PlainCode, cause: RemoteError) -> RemoteError {
        let own = Cancel::with_deadline_on(
            Arc::clone(&self.clock),
            self.clock.now() + self.limits.request_timeout,
        );
        match self.delete_machine(&MachineId::new(runtime_id.as_str()), &own) {
            Ok(()) => RemoteError::MachineRequestWithdrawn {
                cause: Box::new(cause),
                machine: runtime_id.clone(),
            },
            Err(release) => RemoteError::MachineMayExist {
                cause: Box::new(cause),
                machine: runtime_id.clone(),
                release: Box::new(release),
            },
        }
    }

    /// Waits for the operation of a machine request in `answer` to finish. The machine
    /// has to have the name `runtime_id` it was asked for.
    fn await_machine(
        &mut self,
        answer: Answer,
        runtime_id: &PlainCode,
        cancel: &Cancel,
    ) -> Result<Machine, Waited> {
        let mut operation = answer.json().map_err(Waited::Unclear)?;
        let deadline = self.clock.now() + self.limits.create_timeout;
        let wait = self.limits.operation_wait;
        let timeout = format!("{}.{:03}s", wait.as_secs(), wait.subsec_millis());
        while operation["done"].as_bool() != Some(true) {
            if self.clock.now() >= deadline {
                return Err(Waited::Unclear(RemoteError::TimedOut {
                    what: "waiting for a new machine",
                }));
            }
            let name = operation["name"].as_str().unwrap_or("").to_owned();
            check_operation(&name).map_err(Waited::Unclear)?;
            let path = format!(
                "v1beta/{name}:wait?{}",
                encode_form(&[("timeout", timeout.as_str())])
            );
            let answer = self
                .api(Method::Get, &path, None, cancel)
                .map_err(Waited::Unclear)?;
            if !answer.is_success() {
                return Err(Waited::Unclear(classify(&answer)));
            }
            operation = answer.json().map_err(Waited::Unclear)?;
            if operation["done"].as_bool() != Some(true) {
                pause(self.limits.poll_interval, self.limits.poll_interval, cancel)
                    .map_err(Waited::Unclear)?;
            }
        }
        if operation.get("error").is_some_and(|error| !error.is_null()) {
            // The operation ended with a refusal: no machine was made.
            return Err(Waited::Refused(refusal(&GoogleStatus::from_status(
                &operation["error"],
            ))));
        }
        let (machine, connection) =
            parse_runtime(&operation["response"]).map_err(Waited::Unclear)?;
        if machine.id.as_str() != runtime_id.as_str() {
            return Err(Waited::Unclear(RemoteError::protocol(
                "the new machine has another name than the one asked for",
            )));
        }
        self.remember(&machine, connection);
        Ok(machine)
    }

    /// The machines of the account, all pages of the list. A list that names a page it
    /// sent before, has more than [`MAX_LIST_PAGES`] pages or more than
    /// [`MAX_LISTED_MACHINES`] machines is refused. Afterwards this runtime knows only the
    /// machines the list named (and their kernels), so that what it keeps does not grow
    /// with every list.
    pub(super) fn list_machines(&mut self, cancel: &Cancel) -> Result<Vec<Machine>, RemoteError> {
        let mut found = Vec::new();
        let mut asked: HashSet<String> = HashSet::new();
        let mut page: Option<String> = None;
        loop {
            if asked.len() >= MAX_LIST_PAGES {
                return Err(RemoteError::protocol(
                    "the list of machines has more pages than allowed",
                ));
            }
            asked.insert(page.clone().unwrap_or_default());
            let path = match &page {
                Some(token) => format!(
                    "v1beta/runtimes?{}",
                    encode_form(&[("pageToken", token.as_str())])
                ),
                None => "v1beta/runtimes".to_owned(),
            };
            let answer = self.api(Method::Get, &path, None, cancel)?;
            if !answer.is_success() {
                return Err(classify(&answer));
            }
            let value = answer.json()?;
            for runtime in value["runtimes"].as_array().into_iter().flatten() {
                if found.len() >= MAX_LISTED_MACHINES {
                    return Err(RemoteError::protocol(
                        "the list of machines names more machines than allowed",
                    ));
                }
                found.push(parse_runtime(runtime)?);
            }
            match value["nextPageToken"].as_str() {
                Some(next) if !next.is_empty() => {
                    if asked.contains(next) {
                        return Err(RemoteError::protocol(
                            "the list of machines names a page it sent before as the next one",
                        ));
                    }
                    page = Some(next.to_owned());
                }
                _ => break,
            }
        }
        let listed: HashSet<MachineId> = found
            .iter()
            .map(|(machine, _)| machine.id.clone())
            .collect();
        self.machines.retain(|id, _| listed.contains(id));
        let mut machines = Vec::with_capacity(found.len());
        for (machine, connection) in found {
            self.remember(&machine, connection);
            machines.push(machine);
        }
        Ok(machines)
    }

    pub(super) fn machine_status(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<MachineStatus, RemoteError> {
        match self.fetch_machine(machine, cancel) {
            Ok(found) => Ok(MachineStatus::Running(found)),
            Err(RemoteError::MachineGone) => Ok(MachineStatus::Gone),
            Err(other) => Err(other),
        }
    }

    /// Reads a machine and renews its token.
    pub(super) fn renew_connection(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        let found = self.fetch_machine(machine, cancel)?;
        if self.machines.contains_key(&found.id) {
            Ok(())
        } else {
            Err(RemoteError::protocol(
                "a runtime has no connection information",
            ))
        }
    }

    fn fetch_machine(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<Machine, RemoteError> {
        check_machine_id(machine)?;
        let path = format!("v1beta/runtimes/{}", machine.as_str());
        let answer = self.api(Method::Get, &path, None, cancel)?;
        if answer.status == 404 {
            self.machines.remove(machine);
            return Err(RemoteError::MachineGone);
        }
        if !answer.is_success() {
            return Err(classify(&answer));
        }
        let (found, connection) = parse_runtime(&answer.json()?)?;
        if &found.id != machine {
            return Err(RemoteError::protocol(
                "the API answered with another runtime",
            ));
        }
        self.remember(&found, connection);
        Ok(found)
    }

    pub(super) fn delete_machine(
        &mut self,
        machine: &MachineId,
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        check_machine_id(machine)?;
        let path = format!("v1beta/runtimes/{}?allowMissing=true", machine.as_str());
        let answer = self.api(Method::Delete, &path, None, cancel)?;
        if answer.is_success() || answer.status == 404 {
            self.machines.remove(machine);
            return Ok(());
        }
        Err(classify(&answer))
    }
}

/// A machine name goes into an address, so it may only hold plain characters, at most
/// [`MAX_REMOTE_NAME_BYTES`] of them, and may not be `.` or `..`.
fn check_machine_id(machine: &MachineId) -> Result<(), RemoteError> {
    check_plain_name(machine.as_str(), MAX_REMOTE_NAME_BYTES).map_err(|_| {
        RemoteError::protocol("a machine name holds characters that cannot go into an address")
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
#[path = "machines_tests.rs"]
mod tests;
