//! The graphics adapters of one interface, looked for in a process of its own.
//!
//! Looking for graphics adapters loads the drivers of the computer, and a driver that
//! crashes ends the process it was loaded into; nothing in that process can prevent it. So
//! a program that must not end with a driver starts itself once more as a helper, which
//! looks with [`GraphicsProbe`] and writes what it found to its standard output
//! ([`answer_as_helper`]). A helper that crashes, hangs or writes something else is a probe
//! that failed; the other probes go on.
//!
//! The helper runs as every helper of this crate does (see the module `command`): it is
//! stopped at its deadline, what is read from it is bounded, and it ends with this program.

use super::{GraphicsProbe, command};
use crate::model::{Backend, ProbeKind};
use crate::{AdapterSighting, Findings, Probe, ProbeError};
use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// The first argument of a start as a helper. The second is the [`name`] of the interface.
const HELPER: &str = "--look-at-graphics";
/// What the line with the answer of a helper begins with. A driver may write lines of its
/// own to the same output.
const ANSWER: &str = "easylabs-graphics: ";
/// Whether this program answers when it is started as a helper ([`answer_as_helper`]).
static ANSWERS: AtomicBool = AtomicBool::new(false);

/// What a helper writes: the adapters it found, or why it could not look.
type Answer = Result<Vec<AdapterSighting>, ProbeError>;

/// Lists the graphics adapters reachable through one interface, as a helper finds them.
pub(super) struct IsolatedGraphicsProbe {
    pub(super) backend: Backend,
    /// The helper and its arguments, if it is not this program.
    pub(super) helper: Option<(PathBuf, Vec<String>)>,
}

impl Probe for IsolatedGraphicsProbe {
    fn kind(&self) -> ProbeKind {
        ProbeKind::Graphics {
            backend: self.backend,
        }
    }

    fn run(&self, deadline: Instant) -> Result<Findings, ProbeError> {
        let (program, arguments) = match &self.helper {
            Some(helper) => helper.clone(),
            None => (this_program()?, vec![HELPER.to_owned(), name(self.backend)]),
        };
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        // The whole environment: the drivers and their loaders find their files through it.
        let variables: Vec<(String, OsString)> = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value)))
            .collect();
        let environment: Vec<(&str, OsString)> = variables
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        read(&command::run(&program, &arguments, &environment, deadline)?)
    }
}

/// This program, if it answers as a helper. Another one would do what it always does when
/// it is started again, such as open a second window.
fn this_program() -> Result<PathBuf, ProbeError> {
    let refused = |detail: String| ProbeError::Start {
        program: "EasyLabs".to_owned(),
        detail,
    };
    if !ANSWERS.load(Ordering::SeqCst) {
        return Err(refused("it does not answer as a helper".to_owned()));
    }
    std::env::current_exe().map_err(|error| refused(error.to_string()))
}

/// How a helper is told the interface `backend`; the same program says and reads it.
fn name(backend: Backend) -> String {
    format!("{backend:?}")
}

/// What a helper found, from its whole `output`.
fn read(output: &str) -> Result<Findings, ProbeError> {
    let refused = |detail: String| ProbeError::Answer { detail };
    let answer = output
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(ANSWER))
        .ok_or_else(|| refused("the helper did not say what it found".to_owned()))?;
    let answer: Answer =
        serde_json::from_str(answer).map_err(|error| refused(error.to_string()))?;
    Ok(Findings {
        adapters: answer?,
        ..Findings::default()
    })
}

/// The first thing `main` does in a program that uses [`super::isolated_probes`].
///
/// Where this process was started as the helper of such a probe, it looks for graphics
/// adapters, writes what it found and gives the code to end with at once. In every other
/// start it does nothing and gives `None`.
#[must_use = "a process that was started as a helper has to end with this code"]
pub fn answer_as_helper() -> Option<ExitCode> {
    ANSWERS.store(true, Ordering::SeqCst);
    let interface = asked(std::env::args_os().skip(1))?;
    end_with_the_caller();
    Some(match say(&look(&interface)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    })
}

/// The interface that a start with `arguments` asks a helper for; `None` if it is not the
/// start of a helper.
fn asked(mut arguments: impl Iterator<Item = OsString>) -> Option<OsString> {
    (arguments.next()? == HELPER).then(|| arguments.next().unwrap_or_default())
}

/// What this process finds through the interface with the name `interface`.
fn look(interface: &OsStr) -> Answer {
    let probe = GraphicsProbe::for_this_build()
        .into_iter()
        .find(|probe| interface == name(probe.backend).as_str())
        .ok_or(ProbeError::Unsupported)?;
    probe.run(Instant::now()).map(|found| found.adapters)
}

/// Writes `found` to the standard output, on a line of its own whatever a driver wrote.
fn say(found: &Answer) -> std::io::Result<()> {
    let mut output = std::io::stdout().lock();
    writeln!(output, "\n{ANSWER}{}", serde_json::to_string(found)?)?;
    output.flush()
}

/// The job of a helper ends it with the program that started it.
///
/// Its input must not be used for that here: a read that waits holds up everybody who asks
/// what kind of input the process has, and the libraries of drivers ask when they load.
#[cfg(windows)]
fn end_with_the_caller() {}

/// Ends this helper with the program that started it: that program alone holds the other
/// end of its input, and never writes to it.
#[cfg(not(windows))]
fn end_with_the_caller() {
    // Without the thread, the program that started the helper still stops it at the deadline.
    let _ = std::thread::Builder::new()
        .name("easylabs-helper-input".to_owned())
        .spawn(|| {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            // An orderly end would wait for a driver that hangs.
            std::process::abort()
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Capabilities, GraphicsKind, Memory, SystemMemory};
    use crate::probes::{ProcessorProbe, default_probes, isolated_probes};
    use crate::{DetectOptions, ProbeOutcome, detect, detect_until};
    use std::fs::{File, TryLockError};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    /// A time limit no test reaches: it only guards against waiting forever.
    const PATIENCE: Duration = Duration::from_secs(600);

    /// How long a helper that hangs runs unless it is stopped.
    const HANGS_FOR: Duration = Duration::from_secs(120);

    /// How long a test waits for a helper to be gone after it should have been stopped. It
    /// is far below [`HANGS_FOR`]: a helper that is gone within it was stopped and did not
    /// just run out, however slow the machine is.
    const GONE_WAIT: Duration = Duration::from_secs(60);

    /// Stands before the part the second process plays, among its arguments. The test
    /// program takes these for further names of tests, and finds none.
    const PART: &str = "the-part-it-plays";

    /// Not a check: what the second process of the tests below does. It is ignored, so that
    /// an ordinary run lists it as ignored instead of counting it as passed.
    #[test]
    #[ignore = "the second process of the tests below; started by them, checks nothing alone"]
    fn the_second_process() {
        let words: Vec<String> = std::env::args()
            .skip_while(|word| word != PART)
            .skip(1)
            .collect();
        let part: Vec<&str> = words.iter().map(String::as_str).collect();
        match part.as_slice() {
            ["crash"] => std::process::abort(),
            ["nonsense"] => println!("\n{ANSWER}{{\"Ok\":[{{\"backend\":\"vul"),
            ["look", interface] => say(&look(OsStr::new(interface))).unwrap(),
            ["hang", file] => {
                end_with_the_caller();
                let held = File::create(file).unwrap();
                held.lock().unwrap();
                std::thread::sleep(HANGS_FOR);
            }
            // A program that ends while it still looks at the computer, as the window does
            // when it is closed then: it waits for nothing.
            ["window", file] => {
                let helper = played(&["hang", *file]);
                std::thread::spawn(move || {
                    detect(
                        vec![Box::new(helper)],
                        &DetectOptions {
                            probe_timeout: PATIENCE,
                        },
                    )
                });
                let until = Instant::now() + GONE_WAIT;
                while !is_held(file) {
                    assert!(Instant::now() < until, "the helper did not start");
                    std::thread::sleep(Duration::from_millis(20));
                }
                std::process::exit(0);
            }
            _ => {}
        }
    }

    /// The arguments with which this test program plays `part`.
    fn playing(part: &[&str]) -> Vec<String> {
        let start = [
            "--exact",
            "probes::isolated::tests::the_second_process",
            "--ignored",
            "--nocapture",
            PART,
        ];
        start
            .iter()
            .chain(part)
            .map(|word| (*word).to_owned())
            .collect()
    }

    /// A probe for Vulkan whose helper is this test program, playing `part`.
    fn played(part: &[&str]) -> IsolatedGraphicsProbe {
        IsolatedGraphicsProbe {
            backend: Backend::Vulkan,
            helper: Some((std::env::current_exe().unwrap(), playing(part))),
        }
    }

    /// Whether a helper that hangs holds `file` now.
    fn is_held(file: &str) -> bool {
        File::open(file).is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
    }

    /// The file a helper that hangs holds as long as it runs, in a folder of its own.
    struct HeldFile {
        folder: PathBuf,
    }

    impl HeldFile {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "easylabs-devices-helper-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self { folder }
        }

        /// The file, as an argument of the helper.
        fn file(&self) -> String {
            self.folder.join("held").display().to_string()
        }

        /// Whether the helper is gone within [`GONE_WAIT`].
        fn is_released(&self) -> bool {
            let until = Instant::now() + GONE_WAIT;
            while is_held(&self.file()) {
                if Instant::now() >= until {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            true
        }
    }

    impl Drop for HeldFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    const MEMORY: Memory = Memory::ReportedBySystem { bytes: 16 << 30 };

    /// Knows the size of the main memory, as the probe does that asks the system.
    struct KnowsTheMemory;

    impl Probe for KnowsTheMemory {
        fn kind(&self) -> ProbeKind {
            ProbeKind::System
        }
        fn run(&self, _deadline: Instant) -> Result<Findings, ProbeError> {
            Ok(Findings {
                memory: Some(SystemMemory {
                    total: MEMORY,
                    available: Memory::Unknown,
                }),
                ..Findings::default()
            })
        }
    }

    /// The code `probe` fails with in a detection of at most `limit`, which finds all the
    /// same what is known without a driver.
    #[track_caller]
    fn failure_of(probe: IsolatedGraphicsProbe, limit: Duration) -> &'static str {
        let inventory = detect(
            // The memory of the test comes first: the first size that is told stays, and the
            // processor tells the size of this computer on Windows.
            vec![
                Box::new(KnowsTheMemory),
                Box::new(ProcessorProbe),
                Box::new(probe),
            ],
            &DetectOptions {
                probe_timeout: limit,
            },
        );
        assert!(inventory.cpu.available_threads.is_some(), "{inventory:?}");
        assert_eq!(inventory.memory.total, MEMORY);
        assert!(inventory.graphics.is_empty(), "{inventory:?}");
        match &inventory.probes[2].outcome {
            ProbeOutcome::Failed { error } => error.code(),
            other => panic!("the probe did not fail: {other:?}"),
        }
    }

    #[test]
    fn a_helper_that_crashes_is_a_failed_probe_and_the_rest_is_known() {
        assert_eq!(failure_of(played(&["crash"]), PATIENCE), "EL-DEVICES-104");
    }

    #[test]
    fn a_helper_that_hangs_is_stopped_at_the_limit_and_the_rest_is_known() {
        let held = HeldFile::new("hang");
        let probe = played(&["hang", &held.file()]);
        // Long enough for the other probes to get a thread on a busy computer.
        assert_eq!(failure_of(probe, Duration::from_secs(5)), "EL-DEVICES-108");
        assert!(held.is_released(), "the helper still runs");
    }

    #[test]
    fn a_helper_that_talks_nonsense_is_a_failed_probe_and_the_rest_is_known() {
        let nonsense = played(&["nonsense"]);
        assert_eq!(failure_of(nonsense, PATIENCE), "EL-DEVICES-105");
        // The test program with nothing to play ends well and writes only what it always does.
        assert_eq!(failure_of(played(&[]), PATIENCE), "EL-DEVICES-105");
    }

    #[test]
    fn a_missing_helper_is_a_failed_probe_and_the_rest_is_known() {
        let missing = IsolatedGraphicsProbe {
            backend: Backend::Vulkan,
            helper: Some((PathBuf::from("no-such-program-for-easylabs"), Vec::new())),
        };
        assert_eq!(failure_of(missing, PATIENCE), "EL-DEVICES-103");
    }

    /// This test program never calls [`answer_as_helper`]. Started again it would run tests.
    #[test]
    fn a_program_that_does_not_answer_as_a_helper_is_not_started_again() {
        let unprepared = IsolatedGraphicsProbe {
            backend: Backend::Vulkan,
            helper: None,
        };
        assert_eq!(failure_of(unprepared, PATIENCE), "EL-DEVICES-103");
    }

    #[test]
    fn a_detection_that_is_given_up_stops_its_helper_and_says_nothing() {
        let held = HeldFile::new("given-up");
        let found = detect_until(
            vec![
                Box::new(ProcessorProbe),
                Box::new(played(&["hang", &held.file()])),
            ],
            &DetectOptions {
                probe_timeout: PATIENCE,
            },
            // Given up as soon as the helper runs.
            &|| is_held(&held.file()),
        );
        assert_eq!(found, None);
        assert!(held.is_released(), "the helper still runs");
    }

    #[test]
    fn no_helper_is_left_when_the_program_that_started_it_ends() {
        let held = HeldFile::new("window");
        let ended = Command::new(std::env::current_exe().unwrap())
            .args(playing(&["window", &held.file()]))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(ended.success(), "no helper ran in it: {ended}");
        assert!(held.is_released(), "the helper still runs");
    }

    /// An adapter with texts that need care on their way through JSON and lines.
    fn adapter() -> AdapterSighting {
        AdapterSighting {
            backend: Backend::Dx12,
            name: "Grafik „Ä“ \"one\"\r\n\\two".to_owned(),
            vendor_id: 0x10DE,
            device_id: u32::MAX,
            kind: GraphicsKind::Discrete,
            pci_bus_id: Some("0000:01:00.0".to_owned()),
            driver: String::new(),
            driver_info: "1.0".to_owned(),
            capabilities: Capabilities {
                compute_shaders: true,
                max_buffer_size: u64::MAX,
                ..Capabilities::default()
            },
            memory: Memory::Unknown,
        }
    }

    #[test]
    fn what_a_helper_found_is_read_whatever_a_driver_writes_around_it() {
        for found in [
            Ok(vec![adapter(), adapter()]),
            Ok(Vec::new()),
            Err(ProbeError::Unsupported),
            Err(ProbeError::Driver {
                detail: "no".to_owned(),
            }),
        ] {
            let said = serde_json::to_string(&found).unwrap();
            let output = format!("a driver talks\r\n\n{ANSWER}{said}\r\nand goes on");
            let heard = read(&output).map(|findings| findings.adapters);
            assert_eq!(heard, found);
        }
    }

    #[test]
    fn an_output_without_a_whole_answer_is_refused() {
        let part = format!("{ANSWER}{{\"Ok\":[{{\"backend\":\"dx12\"}}]}}");
        for output in ["", "running 1 test\n", ANSWER, &part[..]] {
            let error = read(output).unwrap_err();
            assert_eq!(error.code(), "EL-DEVICES-105", "{output}");
        }
    }

    #[test]
    fn only_the_start_of_a_helper_is_taken_for_one() {
        let ordinary: [&[&str]; 3] = [&[], &["C:\\Projects\\Stories"], &["Vulkan", HELPER]];
        for arguments in ordinary {
            let interface = asked(arguments.iter().map(OsString::from));
            assert_eq!(interface, None, "{arguments:?}");
        }
        let interface = asked([HELPER, "Vulkan"].iter().map(OsString::from));
        assert_eq!(interface, Some(OsString::from("Vulkan")));
        // A name no interface has: no driver is loaded.
        assert_eq!(look(OsStr::new("none")), Err(ProbeError::Unsupported));
    }

    #[test]
    fn the_isolated_probes_look_at_the_same_parts_as_the_others() {
        let kinds = |probes: Vec<Box<dyn Probe>>| -> Vec<ProbeKind> {
            probes.iter().map(|probe| probe.kind()).collect()
        };
        assert_eq!(kinds(isolated_probes()), kinds(default_probes()));
    }

    /// The real drivers of the machine the tests run on. Whatever they list here, they list
    /// in a helper too: neither its bounds nor its place take anything away from them.
    #[test]
    fn a_helper_finds_the_adapters_that_this_process_finds() {
        for here in GraphicsProbe::for_this_build() {
            let there = IsolatedGraphicsProbe {
                backend: here.backend,
                ..played(&["look", &name(here.backend)])
            };
            let deadline = Instant::now() + PATIENCE;
            let found = here.run(deadline);
            assert_eq!(there.run(deadline), found, "{:?}", here.backend);
        }
    }
}
