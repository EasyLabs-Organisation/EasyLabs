//! "Does this fit this computer?": fits, tight, does not fit or unknown, each with its
//! reason. Unknown is never shown as fitting.

use super::{numbers, words::Words};
use easylabs_components::{Arch, Catalog, Fit, GpuVendor, HardwareProfile, Mismatch, Os};

/// What the area knows about the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Knowledge {
    /// The computer has not been detected yet.
    NotDetected,
    /// The detection runs.
    Detecting,
    /// The detection ran, but left out something a fit needs (system, architecture or
    /// main memory).
    Incomplete {
        /// What is missing, in the words of the detection.
        missing: String,
    },
    /// What the computer has.
    Known(HardwareProfile),
}

impl Knowledge {
    /// The profile, if the computer is known.
    pub(crate) fn profile(&self) -> Option<&HardwareProfile> {
        match self {
            Self::Known(profile) => Some(profile),
            _ => None,
        }
    }
}

/// A computer that every requirement accepts. The state of an entry needs a profile;
/// while the real one is unknown, the state is read with this one, and the fit it gives
/// is never shown: it is [`FitVerdict::Unknown`] instead.
pub(crate) fn accepting_profile() -> HardwareProfile {
    HardwareProfile {
        os: Os::current().unwrap_or(Os::Windows),
        arch: Arch::current().unwrap_or(Arch::X86_64),
        gpu_vendors: vec![GpuVendor::Nvidia, GpuVendor::Amd, GpuVendor::Intel],
        memory_mib: u64::MAX,
        gpu_memory_mib: Some(u64::MAX),
        free_disk_mib: None,
    }
}

/// How an entry fits the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FitVerdict {
    /// It fits.
    Fits,
    /// It fits, but needs more of the main memory than the comfortable share.
    Tight {
        /// What the entry or a dependency needs, in MiB.
        needed_mib: u64,
        /// What the computer has, in MiB.
        total_mib: u64,
    },
    /// It does not fit.
    DoesNotFit {
        /// Why not.
        mismatches: Vec<Mismatch>,
    },
    /// Nobody knows yet.
    Unknown(Knowledge),
}

/// Judges the entry `id` of `catalog` whose fit the components gave as `fit`, on the
/// computer the area knows of.
pub(crate) fn judge(
    catalog: &Catalog,
    id: &str,
    fit: &Fit,
    knowledge: &Knowledge,
    comfortable_percent: u8,
) -> FitVerdict {
    let Some(profile) = knowledge.profile() else {
        // Too little room on the disk is known without knowing the computer.
        let no_room: Vec<Mismatch> = fit
            .mismatches
            .iter()
            .filter(|mismatch| matches!(mismatch, Mismatch::DiskSpace { .. }))
            .cloned()
            .collect();
        if !no_room.is_empty() {
            return FitVerdict::DoesNotFit {
                mismatches: no_room,
            };
        }
        return FitVerdict::Unknown(knowledge.clone());
    };
    if !fit.is_suitable() {
        return FitVerdict::DoesNotFit {
            mismatches: fit.mismatches.clone(),
        };
    }
    let needed_mib = catalog
        .with_dependencies(id)
        .unwrap_or_default()
        .iter()
        .map(|entry| entry.requirements.min_memory_mib)
        .max()
        .unwrap_or(0);
    let comfortable = u128::from(profile.memory_mib) * u128::from(comfortable_percent) / 100;
    if needed_mib > 0 && u128::from(needed_mib) > comfortable {
        return FitVerdict::Tight {
            needed_mib,
            total_mib: profile.memory_mib,
        };
    }
    FitVerdict::Fits
}

/// The short word for a verdict, for lists.
pub(crate) fn verdict_word(words: &Words<'_>, verdict: &FitVerdict) -> String {
    words.t(match verdict {
        FitVerdict::Fits => "fit.fits",
        FitVerdict::Tight { .. } => "fit.tight",
        FitVerdict::DoesNotFit { .. } => "fit.does_not_fit",
        FitVerdict::Unknown(_) => "fit.unknown",
    })
}

/// The reasons of a verdict, one sentence each.
pub(crate) fn verdict_reasons(
    words: &Words<'_>,
    verdict: &FitVerdict,
    comfortable_percent: u8,
) -> Vec<String> {
    let language = words.language();
    match verdict {
        FitVerdict::Fits => vec![words.t("fit.fits_reason")],
        FitVerdict::Tight {
            needed_mib,
            total_mib,
        } => vec![words.f(
            "fit.tight_reason",
            &[
                ("needed", &numbers::mebibytes(*needed_mib, language)),
                ("total", &numbers::mebibytes(*total_mib, language)),
                (
                    "share",
                    &numbers::percent(*needed_mib, *total_mib).to_string(),
                ),
                ("comfortable", &comfortable_percent.to_string()),
            ],
        )],
        FitVerdict::DoesNotFit { mismatches } => mismatches
            .iter()
            .map(|mismatch| mismatch_text(words, mismatch))
            .collect(),
        FitVerdict::Unknown(knowledge) => vec![match knowledge {
            Knowledge::NotDetected | Knowledge::Known(_) => words.t("fit.unknown_not_detected"),
            Knowledge::Detecting => words.t("fit.unknown_detecting"),
            Knowledge::Incomplete { missing } => words.f(
                "fit.unknown_incomplete",
                &[("missing", &missing_text(words, missing))],
            ),
        }],
    }
}

/// What the detection could not tell, in the language of `words`.
pub(crate) fn missing_text(words: &Words<'_>, missing: &str) -> String {
    match missing {
        "operating system" => words.t("missing.os"),
        "processor architecture" => words.t("missing.arch"),
        "main memory" => words.t("missing.memory"),
        other => other.to_owned(),
    }
}

/// `items` as one list for a sentence: `a`, `a or b`, `a, b or c` in the language.
fn either(words: &Words<'_>, items: &[String]) -> String {
    let or = words.t("fit.or");
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} {or} {last}", rest.join(", ")),
    }
}

/// One reason why an entry does not fit, in the language of `words`.
pub(crate) fn mismatch_text(words: &Words<'_>, mismatch: &Mismatch) -> String {
    let language = words.language();
    match mismatch {
        Mismatch::OperatingSystem { needed, found } => {
            let needed: Vec<String> = needed.iter().map(ToString::to_string).collect();
            words.f(
                "fit.mismatch_os",
                &[
                    ("needed", &either(words, &needed)),
                    ("found", &found.to_string()),
                ],
            )
        }
        Mismatch::Architecture { needed, found } => {
            let needed: Vec<String> = needed.iter().map(ToString::to_string).collect();
            words.f(
                "fit.mismatch_arch",
                &[
                    ("needed", &either(words, &needed)),
                    ("found", &found.to_string()),
                ],
            )
        }
        Mismatch::GraphicsCard { needed } => {
            let needed: Vec<String> = needed.iter().map(ToString::to_string).collect();
            words.f("fit.mismatch_gpu", &[("needed", &either(words, &needed))])
        }
        Mismatch::GraphicsMemory {
            needed_mib,
            found_mib: Some(found_mib),
        } => words.f(
            "fit.mismatch_gpu_memory",
            &[
                ("needed", &numbers::mebibytes(*needed_mib, language)),
                ("found", &numbers::mebibytes(*found_mib, language)),
            ],
        ),
        Mismatch::GraphicsMemory {
            needed_mib,
            found_mib: None,
        } => words.f(
            "fit.mismatch_gpu_memory_unknown",
            &[("needed", &numbers::mebibytes(*needed_mib, language))],
        ),
        Mismatch::Memory {
            needed_mib,
            found_mib,
        } => words.f(
            "fit.mismatch_memory",
            &[
                ("needed", &numbers::mebibytes(*needed_mib, language)),
                ("found", &numbers::mebibytes(*found_mib, language)),
            ],
        ),
        Mismatch::DiskSpace {
            needed_mib,
            free_mib,
        } => words.f(
            "fit.mismatch_disk",
            &[
                ("needed", &numbers::mebibytes(*needed_mib, language)),
                ("free", &numbers::mebibytes(*free_mib, language)),
            ],
        ),
    }
}
