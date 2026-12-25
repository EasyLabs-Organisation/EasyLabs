//! What a machine has and what the run uses of it, as one line of JSON per sample: the format
//! of a `resources` line. Measured on Linux only; elsewhere there are no samples.

use std::time::Duration;

/// Measures the machine.
pub(super) struct Probe {
    #[cfg(target_os = "linux")]
    linux: linux::Linux,
}

impl Probe {
    /// A probe that is asked about once per `every`.
    pub(super) fn new(every: Duration) -> Self {
        #[cfg(not(target_os = "linux"))]
        let _ = every;
        Self {
            #[cfg(target_os = "linux")]
            linux: linux::Linux::new(every),
        }
    }

    /// A sample as JSON, with the figures of `process`, which computes; none where nothing can
    /// be measured.
    pub(super) fn sample(&mut self, process: Option<u32>) -> Option<String> {
        #[cfg(target_os = "linux")]
        {
            self.linux.sample(process)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = process;
            None
        }
    }
}

/// Reading what the system says as text, apart from asking it.
#[cfg(any(target_os = "linux", test))]
mod texts {
    use easylabs_core::clean_text;
    use serde_json::{Value, json};

    /// The longest name of a graphics card that is passed on, in bytes.
    const MAX_NAME_BYTES: usize = 100;

    /// The field `name` of a text like `/proc/meminfo`, which counts in KiB, in MiB.
    pub(super) fn mib_of(text: &str, name: &str) -> Option<u64> {
        let rest = text
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
        let kib: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
        Some(kib / 1024)
    }

    /// The time all cores together worked and the time that passed for them, since the start
    /// of the machine, from the first line of `/proc/stat`.
    pub(super) fn busy_and_total(text: &str) -> Option<(u64, u64)> {
        let times = text.lines().next()?.strip_prefix("cpu ")?;
        // What a guest system used is part of the first two numbers already.
        let times: Vec<u64> = times
            .split_whitespace()
            .take(8)
            .map(|number| number.parse().ok())
            .collect::<Option<_>>()?;
        let total: u64 = times.iter().sum();
        let idle: u64 = times.iter().skip(3).take(2).sum();
        Some((total - idle, total))
    }

    /// The load between two readings of [`busy_and_total`], in percent.
    pub(super) fn load(before: (u64, u64), now: (u64, u64)) -> Option<u64> {
        let total = now.1.checked_sub(before.1).filter(|total| *total > 0)?;
        let busy = now.0.checked_sub(before.0)?;
        Some((busy.saturating_mul(100) / total).min(100))
    }

    /// The memory limit of a container in MiB, from a file of its control group; none if it is
    /// not below `total_mib`, the memory of the machine.
    pub(super) fn container_limit(text: &str, total_mib: u64) -> Option<u64> {
        let bytes: u64 = text.trim().parse().ok()?;
        Some(bytes / (1024 * 1024)).filter(|limit| *limit < total_mib)
    }

    /// The memory a container uses in MiB, from the files `usage` and `stat` of its control
    /// group. The files the system keeps in memory as long as there is room do not count.
    pub(super) fn container_use(usage: &str, stat: &str) -> Option<u64> {
        let bytes: u64 = usage.trim().parse().ok()?;
        let field = |name: &str| -> Option<u64> {
            stat.lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))?
                .trim()
                .parse()
                .ok()
        };
        // The first version of control groups counts the groups below apart.
        let kept = field("total_inactive_file").or_else(|| field("inactive_file"));
        Some(bytes.saturating_sub(kept.unwrap_or(0)) / (1024 * 1024))
    }

    /// The memory in use in MiB: `machine_mib` of the whole machine, or `container_mib` where
    /// this is a container that may use `limit_mib`. The machine under a container can use much
    /// more than the container may, and that is no use of this run.
    pub(super) fn memory_in_use(
        machine_mib: u64,
        limit_mib: Option<u64>,
        container_mib: Option<u64>,
    ) -> u64 {
        limit_mib.map_or(machine_mib, |limit| {
            container_mib.unwrap_or(machine_mib).min(limit)
        })
    }

    /// The graphics cards `nvidia-smi` lists, one per line: number, name, memory in use, all
    /// memory, load, temperature. A line that is not understood is left out.
    pub(super) fn cards(text: &str) -> Vec<Value> {
        text.lines().filter_map(card).collect()
    }

    fn card(line: &str) -> Option<Value> {
        let fields: Vec<&str> = line.split(',').map(str::trim).collect();
        let [index, name, used, total, load, temperature] = fields[..] else {
            return None;
        };
        let used: u64 = used.parse().ok()?;
        let total: u64 = total.parse().ok()?;
        Some(json!({
            "index": index.parse::<u32>().ok()?,
            "name": clean_text(name, false, MAX_NAME_BYTES),
            "mem_used_mib": used.min(total),
            "mem_total_mib": total,
            // Not every card says these two.
            "util_percent": load.parse::<u64>().ok().map(|load| load.min(100)),
            "temperature_c": temperature.parse::<i32>().ok(),
        }))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::texts;
    use serde_json::{Value, json};
    use std::{
        fs,
        process::{Command, Stdio},
        sync::{Arc, Mutex, PoisonError},
        thread,
        time::{Duration, Instant},
    };

    /// Where the memory limit of a container, what it uses and what for are found, in the two
    /// versions of control groups.
    const CONTAINER_MEMORY: [[&str; 3]; 2] = [
        [
            "/sys/fs/cgroup/memory.max",
            "/sys/fs/cgroup/memory.current",
            "/sys/fs/cgroup/memory.stat",
        ],
        [
            "/sys/fs/cgroup/memory/memory.limit_in_bytes",
            "/sys/fs/cgroup/memory/memory.usage_in_bytes",
            "/sys/fs/cgroup/memory/memory.stat",
        ],
    ];

    pub(super) struct Linux {
        started: Instant,
        /// The last reading of the time the cores worked.
        times: Option<(u64, u64)>,
        cards: Arc<Mutex<Vec<Value>>>,
    }

    impl Linux {
        pub(super) fn new(every: Duration) -> Self {
            let cards = Arc::new(Mutex::new(Vec::new()));
            let found = Arc::clone(&cards);
            // The program of the driver can take long or hang: it is asked on a thread of its
            // own, which nobody waits for and which ends with the process. Without the thread
            // or the program there are no cards.
            let _ = thread::Builder::new()
                .name("graphics-cards".to_owned())
                .spawn(move || {
                    while let Some(text) = ask_driver() {
                        *found.lock().unwrap_or_else(PoisonError::into_inner) = texts::cards(&text);
                        thread::sleep(every);
                    }
                });
            Self {
                started: Instant::now(),
                times: None,
                cards,
            }
        }

        pub(super) fn sample(&mut self, process: Option<u32>) -> Option<String> {
            let memory = fs::read_to_string("/proc/meminfo").ok()?;
            let total = texts::mib_of(&memory, "MemTotal")?;
            let available = texts::mib_of(&memory, "MemAvailable")?;
            let now = fs::read_to_string("/proc/stat")
                .ok()
                .and_then(|text| texts::busy_and_total(&text));
            let load = self
                .times
                .zip(now)
                .and_then(|(before, now)| texts::load(before, now));
            self.times = now;
            let status = process
                .and_then(|process| fs::read_to_string(format!("/proc/{process}/status")).ok())
                .unwrap_or_default();
            let container = CONTAINER_MEMORY.iter().find_map(|[limit, usage, stat]| {
                let limit = texts::container_limit(&fs::read_to_string(limit).ok()?, total)?;
                let used = fs::read_to_string(usage).ok().and_then(|usage| {
                    let stat = fs::read_to_string(stat).unwrap_or_default();
                    texts::container_use(&usage, &stat)
                });
                Some((limit, used))
            });
            let limit = container.map(|(limit, _)| limit);
            let used = container.and_then(|(_, used)| used);
            let cards = self
                .cards
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let sample = json!({
                "schema_version": 1,
                "at_ms": u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "cpu_percent": load,
                "ram_used_mib": texts::memory_in_use(
                    total.saturating_sub(available),
                    limit,
                    used,
                ),
                "ram_total_mib": total,
                "ram_limit_mib": limit,
                "process_rss_mib": texts::mib_of(&status, "VmRSS"),
                "process_peak_mib": texts::mib_of(&status, "VmHWM"),
                "gpus": cards,
            });
            Some(sample.to_string())
        }
    }

    /// What the program of the driver says about the cards; none without it.
    fn ask_driver() -> Option<String> {
        let output = Command::new("nvidia-smi")
            .arg("--query-gpu=index,name,memory.used,memory.total,utilization.gpu,temperature.gpu")
            .arg("--format=csv,noheader,nounits")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::texts::{
        busy_and_total, cards, container_limit, container_use, load, memory_in_use, mib_of,
    };

    #[test]
    fn memory_is_read_in_mebibytes() {
        let text = "MemTotal:       16303456 kB\nMemFree:  1 kB\nMemAvailable:    8388608 kB\n";
        assert_eq!(mib_of(text, "MemTotal"), Some(15_921));
        assert_eq!(mib_of(text, "MemAvailable"), Some(8_192));
        assert_eq!(mib_of(text, "Mem"), None);
        assert_eq!(mib_of("VmRSS:\t 2048 kB", "VmRSS"), Some(2));
    }

    #[test]
    fn the_load_is_what_the_cores_worked_between_two_readings() {
        let before = busy_and_total("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 1 1 1\n").unwrap();
        assert_eq!(before, (150, 1_000));
        let now = busy_and_total("cpu  160 0 65 875 50 0 0 0 9 9\n").unwrap();
        assert_eq!(now, (225, 1_150));
        assert_eq!(load(before, now), Some(50));
        assert_eq!(load(now, now), None);
        assert_eq!(load(now, before), None);
        assert_eq!(busy_and_total("intr 1 2 3\n"), None);
    }

    #[test]
    fn a_container_has_a_limit_only_below_the_memory_of_the_machine() {
        assert_eq!(container_limit("4294967296\n", 16_000), Some(4_096));
        assert_eq!(container_limit("max\n", 16_000), None);
        assert_eq!(container_limit("9223372036854771712\n", 16_000), None);
    }

    #[test]
    fn a_container_never_shows_the_memory_that_others_use_on_its_machine() {
        // 5,120 MiB, of which 1,024 are files the system can drop at any time.
        let usage = "5368709120\n";
        let stat = "anon 4294967296\ninactive_file 1073741824\n";
        assert_eq!(container_use(usage, stat), Some(4_096));
        let older = "inactive_file 1\ntotal_inactive_file 1073741824\n";
        assert_eq!(container_use(usage, older), Some(4_096));
        assert_eq!(container_use(usage, ""), Some(5_120));
        assert_eq!(container_use("", stat), None);

        // The machine uses 200,000 MiB, and the container may use 8,192.
        assert_eq!(memory_in_use(200_000, Some(8_192), Some(4_096)), 4_096);
        assert_eq!(memory_in_use(200_000, Some(8_192), None), 8_192);
        assert_eq!(memory_in_use(200_000, None, None), 200_000);
    }

    #[test]
    fn cards_are_read_line_by_line_and_a_strange_line_is_left_out() {
        let text = "0, Tesla T4, 3000, 15360, 88, 61\nno card here\n1, Other, 1, 2, [N/A], [N/A]\n";
        let found = cards(text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0]["name"], "Tesla T4");
        assert_eq!(found[0]["util_percent"], 88);
        assert_eq!(found[1]["index"], 1);
        assert!(found[1]["util_percent"].is_null());
        assert!(found[1]["temperature_c"].is_null());
    }
}
