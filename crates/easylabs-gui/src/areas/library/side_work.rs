//! The background work of the area besides the components: detecting the computer, saving
//! the settings of the area and handing a web address to the opener of the window.

use super::{
    Detector,
    error::LibraryError,
    failure::Failure,
    fit::Knowledge,
    settings::LibrarySettings,
    work::{Done, Kind, Running, Turns, shelf_of, take_turn},
};
use crate::ExternalOpener;
use easylabs_components::Components;
use easylabs_devices::{Assessment, Inventory, Rules, assess, hardware_profile};
use easylabs_ir::{WriteOptions, write_atomic};
use easylabs_workbench::{Msg, TaskRunner, WbError};
use std::{path::Path, sync::Arc, time::Duration};

/// What the detection found, judged.
#[derive(Debug, Clone)]
pub(crate) struct Machine {
    /// Everything the probes found.
    pub(crate) inventory: Inventory,
    /// The verdicts and the recommendation.
    pub(crate) assessment: Assessment,
    /// What a fit can use.
    pub(crate) knowledge: Knowledge,
}

impl Machine {
    /// Judges `inventory` by the rules the engine follows today.
    pub(crate) fn of(inventory: Inventory) -> Self {
        let assessment = assess(&inventory, &Rules::engine_defaults());
        let knowledge = match hardware_profile(&inventory) {
            Ok(profile) => Knowledge::Known(profile),
            Err(error) => Knowledge::Incomplete {
                missing: match error {
                    easylabs_devices::DevicesError::ProfileIncomplete { missing } => {
                        missing.to_owned()
                    }
                    other => other.to_string(),
                },
            },
        };
        Self {
            inventory,
            assessment,
            knowledge,
        }
    }
}

/// Detects the computer within `limit`, and reads the states again with what it found.
pub(crate) fn spawn_detect(
    tasks: &TaskRunner,
    detector: Arc<dyn Detector>,
    limit: Duration,
    components: Option<Arc<Components>>,
    turns: Turns,
) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.detect"), true, move |task| {
        let found = detector.detect(limit, task).ok_or(WbError::Cancelled)?;
        let machine = Machine::of(found);
        let shelf = components.map(|components| {
            let _turn = take_turn(&turns);
            shelf_of(components, &machine.knowledge, turns.space.as_ref())
        });
        Ok(Done::Detected {
            machine: Box::new(machine),
            shelf,
        })
    });
    Running {
        kind: Kind::Detect,
        handle,
        cancel: None,
        progress: None,
    }
}

/// Writes the settings of the area.
pub(crate) fn spawn_save(tasks: &TaskRunner, root: &Path, settings: &LibrarySettings) -> Running {
    let path = LibrarySettings::path(root);
    let bytes = settings.to_bytes();
    let handle = tasks.spawn(Msg::new("library_task.save"), false, move |_| {
        // A write that replaces renames its temporary file; it never leaves one behind.
        let result = write_atomic(&path, &bytes, WriteOptions { overwrite: true })
            .map(|_| ())
            .map_err(|error| {
                Failure::Library(LibraryError::SettingsNotSaved {
                    detail: error.to_string(),
                })
            });
        Ok(Done::Saved { result })
    });
    Running {
        kind: Kind::Save,
        handle,
        cancel: None,
        progress: None,
    }
}

/// Hands the web address `address` to the opener of the window.
pub(crate) fn spawn_open_link(
    tasks: &TaskRunner,
    opener: Arc<dyn ExternalOpener>,
    address: String,
) -> Running {
    let handle = tasks.spawn(Msg::new("library_task.open_link"), false, move |_| {
        let result = opener.open_web_page(&address).map_err(Failure::Opener);
        Ok(Done::LinkOpened { result })
    });
    Running {
        kind: Kind::Link,
        handle,
        cancel: None,
        progress: None,
    }
}
