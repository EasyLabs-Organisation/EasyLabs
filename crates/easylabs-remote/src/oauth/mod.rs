//! Signing in with Google as a desktop program: OAuth 2.0 with PKCE and a receiver on
//! 127.0.0.1, as Google describes it for "Desktop app" clients.

mod client;
mod loopback;
mod pkce;
mod tokens;

pub use client::OAuthClient;
pub(crate) use loopback::{Receiver, Reply as LoopbackReply};
pub(crate) use pkce::Pkce;
pub(crate) use tokens::{AccessToken, Grant, TokenEndpoint};
