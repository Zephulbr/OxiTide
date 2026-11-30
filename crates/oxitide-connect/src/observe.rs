//! What a cast tells the app besides the engine's reports: its phase, typed
//! notes for the cast log (spec §8), a snapshot for `cast.json` (TC-D11),
//! and the options a cast runs with.
//!
//! Nothing here carries a token or the user id. Notes and snapshots that
//! hold a session or queue id (the app stores them) redact it in `Debug`.

use std::fmt;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use oxitide_tidal::connect_queue::ETag;

use crate::discover::BrowseEvent;
use crate::ids::{DeviceId, SessionId};
use crate::messages::{PlayerState, ServerError};
use crate::session::SessionOptions;

/// Where a cast is. Sent on a `watch` channel: a reader sees the newest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastPhase {
    /// The cloud queue is being created and loaded on the device.
    Loading,
    /// The device has the queue (a load answered, or a reattach mapped).
    Casting,
    /// The socket was lost; reconnect `attempt` of `of` (the last one is the
    /// connect after a browse for the device's id).
    Reconnecting { attempt: u32, of: u32 },
    /// The cast is over, or must be stopped by the app (every reason but
    /// `Stopped` and `LeftPlaying` also reached the engine as a report).
    Ended(EndReason),
}

/// Why a cast ended. `code` is the notice / report code the app's shapes use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// `stop(false)`: `endSession` and the queue `DELETE` were sent.
    Stopped,
    /// `stop(true)`: the socket was dropped, the device left playing.
    LeftPlaying,
    /// The device ended the session itself (`notifySessionEnded`).
    DeviceEnded,
    /// Every reconnect failed, including the one after a browse (TC-D13).
    Lost,
    CertificateRejected,
    /// A token refresh was refused (TC-D2, §5.5).
    SignedOut,
    /// The device reported a server error again after the retry (§5.7).
    ServerError,
    /// The cloud queue could not be created, or the device refused it.
    LoadFailed,
    /// The cloud-queue API answered 404 / 410 (§5.7).
    ConnectChanged,
}

impl EndReason {
    pub fn code(self) -> &'static str {
        match self {
            EndReason::Stopped => "stopped",
            EndReason::LeftPlaying => "left_playing",
            EndReason::DeviceEnded => "device_ended",
            EndReason::Lost => "lost",
            EndReason::CertificateRejected => "certificate_rejected",
            EndReason::SignedOut => "signed_out",
            EndReason::ServerError => "server_error",
            EndReason::LoadFailed => "load_failed",
            EndReason::ConnectChanged => "connect_changed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerErrorKind {
    Content,
    Queue,
}

/// A cloud queue that is still on TIDAL's side after the cast (a `DELETE`
/// that failed or did not fit the budget): `cast.json`'s list (TC-D10).
/// `Debug` hides both values.
#[derive(Clone, PartialEq, Eq)]
pub struct LeftQueue {
    pub queue_id: String,
    pub etag: Option<ETag>,
}

impl fmt::Debug for LeftQueue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LeftQueue").finish_non_exhaustive()
    }
}

/// One thing for the cast log (spec §8). Typed, so no free text can carry a
/// secret.
#[derive(Debug, Clone, PartialEq)]
pub enum CastNote {
    /// The device answered a command with `resultCode` `code`, or not at
    /// all (`code` -1).
    CommandFailed { command: &'static str, code: i64 },
    ServerError {
        kind: ServerErrorKind,
        error: ServerError,
    },
    /// The socket closed or a ping went unanswered; reconnects follow.
    SocketLost,
    /// Reconnect `attempt` ended; `joined` is the device's answer when `ok`.
    Reconnect {
        attempt: u32,
        ok: bool,
        joined: bool,
    },
    /// A new token went to the device (`updateServerInfo`); `next_state` is
    /// the state it reported next (`None`: nothing within 10 s).
    TokenRenewed { next_state: Option<PlayerState> },
    /// The device reported its volume (it never echoes our `setVolume`, so
    /// every report is the device's own: at the session start, or a change
    /// made on the device).
    VolumeReported { level: f32, mute: Option<bool> },
    /// How many Local items the cast leaves out (TC-D4), once per cast.
    LocalSkipped { count: usize },
    /// A queue that could not be deleted (an old one after a re-create, or
    /// the cast's own at the end).
    QueueLeft(LeftQueue),
    /// The device ended the session itself, just before the phase becomes
    /// `Ended(DeviceEnded)`. `suspended` is its `notifySessionEnded` key as
    /// sent (`None`: absent); its meaning is unknown (a stop at the device,
    /// or another app taking it over?), so it is only logged.
    DeviceEnded { suspended: Option<bool> },
}

/// What `cast.json` holds for a running cast (TC-D11). `Debug` shows the
/// device's name and the revision only.
#[derive(Clone, PartialEq, Eq)]
pub struct CastSnapshot {
    pub device_id: Option<DeviceId>,
    pub device_name: String,
    pub session_id: SessionId,
    pub queue_id: Option<String>,
    pub etag: Option<ETag>,
    /// The engine `queue_rev` the cloud queue mirrors.
    pub queue_rev: u64,
}

impl fmt::Debug for CastSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CastSnapshot")
            .field("device_name", &self.device_name)
            .field("has_queue", &self.queue_id.is_some())
            .field("queue_rev", &self.queue_rev)
            .finish_non_exhaustive()
    }
}

type LocateFn =
    dyn Fn(DeviceId, Duration) -> BoxFuture<'static, Option<SocketAddrV4>> + Send + Sync;

/// Finds a device's address again by its TXT id, after the session's own
/// reconnects failed (its address may have changed). The default browses
/// mDNS for that id only (TC-D8's 5 s rule); tests and the app can plug in
/// their own.
#[derive(Clone)]
pub struct Locator(Arc<LocateFn>);

impl fmt::Debug for Locator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Locator")
    }
}

impl Locator {
    pub fn new(
        f: impl Fn(DeviceId, Duration) -> BoxFuture<'static, Option<SocketAddrV4>>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self(Arc::new(f))
    }

    /// One mDNS browse for the id, until it answers or `wait` is up.
    pub fn mdns() -> Self {
        Self::new(|id, wait| {
            Box::pin(async move {
                let mut browse =
                    crate::discover::browse(wait, Some(std::slice::from_ref(&id))).ok()?;
                while let Some(event) = browse.next().await {
                    if let BrowseEvent::Found(device) = event {
                        if device.id == id {
                            return device.addr();
                        }
                    }
                }
                None
            })
        })
    }

    pub(crate) fn locate(
        &self,
        id: DeviceId,
        wait: Duration,
    ) -> BoxFuture<'static, Option<SocketAddrV4>> {
        (self.0)(id, wait)
    }
}

/// How a cast runs. The defaults are the spec's; tests shorten them.
#[derive(Debug, Clone)]
pub struct CastOptions {
    pub session: SessionOptions,
    /// `play` when no PLAYING follows a load that asked for it (TC-D13).
    pub play_fallback: Duration,
    /// Queue revisions are written after this much quiet (spec §5.3) …
    pub coalesce: Duration,
    /// … but never later than this after the first one waiting.
    pub coalesce_max: Duration,
    /// "<device> didn't respond" at most this often (§5.7).
    pub not_responding_every: Duration,
    /// Refresh the token this long before it expires (§5.5).
    pub refresh_margin: Duration,
    /// With no known expiry, refresh this often (§5.5).
    pub no_expiry_refresh: Duration,
    /// Never refresh more often than this, whatever the expiry says.
    pub min_refresh_gap: Duration,
    /// The browse for the device's id after the reconnects failed (TC-D8).
    pub relocate_for: Duration,
    /// How long a reattach waits for the device's status.
    pub status_wait: Duration,
    /// A server error this long after the retry ends the cast (§5.7); a
    /// later one is retried again.
    pub server_error_window: Duration,
    /// A select whose item never reaches the cloud queue is dropped after
    /// this long.
    pub select_wait: Duration,
    /// A re-created queue's old one is deleted this long after the device
    /// was told to load the new one.
    pub retire_after: Duration,
    pub locator: Locator,
}

impl Default for CastOptions {
    fn default() -> Self {
        Self {
            session: SessionOptions::default(),
            play_fallback: Duration::from_secs(3),
            coalesce: Duration::from_millis(150),
            coalesce_max: Duration::from_secs(1),
            not_responding_every: Duration::from_secs(60),
            refresh_margin: Duration::from_secs(5 * 60),
            no_expiry_refresh: Duration::from_secs(30 * 60),
            min_refresh_gap: Duration::from_secs(60),
            relocate_for: Duration::from_secs(5),
            status_wait: Duration::from_secs(2),
            server_error_window: Duration::from_secs(120),
            select_wait: Duration::from_secs(10),
            retire_after: Duration::from_secs(2),
            locator: Locator::mdns(),
        }
    }
}
