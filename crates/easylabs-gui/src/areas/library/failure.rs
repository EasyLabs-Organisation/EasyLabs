//! Everything that can go wrong in the area, as one value that becomes a message card:
//! a title, what happened, why, what to do, the code, and the technical text.

use super::{error::LibraryError, fit::mismatch_text, words::Words};
use crate::GuiError;
use easylabs_components::{
    CatalogError, Damage, InstallError, LibraryError as ModelsError, RemoveError, SourceError,
    StoreError, UpdateError, VerifyError,
};
use easylabs_egui_kit::{CardContent, Severity};
use easylabs_workbench::CoreFailure;

/// Something that went wrong, with its typed error.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Failure {
    /// Installing, updating or repairing.
    Install(InstallError),
    /// Removing.
    Remove(RemoveError),
    /// Loading the catalog of the source.
    Update(UpdateError),
    /// Opening the folder of the components.
    Store(StoreError),
    /// The catalog that ships, under the bounds in force.
    Catalog(CatalogError),
    /// Checking the files of an entry.
    Verify(VerifyError),
    /// The area itself.
    Library(LibraryError),
    /// The library of models and datasets.
    Models(ModelsError),
    /// The opener of the window.
    Opener(GuiError),
    /// The background task itself (for example a panic inside it).
    Task(CoreFailure),
}

/// The values of a list, joined for a text.
fn list(items: &[String]) -> String {
    items
        .iter()
        .map(|item| format!("“{item}”"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What is wrong with an installation, in the language of `words`.
pub(crate) fn damage_text(words: &Words<'_>, damage: &Damage) -> String {
    match damage {
        Damage::Unfinished => words.t("damage.unfinished"),
        Damage::NotAFolder => words.t("damage.not_a_folder"),
        Damage::MissingReceipt => words.t("damage.missing_receipt"),
        Damage::InvalidReceipt { detail } => {
            words.f("damage.invalid_receipt", &[("detail", detail)])
        }
        Damage::MissingFile { path } => words.f("damage.missing_file", &[("path", path)]),
        Damage::WrongSize {
            path,
            expected,
            found,
        } => words.f(
            "damage.wrong_size",
            &[
                ("path", path),
                ("expected", &expected.to_string()),
                ("found", &found.to_string()),
            ],
        ),
        Damage::Unreadable { detail } => words.f("damage.unreadable", &[("detail", detail)]),
        Damage::Changed { paths } => words.f("damage.changed", &[("paths", &paths.join(", "))]),
    }
}

fn source_fields(error: &SourceError) -> Vec<(&'static str, String)> {
    match error {
        SourceError::NotFound { what } => vec![("what", what.clone())],
        SourceError::Io { what, detail } => {
            vec![("what", what.clone()), ("detail", detail.clone())]
        }
        SourceError::Refused { what, reason } => {
            vec![("what", what.clone()), ("reason", reason.clone())]
        }
    }
}

fn catalog_fields(error: &CatalogError) -> Vec<(&'static str, String)> {
    match error {
        CatalogError::TooLarge { limit } => vec![("limit", limit.to_string())],
        CatalogError::Syntax { detail }
        | CatalogError::Format { detail }
        | CatalogError::NotWritable { detail } => vec![("detail", detail.clone())],
        CatalogError::UnsupportedSchemaVersion { found, supported } => vec![
            ("found", found.to_string()),
            ("supported", supported.to_string()),
        ],
        CatalogError::Invalid { field, reason } => {
            vec![("field", field.clone()), ("reason", reason.clone())]
        }
        CatalogError::Path { field, fault } => {
            vec![("field", field.clone()), ("fault", fault.to_string())]
        }
        CatalogError::Name { field, fault } => {
            vec![("field", field.clone()), ("fault", fault.to_string())]
        }
        CatalogError::DuplicateEntry { id } => vec![("id", id.clone())],
        CatalogError::DuplicatePath { entry, path, other } => vec![
            ("entry", entry.clone()),
            ("path", path.clone()),
            ("other", other.clone()),
        ],
        CatalogError::UnknownDependency { entry, dependency } => {
            vec![("entry", entry.clone()), ("dependency", dependency.clone())]
        }
        CatalogError::DependencyCycle { entries } => vec![("entries", entries.join(" -> "))],
    }
}

fn install_fields(words: &Words<'_>, error: &InstallError) -> Vec<(&'static str, String)> {
    use InstallError as E;
    match error {
        E::UnknownEntry { id }
        | E::NotYetAvailable { id }
        | E::Busy { id }
        | E::InUse { id }
        | E::Cancelled { id } => vec![("id", id.clone())],
        E::NotSuitable { id, mismatches } => {
            let reasons: Vec<String> = mismatches
                .iter()
                .map(|mismatch| mismatch_text(words, mismatch))
                .collect();
            vec![("id", id.clone()), ("mismatches", reasons.join("; "))]
        }
        E::MissingDependencies { id, missing } => {
            vec![("id", id.clone()), ("missing", list(missing))]
        }
        E::LengthMismatch {
            path,
            expected,
            announced,
        } => vec![
            ("path", path.clone()),
            ("expected", expected.to_string()),
            ("announced", announced.to_string()),
        ],
        E::TooLarge { path, expected } => {
            vec![("path", path.clone()), ("expected", expected.to_string())]
        }
        E::Truncated {
            path,
            expected,
            received,
        } => vec![
            ("path", path.clone()),
            ("expected", expected.to_string()),
            ("received", received.to_string()),
        ],
        E::ChecksumMismatch {
            path,
            expected,
            found,
        } => vec![
            ("path", path.clone()),
            ("expected", expected.clone()),
            ("found", found.clone()),
        ],
        E::Io {
            operation,
            path,
            detail,
        } => vec![
            ("operation", (*operation).to_owned()),
            ("path", path.clone()),
            ("detail", detail.clone()),
        ],
        E::WouldReplace { id, paths } => vec![("id", id.clone()), ("paths", list(paths))],
        E::Unfinished { id, detail }
        | E::ReceiptNotReadable { id, detail }
        | E::SpaceUnknown { id, detail } => {
            vec![("id", id.clone()), ("detail", detail.clone())]
        }
        E::OlderCatalog {
            id,
            installed_from,
            current,
        } => vec![
            ("id", id.clone()),
            ("installed_from", installed_from.to_string()),
            ("current", current.to_string()),
        ],
        E::Source(error) => source_fields(error),
        E::OfferChanged { id, agreed, listed } => vec![
            ("id", id.clone()),
            ("agreed", agreed.clone()),
            ("listed", listed.clone()),
        ],
    }
}

fn remove_fields(error: &RemoveError) -> Vec<(&'static str, String)> {
    use RemoveError as E;
    match error {
        E::InvalidId { id, fault } => vec![("id", id.clone()), ("fault", fault.to_string())],
        E::NotInstalled { id } | E::Busy { id } | E::InUse { id } | E::NotAFolder { id } => {
            vec![("id", id.clone())]
        }
        E::RequiredBy { id, dependents } => {
            vec![("id", id.clone()), ("dependents", list(dependents))]
        }
        E::Unfinished { id, detail } => vec![("id", id.clone()), ("detail", detail.clone())],
        E::Io {
            operation,
            path,
            detail,
        } => vec![
            ("operation", (*operation).to_owned()),
            ("path", path.clone()),
            ("detail", detail.clone()),
        ],
    }
}

fn verify_fields(words: &Words<'_>, error: &VerifyError) -> Vec<(&'static str, String)> {
    match error {
        VerifyError::NotInstalled { id } | VerifyError::Busy { id } => vec![("id", id.clone())],
        VerifyError::Damaged { id, damage } => {
            vec![("id", id.clone()), ("damage", damage_text(words, damage))]
        }
        VerifyError::ChecksumMismatch {
            path,
            expected,
            found,
        } => vec![
            ("path", path.clone()),
            ("expected", expected.clone()),
            ("found", found.clone()),
        ],
        VerifyError::Io { path, detail } => {
            vec![("path", path.clone()), ("detail", detail.clone())]
        }
        VerifyError::InvalidId { id, fault } => {
            vec![("id", id.clone()), ("fault", fault.to_string())]
        }
        VerifyError::NotNoted { found, detail } => {
            // What the check found first, then why it could not be written down.
            let mut fields = verify_fields(words, found);
            fields.push(("found_code", found.code().to_owned()));
            fields.push(("detail", detail.clone()));
            fields
        }
    }
}

fn models_fields(words: &Words<'_>, error: &ModelsError) -> Vec<(&'static str, String)> {
    use ModelsError as E;
    match error {
        E::UnknownEntry { id }
        | E::NotReleased { id, .. }
        | E::OfferChanged { id }
        | E::Cancelled { id } => vec![("id", id.clone())],
        E::EntryTooLarge { id, bytes, limit } => vec![
            ("id", id.clone()),
            ("bytes", bytes.to_string()),
            ("limit", limit.to_string()),
        ],
        E::NotEnoughSpace { needed, available } => vec![
            ("needed", super::numbers::size(*needed, words.language())),
            (
                "available",
                super::numbers::size(*available, words.language()),
            ),
        ],
        E::SpaceUnknown { detail } => vec![("detail", detail.clone())],
        E::AddressRefused { address, reason } => {
            vec![("address", address.clone()), ("reason", reason.clone())]
        }
        E::RedirectRefused { host } => vec![("host", host.clone())],
        E::TooManyRedirects { limit } => vec![("limit", limit.to_string())],
        E::Status { address, status } => {
            vec![("address", address.clone()), ("status", status.to_string())]
        }
        E::LengthMismatch {
            path,
            expected,
            announced,
        } => vec![
            ("path", path.clone()),
            ("expected", expected.to_string()),
            ("announced", announced.to_string()),
        ],
        E::LengthMissing { path } | E::StorageFull { path } => vec![("path", path.clone())],
        E::RangeMismatch { path, detail } => {
            vec![("path", path.clone()), ("detail", detail.clone())]
        }
        E::TooLong { path, expected } => {
            vec![("path", path.clone()), ("expected", expected.to_string())]
        }
        E::Interrupted {
            path,
            received,
            expected,
            detail,
        } => vec![
            ("path", path.clone()),
            ("received", received.to_string()),
            ("expected", expected.to_string()),
            ("detail", detail.clone()),
        ],
        E::ChecksumMismatch {
            path,
            expected,
            found,
        } => vec![
            ("path", path.clone()),
            ("expected", expected.clone()),
            ("found", found.clone()),
        ],
        E::Transport { address, detail } | E::BadAnswer { address, detail } => {
            vec![("address", address.clone()), ("detail", detail.clone())]
        }
        E::Io {
            operation,
            path,
            detail,
        } => vec![
            ("operation", (*operation).to_owned()),
            ("path", path.clone()),
            ("detail", detail.clone()),
        ],
        E::Catalog(error) => catalog_fields(error),
        E::Store(StoreError::Io {
            operation,
            path,
            detail,
        }) => vec![
            ("operation", (*operation).to_owned()),
            ("path", path.clone()),
            ("detail", detail.clone()),
        ],
        E::Install(error) => install_fields(words, error),
        E::Remove(error) => remove_fields(error),
    }
}

impl Failure {
    /// The stable code of the error.
    pub(crate) fn code(&self) -> String {
        match self {
            Self::Install(error) => error.code().to_owned(),
            Self::Remove(error) => error.code().to_owned(),
            Self::Update(error) => error.code().to_owned(),
            Self::Store(error) => error.code().to_owned(),
            Self::Catalog(error) => error.code().to_owned(),
            Self::Verify(error) => error.code().to_owned(),
            Self::Library(error) => error.code().to_owned(),
            Self::Models(error) => error.code().to_owned(),
            Self::Opener(error) => error.code().to_owned(),
            Self::Task(failure) => failure.code.clone(),
        }
    }

    /// The fields of the error by name, as its explanation uses them.
    fn fields(&self, words: &Words<'_>) -> Vec<(&'static str, String)> {
        match self {
            Self::Install(error) => install_fields(words, error),
            Self::Remove(error) => remove_fields(error),
            Self::Update(UpdateError::Source(error)) => source_fields(error),
            Self::Update(UpdateError::Catalog(error)) | Self::Catalog(error) => {
                catalog_fields(error)
            }
            Self::Update(UpdateError::Older { current, offered }) => vec![
                ("current", current.to_string()),
                ("offered", offered.to_string()),
            ],
            Self::Update(UpdateError::Conflict { revision }) => {
                vec![("revision", revision.to_string())]
            }
            Self::Update(UpdateError::Store { path, detail }) => {
                vec![("path", path.clone()), ("detail", detail.clone())]
            }
            Self::Store(StoreError::Io {
                operation,
                path,
                detail,
            }) => vec![
                ("operation", (*operation).to_owned()),
                ("path", path.clone()),
                ("detail", detail.clone()),
            ],
            Self::Verify(error) => verify_fields(words, error),
            Self::Library(error) => error.fields(),
            Self::Models(error) => models_fields(words, error),
            Self::Opener(GuiError::OpenerFailed { reason, .. }) => {
                vec![("reason", reason.clone())]
            }
            Self::Opener(GuiError::PageNotOpened { address, .. }) => {
                vec![("address", address.clone())]
            }
            Self::Opener(_) | Self::Task(_) => Vec::new(),
        }
    }

    /// The technical text of the error, as the crate that made it words it.
    fn technical(&self) -> String {
        match self {
            Self::Install(error) => error.to_string(),
            Self::Remove(error) => error.to_string(),
            Self::Update(error) => error.to_string(),
            Self::Store(error) => error.to_string(),
            Self::Catalog(error) => error.to_string(),
            Self::Verify(error) => error.to_string(),
            Self::Library(error) => error.to_string(),
            Self::Models(error) => error.to_string(),
            // The opener names the address it was given, and a folder by its own name;
            // nothing else of the system.
            Self::Opener(error) => error.to_string(),
            Self::Task(failure) => failure.message.clone(),
        }
    }

    /// What the person can copy to open it themselves, with the key of the label of the
    /// button for it: the address of a web page or the path of a folder that did not open.
    pub(crate) fn copy(&self) -> Option<(&'static str, String)> {
        let Self::Opener(error) = self else {
            return None;
        };
        let label = match error {
            GuiError::PageNotOpened { .. } => "action.copy_address",
            _ => "action.copy_path",
        };
        error.copyable().map(|text| (label, text))
    }

    /// Whether the failure is a cancel the user asked for, which is no error.
    pub(crate) fn is_cancel(&self) -> bool {
        matches!(
            self,
            Self::Install(InstallError::Cancelled { .. })
                | Self::Models(ModelsError::Cancelled { .. })
        )
    }

    /// The message card of the failure, with `title` as its headline and `actions` as
    /// its buttons.
    pub(crate) fn card(
        &self,
        words: &Words<'_>,
        title: String,
        actions: Vec<String>,
    ) -> CardContent {
        let code = self.code();
        let fields = self.fields(words);
        let borrowed: Vec<(&str, &str)> = fields
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let explanation = words.explain(&code, &borrowed);
        CardContent {
            severity: if self.is_cancel() {
                Severity::Info
            } else {
                Severity::Error
            },
            title,
            what: super::shown::visible(&explanation.what, true),
            why: super::shown::visible(&explanation.why, true),
            fix: super::shown::visible(&explanation.fix, true),
            code,
            technical: super::shown::visible(&self.technical(), true),
            actions,
        }
    }
}
