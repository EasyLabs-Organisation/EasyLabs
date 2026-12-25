//! Runs on a real machine: the program `easylabs` from the outside, the `ssh` of this computer,
//! an SSH server and the real worker. The tests are ignored unless somebody asks for them,
//! because they need a machine with Linux on x86_64 that this computer reaches over SSH with a
//! key. It can be any machine of your own, also this computer.
//!
//! Environment variables name it, and a test that misses some of them says which:
//!
//! | Variable | What it holds |
//! |---|---|
//! | `EASYLABS_REAL_MACHINE_HOST` | the address of the machine, or its name in the network |
//! | `EASYLABS_REAL_MACHINE_PORT` | the port of its SSH server |
//! | `EASYLABS_REAL_MACHINE_USER` | the account there |
//! | `EASYLABS_REAL_MACHINE_KEY` | the full path of the key file to log in with |
//! | `EASYLABS_REAL_MACHINE_FINGERPRINT` | the fingerprint of the key of the machine, `SHA256:...` |
//! | `EASYLABS_MACHINE_WORKER` | the full path of the worker built for Linux |
//! | `EASYLABS_REAL_MACHINE_WRONG_NAME` | may be missing: another name of the machine, for which `ssh` knows a key that is not the one of the machine |
//!
//! Like EasyLabs itself, the tests connect only to a machine whose key `ssh` knows already:
//! connect to it once by hand, and accept its key only if the fingerprint is the right one.
//! Then:
//!
//! ```text
//! cargo build --locked --offline -p easylabs-worker
//! cargo test --locked --offline -p easylabs-cli --test real_machine -- --ignored
//! ```
//!
//! Every test works in a folder of its own in the home folder of the account on the machine,
//! and removes it at the end.

use easylabs_ir::{DeviceChoice, Event, EventLog, JsonFile, ParamValue, Recipe, fingerprint};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{self, Child, Command, Output, Stdio},
    sync::{
        Mutex, MutexGuard, OnceLock, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const HOST: &str = "EASYLABS_REAL_MACHINE_HOST";
const PORT: &str = "EASYLABS_REAL_MACHINE_PORT";
const USER: &str = "EASYLABS_REAL_MACHINE_USER";
const KEY: &str = "EASYLABS_REAL_MACHINE_KEY";
const FINGERPRINT: &str = "EASYLABS_REAL_MACHINE_FINGERPRINT";
const WORKER: &str = "EASYLABS_MACHINE_WORKER";
const WRONG_NAME: &str = "EASYLABS_REAL_MACHINE_WRONG_NAME";

/// The longest time one call of `easylabs` may take; past it the call is ended and the test
/// fails.
const CALL_LIMIT: Duration = Duration::from_secs(180);
/// The steps of a run that lasts long enough to be interrupted: the most a new project allows.
const STEPS: u64 = 2_000;
/// After so many steps a run saves a checkpoint, and again at its end.
const CHECKPOINT_EVERY: u64 = 1_000;

/// The long run.
const LONG: &str = "recipes/long.json";
/// The long run with more data in every step, so that each takes longer.
const WIDE: &str = "recipes/wide.json";
/// The long run for a graphics card.
const CARD: &str = "recipes/card.json";

/// The words that compute `recipe` on the machine. The first five compute it on this computer.
fn on_attic(recipe: &str) -> [&str; 7] {
    [
        "run",
        "--project",
        "lab",
        "--recipe",
        recipe,
        "--on",
        "Attic",
    ]
}

/// What a run says once it has done all its steps.
fn finished() -> String {
    format!("finished after {STEPS} steps")
}

/// The environment variable `name`, if there is something in it.
fn given(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

/// Says what could not be checked here, past the test harness, which holds back what a test
/// that passes prints.
fn not_checked(what: &str) {
    let _ = writeln!(io::stderr(), "NOT CHECKED: {what}");
}

/// The machine of the tests.
struct Machine {
    host: String,
    port: String,
    user: String,
    key: String,
    /// The home folder of the account there.
    home: String,
}

impl Machine {
    /// The machine the environment names, looked for once.
    fn get() -> &'static Self {
        static MACHINE: OnceLock<Machine> = OnceLock::new();
        MACHINE.get_or_init(Self::find)
    }

    /// Reads the variables, logs in, and compares the key the machine shows.
    fn find() -> Self {
        let names = [HOST, PORT, USER, KEY, FINGERPRINT, WORKER];
        let missing: Vec<&str> = names
            .into_iter()
            .filter(|name| given(name).is_none())
            .collect();
        assert!(
            missing.is_empty(),
            "the environment does not name a machine, it misses {}; the top of {} says what to \
             set",
            missing.join(", "),
            file!()
        );
        let [host, port, user, key, fingerprint, worker] =
            names.map(|name| given(name).unwrap_or_default());
        for (name, file) in [(KEY, &key), (WORKER, &worker)] {
            let file = Path::new(file);
            assert!(
                file.is_absolute() && file.is_file(),
                "{name} has to be the full path of a file"
            );
        }
        let machine = Self {
            host,
            port,
            user,
            key,
            home: String::new(),
        };
        let login = machine.shell("echo \"$HOME\"").unwrap();
        assert!(
            login.status.success(),
            "the tests cannot log in. If `ssh` does not know the key of the machine, connect once \
             by hand, and accept the key only if its fingerprint is {fingerprint}.\n{}",
            messages(&login)
        );
        let said = String::from_utf8_lossy(&login.stderr);
        let shown = said
            .lines()
            .find(|line| line.contains("Server host key:"))
            .unwrap_or_default();
        assert!(
            shown.ends_with(&format!(" {fingerprint}")),
            "the machine shows another key than the one of {FINGERPRINT}: {shown}"
        );
        let home = String::from_utf8_lossy(&login.stdout).trim().to_owned();
        // The tests remove their folders there again. A name that a shell could read in another
        // way must never come that far.
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte);
        assert!(
            home.len() > 1 && home.starts_with('/') && home.bytes().all(plain),
            "the tests do not work in a home folder of this name: {home}"
        );
        Self { home, ..machine }
    }

    /// Whether the machine is the computer the tests run on.
    fn is_this_computer(&self) -> bool {
        matches!(self.host.as_str(), "localhost" | "127.0.0.1" | "::1")
    }

    /// Runs `line` in a shell on the machine, over a connection of its own.
    fn shell(&self, line: &str) -> io::Result<Output> {
        assert!(!line.contains('\''), "{line}");
        let client = if cfg!(windows) {
            PathBuf::from(env::var_os("SystemRoot").unwrap())
                .join("System32")
                .join("OpenSSH")
                .join("ssh.exe")
        } else {
            PathBuf::from("/usr/bin/ssh")
        };
        Command::new(client)
            .args(["-v", "-F", "none", "-T", "-p", &self.port, "-l", &self.user])
            .args(["-i", &self.key, "-o", "IdentitiesOnly=yes"])
            .args(["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes"])
            .args(["-o", "ConnectTimeout=20", "-o", "ServerAliveInterval=10"])
            .args(["--", &self.host, &format!("sh -c '{line}'")])
            .stdin(Stdio::null())
            .output()
    }

    /// What `line` prints on the machine. It has to succeed there.
    fn ask(&self, line: &str) -> String {
        let answer = self.shell(line).unwrap();
        assert!(answer.status.success(), "{line}\n{}", messages(&answer));
        String::from_utf8_lossy(&answer.stdout).trim().to_owned()
    }
}

/// The messages of `ssh`, and of what it called, in `output`; without the notes of `-v`.
fn messages(output: &Output) -> String {
    let said = String::from_utf8_lossy(&output.stderr);
    let lines = said.lines().filter(|line| !line.starts_with("debug1: "));
    lines.collect::<Vec<_>>().join("\n")
}

/// A call of `easylabs` that is under way. It is ended with this value, if it still goes on.
struct Call {
    child: Child,
    lines: Receiver<String>,
    errors: Option<JoinHandle<String>>,
    /// The call and all it said until now, without the lines of the steps.
    said: String,
    deadline: Instant,
}

impl Call {
    /// The next line, once it is there; none after the last one.
    fn line(&mut self) -> Option<String> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        match self.lines.recv_timeout(left) {
            Ok(line) => {
                if !line.starts_with("step ") {
                    self.said.push_str(&line);
                    self.said.push('\n');
                }
                Some(line)
            }
            Err(RecvTimeoutError::Disconnected) => None,
            Err(RecvTimeoutError::Timeout) => {
                panic!("this did not end within {CALL_LIMIT:?}:\n{}", self.said)
            }
        }
    }

    /// Reads on up to a line that begins with `beginning`.
    fn wait_for(&mut self, beginning: &str) {
        while let Some(line) = self.line() {
            if line.starts_with(beginning) {
                return;
            }
        }
        let (_, said) = self.end();
        panic!("this ended without a line that begins with \"{beginning}\":\n{said}");
    }

    /// Waits for the end. Gives whether the call succeeded, and all it said.
    fn end(&mut self) -> (bool, String) {
        while self.line().is_some() {}
        if let Some(errors) = self.errors.take() {
            self.said.push_str(&errors.join().unwrap());
        }
        (self.child.wait().unwrap().success(), self.said.clone())
    }

    /// Ends the `ssh` this call has started, as if the network went away. Between two
    /// connections there is none for a moment.
    fn break_connection(&self) {
        let own = self.child.id().to_string();
        let mut command = if cfg!(windows) {
            let mut command = Command::new("powershell.exe");
            command
                .args(["-NoProfile", "-NonInteractive", "-Command"])
                .arg(format!(
                    "$ssh = Get-CimInstance Win32_Process -Filter \
                     \"ParentProcessId = {own} AND Name = 'ssh.exe'\"; \
                     if (-not $ssh) {{ exit 1 }}; \
                     $ssh | ForEach-Object {{ Stop-Process -Force -Id $_.ProcessId }}"
                ));
            command
        } else {
            let mut command = Command::new("pkill");
            command.args(["-KILL", "-x", "-P", &own, "ssh"]);
            command
        };
        command.stdin(Stdio::null());
        let deadline = Instant::now() + Duration::from_secs(20);
        while !command.output().unwrap().status.success() {
            assert!(Instant::now() < deadline, "there is no connection to break");
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The numbers of a run, as its log and its checkpoints hold them.
#[derive(Default)]
struct Numbers {
    /// Every step, with the bits of its loss and of its learning rate.
    steps: Vec<(u64, u64, u64)>,
    /// The step and the bytes of every checkpoint.
    checkpoints: Vec<(u64, Vec<u8>)>,
}

impl Numbers {
    /// How many steps are done.
    fn done(&self) -> u64 {
        self.steps.len() as u64
    }

    fn checkpoint_steps(&self) -> Vec<u64> {
        self.checkpoints.iter().map(|(step, _)| *step).collect()
    }

    /// Fails unless both hold the same, bit for bit, and says where they part.
    fn assert_equals(&self, expected: &Self) {
        let shown = |(step, loss, rate): &(u64, u64, u64)| {
            let (loss, rate) = (f64::from_bits(*loss), f64::from_bits(*rate));
            format!("step {step}, loss {loss:e}, learning rate {rate:e}")
        };
        for (found, expected) in self.steps.iter().zip(&expected.steps) {
            assert!(
                found == expected,
                "{} instead of {}",
                shown(found),
                shown(expected)
            );
        }
        assert_eq!(self.done(), expected.done());
        assert_eq!(self.checkpoint_steps(), expected.checkpoint_steps());
        for ((step, found), (_, expected)) in self.checkpoints.iter().zip(&expected.checkpoints) {
            assert!(
                found == expected,
                "the checkpoints after step {step} differ"
            );
        }
    }

    /// Fails unless both are the same training: the same steps with the same learning rates, and
    /// it begins with the same loss. Two computers can differ in the last digits of a loss, and
    /// over many steps these differences grow.
    fn assert_resembles(&self, other: &Self) {
        for ((step, _, one), (_, _, two)) in self.steps.iter().zip(&other.steps) {
            assert_eq!(one, two, "the learning rates differ at step {step}");
        }
        assert_eq!(self.done(), other.done());
        assert_eq!(self.checkpoint_steps(), other.checkpoint_steps());
        let first = |numbers: &Self| f64::from_bits(numbers.steps[0].1);
        let (one, two) = (first(self), first(other));
        assert!((one - two).abs() < 1e-3, "{one} and {two}");
    }
}

/// A project on this computer and a working folder on the machine for one test. Both are
/// removed when the test ends in any way.
struct Lab {
    machine: &'static Machine,
    root: PathBuf,
    /// The working folder on the machine.
    work: String,
    /// One test after the other has a lab. None then slows another down, and the machine does
    /// not turn connections away because there are too many at once.
    _turn: MutexGuard<'static, ()>,
}

impl Lab {
    fn new(name: &str) -> Self {
        static TURN: Mutex<()> = Mutex::new(());
        // A test that failed in its turn leaves nothing behind that could harm the next one.
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let machine = Machine::get();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = env::temp_dir().join(format!("easylabs-cli-real-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let lab = Self {
            machine,
            root,
            work: format!(
                "{}/easylabs-test-{name}-{:x}",
                machine.home,
                now.as_micros()
            ),
            _turn: turn,
        };
        lab.ok(&["new", "--folder", "lab", "--template", "tiny-bytes"]);
        lab.write(LONG, 8, DeviceChoice::Cpu);
        lab.write(WIDE, 64, DeviceChoice::Cpu);
        lab.write(CARD, 8, DeviceChoice::Gpu);
        lab.enter("Attic", &machine.host);
        let checked = lab.ok(&["machine-check", "--name", "Attic"]);
        let able = "Attic can compute runs: Linux on x86_64, ";
        assert!(checked.contains(able), "{checked}");
        lab
    }

    /// Writes the recipe of the template as `file`, with many steps of `batch` examples on
    /// `device`.
    fn write(&self, file: &str, batch: u32, device: DeviceChoice) {
        let project = self.root.join("lab");
        let bytes = fs::read(project.join("recipes/default.json")).unwrap();
        let mut recipe = Recipe::from_json(&bytes).unwrap();
        recipe.steps = STEPS;
        recipe.checkpoint_every = CHECKPOINT_EVERY;
        recipe.batch = batch;
        recipe.device = device;
        // The rate of the template is made for a few steps. Over so many, a loss could get out
        // of hand with it.
        let rate = ParamValue::Float(0.002);
        recipe.schedule.params.insert("lr".to_owned(), rate);
        fs::write(project.join(file), recipe.to_json().unwrap()).unwrap();
    }

    /// Enters the machine as `name`, with `host` as its address.
    fn enter(&self, name: &str, host: &str) {
        let Machine {
            port, user, key, ..
        } = self.machine;
        self.ok(&[
            "machine-add",
            "--name",
            name,
            "--host",
            host,
            "--port",
            port,
            "--user",
            user,
            "--key",
            key,
            "--folder",
            &self.work,
        ]);
    }

    /// Calls `easylabs` with `arguments` in the folder of the test.
    fn start(&self, arguments: &[&str]) -> Call {
        let program = Path::new(env!("CARGO_BIN_EXE_easylabs"));
        let worker = program.with_file_name(format!("easylabs-worker{}", env::consts::EXE_SUFFIX));
        assert!(
            worker.is_file(),
            "the worker {} is missing; build it first with `cargo build -p easylabs-worker`",
            worker.display()
        );
        let mut child = Command::new(program)
            .current_dir(&self.root)
            .env("EASYLABS_HOME", self.root.join("home"))
            .env("EASYLABS_WORKER", worker)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Both are read beside the test, so that the program never waits for a reader.
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut errors = child.stderr.take().unwrap();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let errors = thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = errors.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        });
        Call {
            child,
            lines,
            errors: Some(errors),
            said: format!("> easylabs {}\n", arguments.join(" ")),
            deadline: Instant::now() + CALL_LIMIT,
        }
    }

    /// What `easylabs` says to `arguments`. It has to succeed.
    fn ok(&self, arguments: &[&str]) -> String {
        let (succeeded, said) = self.start(arguments).end();
        assert!(succeeded, "{said}");
        said
    }

    /// Expects `easylabs` to refuse `arguments` and to say `why`.
    fn refused(&self, arguments: &[&str], why: &str) {
        let (succeeded, said) = self.start(arguments).end();
        assert!(!succeeded && said.contains(why), "{why}: {said}");
    }

    /// The list of the runs of the project.
    fn runs(&self) -> String {
        self.ok(&["runs", "--project", "lab"])
    }

    /// The names of the folders in the working folder on the machine: one for each run that has
    /// something there.
    fn there(&self) -> String {
        self.machine.ask(&format!("ls -A \"{}\"", self.work))
    }

    /// Waits until `run` has reported its end on the machine, while nobody is connected to it.
    /// Gives that last event.
    fn end_there(&self, run: &str) -> String {
        let events = format!("{}/*/project/runs/{run}/events.jsonl", self.work);
        self.machine.ask(&format!(
            "n=0; until tail -n 1 {events} | grep -q -e finished -e failed -e cancelled; do \
             n=$((n + 1)); test $n -lt 100 || exit 1; sleep 1; done; tail -n 1 {events}"
        ))
    }

    /// The numbers of `run`. Every step has to be there once and in order, and every checkpoint
    /// has to be the file the log names. A run that was continued goes on from a checkpoint: what
    /// it had computed after that one does not count any more.
    fn numbers(&self, run: &str) -> Numbers {
        let folder = self.root.join("lab/runs").join(run);
        let log = EventLog::load(&folder.join("events.jsonl"), 1 << 24).unwrap();
        let mut numbers = Numbers::default();
        for event in &log.events {
            match event {
                Event::Started { step, .. } => {
                    numbers.steps.retain(|(done, _, _)| done <= step);
                    numbers.checkpoints.retain(|(done, _)| done <= step);
                }
                Event::Step {
                    step,
                    loss,
                    learning_rate,
                } => {
                    assert_eq!(*step, numbers.done() + 1, "{run}");
                    let bits = (*step, loss.to_bits(), learning_rate.to_bits());
                    numbers.steps.push(bits);
                }
                Event::Checkpoint { step, file, sha256 } => {
                    let bytes = fs::read(folder.join(file)).unwrap();
                    assert_eq!(fingerprint(&bytes), *sha256, "{run}: {file}");
                    numbers.checkpoints.push((*step, bytes));
                }
                _ => {}
            }
        }
        numbers
    }

    /// The numbers of `run`, which the machine has computed to its end: all of it is here, and
    /// nothing is left there.
    fn over(&self, run: &str) -> Numbers {
        let listed = self.runs();
        let line = listed.lines().find(|line| line.starts_with(run)).unwrap();
        assert!(
            line.contains("  finished  ") && line.ends_with("  computed on Attic"),
            "{line}"
        );
        assert_eq!(self.there(), "", "something of {run} is left there");
        let numbers = self.numbers(run);
        assert_eq!(numbers.done(), STEPS);
        assert_eq!(numbers.checkpoint_steps(), [CHECKPOINT_EVERY, STEPS]);
        numbers
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let removed = self
            .machine
            .shell(&format!("rm -rf -- \"{}\"", self.work))
            .is_ok_and(|answer| answer.status.success());
        if !removed {
            eprintln!("the folder {} on the machine was not removed", self.work);
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The name of the run that a call started, from what it said.
fn run_id(said: &str) -> String {
    let line = said.lines().find(|line| line.starts_with("run ")).unwrap();
    line.split_whitespace().nth(1).unwrap().to_owned()
}

/// A run on the machine that nothing interrupted: what `easylabs` said, and its numbers.
struct Whole {
    said: String,
    numbers: Numbers,
}

/// The run every other one is compared with. It is computed once, in a lab of its own: a test
/// that still has one would wait for itself.
fn whole() -> &'static Whole {
    static WHOLE: OnceLock<Whole> = OnceLock::new();
    WHOLE.get_or_init(|| {
        let lab = Lab::new("whole");
        let said = lab.ok(&on_attic(LONG));
        assert!(said.contains(&finished()), "{said}");
        let numbers = lab.over(&run_id(&said));
        Whole { said, numbers }
    })
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_run_there_has_the_numbers_of_a_run_here_and_leaves_nothing_there() {
    let Whole { said, numbers } = whole();
    for part in [
        "Attic: connecting",
        "Attic: starting the run there",
        "Attic: connected; the run computes there",
        "checkpoint after step 1000",
        "checkpoint after step 2000",
        "Attic: removing the files of the run there",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let lab = Lab::new("here");
    let said = lab.ok(&on_attic(LONG)[..5]);
    assert!(said.contains(&finished()), "{said}");
    let here = lab.numbers(&run_id(&said));
    if lab.machine.is_this_computer() {
        numbers.assert_equals(&here);
    } else {
        numbers.assert_resembles(&here);
    }
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_machine_that_shows_another_key_is_refused() {
    let lab = Lab::new("key");
    let Some(name) = given(WRONG_NAME) else {
        not_checked(&format!(
            "that a machine with another key is refused; {WRONG_NAME} names none"
        ));
        return;
    };
    lab.enter("Cellar", &name);
    lab.refused(&["machine-check", "--name", "Cellar"], "EL-REMOTE-103");
    // A machine whose check failed computes nothing.
    let mut words = on_attic(LONG);
    words[6] = "Cellar";
    lab.refused(&words, "EL-REMOTE-115");
    let listed = lab.runs();
    assert!(listed.contains("the project has no runs yet"), "{listed}");
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_run_that_was_let_go_of_computes_on_and_is_found_again() {
    let lab = Lab::new("let-go");
    let mut call = lab.start(&on_attic(LONG));
    call.wait_for("step ");
    let run = run_id(&call.said);
    // As if its terminal was closed.
    drop(call);
    let here = lab.numbers(&run).done();
    assert!(here < STEPS, "this machine is too fast for {STEPS} steps");
    let listed = lab.runs();
    let goes_on = "  on Attic, where it may still compute";
    assert!(listed.contains(goes_on), "{listed}");
    let end = lab.end_there(&run);
    assert!(end.contains("finished"), "{end}");

    let said = lab.ok(&["reconnect", "--project", "lab", "--run", &run]);
    assert!(said.contains(&finished()), "{said}");
    let numbers = lab.over(&run);
    drop(lab);
    numbers.assert_equals(&whole().numbers);
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_connection_that_breaks_costs_the_run_nothing() {
    let lab = Lab::new("break");
    let mut call = lab.start(&on_attic(LONG));
    call.wait_for("step ");
    call.break_connection();
    let (succeeded, said) = call.end();
    assert!(succeeded, "{said}");
    assert!(said.contains("Attic: the connection broke"), "{said}");
    assert!(said.contains(&finished()), "{said}");
    let numbers = lab.over(&run_id(&said));
    drop(lab);
    numbers.assert_equals(&whole().numbers);
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_run_that_was_given_up_is_left_alone_there_and_continues_here() {
    let lab = Lab::new("give-up");
    let mut call = lab.start(&on_attic(LONG));
    call.wait_for(&format!("checkpoint after step {CHECKPOINT_EVERY}"));
    let run = run_id(&call.said);
    drop(call);

    let words = [
        "give-up",
        "--project",
        "lab",
        "--run",
        &run,
        "--confirm-loss",
    ];
    lab.refused(&words[..5], "Nothing was changed");
    let said = lab.ok(&words);
    let last = format!("the last checkpoint here is from step {CHECKPOINT_EVERY}");
    assert!(said.contains(&last), "{said}");
    // The folder it names is the one there, and the run goes on to its end in it.
    let place = format!(" is {}\n", lab.there());
    assert!(said.contains(&place), "{place}: {said}");
    let end = lab.end_there(&run);
    assert!(end.contains("finished"), "{end}");

    let said = lab.ok(&["resume", "--project", "lab", "--run", &run]);
    let continues = format!("run {run} continues from step {CHECKPOINT_EVERY} on ");
    assert!(said.contains(&continues), "{said}");
    assert!(said.contains(&finished()), "{said}");
    let numbers = lab.numbers(&run);
    assert_eq!(numbers.done(), STEPS);
    let on_one_computer = lab.machine.is_this_computer();
    drop(lab);
    if on_one_computer {
        numbers.assert_equals(&whole().numbers);
    }
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_run_that_is_stopped_there_is_paused_here_and_continues_there() {
    let lab = Lab::new("stop");
    let mut call = lab.start(&on_attic(WIDE));
    call.wait_for("step ");
    let run = run_id(&call.said);
    // What the window sends when somebody pauses the run.
    let answer = lab.machine.ask(&format!(
        "cd \"{}\"/*/ && ./easylabs-worker remote cancel --run-dir \"$PWD/project/runs/{run}\"",
        lab.work
    ));
    assert_eq!(answer, "@easylabs/1 cancel-sent");
    let (succeeded, said) = call.end();
    assert!(succeeded, "{said}");
    let (_, rest) = said.split_once("paused after ").expect(&said);
    let paused_at: u64 = rest.split_whitespace().next().unwrap().parse().unwrap();
    assert_eq!(lab.there(), "", "{said}");

    // Ten steps more there, and the same number of steps in one piece.
    let steps = (paused_at + 10).to_string();
    let end = format!("paused after {steps} steps");
    let stop_after = ["--stop-after", &steps];
    let words = ["resume", "--project", "lab", "--run", &run, "--on", "Attic"];
    let said = lab.ok(&[&words[..], &stop_after[..]].concat());
    let continues = format!("run {run} continues from step {paused_at} on ");
    assert!(said.contains(&continues), "{said}");
    assert!(said.contains(&end), "{said}");
    let said = lab.ok(&[&on_attic(WIDE)[..], &stop_after[..]].concat());
    assert!(said.contains(&end), "{said}");
    assert_eq!(lab.there(), "", "{said}");
    let in_one_piece = lab.numbers(&run_id(&said));
    let mut resumed = lab.numbers(&run);
    // It holds one checkpoint more: the one it went on from.
    let (step, _) = resumed.checkpoints.remove(0);
    assert_eq!(step, paused_at);
    resumed.assert_equals(&in_one_piece);
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_run_that_was_let_go_of_is_paused_there_with_a_command() {
    let lab = Lab::new("pause");
    let mut call = lab.start(&on_attic(WIDE));
    call.wait_for("step ");
    let run = run_id(&call.said);
    // As if its terminal was closed.
    drop(call);
    let said = lab.ok(&["pause", "--project", "lab", "--run", &run]);
    let (_, rest) = said.split_once("paused after ").expect(&said);
    let paused_at: u64 = rest.split_whitespace().next().unwrap().parse().unwrap();
    assert!(paused_at < STEPS, "{said}");
    let again = format!("continue with: easylabs resume --project lab --run {run} --on Attic");
    assert!(said.contains(&again), "{said}");
    assert_eq!(lab.there(), "", "{said}");
    assert_eq!(lab.numbers(&run).done(), paused_at);
    let listed = lab.runs();
    let line = listed.lines().find(|line| line.starts_with(&run)).unwrap();
    assert!(line.contains("  paused  "), "{line}");
}

#[test]
#[ignore = "needs a machine that is reached over SSH; the top of the file says how to name one"]
fn a_run_for_a_graphics_card_never_computes_on_the_processor_instead() {
    let lab = Lab::new("card");
    let words = [&on_attic(CARD)[..], &["--stop-after", "20"][..]].concat();
    let (succeeded, said) = lab.start(&words).end();
    let started = said.lines().find(|line| line.contains(" started on "));
    if succeeded {
        let device = started.unwrap();
        assert!(!device.contains("CPU ("), "{said}");
        assert!(!device.contains("llvmpipe"), "{said}");
        return;
    }
    assert!(said.contains("error EL-API-401"), "{said}");
    assert!(said.contains("vulkaninfo"), "{said}");
    assert_eq!(started, None, "{said}");
    assert_eq!(lab.there(), "", "{said}");
    let listed = lab.runs();
    assert!(listed.contains("the project has no runs yet"), "{listed}");
    not_checked("a run on a graphics card of the machine; EasyLabs found none that it can use");
}
