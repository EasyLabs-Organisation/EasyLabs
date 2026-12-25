//! What a run on a machine reports, on its way to the core.

use crate::{
    Cancel, GpuSample, RemoteError, RemoteLimits, ResourceSample, RunObserver, RunPhase, RunPlan,
    Transfer,
    local_events::{LocalEvents, event_of_line},
};
use easylabs_core::{AwayLink, MachineNews, MachineUse, Wish};
use easylabs_ir::{EngineInfo, Event, WriteOptions, read_bounded, write_atomic};
use serde::Deserialize;
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

/// The most bytes of the note about the engine.
const MAX_ENGINE_BYTES: u64 = 64 * 1024;

/// The signal for the wishes of `link`: a stop cancels, letting go leaves.
pub(super) fn signal_of(link: &AwayLink) -> Cancel {
    let cancel = Cancel::new();
    let signal = cancel.clone();
    link.when_wished(move |wish| match wish {
        Wish::GoOn => {}
        Wish::Stop => signal.cancel(),
        Wish::Leave => signal.leave(),
    });
    cancel
}

/// The size of a local file; 0 if it cannot be read, which its upload then says.
fn size_of(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |meta| meta.len())
}

/// Passes on to the core what a run reports.
pub(super) struct Reporter<'a> {
    link: &'a AwayLink,
    /// The wishes of the user. A run the core does not listen to any more is let go of with it.
    cancel: &'a Cancel,
    /// The sizes of the files that are sent: the worker, then the files of the plan.
    sizes: Vec<u64>,
    /// The bytes of the files sent before the one that is being sent.
    before: u64,
    fetching: bool,
    stopping: bool,
    /// The note about the engine beside the local copy of the events.
    engine_file: PathBuf,
    engine: Option<EngineInfo>,
}

impl<'a> Reporter<'a> {
    pub(super) fn new(link: &'a AwayLink, cancel: &'a Cancel, plan: &RunPlan) -> Self {
        Self {
            link,
            cancel,
            sizes: std::iter::once(&plan.worker)
                .chain(&plan.files)
                .map(|upload| size_of(&upload.local))
                .collect(),
            before: 0,
            fetching: false,
            stopping: false,
            engine_file: plan.local_events.with_extension("engine.json"),
            engine: None,
        }
    }

    /// Passes on whether the core still listens. A job that has ended says itself whether the run
    /// has to stop; without that, nothing speaks against the run, so it goes on there.
    fn heard(&self, listens: bool) {
        if !listens && !self.cancel.is_cancelled() {
            self.cancel.leave();
        }
    }

    /// Says that `done` bytes of the file being sent are there, and all those before it.
    fn sent(&self, done: u64) {
        self.link.news(MachineNews::Sending {
            done: self.before.saturating_add(done),
            total: self.sizes.iter().sum(),
        });
    }

    /// Reports the events of the local copy of `plan`, which an earlier follow read. The core
    /// has to know the engine before the first of them, and it is not one of them: without the
    /// note about it the copy of a run that began is of no use, and is read from the machine
    /// once more. So is one that is damaged; it is set aside.
    pub(super) fn repeat(
        &mut self,
        plan: &RunPlan,
        limits: &RemoteLimits,
    ) -> Result<(), RemoteError> {
        let local = |error: std::io::Error| {
            RemoteError::local("the local event file could not be used", &error)
        };
        // Checks every line and cuts off one that was not written to its end.
        match LocalEvents::open(&plan.local_events, limits, &plan.run_id) {
            Ok(_) => {}
            // Not every event is flushed to the disk here, so a power cut can damage the copy.
            Err(RemoteError::Events { .. } | RemoteError::EventsContradict { .. }) => {
                let aside = plan.local_events.with_extension("damaged.jsonl");
                return std::fs::rename(&plan.local_events, aside).map_err(local);
            }
            Err(error) => return Err(error),
        }
        let file = File::open(&plan.local_events).map_err(local)?;
        let mut events = BufReader::new(file)
            .lines()
            .map(|line| event_of_line(&line.map_err(local)?));
        let Some(first) = events.next().transpose()? else {
            return Ok(());
        };
        match self.noted_engine() {
            Some(engine) => self.engine(&engine),
            None if matches!(first, Event::Started { .. }) => {
                drop(events);
                return std::fs::remove_file(&plan.local_events).map_err(local);
            }
            None => {}
        }
        self.event(&first);
        for event in events {
            self.event(&event?);
        }
        Ok(())
    }

    fn noted_engine(&self) -> Option<EngineInfo> {
        let bytes = read_bounded(&self.engine_file, MAX_ENGINE_BYTES).ok()?;
        EngineInfo::deserialize(&easylabs_ir::parse(&bytes).ok()?).ok()
    }
}

impl RunObserver for Reporter<'_> {
    fn phase(&mut self, phase: &RunPhase) {
        self.fetching = matches!(phase, RunPhase::FetchingCheckpoint { .. });
        match phase {
            RunPhase::Uploading { index } => {
                self.before = self.sizes.iter().take(*index).sum();
                self.sent(0);
            }
            RunPhase::Verifying { .. } | RunPhase::Finished => {}
            RunPhase::Starting => self.link.news(MachineNews::Starting),
            // A run that was asked to stop still computes, but that is not the news.
            RunPhase::Following { .. } if self.stopping => {
                self.link.news(MachineNews::Stopping);
            }
            RunPhase::Following { .. } => self.link.news(MachineNews::Computing),
            RunPhase::Reconnecting { attempt, .. } => {
                self.link
                    .news(MachineNews::Reconnecting { attempt: *attempt });
            }
            RunPhase::FetchingCheckpoint { .. } => self.link.news(MachineNews::Fetching {
                done: 0,
                total: None,
            }),
            RunPhase::Cancelling => {
                self.stopping = true;
                self.link.news(MachineNews::Stopping);
            }
        }
    }

    fn transfer(&mut self, transfer: &Transfer) {
        if self.fetching {
            self.link.news(MachineNews::Fetching {
                done: transfer.done,
                total: transfer.total,
            });
        } else {
            self.sent(transfer.done);
        }
    }

    fn engine(&mut self, engine: &EngineInfo) {
        if self.engine.as_ref() != Some(engine) {
            self.engine = Some(engine.clone());
            // Without the note the events are read once more, so a failure costs only time.
            if let Ok(bytes) = serde_json::to_vec(engine) {
                let overwrite = WriteOptions { overwrite: true };
                let _ = write_atomic(&self.engine_file, &bytes, overwrite);
            }
        }
        self.heard(self.link.engine(engine));
    }

    fn event(&mut self, event: &Event) {
        self.heard(self.link.event(event));
    }

    fn resources(&mut self, sample: &ResourceSample) {
        self.link.uses(use_of(sample));
    }
}

/// `sample` as the core passes it on.
fn use_of(sample: &ResourceSample) -> MachineUse {
    let cards = || sample.gpus.iter();
    // The machine says the sizes, and may say anything.
    let all = |size: fn(&GpuSample) -> u64| cards().map(size).fold(0, u64::saturating_add);
    MachineUse {
        cpu_percent: sample.cpu_percent,
        memory_used_mib: sample.ram_used_mib,
        memory_total_mib: sample.ram_limit_mib.map_or(sample.ram_total_mib, |limit| {
            limit.min(sample.ram_total_mib)
        }),
        cards_used_mib: all(|card| card.mem_used_mib),
        cards_total_mib: all(|card| card.mem_total_mib),
        cards_percent: cards().filter_map(|card| card.util_percent).max(),
    }
}

#[cfg(test)]
mod tests {
    use super::use_of;
    use crate::{GpuSample, RESOURCES_SCHEMA_VERSION, ResourceSample};
    use easylabs_core::MachineUse;

    #[test]
    fn a_container_has_the_memory_it_may_use_and_all_cards_count() {
        let card = |used, percent| GpuSample {
            index: 0,
            name: "Card".to_owned(),
            mem_used_mib: used,
            mem_total_mib: 16_000,
            util_percent: percent,
            temperature_c: None,
        };
        let mut sample = ResourceSample {
            schema_version: RESOURCES_SCHEMA_VERSION,
            at_ms: 1,
            cpu_percent: Some(40),
            ram_used_mib: 3_000,
            ram_total_mib: 64_000,
            ram_limit_mib: Some(8_000),
            process_rss_mib: None,
            process_peak_mib: None,
            gpus: vec![card(1_000, Some(10)), card(2_000, Some(90)), card(5, None)],
        };
        let expected = MachineUse {
            cpu_percent: Some(40),
            memory_used_mib: 3_000,
            memory_total_mib: 8_000,
            cards_used_mib: 3_005,
            cards_total_mib: 48_000,
            cards_percent: Some(90),
        };
        assert_eq!(use_of(&sample), expected);
        sample.ram_limit_mib = None;
        sample.gpus.clear();
        let plain = use_of(&sample);
        assert_eq!(plain.memory_total_mib, 64_000);
        assert_eq!((plain.cards_total_mib, plain.cards_percent), (0, None));
    }
}
