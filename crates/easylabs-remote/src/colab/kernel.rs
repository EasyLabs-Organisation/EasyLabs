//! Commands of a [`ColabRuntime`]: one Jupyter kernel per lane, one `!` line of IPython per
//! command, the output read live from the WebSocket of the kernel.
//!
//! The line is `!<program> <args> ; echo @easylabs/exit $$?`: IPython hands what follows
//! `!` to a shell and turns `$$` into `$`, so the shell prints the exit code of the program
//! as the last line, which is taken out of the output. Program and arguments hold only
//! plain characters (see [`RemotePath`](crate::RemotePath)), so neither IPython nor the
//! shell changes them.

use super::{ColabRuntime, KernelState, api::machine_request};
use crate::{
    Cancel, Clock, CommandEnd, Flow, Lane, MachineId, OutputLine, RemoteCommand, RemoteError,
    RemoteLimits, Secret, jupyter,
    jupyter::Incoming,
    lines::Lines,
    random, redact,
    remote_path::{check_argument, check_line_length, check_program},
    ws::{self, Socket},
};
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tungstenite::Message;

/// What follows every command; the shell prints the exit code behind the marker.
pub(crate) const EXIT_SUFFIX: &str = " ; echo @easylabs/exit $$?";

/// The marker of the exit code in the output.
const EXIT_MARKER: &str = "@easylabs/exit ";

/// The `!` line for a command, after checking every part of it.
fn command_line(command: &RemoteCommand) -> Result<String, RemoteError> {
    check_program(&command.program)?;
    let mut line = format!("!{}", command.program);
    for argument in &command.args {
        check_argument(argument)?;
        line.push(' ');
        line.push_str(argument);
    }
    line.push_str(EXIT_SUFFIX);
    check_line_length(&line)?;
    Ok(line)
}

/// Splits the exit marker off a line of standard output: the output before it (if any)
/// and the exit code.
fn split_exit(line: &str) -> (Option<&str>, Option<i32>) {
    if let Some(position) = line.rfind(EXIT_MARKER)
        && let Ok(code) = line[position + EXIT_MARKER.len()..].parse::<i32>()
    {
        let before = &line[..position];
        return ((!before.is_empty()).then_some(before), Some(code));
    }
    (Some(line), None)
}

/// How reading an execution ended.
struct Reading {
    result: Result<CommandEnd, RemoteError>,
    /// The kernel finished the execution (it reported `idle` and sent its reply).
    finished: bool,
}

impl Reading {
    fn early(error: RemoteError) -> Self {
        Self {
            result: Err(error),
            finished: false,
        }
    }
}

/// Whether a message of an execution shows that it goes on. A piece of output without a
/// line break does not: a line that never ends is no sign of life.
fn moves_on(incoming: &Incoming) -> bool {
    match incoming {
        Incoming::Stream { text, .. } => text.contains('\n'),
        Incoming::Other => false,
        Incoming::Error { .. } | Incoming::Status(_) | Incoming::Reply { .. } => true,
    }
}

/// The state of one execution while its messages arrive.
struct Execution<'a> {
    output: &'a mut dyn FnMut(OutputLine) -> Flow,
    stdout: Lines,
    stderr: Lines,
    exit: Option<i32>,
    error: Option<String>,
    /// The token of the machine: a machine that prints it gets it into no line and no
    /// error (see `redact.rs`).
    hidden: &'a [Secret],
}

impl Execution<'_> {
    fn without_secrets(&self, text: &str) -> String {
        let secrets: Vec<&str> = self.hidden.iter().map(Secret::expose).collect();
        redact::without_secrets(text, &secrets)
    }

    /// Passes complete lines on. `Ok(false)` if the reader said stop.
    fn pass(&mut self, stdout: bool, lines: Vec<String>) -> bool {
        for line in lines {
            let line = self.without_secrets(&line);
            let shown = if stdout {
                let (before, exit) = split_exit(&line);
                if exit.is_some() {
                    self.exit = exit;
                }
                before.map(OutputLine::stdout)
            } else {
                Some(OutputLine::stderr(line))
            };
            if let Some(shown) = shown
                && (self.output)(shown) == Flow::Stop
            {
                return false;
            }
        }
        true
    }

    /// Handles one message. `Some` when reading ends.
    fn handle(
        &mut self,
        incoming: Incoming,
        idle: &mut bool,
        replied: &mut bool,
    ) -> Option<Reading> {
        match incoming {
            Incoming::Stream { stdout, text } => {
                let lines = if stdout {
                    self.stdout.push(&text)
                } else {
                    self.stderr.push(&text)
                };
                match lines {
                    Ok(lines) => {
                        if !self.pass(stdout, lines) {
                            return Some(Reading {
                                result: Ok(CommandEnd::Stopped),
                                finished: false,
                            });
                        }
                    }
                    Err(error) => return Some(Reading::early(error)),
                }
            }
            Incoming::Error { detail } => self.error = Some(self.without_secrets(&detail)),
            Incoming::Status(state) => match state.as_str() {
                "idle" => *idle = true,
                "dead" | "restarting" => return Some(Reading::early(RemoteError::KernelGone)),
                _ => {}
            },
            Incoming::Reply { ok, detail } => {
                *replied = true;
                if !ok && self.error.is_none() {
                    self.error = Some(self.without_secrets(&detail));
                }
            }
            Incoming::Other => {}
        }
        if !(*idle && *replied) {
            return None;
        }
        let rests = [
            (true, self.stdout.take_rest()),
            (false, self.stderr.take_rest()),
        ];
        for (stdout, rest) in rests {
            if let Some(rest) = rest
                && !self.pass(stdout, vec![rest])
            {
                break;
            }
        }
        let result = match self.error.take() {
            Some(detail) => {
                // What Python said is output of the command, passed on as such; the
                // error says only that there was one.
                for line in detail.lines() {
                    if (self.output)(OutputLine::stderr(line)) == Flow::Stop {
                        break;
                    }
                }
                Err(RemoteError::CommandFailed {
                    reason: "the kernel reported an error of the command; its text is in the output of the command",
                    exit_code: None,
                })
            }
            None => Ok(CommandEnd::Exited { code: self.exit }),
        };
        Some(Reading {
            result,
            finished: true,
        })
    }
}

/// What reading an execution needs besides the socket.
struct Reader<'a> {
    /// The longest time without a sign that the command goes on.
    quiet: Duration,
    msg_id: &'a str,
    cancel: &'a Cancel,
    limits: &'a RemoteLimits,
    clock: &'a dyn Clock,
    hidden: &'a [Secret],
}

/// Reads the messages of the execution `msg_id` until it ends. A pause in the output
/// longer than `quiet` is measured on the clock of `reader`.
fn read_execution(
    socket: &mut Socket,
    reader: &Reader<'_>,
    output: &mut dyn FnMut(OutputLine) -> Flow,
) -> Reading {
    let Reader {
        quiet,
        msg_id,
        cancel,
        limits,
        clock,
        hidden,
    } = *reader;
    let mut execution = Execution {
        output,
        stdout: Lines::new(limits.max_line_bytes),
        stderr: Lines::new(limits.max_line_bytes),
        exit: None,
        error: None,
        hidden,
    };
    let (mut idle, mut replied) = (false, false);
    let mut last = clock.now();
    loop {
        if cancel.is_cancelled() {
            return Reading::early(RemoteError::Cancelled);
        }
        match socket.read() {
            Ok(Message::Text(text)) => match jupyter::parse(text.as_str(), msg_id) {
                Ok(Some(incoming)) => {
                    if moves_on(&incoming) {
                        last = clock.now();
                    }
                    if let Some(reading) = execution.handle(incoming, &mut idle, &mut replied) {
                        return reading;
                    }
                }
                // A message of another execution.
                Ok(None) => {}
                Err(error) => return Reading::early(error),
            },
            // The connection may break because the call was cancelled: then it is a cancel.
            Ok(Message::Close(_)) => {
                return Reading::early(RemoteError::Disconnected {
                    reason: "the machine closed the connection",
                });
            }
            // A ping says that the connection lives, not that the command does.
            Ok(_) => {}
            Err(error) if ws::is_quiet(&error) => {}
            Err(error) => return Reading::early(ws::map_error(&error)),
        }
        if clock.now().saturating_duration_since(last) >= quiet {
            return Reading::early(RemoteError::Disconnected {
                reason: "nothing arrived for longer than the time limit of the command",
            });
        }
    }
}

impl ColabRuntime {
    fn kernel_entry(&mut self, machine: &MachineId, lane: Lane) -> Option<&mut KernelState> {
        self.machines.get_mut(machine)?.kernels.get_mut(&lane)
    }

    fn forget_kernel(&mut self, machine: &MachineId, lane: Lane) {
        if let Some(state) = self.machines.get_mut(machine) {
            state.kernels.remove(&lane);
        }
    }

    /// The kernel of a lane: the known one, interrupted first if its last command did not
    /// end by itself, or a new one.
    fn kernel_for(
        &mut self,
        machine: &MachineId,
        lane: Lane,
        cancel: &Cancel,
    ) -> Result<String, RemoteError> {
        if let Some(kernel) = self
            .kernel_entry(machine, lane)
            .map(|kernel| kernel.clone())
        {
            if !kernel.needs_interrupt {
                return Ok(kernel.id);
            }
            if self.interrupt(machine, lane, &kernel.id, cancel)? {
                return Ok(kernel.id);
            }
        }
        let body = json!({"name": "python3"});
        let answer = self.on_machine_repeating(
            machine,
            cancel,
            |http, url, token| {
                http.send(
                    machine_request(crate::http::Method::Post, url.join("api/kernels"), token)
                        .json(&body),
                )
            },
            |answer| answer.status,
        )?;
        if !answer.is_success() {
            return Err(RemoteError::CommandFailed {
                reason: "the machine started no kernel",
                exit_code: None,
            });
        }
        let id = answer.json()?["id"].as_str().unwrap_or("").to_owned();
        if crate::remote_text::check_plain_name(&id, crate::limits::MAX_REMOTE_NAME_BYTES).is_err()
            || id.contains('.')
        {
            return Err(RemoteError::protocol(
                "the machine named its kernel unexpectedly",
            ));
        }
        if let Some(state) = self.machines.get_mut(machine) {
            state.kernels.insert(
                lane,
                KernelState {
                    id: id.clone(),
                    needs_interrupt: false,
                },
            );
        }
        Ok(id)
    }

    /// Interrupts the kernel `id` of `lane`: `true` once it is free again, `false` if the
    /// machine no longer knows it (it is forgotten then).
    fn interrupt(
        &mut self,
        machine: &MachineId,
        lane: Lane,
        id: &str,
        cancel: &Cancel,
    ) -> Result<bool, RemoteError> {
        let path = format!("api/kernels/{id}/interrupt");
        let answer = self.on_machine_repeating(
            machine,
            cancel,
            |http, url, token| {
                http.send(machine_request(
                    crate::http::Method::Post,
                    url.join(&path),
                    token,
                ))
            },
            |answer| answer.status,
        )?;
        if answer.is_success() {
            if let Some(entry) = self.kernel_entry(machine, lane) {
                entry.needs_interrupt = false;
            }
            return Ok(true);
        }
        if answer.status != 404 {
            return Err(RemoteError::CommandFailed {
                reason: "the kernel could not be interrupted",
                exit_code: None,
            });
        }
        self.forget_kernel(machine, lane);
        Ok(false)
    }

    /// After a command that did not end by itself (cancelled, stopped, quiet, cut off):
    /// interrupts its kernel at once, with a time of its own, so that the program does not
    /// go on on the machine. If that fails, the kernel stays marked and is interrupted
    /// before its lane runs the next command.
    fn interrupt_now(&mut self, machine: &MachineId, lane: Lane, id: &str) {
        let own = Cancel::with_deadline_on(
            Arc::clone(&self.clock),
            self.clock.now() + self.limits.request_timeout,
        );
        let _ = self.interrupt(machine, lane, id, &own);
    }

    pub(super) fn execute_command(
        &mut self,
        machine: &MachineId,
        command: &RemoteCommand,
        output: &mut dyn FnMut(OutputLine) -> Flow,
        cancel: &Cancel,
    ) -> Result<CommandEnd, RemoteError> {
        let quiet = self.limits.output_idle_timeout;
        self.execute_quiet(machine, command, quiet, output, cancel)
    }

    /// Runs a command that may say nothing for as long as `quiet`.
    pub(super) fn execute_quiet(
        &mut self,
        machine: &MachineId,
        command: &RemoteCommand,
        quiet: Duration,
        output: &mut dyn FnMut(OutputLine) -> Flow,
        cancel: &Cancel,
    ) -> Result<CommandEnd, RemoteError> {
        let code = command_line(command)?;
        cancel.check()?;
        let kernel = self.kernel_for(machine, command.lane, cancel)?;
        let session = random::uuid4()?;
        let path = format!("api/kernels/{kernel}/channels?session_id={session}");
        let limits = self.limits;
        // The token the connection carries: the machine may print it.
        let mut hidden: Vec<Secret> = Vec::new();
        let connected = self.on_machine_repeating(
            machine,
            cancel,
            |_, url, token| {
                hidden.push(token.clone());
                ws::connect(url, &path, token, &limits)
            },
            |connected| match connected {
                Ok(_) => 101,
                Err(status) => *status,
            },
        )?;
        let mut socket = match connected {
            Ok(socket) => socket,
            Err(404) => {
                self.forget_kernel(machine, command.lane);
                return Err(RemoteError::KernelGone);
            }
            Err(_) => {
                return Err(RemoteError::Disconnected {
                    reason: "the kernel refused the connection",
                });
            }
        };
        // Until the kernel reports the end, the command may still run on it.
        if let Some(entry) = self.kernel_entry(machine, command.lane) {
            entry.needs_interrupt = true;
        }
        let msg_id = random::uuid4()?;
        let request = jupyter::execute_request(&msg_id, &session, &code);
        let reader = Reader {
            quiet,
            msg_id: &msg_id,
            cancel,
            limits: &limits,
            clock: &*self.clock,
            hidden: &hidden,
        };
        let reading = match socket.send(Message::text(request)) {
            Ok(()) => read_execution(&mut socket, &reader, output),
            Err(error) => Reading::early(ws::map_error(&error)),
        };
        // Closing is a courtesy; the connection ends with the socket either way.
        let _ = socket.close(None);
        let _ = socket.flush();
        if reading.finished
            && let Some(entry) = self.kernel_entry(machine, command.lane)
        {
            entry.needs_interrupt = false;
        }
        if matches!(reading.result, Err(RemoteError::KernelGone)) {
            self.forget_kernel(machine, command.lane);
        } else if !reading.finished {
            self.interrupt_now(machine, command.lane, &kernel);
        }
        reading.result
    }
}

#[cfg(test)]
mod tests {
    use super::{command_line, split_exit};
    use crate::{Lane, RemoteCommand};

    #[test]
    fn lines_are_built_and_exit_codes_split_off() {
        let command = RemoteCommand {
            program: "/content/bin/w".into(),
            args: vec!["remote".into(), "--from".into(), "12".into()],
            lane: Lane::Main,
        };
        assert_eq!(
            command_line(&command).expect("line"),
            "!/content/bin/w remote --from 12 ; echo @easylabs/exit $$?"
        );
        assert_eq!(split_exit("@easylabs/exit 0"), (None, Some(0)));
        assert_eq!(
            split_exit("tail@easylabs/exit 127"),
            (Some("tail"), Some(127))
        );
        assert_eq!(
            split_exit("@easylabs/exit x"),
            (Some("@easylabs/exit x"), None)
        );
        assert_eq!(split_exit("plain"), (Some("plain"), None));
    }
}
