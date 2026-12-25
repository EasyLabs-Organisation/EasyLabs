//! `remote follow`: what a run reported from a byte of its event file on, as it comes.
//!
//! The command only reads. It can be ended at any moment, also in the middle of a line, and
//! called again from the last byte that arrived: every line it prints says where the line ends
//! in the file, so nothing is lost and nothing comes twice.

use super::{Frames, file_failure, resources::Probe, state::RunState, usage};
use crate::{codes, failure::failure};
use easylabs_core::{
    Failure,
    protocol::{LineRead, read_line_bounded},
};
use easylabs_ir::{Event, MAX_JSON_BYTES};
use serde_json::json;
use std::{
    fs::File,
    io::{self, BufReader, Seek, SeekFrom},
    path::Path,
    thread,
    time::{Duration, Instant},
};

/// How often the event file is looked at.
const POLL: Duration = Duration::from_millis(100);

/// How often something is printed besides the events.
pub(super) struct Rhythm {
    /// A `beat` after this long without another line.
    pub(super) heartbeat: Duration,
    /// A sample of the machine once per this long.
    pub(super) resources: Duration,
}

/// Prints the run whose event file is `events` from the byte `from` on, until it is over or
/// nobody reads any more.
pub(super) fn follow(
    events: &Path,
    from: u64,
    rhythm: Rhythm,
    frames: &mut Frames<'_>,
) -> Result<(), Failure> {
    let folder = events
        .parent()
        .ok_or_else(|| usage("the event file lies in no folder"))?;
    let state = RunState::of(folder);
    let mut lines = match Lines::open(events, from) {
        // A power cut takes back the steps that were not on the disk yet, also those somebody
        // read already: the file ends before them, or is empty from there on. The run is over
        // then, and nothing comes after them.
        Err(_) if !state.is_alive()? && Lines::open(events, 0)?.complete_bytes()? < from => {
            let _ = frames.send(&format!("end {from} gone"));
            return Ok(());
        }
        lines => lines?,
    };
    let mut probe = Probe::new(rhythm.resources);
    let mut engine_told = false;
    let mut said = Instant::now();
    let mut sampled: Option<Instant> = None;
    loop {
        // Asked before the file is read: what a run writes before it ends is then in the file.
        let alive = state.is_alive()?;
        while let Some(line) = lines.next_line()? {
            // The run notes its engine before its first event.
            if !engine_told && let Some(computing) = state.computing() {
                let engine = json!({
                    "name": computing.engine.name,
                    "version": computing.engine.version,
                });
                if frames.send(&format!("engine {engine}")).is_err() {
                    return Ok(());
                }
                engine_told = true;
            }
            if frames
                .send(&format!("event {} {line}", lines.offset))
                .is_err()
            {
                return Ok(());
            }
            said = Instant::now();
        }
        if !alive {
            let reason = if lines.ended { "final" } else { "gone" };
            let _ = frames.send(&format!("end {} {reason}", lines.offset));
            return Ok(());
        }
        if sampled.is_none_or(|sampled| sampled.elapsed() >= rhythm.resources) {
            sampled = Some(Instant::now());
            let process = state.computing().map(|computing| computing.process);
            if let Some(sample) = probe.sample(process) {
                if frames.send(&format!("resources {sample}")).is_err() {
                    return Ok(());
                }
                said = Instant::now();
            }
        }
        if said.elapsed() >= rhythm.heartbeat {
            if frames
                .send(&format!("beat {} alive", lines.offset))
                .is_err()
            {
                return Ok(());
            }
            said = Instant::now();
        }
        thread::sleep(POLL.min(rhythm.heartbeat));
    }
}

/// The complete lines of the event file, one after the other.
struct Lines {
    file: BufReader<File>,
    /// The byte after the last line read.
    offset: u64,
    /// Whether that line is a final event.
    ended: bool,
}

impl Lines {
    /// Opens the event file `path` at the byte `from`, which has to be the start of a line.
    fn open(path: &Path, from: u64) -> Result<Self, Failure> {
        let refused = |what: &str| failure(codes::REMOTE_EVENTS, what);
        let file = File::open(path)
            .map_err(|_| refused("the event file of the run is missing or cannot be read"))?;
        let mut lines = Self {
            file: BufReader::new(file),
            offset: 0,
            ended: false,
        };
        // The lines before are read as well: the last of them says whether the run is over.
        while lines.offset < from {
            if lines.next_line()?.is_none() {
                return Err(refused(
                    "the event file is shorter than what was read of it before",
                ));
            }
        }
        if lines.offset != from {
            return Err(refused("no line of the event file begins at that byte"));
        }
        Ok(lines)
    }

    /// How many bytes the complete lines of the file have together.
    fn complete_bytes(mut self) -> Result<u64, Failure> {
        while self.next_line()?.is_some() {}
        Ok(self.offset)
    }

    /// The next complete line without its line break; none if the file holds no more now. The
    /// rest of a line that is still being written stays for the next call.
    fn next_line(&mut self) -> Result<Option<String>, Failure> {
        let unreadable = |error: io::Error| file_failure("reading the event file", &error);
        let read = read_line_bounded(&mut self.file, MAX_JSON_BYTES).map_err(unreadable)?;
        let line = match read {
            LineRead::Line(line) => line,
            LineRead::End { partial } => {
                if partial {
                    self.file
                        .seek(SeekFrom::Start(self.offset))
                        .map_err(unreadable)?;
                }
                return Ok(None);
            }
            LineRead::TooLong => {
                return Err(failure(
                    codes::REMOTE_EVENTS,
                    format!("a line of the event file is longer than {MAX_JSON_BYTES} bytes"),
                ));
            }
        };
        let length = u64::try_from(line.len()).unwrap_or(u64::MAX);
        let line = String::from_utf8(line).map_err(|_| {
            failure(
                codes::REMOTE_EVENTS,
                "a line of the event file is not UTF-8",
            )
        })?;
        self.offset = self.offset.saturating_add(length).saturating_add(1);
        self.ended = Event::from_line(&line).is_ok_and(|event| event.is_final());
        Ok(Some(line))
    }
}

#[cfg(test)]
mod tests {
    use super::Lines;
    use crate::codes;
    use std::{
        fs::{self, OpenOptions},
        io::Write,
        path::PathBuf,
    };

    /// A file of its own for one test, removed with its folder.
    struct EventFile {
        folder: PathBuf,
        path: PathBuf,
    }

    impl EventFile {
        fn new(name: &str, content: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "easylabs-worker-follow-{name}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join("events.jsonl");
            fs::write(&path, content).unwrap();
            Self { folder, path }
        }

        fn append(&self, text: &str) {
            let mut file = OpenOptions::new().append(true).open(&self.path).unwrap();
            file.write_all(text.as_bytes()).unwrap();
        }
    }

    impl Drop for EventFile {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    #[test]
    fn a_line_comes_once_it_is_complete_and_only_once() {
        let file = EventFile::new("partial", "first\nsec");
        let mut lines = Lines::open(&file.path, 0).unwrap();
        assert_eq!(lines.next_line().unwrap().as_deref(), Some("first"));
        assert_eq!(lines.offset, 6);
        assert_eq!(lines.next_line().unwrap(), None);
        file.append("ond");
        assert_eq!(lines.next_line().unwrap(), None);
        assert_eq!(lines.offset, 6);
        file.append("\n{\"event\":\"cancelled\",\"step\":3}\n");
        assert_eq!(lines.next_line().unwrap().as_deref(), Some("second"));
        assert!(!lines.ended);
        assert_eq!(
            lines.next_line().unwrap().as_deref(),
            Some("{\"event\":\"cancelled\",\"step\":3}")
        );
        assert!(lines.ended);
        assert_eq!(lines.next_line().unwrap(), None);
        assert!(lines.ended, "a look that finds nothing new changes nothing");
    }

    #[test]
    fn a_follow_goes_on_only_where_a_line_begins() {
        let file = EventFile::new("offsets", "first\nsecond\n");
        let mut lines = Lines::open(&file.path, 6).unwrap();
        assert_eq!(lines.next_line().unwrap().as_deref(), Some("second"));
        assert_eq!(lines.offset, 13);
        assert!(Lines::open(&file.path, 13).is_ok());
        for from in [3, 14, u64::MAX] {
            let error = Lines::open(&file.path, from).err().unwrap();
            assert_eq!(error.code, codes::REMOTE_EVENTS, "{from}: {error}");
        }
        assert!(Lines::open(&file.folder.join("missing"), 0).is_err());
    }
}
