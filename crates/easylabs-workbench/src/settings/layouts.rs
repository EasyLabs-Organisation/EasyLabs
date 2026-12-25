//! The saved pane arrangements: the expert arrangement of each area and named ones.

use super::fault::{Faults, name_fault};
use crate::{Area, Arrangement, DockLayout, WbError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A pane arrangement the user saved under a name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedLayout {
    /// The name, unique within its area.
    pub name: String,
    /// The area it arranges.
    pub area: Area,
    /// The arrangement.
    pub layout: DockLayout,
}

/// The pane arrangements of the user.
///
/// The simple arrangement is fixed. The expert arrangement of each area is kept as the user
/// leaves it; named arrangements can be saved, put back, renamed and removed.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SavedLayouts {
    /// The current expert arrangement of each area that differs from its default.
    pub expert: BTreeMap<Area, DockLayout>,
    /// The named arrangements, in the order they were saved.
    pub custom: Vec<NamedLayout>,
}

impl SavedLayouts {
    /// The arrangement of `area` to show.
    pub fn layout_for(&self, area: Area, arrangement: Arrangement) -> DockLayout {
        match arrangement {
            Arrangement::Simple => DockLayout::default_for(area, Arrangement::Simple),
            Arrangement::Expert => self
                .expert
                .get(&area)
                .cloned()
                .unwrap_or_else(|| DockLayout::default_for(area, Arrangement::Expert)),
        }
    }

    /// Keeps `layout` as the expert arrangement of `area`.
    pub fn set_expert(&mut self, area: Area, layout: DockLayout) -> Result<(), WbError> {
        layout.validate_for(area)?;
        self.expert.insert(area, layout);
        Ok(())
    }

    /// Saves `layout` under `name` for `area`, replacing one of the same name.
    pub fn save_custom(
        &mut self,
        name: &str,
        area: Area,
        layout: DockLayout,
    ) -> Result<(), WbError> {
        check_name(name)?;
        layout.validate_for(area)?;
        match self.position(area, name) {
            Some(index) => self.custom[index].layout = layout,
            None => self.custom.push(NamedLayout {
                name: name.to_owned(),
                area,
                layout,
            }),
        }
        Ok(())
    }

    /// The named arrangements of `area`.
    pub fn custom_for(&self, area: Area) -> impl Iterator<Item = &NamedLayout> {
        self.custom.iter().filter(move |saved| saved.area == area)
    }

    /// Makes the named arrangement `name` the expert arrangement of `area`.
    pub fn use_custom(&mut self, area: Area, name: &str) -> Result<(), WbError> {
        let index = self.position(area, name).ok_or_else(|| unknown(name))?;
        let layout = self.custom[index].layout.clone();
        self.expert.insert(area, layout);
        Ok(())
    }

    /// Renames the named arrangement `from` of `area` to `to`.
    pub fn rename_custom(&mut self, area: Area, from: &str, to: &str) -> Result<(), WbError> {
        check_name(to)?;
        let index = self.position(area, from).ok_or_else(|| unknown(from))?;
        if from != to && self.position(area, to).is_some() {
            return Err(WbError::LayoutName {
                name: to.to_owned(),
                reason: "another arrangement of this area has it".to_owned(),
            });
        }
        self.custom[index].name = to.to_owned();
        Ok(())
    }

    /// Removes the named arrangement; `false` if there is none of that name.
    pub fn remove_custom(&mut self, area: Area, name: &str) -> bool {
        match self.position(area, name) {
            Some(index) => {
                self.custom.remove(index);
                true
            }
            None => false,
        }
    }

    fn position(&self, area: Area, name: &str) -> Option<usize> {
        self.custom
            .iter()
            .position(|saved| saved.area == area && saved.name == name)
    }

    pub(crate) fn faults(&self, faults: &mut Faults<'_>) {
        for (area, layout) in &self.expert {
            if let Err(error) = layout.validate_for(*area) {
                faults.add(&format!("expert.{}", area.name()), error.to_string());
            }
        }
        for (index, saved) in self.custom.iter().enumerate() {
            let place = format!("custom.{index}");
            if let Some(reason) = name_fault(&saved.name) {
                faults.add(&format!("{place}.name"), reason);
            }
            if self.position(saved.area, &saved.name) != Some(index) {
                faults.add(
                    &format!("{place}.name"),
                    format!("\"{}\" is used twice in one area", saved.name),
                );
            }
            if let Err(error) = saved.layout.validate_for(saved.area) {
                faults.add(&format!("{place}.layout"), error.to_string());
            }
        }
    }
}

fn check_name(name: &str) -> Result<(), WbError> {
    match name_fault(name) {
        Some(reason) => Err(WbError::LayoutName {
            name: name.to_owned(),
            reason: reason.to_owned(),
        }),
        None => Ok(()),
    }
}

fn unknown(name: &str) -> WbError {
    WbError::LayoutUnknown {
        name: name.to_owned(),
    }
}
