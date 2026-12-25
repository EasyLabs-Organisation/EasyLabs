//! Which profile is in effect for a project folder: decided by the user on this machine,
//! never by a file in the folder.
//!
//! A project folder can come from anywhere, and every file in it can be written by hand.
//! What a file says about profiles is therefore only a wish ([`RequestedProfile`]). What
//! applies is an [`EffectiveProfile`], which needs the decision of the user on this machine
//! ([`ProjectTrust`]) and, for a run in the free profile, the user's confirmation of that
//! very run ([`FreeConfirmation`]). Both decisions are kept outside the project folder, in
//! the settings of the user, and none of these types can be read from a file.

use crate::{Hardware, Limits, SafetyProfile};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The profile a project file asks for.
///
/// It is a wish of whoever wrote the file and has no limits of its own; only
/// [`EffectiveProfile::decide`] turns it into limits, together with the decision of the
/// user. It is written in a file as the profile itself, for example `"standard"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestedProfile(SafetyProfile);

impl RequestedProfile {
    /// A request for `profile`.
    pub const fn new(profile: SafetyProfile) -> Self {
        Self(profile)
    }

    /// The profile that is asked for. It is not in effect by itself.
    pub fn wish(&self) -> SafetyProfile {
        self.0
    }
}

/// What the user on this machine has decided about one project folder.
///
/// The decision is kept in the settings of the user, outside the project folder and bound
/// to its path. A folder the user has not decided about is [`ProjectTrust::ReadOnly`]: a
/// downloaded folder opens that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTrust {
    /// The folder is open for reading only: everything in it can be seen, nothing runs.
    ReadOnly,
    /// The user allows runs in the folder, up to the profile `up_to`.
    Approved {
        /// The freest profile the user allows for the folder.
        up_to: SafetyProfile,
    },
}

/// One run, as the user's confirmation of the free profile names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunIdentity {
    /// The project folder, as the settings of the user name it.
    pub project: PathBuf,
    /// The name of the run.
    pub run_id: String,
    /// The fingerprint of the recipe of the run.
    pub recipe_sha256: String,
}

/// The user's confirmation that one run may use the free profile.
///
/// It is given in the window of the program, kept in the settings of the user and holds
/// for one project folder, one run and one recipe. A run manifest only repeats it in its
/// field `free_profile_confirmed`; that field confirms nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeConfirmation {
    run: RunIdentity,
}

impl FreeConfirmation {
    /// Records that the user confirmed the free profile for `run`.
    ///
    /// Only the code that asks the user may call this, never code that reads a file of a
    /// project folder.
    pub fn given_by_user(run: RunIdentity) -> Self {
        Self { run }
    }

    /// The run the confirmation is for.
    pub fn run(&self) -> &RunIdentity {
        &self.run
    }
}

/// Why a run may not start under the profile in effect. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrustError {
    /// The project folder is open for reading only.
    #[error(
        "the project folder is open for reading only; running needs the approval of the user \
         on this machine"
    )]
    ReadOnly,
    /// The free profile is in effect, and the user has not confirmed it for this run.
    #[error(
        "the run \"{run_id}\" needs the user's confirmation of the free profile for this \
         project, this run and this recipe"
    )]
    FreeNotConfirmed {
        /// The run.
        run_id: String,
    },
}

impl TrustError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ReadOnly => "EL-IR-321",
            Self::FreeNotConfirmed { .. } => "EL-IR-322",
        }
    }
}

/// The limits to open a project folder with, before anything in it is known: those of the
/// standard profile on this machine.
///
/// `easylabs.toml` itself is read under these limits, and so is every file of a folder the
/// user has not approved. They are bounded on every machine and do not depend on any file.
pub fn opening_limits(hardware: &Hardware) -> Limits {
    SafetyProfile::Standard.limits(hardware)
}

/// How free a profile is: the stricter of two profiles has the smaller rank.
fn rank(profile: SafetyProfile) -> u8 {
    match profile {
        SafetyProfile::Learning => 0,
        SafetyProfile::Standard => 1,
        SafetyProfile::Free => 2,
    }
}

/// The profile in effect for one project folder.
///
/// The only way to one is [`EffectiveProfile::decide`], which needs the decision of the
/// user; the type cannot be read from a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectiveProfile {
    /// The profile runs use; `None` while the folder is open for reading only.
    profile: Option<SafetyProfile>,
}

impl EffectiveProfile {
    /// Decides the profile in effect: the stricter of what the file asks for and what the
    /// user allows. A folder open for reading only has no profile for runs.
    pub fn decide(requested: RequestedProfile, trust: ProjectTrust) -> Self {
        let profile = match trust {
            ProjectTrust::ReadOnly => None,
            ProjectTrust::Approved { up_to } => {
                let wish = requested.wish();
                Some(if rank(wish) <= rank(up_to) {
                    wish
                } else {
                    up_to
                })
            }
        };
        Self { profile }
    }

    /// The profile runs use, or `None` while the folder is open for reading only.
    pub fn profile(&self) -> Option<SafetyProfile> {
        self.profile
    }

    /// The limits to read and check the files of the folder with.
    ///
    /// These are the [`opening_limits`], unless the user allows the free profile and the
    /// project asks for it; then they are those of the free profile.
    pub fn reading_limits(&self, hardware: &Hardware) -> Limits {
        match self.profile {
            Some(SafetyProfile::Free) => SafetyProfile::Free.limits(hardware),
            _ => opening_limits(hardware),
        }
    }

    /// The limits `run` may use, on a machine with `hardware`.
    ///
    /// A folder open for reading only runs nothing. The free profile also needs the user's
    /// `confirmation` for this project folder, this run and this recipe.
    pub fn run_limits(
        &self,
        hardware: &Hardware,
        run: &RunIdentity,
        confirmation: Option<&FreeConfirmation>,
    ) -> Result<Limits, TrustError> {
        let profile = self.profile.ok_or(TrustError::ReadOnly)?;
        let confirmed = confirmation.is_some_and(|given| given.run() == run);
        if profile.requires_confirmation() && !confirmed {
            return Err(TrustError::FreeNotConfirmed {
                run_id: run.run_id.clone(),
            });
        }
        Ok(profile.limits(hardware))
    }
}
