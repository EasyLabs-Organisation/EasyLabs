//! The settings of the earlier application: interface and compute profile.

use crate::{
    ImportReport, LegacyError,
    fields::{Object, expect_schema},
};
use easylabs_ir::Language;
use serde::Serialize;
use serde_json::Value;

const PREFERENCES: &str = "kb-native-preferences-v1";
const PROFILE: &str = "kb-compute-profile-v1";

/// The colours of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Light text on a dark ground.
    Dark,
    /// Dark text on a light ground.
    Light,
}

/// The interface settings of the earlier application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct InterfaceSettings {
    /// Whether the expert mode was on.
    pub expert: bool,
    /// The language of the interface.
    pub language: Language,
    /// The colours.
    pub theme: Theme,
    /// The scale of the interface in percent, 75 to 200.
    pub scale_percent: u16,
}

/// What the worker of a run may use, as the earlier application asked for it.
///
/// It is a wish: the safety profile of a project decides what a run gets, and this never
/// raises it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ComputeWish {
    /// The share of the processor time of the machine, 1 to 100; `None` when the number of
    /// logical processors of the machine was not given, so the old count of processors
    /// cannot become a share.
    pub cpu_percent: Option<u8>,
    /// The memory in MiB.
    pub memory_mib: u32,
}

/// The settings carried over from one old file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ImportedSettings {
    /// The interface settings; `None` for a compute profile alone.
    pub interface: Option<InterfaceSettings>,
    /// The compute wish.
    pub compute: ComputeWish,
}

/// The settings and the report of what was done.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsImport {
    /// The settings.
    pub settings: ImportedSettings,
    /// What was lost, assumed and carried elsewhere.
    pub report: ImportReport,
}

/// Reads the settings of the earlier application: `kb-native-preferences-v1`
/// (`Native-Preferences.json`) or a `kb-compute-profile-v1` alone.
///
/// The file is checked as the earlier application checked it: exactly its fields, a scale
/// of 75 to 200 percent, a budget of 1 to 256 processors and 16 MiB to 1 TiB of memory.
/// `english` becomes the language (German otherwise, as the old interface showed it). The
/// budget of logical processors becomes a share of the `logical_processors` of the
/// machine, rounded up; without that number it is reported as lost. The requests for
/// graphics processor, graphics memory and NPU are reported as lost: a run of EasyLabs
/// computes on the processor, and its cap bounds no graphics memory.
pub fn import_settings(
    value: &Value,
    logical_processors: Option<u32>,
) -> Result<SettingsImport, LegacyError> {
    let format = expect_schema(value, &[PREFERENCES, PROFILE])?;
    let mut report = ImportReport::new(format);
    let mut file = Object::new(format, value, "")?;
    file.get("schema");
    let settings = if format == PREFERENCES {
        let expert = file.switch("expert")?;
        let english = file.switch("english")?;
        let theme = match file.text("theme")? {
            "dark" => Theme::Dark,
            "light" => Theme::Light,
            _ => return Err(file.malformed("theme", "expected dark or light")),
        };
        let scale_percent = ranged(&mut file, "scale_percent", 75, 200)?;
        let mut profile = file.object("compute")?;
        profile.get("schema");
        if profile_schema(value) != Some(PROFILE) {
            return Err(file.malformed("compute.schema", format!("expected {PROFILE}")));
        }
        let compute = compute(&mut profile, logical_processors, &mut report)?;
        profile.finish_strict()?;
        ImportedSettings {
            interface: Some(InterfaceSettings {
                expert,
                language: if english { Language::En } else { Language::De },
                theme,
                scale_percent: u16::try_from(scale_percent).unwrap_or(u16::MAX),
            }),
            compute,
        }
    } else {
        ImportedSettings {
            interface: None,
            compute: compute(&mut file, logical_processors, &mut report)?,
        }
    };
    file.finish_strict()?;
    Ok(SettingsImport { settings, report })
}

fn profile_schema(value: &Value) -> Option<&str> {
    value.get("compute")?.get("schema")?.as_str()
}

fn compute(
    profile: &mut Object<'_>,
    logical_processors: Option<u32>,
    report: &mut ImportReport,
) -> Result<ComputeWish, LegacyError> {
    let processors = ranged(profile, "cpu_logical_budget", 1, 256)?;
    let memory = ranged(profile, "ram_mib_budget", 16, 1_048_576)?;
    for (key, maximum) in [
        ("gpu_percent_requested", 100),
        ("vram_mib_requested", 1_048_576),
        ("npu_percent_requested", 100),
    ] {
        let requested = ranged(profile, key, 0, maximum)?;
        report.lose(
            profile.field(key),
            &Value::from(requested),
            "a run of EasyLabs computes on the processor; its cap bounds no graphics memory or NPU",
        );
    }
    let cpu_percent = match logical_processors.filter(|count| *count > 0) {
        Some(count) => {
            let share = (processors.saturating_mul(100)).div_ceil(u64::from(count));
            let percent = u8::try_from(share.clamp(1, 100)).unwrap_or(100);
            report.assume(
                profile.field("cpu_logical_budget"),
                &Value::from(percent),
                "a cap is a share of the whole machine; this is the old count of processors as a share, rounded up",
            );
            Some(percent)
        }
        None => {
            report.lose(
                profile.field("cpu_logical_budget"),
                &Value::from(processors),
                "a cap is a share of the whole machine, and the number of its processors was not given",
            );
            None
        }
    };
    Ok(ComputeWish {
        cpu_percent,
        memory_mib: u32::try_from(memory).unwrap_or(u32::MAX),
    })
}

fn ranged(object: &mut Object<'_>, key: &str, low: u64, high: u64) -> Result<u64, LegacyError> {
    let value = object.whole(key)?;
    if (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(object.malformed(
            key,
            format!("it is {value}, the earlier application allowed {low} to {high}"),
        ))
    }
}
