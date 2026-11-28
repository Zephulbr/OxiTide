//! The device side of TIDAL Connect casting (spec
//! `2026-11-25-oxitide-tidal-connect-design.md`, TC-D6–TC-D8, TC-D13):
//!
//! - [`discover`]: an on-demand mDNS browse for `_tidalconnect._tcp`, devices
//!   keyed by TXT `id` and merged across addresses, cast targets only;
//! - [`tls`]: the rustls verifier whose only anchors are TIDAL's Connect CA;
//! - [`Session`]: the `wss://` session, its typed commands and results, the
//!   device's messages, the ping and the reconnects.
//!
//! The cloud queue's HTTP calls are `oxitide_tidal::connect_queue`; the
//! `Renderer` that drives a session from the engine, the queue mirror and
//! token upkeep come with the adapter, later in M6b. This crate never reads
//! the keyring and never refreshes a token: the caller hands both in.

pub mod discover;
pub mod error;
mod ids;
pub mod messages;
pub mod net;
mod session;
pub mod tls;

#[cfg(test)]
mod testing;

pub use discover::{browse, Browse, BrowseEvent, Device};
pub use error::{Error, Result};
pub use ids::{DeviceId, SessionId};
pub use messages::{
    DeviceMessage, Images, Load, MediaInfo, MediaType, Metadata, PlayerState, QueueInfo,
    ServerAuth, ServerError,
};
pub use session::{
    Credentials, Events, GoneReason, Session, SessionEvent, SessionOptions, Started, Target,
    Timing, MAX_MESSAGE_BYTES,
};
