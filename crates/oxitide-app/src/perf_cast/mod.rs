//! Perf scenario S18 (plan `2026-11-28-v2-m6b-connect.md`, T65a): a cast of 1,000 items
//! and 50 edits to a fake TIDAL Connect device inside the app.
//!
//! **Inert unless both switches are on:** the `perf-cast` cargo feature (off by default;
//! `npm --prefix ui run app:build:perf-cast`) **and** `OXITIDE_PERF_SCENARIO=S18`. A
//! build without the feature has no fake at all: [`PerfCast`] is then an empty enum and
//! [`active`] is always `None`, so neither the test CA nor the fake is in a default, CI or
//! release build (`oxitide-connect`'s `test-support` comes in only with the feature).
//!
//! **With both**, `fake.rs` starts, on its own small runtime and on `127.0.0.1` only:
//! T62's fake receiver (its certificate from a freshly generated test CA, which only the
//! cast's session options trust) and a fake cloud queue that applies the item writes and
//! checks the ETags. The app's cast controller finds the device through its [`Finder`]
//! seam (no mDNS), and every cast command's [`CastContext`] gets a dummy [`TidalClient`]
//! whose cloud-queue base is the fake: a placeholder token and user id, never the
//! account's. The cast's files (`cast.json`, the known devices, the cast log) go to a
//! temporary folder, not the identity's config. The app writes a `probe` row named
//! `cast_fake` to the perf run, and `perf_cast_status` lets the driver follow the fake.
//!
//! [`Finder`]: crate::cast::controller::Finder
//! [`CastContext`]: crate::cast::controller::CastContext
//! [`TidalClient`]: oxitide_tidal::TidalClient

use serde::Serialize;

#[cfg(feature = "perf-cast")]
mod fake;

#[cfg(feature = "perf-cast")]
pub use fake::PerfCast;

/// The scenario that turns the fake on.
#[cfg_attr(not(feature = "perf-cast"), allow(dead_code))]
pub const SCENARIO: &str = "S18";

/// Whether `scenario` (the value of `OXITIDE_PERF_SCENARIO`, if set) asks for the fake.
/// Exactly `S18`, whatever the case; any other scenario, and none, leaves casting as it is.
/// A build without `perf-cast` never asks (only its tests call this).
#[cfg_attr(not(feature = "perf-cast"), allow(dead_code))]
pub fn wanted(scenario: Option<&str>) -> bool {
    scenario.is_some_and(|s| s.trim().eq_ignore_ascii_case(SCENARIO))
}

/// The running fake: `Some` only in a `perf-cast` build started with
/// `OXITIDE_PERF_SCENARIO=S18`. Started on the first call.
pub fn active() -> Option<&'static PerfCast> {
    #[cfg(feature = "perf-cast")]
    {
        fake::from_env()
    }
    #[cfg(not(feature = "perf-cast"))]
    {
        None
    }
}

/// No fake in a build without `perf-cast`: nothing can make one, so [`active`] is `None`
/// and every method below is unreachable.
#[cfg(not(feature = "perf-cast"))]
pub enum PerfCast {}

#[cfg(not(feature = "perf-cast"))]
impl PerfCast {
    pub fn finder(&self) -> std::sync::Arc<dyn crate::cast::controller::Finder> {
        match *self {}
    }

    pub fn options(&self) -> oxitide_connect::CastOptions {
        match *self {}
    }

    pub fn dir(&self) -> std::path::PathBuf {
        match *self {}
    }

    pub fn apply(&self, _ctx: &mut crate::cast::controller::CastContext) {
        match *self {}
    }

    pub fn status(&self, _engine: Option<&oxitide_audio::engine::Engine>) -> PerfCastStatus {
        match *self {}
    }
}

/// `perf_cast_status`: what the fake has seen, for S18's driver. Ids are the fake's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PerfCastStatus {
    /// The fake device's TXT id, for `cast_to`.
    pub device_id: String,
    pub device_name: String,
    /// HTTP requests the fake cloud queue answered, all of them.
    pub requests: u64,
    /// Messages the fake device received.
    pub device_commands: u64,
    /// Items in the cloud queue the cast uses (`None` before one is created).
    pub queue_len: Option<usize>,
    /// TIDAL items in the engine's queue.
    pub engine_len: usize,
    /// The cloud queue holds the engine queue's TIDAL items, in order.
    pub in_sync: bool,
    /// When the cloud queue last changed (Unix ms).
    pub last_write_unix_ms: Option<u64>,
    /// Cloud queues deleted (a stop deletes the cast's).
    pub deletes: u64,
    /// Requests whose `Authorization` was not the placeholder token (must stay 0).
    pub foreign_auth: u64,
    /// Requests for anything the fake does not serve (must stay 0).
    pub unexpected: u64,
    /// Writes refused for a stale `If-Match`.
    pub stale: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_s18_asks_for_the_fake() {
        assert!(wanted(Some("S18")));
        assert!(wanted(Some("s18")));
        assert!(wanted(Some(" S18 ")));
        for other in [
            None,
            Some(""),
            Some("S1"),
            Some("S7"),
            Some("S14"),
            Some("S16"),
            Some("S180"),
            Some("S18-x"),
        ] {
            assert!(!wanted(other), "{other:?}");
        }
    }

    /// The seam is inert without the scenario variable, in this build whatever its
    /// features: no fake starts and the cast path is the app's own.
    #[test]
    fn without_the_scenario_variable_there_is_no_fake() {
        assert!(
            std::env::var_os(crate::perf::SCENARIO_ENV).is_none(),
            "the tests run without {}",
            crate::perf::SCENARIO_ENV
        );
        assert!(active().is_none());
        // `Cast::default` (every `AppState`) builds the app's own controller then.
        let cast = crate::cast::Cast::default();
        assert!(!cast.is_perf_fake());
        let state = crate::state::AppState::default();
        let ctx = crate::cast::app::context(&state);
        assert!(
            ctx.client.is_none(),
            "signed out: no client, dummy or other"
        );
    }
}
