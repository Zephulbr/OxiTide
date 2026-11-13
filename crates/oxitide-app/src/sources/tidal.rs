//! TIDAL as the first [`Source`] (V2-D24 / V2-D25): the session and its
//! resolver, one batch of track summaries, and the state the sidebar shows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use futures_util::stream::{self, StreamExt};
use oxitide_core::{
    AlbumRef, ArtRef, ArtistLink, ArtistRef, Metadata, Playback, Quality, Resolved, Source,
    SourceError, SourceInfo, SourceKey, SourceKind, SourceState, SourceStatus, TrackRef,
    TrackSummary,
};
use oxitide_tidal::client::TidalClient;
use oxitide_tidal::models::Track;
use oxitide_tidal::Error;

use crate::player::TidalResolver;

/// The refs of this source carry this key.
pub const TIDAL_KEY: &str = "tidal";
const TIDAL_NAME: &str = "TIDAL";
/// How many lookups one `track_summaries` keeps in flight.
const SUMMARY_CONCURRENCY: usize = 4;
/// What the engine reports for a track while TIDAL cannot play it.
const SIGNED_OUT: &str = "TIDAL is signed out";

struct Session {
    client: TidalClient,
    resolver: Arc<TidalResolver>,
}

/// TIDAL's current login. The client and the engine's resolver are replaced
/// together on a sign-in and dropped together on a sign-out.
pub struct TidalSource {
    key: SourceKey,
    session: RwLock<Option<Session>>,
    /// The app saw the session expire; a new sign-in clears it.
    expired: AtomicBool,
}

impl TidalSource {
    pub fn new() -> Self {
        Self {
            key: SourceKey::new(TIDAL_KEY).expect("TIDAL is a valid source key"),
            session: RwLock::new(None),
            expired: AtomicBool::new(false),
        }
    }

    /// Record a sign-in. The resolver is built before anything is replaced, so
    /// a failure leaves the previous login untouched. `Some(info)` when the
    /// visible state changed.
    pub fn sign_in(&self, client: TidalClient) -> Result<Option<SourceInfo>, String> {
        let resolver = Arc::new(TidalResolver::new(client.clone()).map_err(|e| e.to_string())?);
        let was = self.current_status().state;
        let previous = self
            .session
            .write()
            .unwrap()
            .replace(Session { client, resolver });
        // The replaced resolver owns a Tokio runtime. It is dropped after the
        // lock is released and inside whatever async command is signing in
        // (`auth_restore` runs on a page reload); `TidalResolver::drop` shuts
        // the runtime down with `shutdown_background`.
        drop(previous);
        self.expired.store(false, Ordering::SeqCst);
        Ok((self.current_status().state != was).then(|| self.info()))
    }

    /// Record a sign-out: the client and resolver go, dropped outside the
    /// lock. `Some(info)` when the visible state changed.
    pub fn sign_out(&self) -> Option<SourceInfo> {
        let was = self.current_status().state;
        let previous = self.session.write().unwrap().take();
        drop(previous);
        self.expired.store(false, Ordering::SeqCst);
        (self.current_status().state != was).then(|| self.info())
    }

    /// Record a session expiry. The client stays (a restore may refresh it),
    /// but the source reports `signed_out` and playback is refused.
    pub fn mark_expired(&self) -> Option<SourceInfo> {
        if self.expired.swap(true, Ordering::SeqCst) {
            return None;
        }
        let changed = self.session.read().unwrap().is_some();
        changed.then(|| self.info())
    }

    /// A new login replaced the session: an expiry the old player saw no
    /// longer applies. The visible state is announced by `sign_in`.
    pub fn clear_expired(&self) {
        self.expired.store(false, Ordering::SeqCst);
    }

    /// `ready` with a live session, `signed_out` without one or after
    /// expiry.
    ///
    /// `offline` is not reported yet: it needs a probe of TIDAL's
    /// reachability (V2-D36), which M2 does not add; a failed stream resolve
    /// reaches the engine as `SourceError::Network` instead.
    fn current_status(&self) -> SourceStatus {
        let signed_out =
            self.expired.load(Ordering::SeqCst) || self.session.read().unwrap().is_none();
        SourceStatus {
            state: if signed_out {
                SourceState::SignedOut
            } else {
                SourceState::Ready
            },
            message: None,
        }
    }

    /// The client and resolver clones for one call; both are cheap refcount
    /// clones and the session lock is released before the call runs.
    fn require_session(&self) -> Result<(TidalClient, Arc<TidalResolver>), SourceError> {
        if self.expired.load(Ordering::SeqCst) {
            return Err(SourceError::Auth(SIGNED_OUT.into()));
        }
        match self.session.read().unwrap().as_ref() {
            Some(session) => Ok((session.client.clone(), Arc::clone(&session.resolver))),
            None => Err(SourceError::Auth(SIGNED_OUT.into())),
        }
    }
}

impl Default for TidalSource {
    fn default() -> Self {
        Self::new()
    }
}

impl Source for TidalSource {
    fn key(&self) -> &SourceKey {
        &self.key
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Tidal
    }

    fn name(&self) -> String {
        TIDAL_NAME.into()
    }

    fn status(&self) -> SourceStatus {
        self.current_status()
    }

    fn playback(&self) -> &dyn Playback {
        self
    }

    fn metadata(&self) -> &dyn Metadata {
        self
    }
}

impl Playback for TidalSource {
    fn resolve(&self, track: &TrackRef, quality: Quality) -> Result<Resolved, SourceError> {
        let (_, resolver) = self.require_session()?;
        resolver.resolve(track, quality)
    }
}

#[async_trait]
impl Metadata for TidalSource {
    async fn track_summaries(
        &self,
        tracks: &[TrackRef],
    ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
        let (client, _) = self.require_session()?;
        summary_batch(tracks.to_vec(), |track| {
            let client = client.clone();
            async move { summary_for(&client, &track).await }
        })
        .await
    }
}

/// Look up each track, at most [`SUMMARY_CONCURRENCY`] at once, keeping the
/// input order. One place owns the cap, so a later change cannot make
/// `track_summaries` flood TIDAL with one request per queue item.
async fn summary_batch<F, Fut>(
    tracks: Vec<TrackRef>,
    lookup: F,
) -> Result<Vec<Option<TrackSummary>>, SourceError>
where
    F: Fn(TrackRef) -> Fut + Send,
    Fut: std::future::Future<Output = Result<Option<TrackSummary>, SourceError>> + Send,
{
    // `buffered` (not `buffer_unordered`): the result list stays aligned with
    // the input, which core's `Metadata` contract requires.
    let results = stream::iter(tracks)
        .map(lookup)
        .buffered(SUMMARY_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    results.into_iter().collect()
}

/// One track lookup. `None` for another source's ref and for a track TIDAL no
/// longer has; any other failure fails the whole batch (core's contract).
async fn summary_for(
    client: &TidalClient,
    track: &TrackRef,
) -> Result<Option<TrackSummary>, SourceError> {
    if track.source() != TIDAL_KEY {
        return Ok(None);
    }
    let Some(id) = track.tidal_id() else {
        // TIDAL track ids are numeric; anything else names nothing it has.
        return Ok(None);
    };
    match client.track(id).await {
        Ok(track) => Ok(Some(summary_of(track))),
        Err(Error::NotFound(_)) => Ok(None),
        Err(error) => Err(SourceError::from(error)),
    }
}

fn summary_of(track: Track) -> TrackSummary {
    let album = track.album.as_ref();
    let artist = track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    TrackSummary {
        track: TrackRef::tidal(track.id),
        title: track.title,
        artist,
        artists: track
            .artists
            .iter()
            .map(|artist| ArtistLink {
                artist: ArtistRef::tidal(artist.id),
                name: artist.name.clone(),
            })
            .collect(),
        album: album.map(|album| album.title.clone()),
        album_ref: album.map(|album| AlbumRef::tidal(album.id)),
        duration_secs: track.duration,
        art: album
            .and_then(|album| album.cover.as_deref())
            .and_then(ArtRef::from_legacy_str),
        track_number: (track.track_number > 0).then_some(track.track_number),
        disc_number: (track.volume_number > 0).then_some(track.volume_number),
        // The v1 track payload carries no release date.
        year: None,
        explicit: Some(track.explicit),
        // What actually plays is the stream's, not the catalogue's ceiling.
        format: None,
        available: true,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use oxitide_core::Capabilities;
    use oxitide_tidal::auth::SessionInfo;
    use oxitide_tidal::token_store::{MemoryStore, TokenSet};
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn client(server: &MockServer) -> TidalClient {
        TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            SessionInfo {
                session_id: "s".into(),
                country_code: "GR".into(),
                user_id: 7,
            },
            TokenSet {
                access_token: "AT".into(),
                refresh_token: None,
                token_type: "Bearer".into(),
                expires_at: None,
            },
            Arc::new(MemoryStore::default()),
        )
    }

    fn signed_in(server: &MockServer) -> TidalSource {
        let source = TidalSource::new();
        source.sign_in(client(server)).unwrap();
        source
    }

    fn track_json(id: u64) -> serde_json::Value {
        json!({
            "id": id,
            "title": format!("Track {id}"),
            "duration": 200,
            "artists": [{ "id": 56, "name": "The Prodigy" }],
            "album": {
                "id": 34,
                "title": "Music for the Jilted Generation",
                "cover": "0f8fad5b-d9cb-469f-a165-70867728950e",
            },
            "trackNumber": 3,
            "volumeNumber": 1,
            "explicit": true,
        })
    }

    #[test]
    fn the_source_reports_its_identity() {
        let source = TidalSource::new();
        assert_eq!(source.key().as_str(), TIDAL_KEY);
        assert_eq!(source.kind(), SourceKind::Tidal);
        assert_eq!(source.name(), "TIDAL");
        let info = source.info();
        assert_eq!(info.key.as_str(), "tidal");
        assert_eq!(info.state, SourceState::SignedOut);
        assert_eq!(info.caps, Capabilities::none());
    }

    #[tokio::test]
    async fn status_follows_sign_in_sign_out_and_expiry() {
        let server = MockServer::start().await;
        let source = TidalSource::new();
        assert_eq!(source.current_status().state, SourceState::SignedOut);

        let ready = source
            .sign_in(client(&server))
            .unwrap()
            .expect("signing in is a change");
        assert_eq!(ready.state, SourceState::Ready);
        assert!(
            source.sign_in(client(&server)).unwrap().is_none(),
            "a page reload's restore is not a new state"
        );

        let expired = source.mark_expired().expect("expiry is a change");
        assert_eq!(expired.state, SourceState::SignedOut);
        assert!(source.mark_expired().is_none(), "expiry is idempotent");

        let renewed = source
            .sign_in(client(&server))
            .unwrap()
            .expect("a login after expiry is a change");
        assert_eq!(renewed.state, SourceState::Ready);

        let out = source.sign_out().expect("signing out is a change");
        assert_eq!(out.state, SourceState::SignedOut);
        assert!(source.sign_out().is_none());
    }

    #[test]
    fn playback_while_signed_out_is_auth() {
        let source = TidalSource::new();
        assert_eq!(
            source
                .playback()
                .resolve(&TrackRef::tidal(1), Quality::High)
                .unwrap_err(),
            SourceError::Auth(SIGNED_OUT.into())
        );
    }

    #[tokio::test]
    async fn track_summaries_while_signed_out_is_auth() {
        let source = TidalSource::new();
        let error = source
            .metadata()
            .track_summaries(&[TrackRef::tidal(1)])
            .await
            .unwrap_err();
        assert_eq!(error, SourceError::Auth(SIGNED_OUT.into()));
    }

    #[tokio::test]
    async fn a_track_maps_to_the_shared_summary() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/5"))
            .respond_with(ResponseTemplate::new(200).set_body_json(track_json(5)))
            .mount(&server)
            .await;
        let source = signed_in(&server);
        let summaries = source
            .metadata()
            .track_summaries(&[TrackRef::tidal(5)])
            .await
            .unwrap();
        assert_eq!(
            serde_json::to_value(summaries[0].as_ref().unwrap()).unwrap(),
            json!({
                "track": "tidal:5",
                "title": "Track 5",
                "artist": "The Prodigy",
                "artists": [{ "ref": "tidal:56", "name": "The Prodigy" }],
                "album": "Music for the Jilted Generation",
                "album_ref": "tidal:34",
                "duration_secs": 200,
                "art": "tidal:0f8fad5b-d9cb-469f-a165-70867728950e",
                "track_number": 3,
                "disc_number": 1,
                "explicit": true,
                "available": true,
            })
        );
    }

    #[tokio::test]
    async fn track_summaries_keeps_order_and_reports_unknown_refs_as_none() {
        let server = MockServer::start().await;
        for id in [5_u64, 7] {
            Mock::given(method("GET"))
                .and(path(format!("/tracks/{id}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(track_json(id)))
                .mount(&server)
                .await;
        }
        let source = signed_in(&server);
        let input = [
            TrackRef::parse("tidal:5").unwrap(),
            TrackRef::tidal(13),
            TrackRef::parse("local:f3k9a").unwrap(),
            TrackRef::parse("tidal:not-a-number").unwrap(),
            TrackRef::tidal(7),
        ];
        let summaries = source.metadata().track_summaries(&input).await.unwrap();
        assert_eq!(summaries.len(), input.len());
        assert_eq!(summaries[0].as_ref().unwrap().title, "Track 5");
        assert!(summaries[1].is_none(), "a 404 is None, not an error");
        assert!(summaries[2].is_none(), "another source's ref is None");
        assert!(
            summaries[3].is_none(),
            "a non-numeric TIDAL id names nothing"
        );
        assert_eq!(summaries[4].as_ref().unwrap().title, "Track 7");
    }

    #[tokio::test]
    async fn another_server_error_fails_the_batch() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/9"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let source = signed_in(&server);
        assert!(source
            .metadata()
            .track_summaries(&[TrackRef::tidal(9)])
            .await
            .is_err());
    }

    #[tokio::test]
    async fn at_most_four_lookups_run_at_once() {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let tracks: Vec<TrackRef> = (1..=12_u64).map(TrackRef::tidal).collect();
        let summaries = summary_batch(tracks, |track| {
            let active = Arc::clone(&active);
            let peak = Arc::clone(&peak);
            async move {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                // Let the other in-flight lookups start before this one ends.
                for _ in 0..4 {
                    tokio::task::yield_now().await;
                }
                active.fetch_sub(1, Ordering::SeqCst);
                Ok(Some(TrackSummary::new(track, "T", "A", 1)))
            }
        })
        .await
        .unwrap();
        assert_eq!(summaries.len(), 12);
        assert_eq!(
            peak.load(Ordering::SeqCst),
            SUMMARY_CONCURRENCY,
            "`buffered` must keep exactly four lookups in flight"
        );
    }
}
