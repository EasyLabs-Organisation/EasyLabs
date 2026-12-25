//! Whether the Colab way is set up: only with a sign-in client the person made in their
//! own Google Cloud project. This crate carries no client of its own and asks nothing of
//! the network to find out.

use crate::{OAuthClient, RemoteError};
use std::path::Path;

/// What the interface shows for Colab before anything else happens.
#[derive(Debug, Clone)]
pub enum ColabSetup {
    /// No client file was given, or the file is not there: Colab is not set up. Nothing
    /// is sent anywhere.
    NotSetUp,
    /// A client file is there but cannot be used ([`RemoteError::ClientNotConfigured`]).
    Unusable(RemoteError),
    /// The client of the person, ready for a [`ColabConfig`](crate::ColabConfig).
    Ready(OAuthClient),
}

impl ColabSetup {
    /// Looks at the client file the person chose (`None` if they chose none), at most
    /// `max_bytes` long. Reads only that file; makes no request.
    pub fn from_client_file(file: Option<&Path>, max_bytes: u64) -> Self {
        let Some(file) = file else {
            return Self::NotSetUp;
        };
        if !file.exists() {
            return Self::NotSetUp;
        }
        match OAuthClient::load(file, max_bytes) {
            Ok(client) => Self::Ready(client),
            Err(error) => Self::Unusable(error),
        }
    }

    /// Whether Colab can be used.
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }
}
