//! The kernel of the fake runtime: the Jupyter messages on the WebSocket, the `!` lines of
//! a shell, and a simulated EasyLabs worker with its `remote` commands.

use super::fake::{State, lock};
use easylabs_ir::Event;
use serde_json::{Value, json};
use std::{
    net::TcpStream,
    sync::{Arc, Mutex},
};
use tungstenite::{Message, WebSocket};

/// The suffix the client puts behind every command line.
pub const EXIT_SUFFIX: &str = " ; echo @easylabs/exit $$?";

pub use super::sim_run::{SimRun, hex};

/// Writes the events that are due into the file system of the runtime.
fn advance(state: &mut State, runtime_id: &str) {
    let Some(runtime) = state.runtimes.get_mut(runtime_id) else {
        return;
    };
    for run in runtime.runs.values_mut() {
        if run.done {
            continue;
        }
        let due =
            1 + (run.started.elapsed().as_millis() / run.interval.as_millis().max(1)) as usize;
        while run.written < due.min(run.lines.len()) {
            if run.cancelled {
                break;
            }
            let index = run.written;
            for (line, file, bytes) in &run.checkpoints {
                if *line == index {
                    runtime
                        .files
                        .insert(format!("{}/{file}", run.run_dir), bytes.clone());
                }
            }
            runtime
                .files
                .entry(run.events_path.clone())
                .or_default()
                .extend_from_slice(run.lines[index].as_bytes());
            run.written += 1;
        }
        if run.cancelled {
            let step = run.lines[..run.written]
                .iter()
                .filter_map(|line| Event::from_line(line).ok())
                .map(|event| event.step())
                .next_back()
                .unwrap_or(0);
            let line = Event::Cancelled { step }.to_line().unwrap_or_default();
            runtime
                .files
                .entry(run.events_path.clone())
                .or_default()
                .extend_from_slice(line.as_bytes());
            run.done = true;
        } else if run.written == run.lines.len() {
            run.done = true;
        }
    }
}

struct Exec<'a> {
    socket: &'a mut WebSocket<TcpStream>,
    parent: Value,
    split: bool,
}

impl Exec<'_> {
    fn send(&mut self, channel: &str, msg_type: &str, content: Value) -> bool {
        let message = json!({
            "header": {"msg_id": format!("srv-{}", rand_id()), "msg_type": msg_type, "session": "fake", "username": "", "version": "5.3", "date": "2026-12-19T00:00:00Z"},
            "parent_header": self.parent,
            "metadata": {},
            "content": content,
            "channel": channel,
        });
        self.socket.send(Message::text(message.to_string())).is_ok()
    }

    /// Sends text on stdout, split in two messages every other time.
    fn out(&mut self, name: &str, text: &str) -> bool {
        self.split = !self.split;
        if self.split && text.len() > 3 {
            let mut cut = text.len() / 3;
            while !text.is_char_boundary(cut) {
                cut += 1;
            }
            self.send(
                "iopub",
                "stream",
                json!({"name": name, "text": &text[..cut]}),
            ) && self.send(
                "iopub",
                "stream",
                json!({"name": name, "text": &text[cut..]}),
            )
        } else {
            self.send("iopub", "stream", json!({"name": name, "text": text}))
        }
    }

    fn finish(&mut self, code: i32) -> bool {
        self.out("stdout", &format!("@easylabs/exit {code}\n"))
            && self.send("iopub", "status", json!({"execution_state": "idle"}))
            && self.send(
                "shell",
                "execute_reply",
                json!({"status": "ok", "execution_count": 1}),
            )
    }

    fn fail(&mut self, ename: &str, evalue: &str) -> bool {
        self.send(
            "iopub",
            "error",
            json!({"ename": ename, "evalue": evalue, "traceback": []}),
        ) && self.send("iopub", "status", json!({"execution_state": "idle"}))
            && self.send(
                "shell",
                "execute_reply",
                json!({"status": "error", "ename": ename, "evalue": evalue}),
            )
    }
}

fn rand_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub fn serve(
    shared: &Arc<Mutex<State>>,
    id: &str,
    kernel_id: &str,
    mut socket: WebSocket<TcpStream>,
) {
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let message: Value = serde_json::from_str(text.as_str()).unwrap_or(Value::Null);
                if message["header"]["msg_type"] == "execute_request"
                    && message["channel"] == "shell"
                    && !execute(shared, id, kernel_id, &mut socket, &message)
                {
                    return;
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
    }
}

/// Runs one `execute_request`. Returns false when the connection is gone.
fn execute(
    shared: &Arc<Mutex<State>>,
    id: &str,
    kernel_id: &str,
    socket: &mut WebSocket<TcpStream>,
    message: &Value,
) -> bool {
    let code = message["content"]["code"].as_str().unwrap_or("").to_owned();
    let mut exec = Exec {
        socket,
        parent: message["header"].clone(),
        split: false,
    };
    let execution = {
        let mut state = lock(shared);
        let execution = state.next();
        let Some(kernel) = state
            .runtimes
            .get_mut(id)
            .and_then(|runtime| runtime.kernels.get_mut(kernel_id))
        else {
            return false;
        };
        kernel.codes.push(code.clone());
        if kernel.running.is_some() {
            drop(state);
            return exec.fail(
                "KernelBusy",
                "an earlier execution still runs; interrupt first",
            );
        }
        kernel.running = Some(execution);
        execution
    };
    if !exec.send("iopub", "status", json!({"execution_state": "busy"})) {
        return false;
    }
    let Some(line) = code
        .strip_prefix('!')
        .and_then(|rest| rest.strip_suffix(EXIT_SUFFIX))
    else {
        lock(shared)
            .violations
            .push(format!("unexpected code: {code}"));
        clear(shared, id, kernel_id, execution);
        return exec.fail("SyntaxError", "the fake kernel only runs shell lines");
    };
    let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
    let mut shell = Shell {
        exec: &mut exec,
        shared,
        id,
        kernel_id,
        execution,
        exited: false,
    };
    let alive = super::worker::run(shared, id, kernel_id, execution, &words, &mut shell);
    if !alive {
        return false;
    }
    if shell.exited {
        return true;
    }
    // The program stopped without exiting: it was interrupted.
    clear(shared, id, kernel_id, execution);
    exec.fail("KeyboardInterrupt", "")
}

/// Ends `execution` if it is still the running one. Returns whether it was.
pub fn clear(shared: &Arc<Mutex<State>>, id: &str, kernel_id: &str, execution: u64) -> bool {
    let mut state = lock(shared);
    match state
        .runtimes
        .get_mut(id)
        .and_then(|runtime| runtime.kernels.get_mut(kernel_id))
    {
        Some(kernel) if kernel.running == Some(execution) => {
            kernel.running = None;
            true
        }
        _ => false,
    }
}

/// What a simulated program can do with the connection.
pub struct Shell<'a, 'b> {
    exec: &'a mut Exec<'b>,
    shared: &'a Arc<Mutex<State>>,
    id: &'a str,
    kernel_id: &'a str,
    execution: u64,
    exited: bool,
}

impl Shell<'_, '_> {
    pub fn out(&mut self, text: &str) -> bool {
        self.exec.out("stdout", text)
    }

    pub fn err(&mut self, text: &str) -> bool {
        self.exec.out("stderr", text)
    }

    /// Ends the program: the kernel is free before the client hears of the end.
    pub fn exit(&mut self, code: i32) -> bool {
        clear(self.shared, self.id, self.kernel_id, self.execution);
        self.exited = true;
        self.exec.finish(code)
    }

    /// Sends a ping, as the server does now and then whatever its programs do.
    pub fn ping(&mut self) -> bool {
        self.exec
            .socket
            .send(Message::Ping(Vec::<u8>::new().into()))
            .is_ok()
    }

    /// Waits a little for a message from the client. False if the client is gone.
    pub fn pause(&mut self) -> bool {
        match self.exec.socket.read() {
            Ok(Message::Close(_)) => false,
            Ok(_) => true,
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                true
            }
            Err(_) => false,
        }
    }

    /// Cuts the connection without a closing handshake, like a network failure.
    pub fn cut(&mut self) {
        let _ = self
            .exec
            .socket
            .get_mut()
            .shutdown(std::net::Shutdown::Both);
    }
}

pub fn start_run(state: &mut State, id: &str, run_id: &str, events: &str, run_dir: &str) {
    let run = SimRun::new(state, run_id, events, run_dir);
    advance_now(state, id, Some(run));
}

pub fn advance_now(state: &mut State, id: &str, new_run: Option<SimRun>) {
    if let Some(run) = new_run
        && let Some(runtime) = state.runtimes.get_mut(id)
    {
        runtime.files.insert(run.events_path.clone(), Vec::new());
        runtime.runs.insert(run.run_dir.clone(), run);
    }
    advance(state, id);
}
