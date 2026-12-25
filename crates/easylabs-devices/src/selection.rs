//! One device out of an inventory: the recommendation, or what the user chose.
//!
//! The programs do not use this yet: nobody is asked which card to take, a recipe names only the
//! kind of device, and the engine takes the graphics card its interface prefers.
//!
//! The user may choose any device the inventory holds, also one that is not recommended
//! or that the rules judge unusable. The choice is then kept, and every concern comes
//! with it as a [`SelectionWarning`].

use crate::DevicesError;
use crate::model::{Backend, Inventory};
use crate::verdict::{Assessment, DeviceRef, Reason, Usability};
use serde::{Deserialize, Serialize};

/// What the user chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// The device.
    pub device: DeviceRef,
    /// The interface, for a graphics device; `None` takes its best interface.
    pub backend: Option<Backend>,
}

/// What tells a chosen device from the others beyond its id, which only says at which place
/// one detection listed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceIdentity {
    /// The vendor id; 0 if none was reported.
    pub vendor_id: u32,
    /// The device id; 0 if none was reported.
    pub device_id: u32,
    /// The name the driver or the operating system reported.
    pub name: String,
    /// The PCI bus address, if one was reported. It tells identical cards apart.
    pub pci_bus_id: Option<String>,
    /// Whether another device with the same ids and name was there when this one was chosen.
    pub had_twin: bool,
}

/// A choice that is kept for later detections: the choice, and what the device was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptChoice {
    /// What the user chose, with the id of the detection it was chosen from.
    pub choice: Choice,
    /// What the device was; `None` for the processor, and for a choice whose device was not
    /// in the inventory.
    pub identity: Option<DeviceIdentity>,
}

/// A graphics device or an accelerator of an inventory, as an identity describes it.
struct Listed<'a> {
    id: &'a str,
    vendor_id: u32,
    device_id: u32,
    name: &'a str,
    pci_bus_id: Option<&'a str>,
}

impl Listed<'_> {
    /// Whether ids and name are the same: the same model, though not always the same card.
    fn same_model(&self, vendor_id: u32, device_id: u32, name: &str) -> bool {
        self.vendor_id == vendor_id && self.device_id == device_id && self.name == name
    }
}

/// The devices of `inventory` of the same sort as `device`; none for the processor.
fn listed<'a>(inventory: &'a Inventory, device: &DeviceRef) -> Vec<Listed<'a>> {
    match device {
        DeviceRef::Processor => Vec::new(),
        DeviceRef::Graphics { .. } => inventory
            .graphics
            .iter()
            .map(|device| Listed {
                id: &device.id,
                vendor_id: device.vendor_id,
                device_id: device.device_id,
                name: &device.name,
                pci_bus_id: device.pci_bus_id.as_deref(),
            })
            .collect(),
        DeviceRef::Accelerator { .. } => inventory
            .accelerators
            .iter()
            .map(|device| Listed {
                id: &device.id,
                vendor_id: device.vendor_id.unwrap_or(0),
                device_id: device.device_id.unwrap_or(0),
                name: &device.name,
                pci_bus_id: None,
            })
            .collect(),
    }
}

impl KeptChoice {
    /// Keeps `choice`, made from `inventory`, with what its device is there.
    pub fn new(inventory: &Inventory, choice: Choice) -> Self {
        let devices = listed(inventory, &choice.device);
        let chosen = match &choice.device {
            DeviceRef::Processor => None,
            DeviceRef::Graphics { id } | DeviceRef::Accelerator { id } => {
                devices.iter().find(|device| device.id == id)
            }
        };
        let identity = chosen.map(|chosen| DeviceIdentity {
            vendor_id: chosen.vendor_id,
            device_id: chosen.device_id,
            name: chosen.name.to_owned(),
            pci_bus_id: chosen.pci_bus_id.map(str::to_owned),
            had_twin: devices.iter().any(|other| {
                other.id != chosen.id
                    && other.same_model(chosen.vendor_id, chosen.device_id, chosen.name)
            }),
        });
        Self { choice, identity }
    }

    /// The choice with the id its device has in `inventory`, which may be another one than
    /// when it was chosen.
    ///
    /// The device has to have the same vendor id, device id and name. Where several devices
    /// have them, or had them when the choice was made, the PCI bus address decides; only
    /// if none was reported, for identical devices that were already there, the id does.
    ///
    /// # Errors
    ///
    /// [`DevicesError::ChosenDeviceMissing`] if no device is certainly the chosen one.
    pub fn find(&self, inventory: &Inventory) -> Result<Choice, DevicesError> {
        let chosen_id = match &self.choice.device {
            DeviceRef::Processor => return Ok(self.choice.clone()),
            DeviceRef::Graphics { id } | DeviceRef::Accelerator { id } => id.as_str(),
        };
        let Some(identity) = &self.identity else {
            return Err(DevicesError::ChosenDeviceMissing {
                device: chosen_id.to_owned(),
            });
        };
        let mut alike = listed(inventory, &self.choice.device);
        alike.retain(|device| {
            device.same_model(identity.vendor_id, identity.device_id, &identity.name)
        });
        let several = alike.len() > 1;
        let here: Vec<&Listed<'_>> = alike
            .iter()
            .filter(|device| device.pci_bus_id == identity.pci_bus_id.as_deref())
            .collect();
        let found = match here[..] {
            // One device of this model, then and now: the bus address may change when other
            // cards come or go.
            _ if !several && !identity.had_twin => alike.first(),
            [only] if identity.pci_bus_id.is_some() || (several && identity.had_twin) => Some(only),
            // Nothing told them apart when one was chosen either.
            [_, _, ..] if identity.had_twin => {
                here.iter().copied().find(|device| device.id == chosen_id)
            }
            _ => None,
        };
        let id = found.map(|device| device.id.to_owned()).ok_or_else(|| {
            DevicesError::ChosenDeviceMissing {
                device: identity.name.clone(),
            }
        })?;
        let device = match &self.choice.device {
            DeviceRef::Accelerator { .. } => DeviceRef::Accelerator { id },
            _ => DeviceRef::Graphics { id },
        };
        Ok(Choice {
            device,
            backend: self.choice.backend,
        })
    }
}

/// Who decided on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectedBy {
    /// The recommendation of the rules.
    Recommendation,
    /// The user.
    User,
}

/// A concern about a chosen device. Each warning has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "warning", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelectionWarning {
    /// The chosen device is not the recommended one.
    NotRecommended {
        /// The recommended device.
        recommended: DeviceRef,
        /// Its interface.
        backend: Option<Backend>,
    },
    /// The chosen device or interface is usable only with a restriction.
    Limited {
        /// The restrictions.
        reasons: Vec<Reason>,
    },
    /// The rules judge the chosen device or interface unusable; the run will probably fail.
    NotUsable {
        /// Why.
        reasons: Vec<Reason>,
    },
}

impl SelectionWarning {
    /// The stable code of this warning.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotRecommended { .. } => "EL-DEVICES-301",
            Self::Limited { .. } => "EL-DEVICES-302",
            Self::NotUsable { .. } => "EL-DEVICES-303",
        }
    }
}

/// The device that was selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    /// The device.
    pub device: DeviceRef,
    /// The interface, for a graphics device.
    pub backend: Option<Backend>,
    /// Who decided.
    pub by: SelectedBy,
    /// Every concern about the choice; empty for the recommendation.
    pub warnings: Vec<SelectionWarning>,
}

/// [`select`] for a choice that was kept: its device is looked for in `inventory` first
/// ([`KeptChoice::find`]), so that a choice never means another device than the one chosen.
///
/// # Errors
///
/// [`DevicesError::ChosenDeviceMissing`] if the device is not there, and the errors of
/// [`select`].
pub fn select_kept(
    inventory: &Inventory,
    assessment: &Assessment,
    kept: Option<&KeptChoice>,
) -> Result<Selection, DevicesError> {
    let choice = kept.map(|kept| kept.find(inventory)).transpose()?;
    select(inventory, assessment, choice.as_ref())
}

/// Selects a device: `choice` if the user made one, else the recommendation.
///
/// `choice` has to come from `inventory`, because its id is a place in that list. A choice
/// made earlier is selected with [`select_kept`].
///
/// # Errors
///
/// [`DevicesError::UnknownDevice`] if the chosen device is not in `inventory`, and
/// [`DevicesError::UnknownRoute`] if the chosen interface was not seen for it, or if an
/// interface is named for the processor or an accelerator.
pub fn select(
    inventory: &Inventory,
    assessment: &Assessment,
    choice: Option<&Choice>,
) -> Result<Selection, DevicesError> {
    let recommended = &assessment.recommendation;
    let Some(choice) = choice else {
        return Ok(Selection {
            device: recommended.device.clone(),
            backend: recommended.backend,
            by: SelectedBy::Recommendation,
            warnings: Vec::new(),
        });
    };
    let verdict =
        assessment
            .verdict(&choice.device)
            .ok_or_else(|| DevicesError::UnknownDevice {
                device: choice.device.to_string(),
            })?;
    let backend = match (&choice.device, choice.backend) {
        (DeviceRef::Graphics { id }, Some(backend)) => {
            let seen = inventory
                .graphics_device(id)
                .is_some_and(|device| device.route(backend).is_some());
            if !seen {
                return Err(DevicesError::UnknownRoute {
                    device: id.clone(),
                    backend,
                });
            }
            Some(backend)
        }
        (DeviceRef::Graphics { .. }, None) => verdict
            .best_backend
            .or_else(|| verdict.routes.first().map(|route| route.backend)),
        (_, Some(backend)) => {
            // The processor and accelerators are not reached through a graphics interface.
            return Err(DevicesError::UnknownRoute {
                device: choice.device.to_string(),
                backend,
            });
        }
        (_, None) => None,
    };
    let (usability, reasons) = match backend {
        Some(backend) => verdict
            .routes
            .iter()
            .find(|route| route.backend == backend)
            .map_or((verdict.usability, verdict.reasons.clone()), |route| {
                (route.usability, route.reasons.clone())
            }),
        None => (verdict.usability, verdict.reasons.clone()),
    };

    let mut warnings = Vec::new();
    if choice.device != recommended.device || backend != recommended.backend {
        warnings.push(SelectionWarning::NotRecommended {
            recommended: recommended.device.clone(),
            backend: recommended.backend,
        });
    }
    match usability {
        Usability::Yes => {}
        Usability::Limited => warnings.push(SelectionWarning::Limited { reasons }),
        Usability::No => warnings.push(SelectionWarning::NotUsable { reasons }),
    }
    Ok(Selection {
        device: choice.device.clone(),
        backend,
        by: SelectedBy::User,
        warnings,
    })
}
