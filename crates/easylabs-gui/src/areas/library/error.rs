//! The errors of the area Library itself. Each kind has a stable code `EL-GUI-3NN`; the
//! errors of components and devices keep their own codes.

/// What went wrong in the area itself.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LibraryError {
    /// The settings file of the area cannot be read; the defaults apply, and the file is
    /// left as it is until a setting changes.
    #[error("the settings of the library cannot be read: {detail}")]
    SettingsUnreadable {
        /// What is wrong.
        detail: String,
    },
    /// The settings of the area could not be written.
    #[error("the settings of the library could not be saved: {detail}")]
    SettingsNotSaved {
        /// What the system reported.
        detail: String,
    },
    /// The files of an entry could not be listed for the preview of a change.
    #[error("the files of \"{id}\" could not be listed: {detail}")]
    PreviewFailed {
        /// The entry.
        id: String,
        /// What the system reported.
        detail: String,
    },
    /// An address from the catalog is not a plain web address, so it is not opened.
    #[error("the address \"{address}\" is not opened: only http and https addresses are")]
    AddressRefused {
        /// The address, with hidden characters written out.
        address: String,
    },
}

impl LibraryError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::SettingsUnreadable { .. } => "EL-GUI-301",
            Self::SettingsNotSaved { .. } => "EL-GUI-302",
            Self::PreviewFailed { .. } => "EL-GUI-303",
            Self::AddressRefused { .. } => "EL-GUI-304",
        }
    }

    /// The fields of the error by name, for its explanation.
    pub(crate) fn fields(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::SettingsUnreadable { detail } | Self::SettingsNotSaved { detail } => {
                vec![("detail", detail.clone())]
            }
            Self::PreviewFailed { id, detail } => {
                vec![("id", id.clone()), ("detail", detail.clone())]
            }
            Self::AddressRefused { address } => vec![("address", address.clone())],
        }
    }
}
