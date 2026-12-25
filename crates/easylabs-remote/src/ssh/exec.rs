//! Commands of an [`SshRuntime`]: one `ssh` process per command, its output read live.
//!
//! Each command has a session of its own, so the lanes never wait for each other and no
//! command has to be interrupted before the next: when the reader stops a command, the
//! local `ssh` is killed. The program on the machine ends then when it next writes
//! (the pipe is closed); a command that is silent keeps running, so a run is cancelled
//! through its worker (`remote cancel`), not by closing the session.

use super::{
    SshRuntime,
    byte_lines::ByteLines,
    diagnose::SSH_FAILURE,
    process::{Ended, Idle, Input, Moves, Piece, Watch},
    quote,
};
use crate::{Cancel, CommandEnd, Flow, MachineId, OutputLine, RemoteCommand, RemoteError};
use std::cell::Cell;

/// Splits the two output streams into lines and hands them on, each as untrusted text of
/// the machine ([`OutputLine`]). Standard error carries the greeting of the server and what
/// the program writes there; the messages of the client, which can name the key file and the
/// machine, go to a file of their own (`client_log.rs`). Standard output is the program's
/// own and carries the frames of the worker.
struct Output<'a> {
    sink: &'a mut dyn FnMut(OutputLine) -> Flow,
    stdout: ByteLines,
    stderr: ByteLines,
    failure: Option<RemoteError>,
    /// Set when a whole line arrived. A line that never ends is no sign of life.
    moved: &'a Cell<bool>,
}

impl Output<'_> {
    fn pass(&mut self, piece: Piece) -> Flow {
        let (stdout, lines) = match piece {
            Piece::Out(bytes) => (true, self.stdout.push(&bytes)),
            Piece::Err(bytes) => (false, self.stderr.push(&bytes)),
        };
        match lines {
            Ok(lines) => self.lines(stdout, lines),
            Err(error) => {
                self.failure = Some(error);
                Flow::Stop
            }
        }
    }

    fn lines(&mut self, stdout: bool, lines: Vec<String>) -> Flow {
        for line in lines {
            self.moved.set(true);
            let line = if stdout {
                OutputLine::stdout(line)
            } else {
                OutputLine::stderr(line)
            };
            if (self.sink)(line) == Flow::Stop {
                return Flow::Stop;
            }
        }
        Flow::Continue
    }

    /// Text after the last line break at the end of the command.
    fn rests(&mut self) {
        if let Some(rest) = self.stdout.take_rest() {
            self.lines(true, vec![rest]);
        }
        if let Some(rest) = self.stderr.take_rest() {
            self.lines(false, vec![rest]);
        }
    }
}

impl SshRuntime {
    pub(super) fn execute_command(
        &mut self,
        machine: &MachineId,
        command: &RemoteCommand,
        output: &mut dyn FnMut(OutputLine) -> Flow,
        cancel: &Cancel,
    ) -> Result<CommandEnd, RemoteError> {
        self.check_machine(machine)?;
        let line = quote::command(&command.program, &command.args)?;
        cancel.check()?;
        self.ensure_posix(cancel)?;
        let mut running = self.start(&line, Input::Nothing, cancel)?;
        let watch = Watch {
            cancel,
            clock: &*self.clock,
            poll: self.limits.poll_interval,
            idle: self.limits.output_idle_timeout,
            moves: Moves::Ticks,
            on_idle: Idle::Broken,
        };
        let max = self.limits.max_line_bytes;
        let moved = Cell::new(false);
        let mut lines = Output {
            sink: output,
            stdout: ByteLines::new(max),
            stderr: ByteLines::new(max),
            failure: None,
            moved: &moved,
        };
        let ended = running.pump(&watch, &mut |piece| lines.pass(piece), &mut || {
            moved.replace(false)
        })?;
        if let Some(error) = lines.failure.take() {
            return Err(error);
        }
        match ended {
            Ended::Stopped => Ok(CommandEnd::Stopped),
            Ended::Exited { code, said } => {
                // A half line before a broken connection is not a line: it is dropped.
                if code == SSH_FAILURE {
                    return Err(self.client_failure(
                        &said,
                        RemoteError::Disconnected {
                            reason: "the SSH client ended the connection during the command",
                        },
                    ));
                }
                lines.rests();
                Ok(CommandEnd::Exited { code: Some(code) })
            }
        }
    }
}
