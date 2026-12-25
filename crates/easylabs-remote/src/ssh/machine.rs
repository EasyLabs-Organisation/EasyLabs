//! What an [`SshRuntime`] asks of the machine itself: a connection check, a measurement,
//! and the removal of a finished run's folder.

use super::{
    SshRuntime,
    diagnose::summary,
    quote::{self, SAMPLE_CGROUP, SAMPLE_GPU, Script},
};
use crate::{
    Cancel, GpuSample, PlainCode, RESOURCES_SCHEMA_VERSION, RemoteError, RemotePath, RemoteText,
    ResourceSample, metrics::known_cards, parse_cgroup_memory_max, parse_meminfo,
};

/// What a successful connection check found out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionReport {
    /// The operating system as `uname -s` names it: `Linux` or `Darwin`.
    pub system: PlainCode,
    /// The processor architecture as `uname -m` names it, for example `x86_64`.
    pub architecture: PlainCode,
    /// The working folder that was proven writable.
    pub work_dir: RemotePath,
    /// The graphics cards `nvidia-smi` lists; empty without a card or a driver.
    pub gpus: Vec<GpuSample>,
    /// Whether `nvidia-smi` exists but listed no card or did not end (a problem of the driver).
    pub silent_driver: bool,
    /// What it said then, as untrusted text of the machine.
    pub gpu_note: Option<RemoteText>,
}

impl SshRuntime {
    /// Checks, step by step: the machine can be reached, the login works, the system is
    /// Unix-like, the working folder can be written, and which graphics cards exist.
    /// Every step has its own error (see [`RemoteError`]).
    pub fn check_connection(&mut self, cancel: &Cancel) -> Result<ConnectionReport, RemoteError> {
        cancel.finish(self.connection_report(cancel))
    }

    pub(super) fn connection_report(
        &mut self,
        cancel: &Cancel,
    ) -> Result<ConnectionReport, RemoteError> {
        let (system, architecture) = self.posix_system(cancel)?;
        let work_dir = self.target.work_dir.clone();
        let line = quote::script(Script::Probe, &[work_dir.as_str()])?;
        let probe = self.short(
            &line,
            self.limits.request_timeout,
            "testing the working folder",
            cancel,
        )?;
        if probe.code != 0 {
            self.remember_client(&probe.said.machine);
            return Err(RemoteError::WorkDirNotWritable);
        }
        let line = quote::script(Script::Cards, &[])?;
        let asked = self.short(
            &line,
            self.limits.request_timeout,
            "asking for graphics cards",
            cancel,
        );
        let (gpus, silent_driver, gpu_note) = match asked {
            Ok(gpu) => {
                let gpus = known_cards(&gpu.stdout);
                // Where there is no such program, there is no driver either.
                let silent = gpus.is_empty() && gpu.code != 127;
                let said = format!("{}\n{}", gpu.stdout, gpu.said.machine);
                (gpus, silent, summary(&said).filter(|_| silent))
            }
            // The machine answered until now, so it is the driver that hangs.
            Err(RemoteError::TimedOut { .. }) => (Vec::new(), true, None),
            Err(error) => return Err(error),
        };
        Ok(ConnectionReport {
            system,
            architecture,
            work_dir,
            gpus,
            silent_driver,
            gpu_note,
        })
    }

    /// One measurement of the machine in the format the worker reports during a run (and
    /// Colab uses): memory in use, the memory limit of the container, the graphics cards.
    /// The processor load needs two readings and stays `None`.
    pub fn sample_resources(&mut self, cancel: &Cancel) -> Result<ResourceSample, RemoteError> {
        cancel.finish(self.measure(&["cards"], cancel))
    }

    /// [`SshRuntime::sample_resources`] without the graphics cards, for which it does not ask the
    /// driver: one that is broken may never answer.
    pub(crate) fn sample_memory(&mut self, cancel: &Cancel) -> Result<ResourceSample, RemoteError> {
        cancel.finish(self.measure(&[], cancel))
    }

    /// Measures with [`Script::Sample`], which is called with `asked`.
    fn measure(&mut self, asked: &[&str], cancel: &Cancel) -> Result<ResourceSample, RemoteError> {
        let line = quote::script(Script::Sample, asked)?;
        let answer = self.short(
            &line,
            self.limits.request_timeout,
            "measuring the machine",
            cancel,
        )?;
        if answer.code != 0 {
            self.remember_client(&answer.said.machine);
            return Err(RemoteError::CommandFailed {
                reason: "the measurement of the machine failed",
                exit_code: Some(answer.code),
            });
        }
        let at_ms = u64::try_from(self.created.elapsed().as_millis()).unwrap_or(u64::MAX);
        sample_of(&answer.stdout, at_ms)
    }

    /// Removes the folder of a run, and everything in it, from the machine. The folder
    /// has to lie below the working folder; the working folder itself is never removed.
    /// Stop the run first: this does not look at what runs.
    pub fn cleanup_run_dir(
        &mut self,
        run_dir: &RemotePath,
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        cancel.finish(self.remove_run_dir(run_dir, cancel))
    }

    fn remove_run_dir(&mut self, run_dir: &RemotePath, cancel: &Cancel) -> Result<(), RemoteError> {
        let inside = run_dir
            .as_str()
            .strip_prefix(self.target.work_dir.as_str())
            .is_some_and(|rest| rest.starts_with('/'));
        if !inside {
            return Err(RemoteError::InvalidRemotePath {
                reason: "only a folder below the working folder is removed",
            });
        }
        self.run_ok(
            "rm",
            &["-rf", "--", run_dir.as_str()],
            "the folder of the run could not be removed",
            cancel,
        )
    }
}

/// The measurement in `text`, which [`Script::Sample`] printed `at_ms` milliseconds after the
/// runtime was made.
pub(super) fn sample_of(text: &str, at_ms: u64) -> Result<ResourceSample, RemoteError> {
    let (meminfo, rest) = text
        .split_once(SAMPLE_CGROUP)
        .ok_or_else(|| RemoteError::protocol("the measurement has no container section"))?;
    let (cgroup, gpus) = rest
        .split_once(SAMPLE_GPU)
        .ok_or_else(|| RemoteError::protocol("the measurement has no graphics section"))?;
    let memory = parse_meminfo(meminfo).ok_or_else(|| {
        RemoteError::protocol("the memory figures of the machine are not in /proc/meminfo form")
    })?;
    // Each version of control groups has a file of its own. Without a limit the first version
    // writes a number that is larger than any memory.
    let limit = cgroup
        .lines()
        .filter_map(parse_cgroup_memory_max)
        .min()
        .filter(|limit| *limit < memory.total_mib);
    let sample = ResourceSample {
        schema_version: RESOURCES_SCHEMA_VERSION,
        at_ms,
        cpu_percent: None,
        ram_used_mib: memory.total_mib.saturating_sub(memory.available_mib),
        ram_total_mib: memory.total_mib,
        ram_limit_mib: limit,
        process_rss_mib: None,
        process_peak_mib: None,
        gpus: known_cards(gpus),
    };
    sample.to_json()?;
    Ok(sample)
}

#[cfg(test)]
mod tests {
    use super::sample_of;

    /// The measurement of a machine with 16,000 MiB that prints `limits` from the files of its
    /// control group and `cards` from the driver.
    fn measured(limits: &str, cards: &str) -> crate::ResourceSample {
        let memory = "MemTotal:       16384000 kB\nMemAvailable:    8192000 kB\n";
        let text = format!("{memory}@@cgroup\n{limits}@@gpu\n{cards}");
        sample_of(&text, 1).expect("a measurement")
    }

    #[test]
    fn a_container_has_the_smallest_limit_below_the_memory_of_the_machine() {
        for (limits, expected) in [
            ("", None),
            ("max\n", None),
            ("4294967296\n", Some(4_096)),
            // How the first version of control groups writes that there is no limit.
            ("9223372036854771712\n", None),
            ("max\n3221225472\n", Some(3_072)),
            ("4294967296\n3221225472\n", Some(3_072)),
        ] {
            let sample = measured(limits, "");
            assert_eq!(sample.ram_limit_mib, expected, "{limits:?}");
            assert_eq!(sample.ram_total_mib, 16_000);
        }
    }

    #[test]
    fn a_line_of_the_driver_that_is_no_card_is_left_out() {
        let sentence = "NVIDIA-SMI has failed because it couldn't communicate with the driver.\n";
        assert!(measured("max\n", sentence).gpus.is_empty());
        let cards = measured("", &format!("0, Card, 1, 2, 3, 4\n{sentence}")).gpus;
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].name, "Card");
    }
}
