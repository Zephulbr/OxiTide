//! The device side of TIDAL Connect casting (spec
//! `2026-11-25-oxitide-tidal-connect-design.md`, TC-D1–TC-D8, TC-D11,
//! TC-D13):
//!
//! - [`discover`]: an on-demand mDNS browse for `_tidalconnect._tcp`, devices
//!   keyed by TXT `id` and merged across addresses, cast targets only;
//! - [`tls`]: the rustls verifier whose only anchors are TIDAL's Connect CA;
//! - [`Session`]: the `wss://` session, its typed commands and results, the
//!   device's messages, the ping and the reconnects;
//! - [`ConnectRenderer`] ([`connect`], [`reattach`]): the session as the
//!   engine's `Renderer`, with the cloud-queue mirror, token upkeep and the
//!   browse after a lost socket.
//!
//! The cloud queue's HTTP calls are `oxitide_tidal::connect_queue`. This
//! crate never reads the keyring: the `TidalClient` it is given refreshes
//! and holds the tokens.

mod controller;
mod diff;
pub mod discover;
pub mod error;
mod ids;
pub mod messages;
mod mirror;
pub mod net;
mod observe;
mod renderer;
mod session;
pub mod tls;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use discover::{browse, Browse, BrowseEvent, Device};
pub use error::{Error, Result};
pub use ids::{DeviceId, SessionId};
pub use messages::{
    DeviceMessage, Images, Load, MediaInfo, MediaType, Metadata, PlayerState, QueueInfo,
    ServerAuth, ServerError,
};
pub use observe::{
    CastNote, CastOptions, CastPhase, CastSnapshot, EndReason, LeftQueue, Locator, ServerErrorKind,
};
pub use renderer::{connect, reattach, ConnectRenderer, Reattached, SavedCast, STOP_GRACE};
pub use session::{
    Credentials, Events, GoneReason, Session, SessionEvent, SessionOptions, Started, Target,
    Timing, MAX_MESSAGE_BYTES,
};

#[cfg(test)]
mod renderer_tests;
