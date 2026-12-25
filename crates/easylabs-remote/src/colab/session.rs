//! The sign-in of a [`ColabRuntime`]: the browser flow, the tokens, signing out.

use super::ColabRuntime;
use crate::{
    AccountStatus, Cancel, RemoteError, Secret, SignInStep, SignInUi, Tier, TokenStore,
    cancel::pause,
    endpoint::encode_form,
    http::Method,
    oauth::{AccessToken, Grant, LoopbackReply, Pkce, Receiver, TokenEndpoint},
    random,
};

/// The tokens of the person.
///
/// The token store is the one truth about the sign-in: several runtimes (windows) may share
/// it, so it is read again before each use, and an entry is deleted only while it is still
/// the one this runtime read.
pub(super) struct Session {
    store: Box<dyn TokenStore>,
    /// The stored form of `grant`, exactly as it was read or written.
    stored: Option<Secret>,
    grant: Option<Grant>,
    pub(super) access: Option<AccessToken>,
}

impl Session {
    pub(super) fn new(store: Box<dyn TokenStore>) -> Self {
        Self {
            store,
            stored: None,
            grant: None,
            access: None,
        }
    }

    /// Forgets the sign-in in this runtime only.
    fn clear(&mut self) {
        self.stored = None;
        self.grant = None;
        self.access = None;
    }
}

impl ColabRuntime {
    /// The stored grant, read from the store again. Another window may have signed out or
    /// in meanwhile: then the grant and access token held here are dropped or replaced.
    fn grant(&mut self) -> Result<Option<&Grant>, RemoteError> {
        let Some(stored) = self.session.store.load(&self.config.store_key)? else {
            self.session.clear();
            return Ok(None);
        };
        if self.session.stored.as_ref() != Some(&stored) {
            self.session.clear();
            self.session.grant = Some(Grant::from_stored(&stored)?);
            self.session.stored = Some(stored);
        }
        Ok(self.session.grant.as_ref())
    }

    /// Forgets the sign-in `read` here and in the store; a different sign-in that another
    /// window stored meanwhile is kept, also one stored in the very moment of the delete
    /// (the store compares and deletes in one step).
    pub(super) fn forget(&mut self, read: &Secret) -> Result<(), RemoteError> {
        self.session.clear();
        self.session.store.delete_if(&self.config.store_key, read)?;
        Ok(())
    }

    /// An access token that lasts at least `token_refresh_margin` more, renewed if needed.
    pub(super) fn bearer(&mut self) -> Result<Secret, RemoteError> {
        if self.grant()?.is_none() {
            return Err(RemoteError::NotSignedIn);
        }
        let margin = self.limits.token_refresh_margin;
        if let Some(access) = &self.session.access
            && access.expires_at > self.clock.now() + margin
        {
            return Ok(access.token.clone());
        }
        let (renewed, read) = match (&self.session.grant, &self.session.stored) {
            (Some(grant), Some(read)) => (
                TokenEndpoint {
                    client: &self.config.client,
                    http: &self.http,
                    clock: &*self.clock,
                }
                .refresh(grant),
                read.clone(),
            ),
            _ => return Err(RemoteError::NotSignedIn),
        };
        match renewed {
            Ok(access) => {
                let token = access.token.clone();
                self.session.access = Some(access);
                Ok(token)
            }
            Err(RemoteError::SignInExpired) => {
                self.forget(&read)?;
                Err(RemoteError::SignInExpired)
            }
            Err(other) => Err(other),
        }
    }

    pub(super) fn account_status(&mut self, cancel: &Cancel) -> Result<AccountStatus, RemoteError> {
        if self.grant()?.is_none() {
            return Ok(AccountStatus {
                signed_in: false,
                tier: None,
            });
        }
        match self.tier(cancel) {
            Ok(tier) => Ok(AccountStatus {
                signed_in: true,
                tier: Some(tier),
            }),
            Err(RemoteError::SignInExpired | RemoteError::NotSignedIn) => Ok(AccountStatus {
                signed_in: false,
                tier: None,
            }),
            Err(other) => Err(other),
        }
    }

    fn tier(&mut self, cancel: &Cancel) -> Result<Tier, RemoteError> {
        let answer = self.api(Method::Get, "v1beta/subscription", None, cancel)?;
        if !answer.is_success() {
            return Err(crate::google_error::classify(&answer));
        }
        let value = answer.json()?;
        Ok(match value["tier"].as_str().unwrap_or("") {
            "SUBSCRIPTION_TIER_FREE" => Tier::Free,
            "SUBSCRIPTION_TIER_PRO" => Tier::Pro,
            "SUBSCRIPTION_TIER_PRO_PLUS" => Tier::ProPlus,
            _ => Tier::Other,
        })
    }

    /// Signs in. The stored form of the sign-in goes to `saved` the moment it is stored,
    /// so that the caller can forget it again after a cancel.
    pub(super) fn sign_in_with(
        &mut self,
        ui: &mut dyn SignInUi,
        saved: &mut Option<Secret>,
        cancel: &Cancel,
    ) -> Result<AccountStatus, RemoteError> {
        let receiver = Receiver::bind()?;
        let pkce = Pkce::new()?;
        let state = random::token(24)?;
        let redirect_uri = receiver.redirect_uri();
        let scope = self.config.scopes.join(" ");
        let query = encode_form(&[
            ("client_id", self.config.client.client_id.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("response_type", "code"),
            ("scope", scope.as_str()),
            ("code_challenge", pkce.challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
            ("prompt", "consent"),
        ]);
        ui.show(&SignInStep::OpenAddress {
            url: format!("{}?{query}", self.config.client.auth_uri),
        });
        let deadline = self.clock.now() + self.limits.sign_in_timeout;
        let reply = loop {
            cancel.check()?;
            if self.clock.now() >= deadline {
                return Err(RemoteError::SignInTimedOut);
            }
            if let Some(reply) = receiver.poll(&state, self.limits.connect_timeout) {
                break reply;
            }
            if let Some(reply) = ui
                .pasted_address()
                .and_then(|address| receiver.pasted(&address, &state))
            {
                break reply;
            }
            pause(self.limits.poll_interval, self.limits.poll_interval, cancel)?;
        };
        let code = match reply {
            LoopbackReply::Code(code) => code,
            LoopbackReply::Error(error) if error == "access_denied" => {
                return Err(RemoteError::ConsentDenied);
            }
            LoopbackReply::Error(error) => {
                return Err(RemoteError::SignInFailed {
                    reason: "Google reported an error to the browser",
                    code: crate::PlainCode::new(&error),
                });
            }
        };
        ui.show(&SignInStep::CodeReceived);
        cancel.check()?;
        let answer = TokenEndpoint {
            client: &self.config.client,
            http: &self.http,
            clock: &*self.clock,
        }
        .exchange(&code, &pkce.verifier, &redirect_uri)?;
        let Some(refresh_token) = answer.refresh_token else {
            return Err(RemoteError::SignInFailed {
                reason: "Google gave no lasting sign-in (no refresh token)",
                code: None,
            });
        };
        let grant = Grant { refresh_token };
        let stored = grant.to_stored()?;
        cancel.check()?;
        self.session.store.save(&self.config.store_key, &stored)?;
        *saved = Some(stored.clone());
        self.session.stored = Some(stored);
        self.session.grant = Some(grant);
        self.session.access = Some(answer.access);
        let tier = self.tier(cancel)?;
        ui.show(&SignInStep::Done);
        Ok(AccountStatus {
            signed_in: true,
            tier: Some(tier),
        })
    }

    pub(super) fn sign_out_now(&mut self, cancel: &Cancel) -> Result<(), RemoteError> {
        cancel.check()?;
        self.machines.clear();
        let read = self.session.store.load(&self.config.store_key)?;
        self.session.clear();
        let Some(read) = read else {
            return Ok(());
        };
        let revoked = match Grant::from_stored(&read) {
            Ok(grant) => TokenEndpoint {
                client: &self.config.client,
                http: &self.http,
                clock: &*self.clock,
            }
            .revoke(&grant.refresh_token),
            // An unreadable sign-in cannot be withdrawn; forgetting it is all there is.
            Err(unreadable) => Err(unreadable),
        };
        // The sign-in is forgotten here even if Google did not confirm; the error says so.
        self.forget(&read)?;
        revoked.map_err(|cause| RemoteError::SignedOutLocallyOnly {
            cause: Box::new(cause),
        })
    }
}
