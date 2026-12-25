//! What the library area of the window shows: one row per entry with its state, and the
//! space the library takes. Every text a person reads comes from `easylabs-i18n` under the
//! keys these types name; the catalog only brings names and the short descriptions.

use super::{Hold, LibraryEntry, LibraryKind, Note, Obligation};
use crate::{Checked, Damage, Progress, Reinstall, Remedy};
use serde::Serialize;

/// The step a load is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoadPhase {
    /// The files come from the source.
    Downloading,
    /// Every file is checked once more and put into place.
    Checking,
}

impl LoadPhase {
    /// The key of its text in `easylabs-i18n`.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::Downloading => "library_phase.downloading",
            Self::Checking => "library_phase.checking",
        }
    }
}

/// How far a load has come.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoadProgress {
    /// The step.
    pub phase: LoadPhase,
    /// Files and bytes of the step.
    pub progress: Progress,
}

impl LoadProgress {
    /// The share done, from 0 to 100.
    pub fn percent(&self) -> u8 {
        percent(self.progress.bytes_done, self.progress.bytes_total)
    }
}

fn percent(done: u64, total: u64) -> u8 {
    if total == 0 {
        return 100;
    }
    let share = u128::from(done.min(total)) * 100 / u128::from(total);
    u8::try_from(share).unwrap_or(100)
}

/// The state of an entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LibraryState {
    /// Listed, but not released for loading: a value is not verified at the source yet, or
    /// the publisher wants an account or consent. Nothing can be loaded.
    NotReleased {
        /// Why.
        holds: Vec<Hold>,
    },
    /// Not loaded. `partial_bytes` came in an earlier attempt and stay for the next one.
    NotLoaded {
        /// Bytes that are already here.
        partial_bytes: u64,
    },
    /// Being loaded now.
    Loading {
        /// How far it has come.
        progress: LoadProgress,
    },
    /// Loaded; every file had its size and checksum when it was put into place, and no
    /// check found one changed since.
    Present {
        /// The revision that is here.
        revision: String,
        /// Whether its files are as they were when their checksums last matched. Either
        /// way they are checked again before every use.
        checked: Checked,
    },
    /// The folder of the entry is not complete or was changed. What loading again and
    /// deleting do for it, the remedy of its row says ([`LibraryRow::remedy`]).
    Damaged {
        /// What is wrong.
        damage: Damage,
    },
    /// Loaded, and the catalog now lists another revision, verified, that can be loaded.
    UpdateAvailable {
        /// The revision that is here.
        installed: String,
        /// The revision the catalog lists.
        offered: String,
    },
}

impl LibraryState {
    /// The key of its name in `easylabs-i18n`.
    pub fn text_key(&self) -> &'static str {
        match self {
            Self::NotReleased { .. } => "library_state.not_released",
            Self::NotLoaded { .. } => "library_state.not_loaded",
            Self::Loading { .. } => "library_state.loading",
            Self::Present {
                checked: Checked::NotSince,
                ..
            } => "library_state.present_unchecked",
            Self::Present { .. } => "library_state.present",
            Self::Damaged { .. } => "library_state.damaged",
            Self::UpdateAvailable { .. } => "library_state.update_available",
        }
    }

    /// The key of the sentence that explains it, in `easylabs-i18n`.
    pub fn hint_key(&self) -> &'static str {
        match self {
            Self::NotReleased { .. } => "library_state_hint.not_released",
            Self::NotLoaded { partial_bytes } if *partial_bytes > 0 => {
                "library_state_hint.not_loaded_partial"
            }
            Self::NotLoaded { .. } => "library_state_hint.not_loaded",
            Self::Loading { .. } => "library_state_hint.loading",
            Self::Present {
                checked: Checked::NotSince,
                ..
            } => "library_state_hint.present_unchecked",
            Self::Present { .. } => "library_state_hint.present",
            Self::Damaged { .. } => "library_state_hint.damaged",
            Self::UpdateAvailable { .. } => "library_state_hint.update_available",
        }
    }

    /// Whether a click on "load" starts something: the entry is released and not being
    /// loaded or already here in the listed revision.
    pub fn can_load(&self) -> bool {
        matches!(
            self,
            Self::NotLoaded { .. } | Self::Damaged { .. } | Self::UpdateAvailable { .. }
        )
    }

    /// Whether "delete" frees something.
    pub fn can_delete(&self, used_bytes: u64) -> bool {
        match self {
            Self::Loading { .. } => false,
            Self::Present { .. } | Self::Damaged { .. } | Self::UpdateAvailable { .. } => true,
            Self::NotLoaded { .. } | Self::NotReleased { .. } => used_bytes > 0,
        }
    }
}

/// What a look at the source found out about its revision.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceCheck {
    /// Not looked at in this session.
    #[default]
    Unchecked,
    /// The source offers the revision the catalog lists.
    Current,
    /// The source offers another revision now. It is not loaded: only a revision the
    /// catalog lists with its checksums is. A later catalog may list it.
    Moved {
        /// The revision the source offers now.
        revision: String,
    },
    /// The look failed.
    Failed {
        /// The code of the error.
        code: String,
    },
}

impl SourceCheck {
    /// The key of its text in `easylabs-i18n`.
    pub fn text_key(&self) -> &'static str {
        match self {
            Self::Unchecked => "library_source.unchecked",
            Self::Current => "library_source.current",
            Self::Moved { .. } => "library_source.moved",
            Self::Failed { .. } => "library_source.failed",
        }
    }
}

/// One row of the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryRow {
    /// The entry as the catalog lists it: name, kind, publisher, source, licence, files,
    /// size, summary and notes.
    pub entry: LibraryEntry,
    /// Its state.
    pub state: LibraryState,
    /// What the last look at the source found.
    pub source: SourceCheck,
    /// The space it takes on disk: its files and what came of an unfinished load.
    pub used_bytes: u64,
    /// The free space loading the listed revision asks for now, as [`Library::load`] counts
    /// it: what is still to load and the reserve that has to stay free. `None` while the
    /// entry is not released for loading.
    ///
    /// [`Library::load`]: crate::Library::load
    pub needed_bytes: Option<u64>,
    /// What loading the listed revision and deleting do for it now; `remove` counts what
    /// an unfinished load left, which deleting clears too.
    pub remedy: Remedy,
}

impl LibraryRow {
    /// Whether a click on "load" starts something that puts the listed revision in place:
    /// the state allows it, the entry is released, also when an earlier version of it is
    /// on disk, and nothing stands in the way that EasyLabs may not move.
    pub fn can_load(&self) -> bool {
        self.state.can_load() && self.entry.is_released() && self.remedy.install_cures()
    }

    /// Whether "delete" frees something.
    pub fn can_delete(&self) -> bool {
        self.state.can_delete(self.used_bytes) && self.remedy.remove
    }

    /// The key of the sentence that explains the state and what can be done about it, in
    /// `easylabs-i18n`. The sentences of a remedy take `{paths}`, `{installed_from}`,
    /// `{current}` and `{detail}`; see [`LibraryRow::hint_paths`].
    pub fn hint_key(&self) -> &'static str {
        let offers = matches!(
            self.state,
            LibraryState::Damaged { .. } | LibraryState::UpdateAvailable { .. }
        );
        match &self.remedy.install {
            Reinstall::MoveAway { .. } if offers => "library_remedy.move_away",
            Reinstall::NewerCatalog { .. } if offers => "library_remedy.newer_catalog",
            Reinstall::Stuck { .. } if offers => "library_remedy.stuck",
            Reinstall::Ready { set_aside }
                if matches!(self.state, LibraryState::Damaged { .. }) =>
            {
                if !set_aside.is_empty() {
                    "library_remedy.set_aside"
                } else if self.remedy.remove {
                    self.state.hint_key()
                } else {
                    // Deleting would delete nothing: only loading puts it right.
                    "library_remedy.load"
                }
            }
            _ => self.state.hint_key(),
        }
    }

    /// The paths a sentence of a remedy names: what is moved aside, or what the person has
    /// to move. Empty for every other sentence.
    pub fn hint_paths(&self) -> &[String] {
        match &self.remedy.install {
            Reinstall::Ready { set_aside } => set_aside,
            Reinstall::MoveAway { paths } => paths,
            Reinstall::NewerCatalog { .. } | Reinstall::Stuck { .. } => &[],
        }
    }
}

/// The whole library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryView {
    /// The revision of the catalog.
    pub catalog_revision: u64,
    /// One row per entry, in catalog order.
    pub rows: Vec<LibraryRow>,
    /// The space all entries take together.
    pub used_bytes: u64,
}

impl LibraryKind {
    /// The key of its name in `easylabs-i18n`.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::Model => "library_kind.model",
            Self::Tokenizer => "library_kind.tokenizer",
            Self::Dataset => "library_kind.dataset",
        }
    }
}

impl Note {
    /// The key of its text in `easylabs-i18n`.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::LearningOnly => "library_note.learning_only",
            Self::RequiresAccount => "library_note.requires_account",
            Self::RequiresConsent => "library_note.requires_consent",
            Self::UserGeneratedContent => "library_note.user_generated_content",
            Self::SyntheticContent => "library_note.synthetic_content",
            Self::ValidationPart => "library_note.validation_part",
            Self::GzipCompressed => "library_note.gzip_compressed",
            Self::NeedsLoaderSupport => "library_note.needs_loader_support",
        }
    }
}

impl Obligation {
    /// The key of its text in `easylabs-i18n`.
    pub fn text_key(self) -> &'static str {
        match self {
            Self::Attribution => "library_obligation.attribution",
            Self::IncludeLicense => "library_obligation.include_license",
            Self::StateChanges => "library_obligation.state_changes",
            Self::ShareAlike => "library_obligation.share_alike",
        }
    }
}

impl Hold {
    /// The key of its text in `easylabs-i18n`; the texts of a file take `{path}`.
    pub fn text_key(&self) -> &'static str {
        match self {
            Self::RevisionUnverified => "library_hold.revision_unverified",
            Self::SizeUnverified { .. } => "library_hold.size_unverified",
            Self::ChecksumUnverified { .. } => "library_hold.checksum_unverified",
            Self::AccountAtPublisher => "library_hold.account_at_publisher",
            Self::ConsentAtPublisher => "library_hold.consent_at_publisher",
        }
    }
}

/// Every key of `easylabs-i18n` the library names, for a test that they all exist.
pub fn library_text_keys() -> Vec<&'static str> {
    let holds = [
        Hold::RevisionUnverified,
        Hold::SizeUnverified {
            path: String::new(),
        },
        Hold::ChecksumUnverified {
            path: String::new(),
        },
        Hold::AccountAtPublisher,
        Hold::ConsentAtPublisher,
    ];
    let states = [
        LibraryState::NotReleased { holds: Vec::new() },
        LibraryState::NotLoaded { partial_bytes: 0 },
        LibraryState::NotLoaded { partial_bytes: 1 },
        LibraryState::Present {
            revision: String::new(),
            checked: Checked::Unchanged,
        },
        LibraryState::Present {
            revision: String::new(),
            checked: Checked::NotSince,
        },
        LibraryState::Damaged {
            damage: Damage::MissingReceipt,
        },
        LibraryState::UpdateAvailable {
            installed: String::new(),
            offered: String::new(),
        },
    ];
    let sources = [
        SourceCheck::Unchecked,
        SourceCheck::Current,
        SourceCheck::Moved {
            revision: String::new(),
        },
        SourceCheck::Failed {
            code: String::new(),
        },
    ];
    let mut keys: Vec<&'static str> = Vec::new();
    keys.extend(holds.iter().map(Hold::text_key));
    for state in &states {
        keys.push(state.text_key());
        keys.push(state.hint_key());
    }
    keys.extend(["library_state.loading", "library_state_hint.loading"]);
    keys.extend(REMEDY_TEXTS);
    keys.extend(sources.iter().map(SourceCheck::text_key));
    keys.extend(
        [
            LibraryKind::Model,
            LibraryKind::Tokenizer,
            LibraryKind::Dataset,
        ]
        .map(LibraryKind::text_key),
    );
    keys.extend(
        [
            Note::LearningOnly,
            Note::RequiresAccount,
            Note::RequiresConsent,
            Note::UserGeneratedContent,
            Note::SyntheticContent,
            Note::ValidationPart,
            Note::GzipCompressed,
            Note::NeedsLoaderSupport,
        ]
        .map(Note::text_key),
    );
    keys.extend(
        [
            Obligation::Attribution,
            Obligation::IncludeLicense,
            Obligation::StateChanges,
            Obligation::ShareAlike,
        ]
        .map(Obligation::text_key),
    );
    keys.extend([LoadPhase::Downloading, LoadPhase::Checking].map(LoadPhase::text_key));
    keys.extend(LIBRARY_TEXTS);
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// The keys of the sentences of [`LibraryRow::hint_key`] about what can be done.
const REMEDY_TEXTS: [&str; 5] = [
    "library_remedy.load",
    "library_remedy.set_aside",
    "library_remedy.move_away",
    "library_remedy.newer_catalog",
    "library_remedy.stuck",
];

/// The keys of the fixed texts of the library area: what it is, what a licence asks for, buttons,
/// the question before a load, and why something cannot be loaded.
pub const LIBRARY_TEXTS: [&str; 7] = [
    "library.intro",
    "library.license",
    "library.obligations",
    "library.delete",
    "library.check_source",
    "library.consent_question",
    "library.not_released_note",
];
