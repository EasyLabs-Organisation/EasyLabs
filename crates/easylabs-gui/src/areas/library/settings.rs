//! The settings of the area Library and the file they are kept in.
//!
//! They live in `library.json` in the EasyLabs folder, next to the settings of the
//! window: how long the detection of the computer may take, when a memory need counts as
//! tight, and which safety profile bounds catalogs and downloads. The file is small JSON
//! with these keys only; an unknown key, a value of the wrong kind or a newer format is
//! refused, and the file is then left as it is until a setting changes.

use super::error::LibraryError;
use easylabs_components::CatalogLimits;
use easylabs_devices::Backend;
use easylabs_ir::{Hardware, SafetyProfile};
use std::path::{Path, PathBuf};

/// The version of the format of the settings file.
const SCHEMA_VERSION: u64 = 1;

/// The name of the settings file in the EasyLabs folder.
pub(crate) const FILE_NAME: &str = "library.json";

/// The settings of the area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LibrarySettings {
    /// The safety profile whose file bounds hold for catalogs, receipts and downloads.
    pub(crate) limits_profile: SafetyProfile,
    /// How long the detection of the computer may take, in seconds, for all probes
    /// together.
    pub(crate) detect_seconds: u64,
    /// The share of the main memory, in percent, that a component may need before its
    /// fit counts as tight.
    pub(crate) comfortable_percent: u8,
}

impl Default for LibrarySettings {
    /// The profile Learning, 20 seconds, 80 percent.
    fn default() -> Self {
        Self {
            limits_profile: SafetyProfile::Learning,
            detect_seconds: 20,
            comfortable_percent: 80,
        }
    }
}

impl LibrarySettings {
    /// The bounds of catalogs, receipts and downloads under the chosen profile: the file
    /// bounds of the profile, and its bounds for names and texts.
    pub(crate) fn catalog_limits(&self, memory_mib: u64) -> CatalogLimits {
        let limits = self.limits_profile.limits(&Hardware { memory_mib });
        CatalogLimits {
            max_catalog_bytes: limits.files.max_file_bytes,
            max_entries: limits.files.max_entries,
            max_files_per_entry: limits.files.max_entries,
            max_file_bytes: limits.files.max_streamed_bytes,
            max_dependencies: limits.files.max_entries,
            max_name_bytes: limits.graph.max_identifier_bytes,
            max_path_bytes: limits.graph.max_text_bytes,
            max_text_bytes: limits.graph.max_text_bytes,
        }
    }

    /// The settings as the bytes of their file.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        format!(
            "{{\n  \"schema_version\": {SCHEMA_VERSION},\n  \"limits_profile\": \"{}\",\n  \"detect_seconds\": {},\n  \"comfortable_percent\": {}\n}}\n",
            profile_name(self.limits_profile),
            self.detect_seconds,
            self.comfortable_percent,
        )
        .into_bytes()
    }

    /// Reads settings from the bytes of their file.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self, LibraryError> {
        let unreadable = |detail: String| LibraryError::SettingsUnreadable { detail };
        let value = easylabs_ir::parse(bytes).map_err(|error| unreadable(error.to_string()))?;
        let object = value
            .as_object()
            .ok_or_else(|| unreadable("the file is not a JSON object".to_owned()))?;
        const KEYS: [&str; 4] = [
            "schema_version",
            "limits_profile",
            "detect_seconds",
            "comfortable_percent",
        ];
        if let Some(unknown) = object.keys().find(|key| !KEYS.contains(&key.as_str())) {
            return Err(unreadable(format!("unknown key \"{unknown}\"")));
        }
        let number = |key: &str| {
            object
                .get(key)
                .and_then(|value| value.as_u64())
                .ok_or_else(|| unreadable(format!("\"{key}\" is not a whole number")))
        };
        let version = number("schema_version")?;
        if version != SCHEMA_VERSION {
            return Err(unreadable(format!(
                "format version {version}; this EasyLabs reads version {SCHEMA_VERSION}"
            )));
        }
        let limits_profile = object
            .get("limits_profile")
            .and_then(|value| value.as_str())
            .ok_or_else(|| unreadable("\"limits_profile\" is not a text".to_owned()))
            .and_then(parse_profile)?;
        let comfortable = number("comfortable_percent")?;
        let comfortable_percent = u8::try_from(comfortable)
            .ok()
            .filter(|percent| (1..=100).contains(percent))
            .ok_or_else(|| unreadable(format!("\"comfortable_percent\" is {comfortable}")))?;
        let detect_seconds = number("detect_seconds")?;
        if detect_seconds == 0 {
            return Err(unreadable("\"detect_seconds\" is 0".to_owned()));
        }
        Ok(Self {
            limits_profile,
            detect_seconds,
            comfortable_percent,
        })
    }

    /// Where the settings of the area are kept, in the EasyLabs folder `root`.
    pub(crate) fn path(root: &Path) -> PathBuf {
        root.join(FILE_NAME)
    }
}

/// The name of a graphics interface for people.
pub(crate) fn backend_label(backend: Backend) -> &'static str {
    match backend {
        Backend::Vulkan => "Vulkan",
        Backend::Dx12 => "DirectX 12",
        Backend::Metal => "Metal",
        Backend::Gl => "OpenGL",
    }
}

/// The name of a safety profile in the file and in the texts.
pub(crate) fn profile_name(profile: SafetyProfile) -> &'static str {
    match profile {
        SafetyProfile::Learning => "learning",
        SafetyProfile::Standard => "standard",
        SafetyProfile::Free => "free",
    }
}

fn parse_profile(text: &str) -> Result<SafetyProfile, LibraryError> {
    [
        SafetyProfile::Learning,
        SafetyProfile::Standard,
        SafetyProfile::Free,
    ]
    .into_iter()
    .find(|profile| profile_name(*profile) == text)
    .ok_or_else(|| LibraryError::SettingsUnreadable {
        detail: format!("\"limits_profile\" is \"{text}\""),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_their_file() {
        let settings = LibrarySettings {
            limits_profile: SafetyProfile::Standard,
            detect_seconds: 7,
            comfortable_percent: 65,
        };
        let back = LibrarySettings::from_bytes(&settings.to_bytes()).unwrap();
        assert_eq!(back, settings);
        let default = LibrarySettings::default();
        assert_eq!(
            LibrarySettings::from_bytes(&default.to_bytes()).unwrap(),
            default
        );
    }

    #[test]
    fn a_file_with_an_unknown_key_or_a_wrong_value_is_refused() {
        let good = String::from_utf8(LibrarySettings::default().to_bytes()).unwrap();
        for bad in [
            good.replace("\"detect_seconds\"", "\"detect_secs\""),
            good.replace("\"schema_version\": 1", "\"schema_version\": 2"),
            good.replace("\"learning\"", "\"careless\""),
            good.replace("\"comfortable_percent\": 80", "\"comfortable_percent\": 0"),
            good.replace("\"detect_seconds\": 20", "\"detect_seconds\": 0"),
            good.replace("\"learning\"", "null"),
            good.replace(
                "\"limits_profile\"",
                "\"device\": \"cpu\",\n  \"limits_profile\"",
            ),
            "[]".to_owned(),
            "{".to_owned(),
        ] {
            let error = LibrarySettings::from_bytes(bad.as_bytes()).unwrap_err();
            assert_eq!(error.code(), "EL-GUI-301", "{bad}");
        }
    }

    #[test]
    fn the_bounds_follow_the_profile() {
        let mut settings = LibrarySettings::default();
        let learning = settings.catalog_limits(16_384);
        settings.limits_profile = SafetyProfile::Standard;
        let standard = settings.catalog_limits(16_384);
        assert!(standard.max_file_bytes > learning.max_file_bytes);
        assert!(standard.max_entries > learning.max_entries);
    }
}
