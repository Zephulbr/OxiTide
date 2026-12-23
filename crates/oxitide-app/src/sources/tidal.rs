//! TIDAL as the first [`Source`] (V2-D24 / V2-D25): the session and its
//! resolver, one batch of track summaries, and the state the sidebar shows.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use futures_util::stream::{self, StreamExt};
use oxitide_core::{
    AlbumRef, AlbumSummary, ArtRef, ArtistLink, ArtistRef, ArtistSummary, FavoriteRefs, Favorites,
    Metadata, Playback, Quality, Resolved, Search, SearchHits, Source, SourceError, SourceInfo,
    SourceKey, SourceKind, SourceState, SourceStatus, TrackRef, TrackSummary,
};
use oxitide_tidal::client::TidalClient;
use oxitide_tidal::models::{Album, Artist, Track};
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

    fn as_search(&self) -> Option<&dyn Search> {
        Some(self)
    }

    fn as_favorites(&self) -> Option<&dyn Favorites> {
        Some(self)
    }
}

impl Playback for TidalSource {
    fn resolve(&self, track: &TrackRef, quality: Quality) -> Result<Resolved, SourceError> {
        // Signed out (or already expired): the track is unavailable, so the engine
        // skips it and a queue that mixes sources plays on. A session that fails
        // now still answers `Auth` from the resolver, which is what expires it.
        let (_, resolver) = self
            .require_session()
            .map_err(|_| SourceError::Unavailable(SIGNED_OUT.into()))?;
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

#[async_trait]
impl Search for TidalSource {
    async fn search(&self, query: &str, limit: u32) -> Result<SearchHits, SourceError> {
        let (client, _) = self.require_session()?;
        let results = client
            .search(query, &["tracks", "albums", "artists"], limit, 0)
            .await
            .map_err(SourceError::from)?;
        // The request asks for `limit` of each; the take keeps the contract
        // even if a response carries more.
        let limit = limit as usize;
        Ok(SearchHits {
            tracks: results
                .tracks
                .items
                .into_iter()
                .take(limit)
                .map(summary_of)
                .collect(),
            albums: results
                .albums
                .items
                .into_iter()
                .take(limit)
                .map(album_summary_of)
                .collect(),
            artists: results
                .artists
                .items
                .into_iter()
                .take(limit)
                .map(artist_summary_of)
                .collect(),
            // TIDAL's search has no genres.
            genres: Vec::new(),
            corrected: None,
        })
    }
}

#[async_trait]
impl Favorites for TidalSource {
    async fn favorite_refs(&self) -> Result<FavoriteRefs, SourceError> {
        let (client, _) = self.require_session()?;
        let ids = client.favorite_ids().await.map_err(SourceError::from)?;
        Ok(FavoriteRefs {
            tracks: ids.tracks.into_iter().map(TrackRef::tidal).collect(),
            albums: ids.albums.into_iter().map(AlbumRef::tidal).collect(),
            artists: ids.artists.into_iter().map(ArtistRef::tidal).collect(),
        })
    }

    async fn set_track(&self, track: &TrackRef, favorite: bool) -> Result<(), SourceError> {
        let id = tidal_favorite_id(track.tidal_id(), track.as_str())?;
        let (client, _) = self.require_session()?;
        client
            .set_favorite_track(id, favorite)
            .await
            .map_err(SourceError::from)
    }

    async fn set_album(&self, album: &AlbumRef, favorite: bool) -> Result<(), SourceError> {
        let id = tidal_favorite_id(album.tidal_id(), album.as_str())?;
        let (client, _) = self.require_session()?;
        client
            .set_favorite_album(id, favorite)
            .await
            .map_err(SourceError::from)
    }

    async fn set_artist(&self, artist: &ArtistRef, favorite: bool) -> Result<(), SourceError> {
        let id = tidal_favorite_id(artist.tidal_id(), artist.as_str())?;
        let (client, _) = self.require_session()?;
        client
            .set_favorite_artist(id, favorite)
            .await
            .map_err(SourceError::from)
    }
}

/// The numeric id a favorite write needs; anything else is a capability gap,
/// not a missing item.
fn tidal_favorite_id(id: Option<u64>, reference: &str) -> Result<u64, SourceError> {
    id.ok_or_else(|| SourceError::Unsupported(format!("TIDAL cannot favorite {reference}")))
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
    let quality = track.catalogue_tier();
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
        quality,
        available: true,
    }
}

fn album_summary_of(album: Album) -> AlbumSummary {
    let artist = album
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    AlbumSummary {
        album: AlbumRef::tidal(album.id),
        title: album.title,
        artist,
        artists: album
            .artists
            .iter()
            .map(|artist| ArtistLink {
                artist: ArtistRef::tidal(artist.id),
                name: artist.name.clone(),
            })
            .collect(),
        year: album.release_date.as_deref().and_then(year_of),
        art: album.cover.as_deref().and_then(ArtRef::from_legacy_str),
        track_count: (album.number_of_tracks > 0).then_some(album.number_of_tracks),
        // The v1 album payload carries no compilation flag.
        compilation: false,
    }
}

fn artist_summary_of(artist: Artist) -> ArtistSummary {
    ArtistSummary {
        artist: ArtistRef::tidal(artist.id),
        name: artist.name,
        // The artist page's rule: the picture, else TIDAL's album-cover
        // fallback.
        art: artist
            .picture
            .as_deref()
            .or(artist.cover_fallback.as_deref())
            .and_then(ArtRef::from_legacy_str),
        covers: Vec::new(),
    }
}

/// The year of a TIDAL `YYYY-MM-DD` release date; anything else is absent.
fn year_of(date: &str) -> Option<u32> {
    date.get(..4)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use oxitide_core::Capabilities;
    use oxitide_tidal::auth::SessionInfo;
    use oxitide_tidal::token_store::{MemoryStore, TokenSet};
    use serde_json::json;
    use wiremock::matchers::{body_string_contains, method, path, query_param};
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

    fn album_json(id: u64) -> serde_json::Value {
        json!({
            "id": id,
            "title": format!("Album {id}"),
            "artists": [{ "id": 56, "name": "The Prodigy" }],
            "cover": "0f8fad5b-d9cb-469f-a165-70867728950e",
            "numberOfTracks": 13,
            "releaseDate": "1994-05-23",
        })
    }

    fn artist_json(id: u64) -> serde_json::Value {
        json!({
            "id": id,
            "name": format!("Artist {id}"),
            "picture": "1f8fad5b-d9cb-469f-a165-70867728950e",
        })
    }

    #[test]
    fn the_source_reports_its_identity() {
        let source = TidalSource::new();
        assert_eq!(source.key().as_str(), TIDAL_KEY);
        assert_eq!(source.kind(), SourceKind::Tidal);
        assert_eq!(source.name(), "TIDAL");
        assert!(source.as_search().is_some());
        assert!(source.as_favorites().is_some());
        let info = source.info();
        assert_eq!(info.key.as_str(), "tidal");
        assert_eq!(info.state, SourceState::SignedOut);
        let mut caps = Capabilities::none();
        caps.search = true;
        caps.favorites = true;
        assert_eq!(info.caps, caps);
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

    /// A signed-out TIDAL track is unavailable, not an auth failure: the engine
    /// skips it, so a queue that mixes sources plays on (V2 M4 T24 review).
    #[test]
    fn playback_while_signed_out_is_unavailable() {
        let source = TidalSource::new();
        let error = source
            .playback()
            .resolve(&TrackRef::tidal(1), Quality::High)
            .unwrap_err();
        assert_eq!(error, SourceError::Unavailable(SIGNED_OUT.into()));
        assert!(error.is_track_unavailable(), "the engine skips it");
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

    #[tokio::test]
    async fn search_maps_one_of_each_kind_and_honours_the_limit() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/search"))
            .and(query_param("query", "prodigy"))
            .and(query_param("types", "tracks,albums,artists"))
            .and(query_param("limit", "2"))
            .and(query_param("offset", "0"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "tracks": { "items": [track_json(1), track_json(2), track_json(3)] },
                "albums": { "items": [album_json(10), album_json(11), album_json(12)] },
                "artists": { "items": [artist_json(20), artist_json(21), artist_json(22)] },
            })))
            .mount(&server)
            .await;
        let source = signed_in(&server);
        let hits = source
            .as_search()
            .unwrap()
            .search("prodigy", 2)
            .await
            .unwrap();

        assert_eq!(hits.tracks.len(), 2, "at most `limit` of each kind");
        assert_eq!(hits.albums.len(), 2);
        assert_eq!(hits.artists.len(), 2);
        assert_eq!(
            serde_json::to_value(&hits.tracks[0]).unwrap(),
            json!({
                "track": "tidal:1",
                "title": "Track 1",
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
        assert_eq!(
            serde_json::to_value(&hits.albums[0]).unwrap(),
            json!({
                "album": "tidal:10",
                "title": "Album 10",
                "artist": "The Prodigy",
                "artists": [{ "ref": "tidal:56", "name": "The Prodigy" }],
                "year": 1994,
                "art": "tidal:0f8fad5b-d9cb-469f-a165-70867728950e",
                "track_count": 13,
                "compilation": false,
            })
        );
        assert_eq!(
            serde_json::to_value(&hits.artists[0]).unwrap(),
            json!({
                "artist": "tidal:20",
                "name": "Artist 20",
                "art": "tidal:1f8fad5b-d9cb-469f-a165-70867728950e",
            })
        );
    }

    #[test]
    fn an_artist_without_a_picture_uses_the_album_cover_fallback() {
        let summary = artist_summary_of(Artist {
            id: 3,
            name: "A".into(),
            picture: None,
            cover_fallback: Some("1f8fad5b-d9cb-469f-a165-70867728950e".into()),
            mixes: None,
            user_id: None,
        });
        assert_eq!(
            summary.art,
            ArtRef::parse("tidal:1f8fad5b-d9cb-469f-a165-70867728950e").ok()
        );
    }

    #[test]
    fn a_release_date_yields_its_year_only_when_it_has_one() {
        assert_eq!(year_of("1994-05-23"), Some(1994));
        assert_eq!(year_of("1994"), Some(1994));
        assert_eq!(year_of(""), None);
        assert_eq!(year_of("abcd-01-01"), None);
    }

    #[tokio::test]
    async fn favorite_refs_maps_the_three_id_lists() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/users/7/favorites/tracks"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [
                    { "item": { "id": 1, "title": "A" } },
                    { "item": { "id": 2, "title": "B" } },
                ],
                "totalNumberOfItems": 2,
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/users/7/favorites/albums"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [{ "item": { "id": 3, "title": "C" } }],
                "totalNumberOfItems": 1,
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/users/7/favorites/artists"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [{ "item": { "id": 4, "name": "D" } }],
                "totalNumberOfItems": 1,
            })))
            .mount(&server)
            .await;

        let source = signed_in(&server);
        let refs = source
            .as_favorites()
            .unwrap()
            .favorite_refs()
            .await
            .unwrap();
        assert_eq!(refs.tracks, [TrackRef::tidal(1), TrackRef::tidal(2)]);
        assert_eq!(refs.albums, [AlbumRef::tidal(3)]);
        assert_eq!(refs.artists, [ArtistRef::tidal(4)]);
    }

    #[tokio::test]
    async fn set_favorite_track_adds_and_removes() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/7/favorites/tracks"))
            .and(body_string_contains("trackId=5"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/users/7/favorites/tracks/5"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let source = signed_in(&server);
        let favorites = source.as_favorites().unwrap();
        favorites
            .set_track(&TrackRef::tidal(5), true)
            .await
            .unwrap();
        favorites
            .set_track(&TrackRef::tidal(5), false)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn set_favorite_album_adds_and_removes() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/7/favorites/albums"))
            .and(body_string_contains("albumId=9"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/users/7/favorites/albums/9"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let source = signed_in(&server);
        let favorites = source.as_favorites().unwrap();
        favorites
            .set_album(&AlbumRef::tidal(9), true)
            .await
            .unwrap();
        favorites
            .set_album(&AlbumRef::tidal(9), false)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn set_favorite_artist_adds_and_removes() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/7/favorites/artists"))
            .and(body_string_contains("artistId=11"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/users/7/favorites/artists/11"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let source = signed_in(&server);
        let favorites = source.as_favorites().unwrap();
        favorites
            .set_artist(&ArtistRef::tidal(11), true)
            .await
            .unwrap();
        favorites
            .set_artist(&ArtistRef::tidal(11), false)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn favorites_refuse_another_sources_refs() {
        let source = TidalSource::new();
        let favorites = source.as_favorites().unwrap();
        for error in [
            favorites
                .set_track(&TrackRef::parse("local:f3k9a").unwrap(), true)
                .await
                .unwrap_err(),
            favorites
                .set_album(&AlbumRef::parse("local:album-1").unwrap(), true)
                .await
                .unwrap_err(),
            favorites
                .set_artist(&ArtistRef::parse("local:artist-1").unwrap(), true)
                .await
                .unwrap_err(),
            favorites
                .set_track(&TrackRef::parse("tidal:not-a-number").unwrap(), true)
                .await
                .unwrap_err(),
        ] {
            assert!(matches!(error, SourceError::Unsupported(_)), "{error:?}");
        }
    }

    #[tokio::test]
    async fn favorites_while_signed_out_are_auth() {
        let source = TidalSource::new();
        let favorites = source.as_favorites().unwrap();
        assert_eq!(
            favorites.favorite_refs().await.unwrap_err(),
            SourceError::Auth(SIGNED_OUT.into())
        );
        assert_eq!(
            favorites
                .set_track(&TrackRef::tidal(1), true)
                .await
                .unwrap_err(),
            SourceError::Auth(SIGNED_OUT.into())
        );
    }
}
