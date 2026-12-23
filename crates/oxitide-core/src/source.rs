//! What a source is: its instance key, kind, state, activity, capability set
//! and the payload `get_sources` / `source_changed` return (V2-D25 / V2-D36).
//!
//! The key uses the grammar `refs` already enforces, so a [`SourceKey`] can
//! only name something a ref can point at. State and activity stay separate:
//! background work never makes a source unready (V2-D36).

use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use serde::de::Visitor;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

use crate::error::SourceError;
use crate::library::{Favorites, Library, Search};
use crate::quality::{AudioFormat, Quality};
use crate::refs::{is_reserved_source, is_valid_source_key, TrackRef};
use crate::replay_gain::ReplayGain;
use crate::stream::{StreamPlan, StreamSource};
use crate::summary::Metadata;

/// A validated source instance key: `[a-z][a-z0-9-]{0,31}`, never one of the
/// reserved keys (`url`, `oxitide`) and never `http` / `https`.
///
/// Cloning is a refcount bump. Equality, ordering and hashing use the key
/// string, and [`Borrow<str>`] lets a map keyed by `SourceKey` be looked up by
/// the `&str` a ref carries.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceKey(Arc<str>);

impl SourceKey {
    /// Validate `key` as a source instance key.
    ///
    /// `http` and `https` fail the grammar (an absolute URL is not a source);
    /// `url` and `oxitide` are valid in a ref but owned by the app.
    pub fn new(key: &str) -> Result<Self, SourceKeyError> {
        if !is_valid_source_key(key) {
            return Err(SourceKeyError::Invalid(key.to_owned()));
        }
        if is_reserved_source(key) {
            return Err(SourceKeyError::Reserved(key.to_owned()));
        }
        Ok(Self(Arc::from(key)))
    }

    /// The key as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Debug for SourceKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("SourceKey").field(&self.0).finish()
    }
}

impl AsRef<str> for SourceKey {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for SourceKey {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl PartialEq<str> for SourceKey {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for SourceKey {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<SourceKey> for str {
    fn eq(&self, other: &SourceKey) -> bool {
        self == other.as_str()
    }
}

impl PartialEq<SourceKey> for &str {
    fn eq(&self, other: &SourceKey) -> bool {
        *self == other.as_str()
    }
}

impl Serialize for SourceKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SourceKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct KeyVisitor;

        impl Visitor<'_> for KeyVisitor {
            type Value = SourceKey;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a source key")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<SourceKey, E> {
                SourceKey::new(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(KeyVisitor)
    }
}

/// Why a string is not a source key.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SourceKeyError {
    /// Fails `[a-z][a-z0-9-]{0,31}`, or is `http` / `https`.
    #[error("invalid source key: {0:?}")]
    Invalid(String),
    /// Valid in a ref, but owned by the app: `url` or `oxitide`.
    #[error("reserved source key: {0:?}")]
    Reserved(String),
}

/// The shipped implementation a source is (V2-D24: sources are compiled in,
/// never loaded as plugins).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum SourceKind {
    Tidal,
    Local,
}

/// A source's own state, independent of its [`SourceActivity`] (V2-D36).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    /// Usable.
    Ready,
    /// Enabled but never configured.
    NeedsSetup,
    /// The session is gone; the user must sign in.
    SignedOut,
    /// Unreachable, but cached content still plays.
    Offline,
    /// Local only: every library drive is missing.
    Unavailable,
    /// Needs attention; the message says what.
    Error,
    /// Switched off: hidden from the sidebar and search, refs render
    /// "source disabled".
    Disabled,
}

/// A [`SourceState`] with the message a user needs to act on it.
///
/// The message accompanies [`SourceState::Error`] and may explain
/// [`SourceState::Unavailable`] or [`SourceState::Offline`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceStatus {
    pub state: SourceState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Background work a source reports beside its state (V2-D36). It never
/// blocks browsing: a scanning library is still ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceActivity {
    /// Idle.
    None,
    /// Walking a library: `done` of `total` files.
    Scanning { done: u32, total: u32 },
    /// Writing the index: `count` items so far.
    Indexing { count: u32 },
    /// Analysing audio: `done` of `total` tracks.
    Analysing { done: u32, total: u32 },
}

/// What a source can do beyond identity, playback and track summaries
/// (V2-D25).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Capabilities {
    pub search: bool,
    pub library: bool,
    pub favorites: bool,
    pub lyrics: bool,
    pub artwork: bool,
    pub tag_editing: bool,
}

impl Capabilities {
    /// Nothing beyond the required parts: what a source with only `Playback`
    /// and `Metadata` reports.
    pub const fn none() -> Self {
        Self {
            search: false,
            library: false,
            favorites: false,
            lyrics: false,
            artwork: false,
            tag_editing: false,
        }
    }
}

/// The `get_sources` / `source_changed` payload for one source
/// (V2-D25 / V2-D36).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceInfo {
    pub key: SourceKey,
    pub kind: SourceKind,
    /// The user-facing name.
    pub name: String,
    pub state: SourceState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub activity: SourceActivity,
    pub caps: Capabilities,
}

/// The engine-facing, synchronous half of a source (V2-D25, §4.2): it is
/// called on the engine's worker thread, so it may block on disk or the
/// network.
pub trait Playback: Send + Sync {
    /// Turn a track ref into something the engine can open. A track the source
    /// cannot serve is [`SourceError::Unavailable`]; a delivery it does not
    /// implement is [`SourceError::Unsupported`].
    fn resolve(&self, track: &TrackRef, quality: Quality) -> Result<Resolved, SourceError>;
}

/// A playable track plus the fields the shared surfaces show without asking
/// the source again.
///
/// For [`StreamSource::Segmented`] the engine uses the plan's own
/// `replay_gain`; `replay_gain` here repeats it, so a consumer that holds only
/// a `Resolved` sees the same values. [`Resolved::from_plan`] fills both from
/// one plan.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub stream: StreamSource,
    pub replay_gain: ReplayGain,
    /// What the source actually serves; `None` when it cannot tell.
    pub format: Option<AudioFormat>,
}

impl Resolved {
    /// Wrap a stream plan, repeating its loudness and turning its format
    /// fields into the neutral descriptor (`None` when the plan has none).
    pub fn from_plan(plan: StreamPlan) -> Self {
        let format = has_format_fields(&plan).then(|| AudioFormat {
            codec: plan.codec.clone(),
            sample_rate: plan.sample_rate,
            bit_depth: plan.bit_depth,
            channels: None,
            bitrate_kbps: plan.bitrate_kbps,
        });
        Self {
            replay_gain: plan.replay_gain,
            stream: StreamSource::Segmented(plan),
            format,
        }
    }
}

fn has_format_fields(plan: &StreamPlan) -> bool {
    plan.codec.is_some()
        || plan.sample_rate.is_some()
        || plan.bit_depth.is_some()
        || plan.bitrate_kbps.is_some()
}

/// A source: its identity and state, plus the capability traits it implements
/// (V2-D25).
///
/// The registry holds `Arc<dyn Source>`. A capability is present exactly when
/// its accessor returns `Some`, and [`Source::capabilities`] derives the flag
/// from that, so a source cannot advertise a trait it does not implement. The
/// accessors are named `as_*` so they do not collide with the trait method of
/// a type that implements `Search` itself.
///
/// The trait deliberately has no downcast: a caller that needs a source's own
/// rich API (TIDAL's pages, V2-D20) keeps the concrete handle beside the
/// `Arc<dyn Source>` it registers.
pub trait Source: Send + Sync {
    /// The instance key refs of this source carry.
    fn key(&self) -> &SourceKey;
    /// The shipped implementation.
    fn kind(&self) -> SourceKind;
    /// The user-facing name.
    fn name(&self) -> String;
    /// The state and its message, for Settings → Sources and the sidebar.
    fn status(&self) -> SourceStatus;
    /// Background work for the sidebar chip; idle by default.
    fn activity(&self) -> SourceActivity {
        SourceActivity::None
    }
    /// Required: the engine's resolver for this source.
    fn playback(&self) -> &dyn Playback;
    /// Required: the shared catalog read.
    fn metadata(&self) -> &dyn Metadata;
    /// Present when the source implements search.
    fn as_search(&self) -> Option<&dyn Search> {
        None
    }
    /// Present when the source implements the generic library views.
    fn as_library(&self) -> Option<&dyn Library> {
        None
    }
    /// Present when the source implements favorites.
    fn as_favorites(&self) -> Option<&dyn Favorites> {
        None
    }
    /// Derived from the accessors; lyrics, artwork and tag editing stay false
    /// until their traits exist (M5).
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            search: self.as_search().is_some(),
            library: self.as_library().is_some(),
            favorites: self.as_favorites().is_some(),
            ..Capabilities::none()
        }
    }
    /// The `get_sources` / `source_changed` payload for this source.
    fn info(&self) -> SourceInfo {
        let status = self.status();
        SourceInfo {
            key: self.key().clone(),
            kind: self.kind(),
            name: self.name(),
            state: status.state,
            message: status.message,
            activity: self.activity(),
            caps: self.capabilities(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};

    use async_trait::async_trait;
    use serde_json::json;

    use super::*;
    use crate::library::{
        AlbumDetail, AlbumQuery, AlbumSort, ArtistDetail, ArtistQuery, FavoriteRefs, FolderEntry,
        GenreHit, Page, Paged, SearchHits, SortDirection, TrackQuery,
    };
    use crate::refs::{AlbumRef, ArtistRef};
    use crate::stream::Segment;
    use crate::summary::{AlbumSummary, ArtistSummary, TrackSummary};

    /// Runs a future the fakes make immediately ready. A `Pending` result means
    /// a fake scheduled work, which core has no executor for.
    fn poll_once<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => value,
            Poll::Pending => panic!("the fake's future is not immediately ready"),
        }
    }

    fn fake_summary(track: &TrackRef) -> Option<TrackSummary> {
        matches!(track.id(), "5" | "7").then(|| {
            TrackSummary::new(
                track.clone(),
                format!("Track {}", track.id()),
                "Fake artist",
                1,
            )
        })
    }

    fn fake_album() -> AlbumSummary {
        AlbumSummary::new(
            AlbumRef::parse("local:album-1").unwrap(),
            "Fake album",
            "Fake artist",
        )
    }

    struct BareSource {
        key: SourceKey,
        status: SourceStatus,
        activity: SourceActivity,
    }

    impl BareSource {
        fn ready() -> Self {
            Self {
                key: SourceKey::new("local").unwrap(),
                status: SourceStatus {
                    state: SourceState::Ready,
                    message: None,
                },
                activity: SourceActivity::None,
            }
        }
    }

    impl Playback for BareSource {
        fn resolve(&self, track: &TrackRef, _quality: Quality) -> Result<Resolved, SourceError> {
            Err(SourceError::Unsupported(format!(
                "the fake cannot play {track}"
            )))
        }
    }

    #[async_trait]
    impl Metadata for BareSource {
        async fn track_summaries(
            &self,
            tracks: &[TrackRef],
        ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
            Ok(tracks.iter().map(fake_summary).collect())
        }
    }

    impl Source for BareSource {
        fn key(&self) -> &SourceKey {
            &self.key
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Local
        }

        fn name(&self) -> String {
            "Local library".into()
        }

        fn status(&self) -> SourceStatus {
            self.status.clone()
        }

        fn activity(&self) -> SourceActivity {
            self.activity
        }

        fn playback(&self) -> &dyn Playback {
            self
        }

        fn metadata(&self) -> &dyn Metadata {
            self
        }
    }

    struct FullSource {
        key: SourceKey,
    }

    impl FullSource {
        fn new() -> Self {
            Self {
                key: SourceKey::new("jf-a1b2c3").unwrap(),
            }
        }
    }

    impl Playback for FullSource {
        fn resolve(&self, track: &TrackRef, _quality: Quality) -> Result<Resolved, SourceError> {
            Err(SourceError::Unsupported(format!(
                "the fake cannot play {track}"
            )))
        }
    }

    #[async_trait]
    impl Metadata for FullSource {
        async fn track_summaries(
            &self,
            tracks: &[TrackRef],
        ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
            Ok(vec![None; tracks.len()])
        }
    }

    #[async_trait]
    impl Search for FullSource {
        async fn search(&self, _query: &str, _limit: u32) -> Result<SearchHits, SourceError> {
            Ok(SearchHits {
                tracks: fake_summary(&TrackRef::new("jf-a1b2c3", "5").unwrap())
                    .into_iter()
                    .collect(),
                albums: Vec::new(),
                artists: Vec::new(),
                genres: Vec::new(),
                corrected: None,
            })
        }
    }

    #[async_trait]
    impl Library for FullSource {
        async fn albums(&self, _query: &AlbumQuery) -> Result<Paged<AlbumSummary>, SourceError> {
            Ok(Paged {
                items: vec![fake_album()],
                total: 1,
            })
        }

        async fn artists(&self, _query: &ArtistQuery) -> Result<Paged<ArtistSummary>, SourceError> {
            Ok(Paged {
                items: Vec::new(),
                total: 0,
            })
        }

        async fn tracks(&self, _query: &TrackQuery) -> Result<Paged<TrackSummary>, SourceError> {
            Ok(Paged {
                items: Vec::new(),
                total: 0,
            })
        }

        async fn album(&self, album: &AlbumRef) -> Result<AlbumDetail, SourceError> {
            Ok(AlbumDetail {
                album: AlbumSummary {
                    album: album.clone(),
                    ..fake_album()
                },
                tracks: Vec::new(),
            })
        }

        async fn artist(&self, artist: &ArtistRef) -> Result<ArtistDetail, SourceError> {
            Ok(ArtistDetail {
                artist: ArtistSummary::new(artist.clone(), "Fake artist"),
                albums: Vec::new(),
            })
        }

        async fn genres(&self, _within: &[String]) -> Result<Vec<GenreHit>, SourceError> {
            Ok(vec![GenreHit {
                name: "fake".into(),
                tracks: 1,
                albums: 1,
                artists: Some(1),
                all_artists: Some(1),
            }])
        }

        async fn folder(
            &self,
            id: Option<&str>,
            _page: Page,
        ) -> Result<Paged<FolderEntry>, SourceError> {
            Ok(Paged {
                items: vec![FolderEntry::folder(id.unwrap_or("root"), "Fake folder")],
                total: 1,
            })
        }
    }

    #[async_trait]
    impl Favorites for FullSource {
        async fn favorite_refs(&self) -> Result<FavoriteRefs, SourceError> {
            Ok(FavoriteRefs {
                tracks: vec![TrackRef::new("jf-a1b2c3", "5").unwrap()],
                albums: Vec::new(),
                artists: Vec::new(),
            })
        }

        async fn set_track(&self, _track: &TrackRef, _favorite: bool) -> Result<(), SourceError> {
            Ok(())
        }

        async fn set_album(&self, _album: &AlbumRef, _favorite: bool) -> Result<(), SourceError> {
            Ok(())
        }

        async fn set_artist(
            &self,
            _artist: &ArtistRef,
            _favorite: bool,
        ) -> Result<(), SourceError> {
            Ok(())
        }
    }

    impl Source for FullSource {
        fn key(&self) -> &SourceKey {
            &self.key
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Local
        }

        fn name(&self) -> String {
            "Fake server".into()
        }

        fn status(&self) -> SourceStatus {
            SourceStatus {
                state: SourceState::Ready,
                message: None,
            }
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

        fn as_library(&self) -> Option<&dyn Library> {
            Some(self)
        }

        fn as_favorites(&self) -> Option<&dyn Favorites> {
            Some(self)
        }
    }

    fn info(state: SourceState, message: Option<&str>, activity: SourceActivity) -> SourceInfo {
        SourceInfo {
            key: SourceKey::new("local").unwrap(),
            kind: SourceKind::Local,
            name: "Local library".into(),
            state,
            message: message.map(str::to_owned),
            activity,
            caps: Capabilities::none(),
        }
    }

    #[test]
    fn source_keys_follow_the_ref_grammar_without_reserved_keys() {
        let longest = "a".repeat(32);
        for valid in [
            "tidal",
            "local",
            "jf-a1b2c3",
            "a",
            "a-0-b",
            longest.as_str(),
        ] {
            assert!(SourceKey::new(valid).is_ok(), "{valid:?} should be valid");
        }
        for invalid in [
            "", "Tidal", "1tidal", "-tidal", "tidal_", "tidal.", "http", "https",
        ] {
            assert!(
                matches!(SourceKey::new(invalid), Err(SourceKeyError::Invalid(_))),
                "{invalid:?} should be invalid"
            );
        }
        assert!(matches!(
            SourceKey::new(&"a".repeat(33)),
            Err(SourceKeyError::Invalid(_))
        ));
        for reserved in ["url", "oxitide"] {
            assert!(
                matches!(SourceKey::new(reserved), Err(SourceKeyError::Reserved(_))),
                "{reserved:?} should be reserved"
            );
        }

        let key = SourceKey::new("jf-a1b2c3").unwrap();
        assert_eq!(key.as_str(), "jf-a1b2c3");
        assert_eq!(key.to_string(), "jf-a1b2c3");
        assert_eq!(format!("{key:?}"), "SourceKey(\"jf-a1b2c3\")");
        assert_eq!(key.clone(), key);
        assert_eq!(key.as_ref(), "jf-a1b2c3");
        assert_eq!(Borrow::<str>::borrow(&key), "jf-a1b2c3");
        assert!(is_valid_source_key(key.as_str()));
        assert!(!is_reserved_source(key.as_str()));

        let mut sources = std::collections::HashMap::new();
        sources.insert(SourceKey::new("tidal").unwrap(), 1);
        assert_eq!(sources.get("tidal"), Some(&1));
    }

    #[test]
    fn source_key_errors_name_the_problem() {
        assert_eq!(
            SourceKey::new("Tidal").unwrap_err().to_string(),
            "invalid source key: \"Tidal\""
        );
        assert_eq!(
            SourceKey::new("oxitide").unwrap_err().to_string(),
            "reserved source key: \"oxitide\""
        );
        let error: &dyn std::error::Error = &SourceKey::new("url").unwrap_err();
        assert!(error.to_string().contains("url"));
    }

    #[test]
    fn source_key_compares_with_strings_both_ways() {
        let key = SourceKey::new("tidal").unwrap();
        assert!(key == "tidal");
        assert!(key == *"tidal");
        assert!("tidal" == key);
        assert!(*"tidal" == key);
        assert!(key != "local");
        assert!("local" != key);
    }

    #[test]
    fn source_key_serde_is_a_plain_validated_string() {
        let key = SourceKey::new("jf-a1b2c3").unwrap();
        assert_eq!(serde_json::to_string(&key).unwrap(), "\"jf-a1b2c3\"");
        assert_eq!(
            serde_json::from_str::<SourceKey>("\"jf-a1b2c3\"").unwrap(),
            key
        );

        for bad in [
            "\"url\"",
            "\"oxitide\"",
            "\"Tidal\"",
            "\"http\"",
            "\"\"",
            "1",
            "null",
            "{}",
        ] {
            assert!(
                serde_json::from_str::<SourceKey>(bad).is_err(),
                "{bad} read as a source key"
            );
        }
        assert!(serde_json::from_str::<SourceKey>("\"url\"")
            .unwrap_err()
            .to_string()
            .contains("reserved source key"));
    }

    #[test]
    fn source_kind_is_lowercase() {
        assert_eq!(
            serde_json::to_string(&SourceKind::Tidal).unwrap(),
            "\"tidal\""
        );
        assert_eq!(
            serde_json::to_string(&SourceKind::Local).unwrap(),
            "\"local\""
        );
        assert_eq!(
            serde_json::from_str::<SourceKind>("\"local\"").unwrap(),
            SourceKind::Local
        );
        for bad in ["\"Tidal\"", "\"jellyfin\"", "1", "null"] {
            assert!(serde_json::from_str::<SourceKind>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn source_state_is_snake_case() {
        for (state, text) in [
            (SourceState::Ready, "\"ready\""),
            (SourceState::NeedsSetup, "\"needs_setup\""),
            (SourceState::SignedOut, "\"signed_out\""),
            (SourceState::Offline, "\"offline\""),
            (SourceState::Unavailable, "\"unavailable\""),
            (SourceState::Error, "\"error\""),
            (SourceState::Disabled, "\"disabled\""),
        ] {
            assert_eq!(serde_json::to_string(&state).unwrap(), text);
            assert_eq!(serde_json::from_str::<SourceState>(text).unwrap(), state);
        }
        for bad in ["\"needsSetup\"", "\"Ready\"", "\"signed-out\"", "0"] {
            assert!(serde_json::from_str::<SourceState>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn source_status_pins_its_shape() {
        assert_eq!(
            serde_json::to_value(SourceStatus {
                state: SourceState::Ready,
                message: None,
            })
            .unwrap(),
            json!({ "state": "ready" })
        );
        assert_eq!(
            serde_json::to_value(SourceStatus {
                state: SourceState::Error,
                message: Some("the session expired".into()),
            })
            .unwrap(),
            json!({ "state": "error", "message": "the session expired" })
        );
        assert_eq!(
            serde_json::from_value::<SourceStatus>(json!({ "state": "offline" })).unwrap(),
            SourceStatus {
                state: SourceState::Offline,
                message: None,
            }
        );
    }

    #[test]
    fn source_activity_is_tagged_by_kind() {
        for (activity, expected) in [
            (SourceActivity::None, json!({ "kind": "none" })),
            (
                SourceActivity::Scanning {
                    done: 120,
                    total: 3000,
                },
                json!({ "kind": "scanning", "done": 120, "total": 3000 }),
            ),
            (
                SourceActivity::Indexing { count: 42 },
                json!({ "kind": "indexing", "count": 42 }),
            ),
            (
                SourceActivity::Analysing {
                    done: 7,
                    total: 3000,
                },
                json!({ "kind": "analysing", "done": 7, "total": 3000 }),
            ),
        ] {
            assert_eq!(serde_json::to_value(activity).unwrap(), expected);
            assert_eq!(
                serde_json::from_value::<SourceActivity>(expected).unwrap(),
                activity
            );
        }
        assert!(serde_json::from_value::<SourceActivity>(json!({ "kind": "waiting" })).is_err());
        assert!(
            serde_json::from_value::<SourceActivity>(json!({ "kind": "scanning", "done": 1 }))
                .is_err()
        );
    }

    #[test]
    fn capabilities_default_is_all_false_and_reads_partial_objects() {
        let none = Capabilities::none();
        assert_eq!(Capabilities::default(), none);
        assert_eq!(
            serde_json::to_value(none).unwrap(),
            json!({
                "search": false,
                "library": false,
                "favorites": false,
                "lyrics": false,
                "artwork": false,
                "tag_editing": false,
            })
        );
        let read: Capabilities = serde_json::from_value(json!({ "library": true })).unwrap();
        assert!(read.library);
        assert!(!read.search);
        assert!(!read.tag_editing);
    }

    #[test]
    fn source_info_pins_its_shape_in_every_state() {
        let ready = info(SourceState::Ready, None, SourceActivity::None);
        assert_eq!(
            serde_json::to_value(&ready).unwrap(),
            json!({
                "key": "local",
                "kind": "local",
                "name": "Local library",
                "state": "ready",
                "activity": { "kind": "none" },
                "caps": {
                    "search": false,
                    "library": false,
                    "favorites": false,
                    "lyrics": false,
                    "artwork": false,
                    "tag_editing": false,
                },
            })
        );
        assert_eq!(
            serde_json::from_value::<SourceInfo>(serde_json::to_value(&ready).unwrap()).unwrap(),
            ready
        );

        for (state, text) in [
            (SourceState::Ready, "ready"),
            (SourceState::NeedsSetup, "needs_setup"),
            (SourceState::SignedOut, "signed_out"),
            (SourceState::Offline, "offline"),
            (SourceState::Unavailable, "unavailable"),
            (SourceState::Error, "error"),
            (SourceState::Disabled, "disabled"),
        ] {
            let value = serde_json::to_value(info(
                state,
                Some("explain"),
                SourceActivity::Indexing { count: 1 },
            ))
            .unwrap();
            assert_eq!(value.get("state"), Some(&json!(text)));
            assert_eq!(value.get("message"), Some(&json!("explain")));
            assert_eq!(
                value.get("activity"),
                Some(&json!({ "kind": "indexing", "count": 1 }))
            );
            assert_eq!(
                serde_json::from_value::<SourceInfo>(value).unwrap(),
                info(
                    state,
                    Some("explain"),
                    SourceActivity::Indexing { count: 1 }
                )
            );
        }

        for activity in [
            SourceActivity::None,
            SourceActivity::Scanning {
                done: 12,
                total: 300,
            },
            SourceActivity::Indexing { count: 42 },
            SourceActivity::Analysing { done: 2, total: 9 },
        ] {
            let info = info(SourceState::Ready, None, activity);
            let value = serde_json::to_value(&info).unwrap();
            assert_eq!(
                value.get("activity"),
                Some(&serde_json::to_value(activity).unwrap())
            );
            assert_eq!(serde_json::from_value::<SourceInfo>(value).unwrap(), info);
        }
    }

    #[test]
    fn source_info_reads_a_missing_message() {
        let read: SourceInfo = serde_json::from_value(json!({
            "key": "tidal",
            "kind": "tidal",
            "name": "TIDAL",
            "state": "signed_out",
            "activity": { "kind": "none" },
            "caps": { "search": true, "favorites": true },
        }))
        .unwrap();
        assert_eq!(read.message, None);
        assert_eq!(read.state, SourceState::SignedOut);
        assert!(read.caps.search);
        assert!(read.caps.favorites);
        assert!(!read.caps.library);
    }

    #[test]
    fn source_identity_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SourceKey>();
        assert_send_sync::<SourceKeyError>();
        assert_send_sync::<SourceKind>();
        assert_send_sync::<SourceState>();
        assert_send_sync::<SourceStatus>();
        assert_send_sync::<SourceActivity>();
        assert_send_sync::<Capabilities>();
        assert_send_sync::<SourceInfo>();
    }

    #[test]
    fn a_source_with_only_the_required_parts_reports_no_capabilities() {
        let source = BareSource::ready();
        assert!(source.as_search().is_none());
        assert!(source.as_library().is_none());
        assert!(source.as_favorites().is_none());
        assert_eq!(source.capabilities(), Capabilities::none());
        assert_eq!(source.activity(), SourceActivity::None);
        assert_eq!(source.kind(), SourceKind::Local);
        assert_eq!(source.name(), "Local library");
        assert_eq!(source.key().as_str(), "local");
        assert_eq!(
            source.status(),
            SourceStatus {
                state: SourceState::Ready,
                message: None,
            }
        );
        assert_eq!(
            serde_json::to_value(source.info()).unwrap(),
            json!({
                "key": "local",
                "kind": "local",
                "name": "Local library",
                "state": "ready",
                "activity": { "kind": "none" },
                "caps": {
                    "search": false,
                    "library": false,
                    "favorites": false,
                    "lyrics": false,
                    "artwork": false,
                    "tag_editing": false,
                },
            })
        );
    }

    #[test]
    fn a_full_source_calls_every_capability_on_the_concrete_type() {
        // The `as_*` accessors and the capability methods coexist on one type
        // without an ambiguous method name.
        let source = FullSource::new();
        assert!(source.as_search().is_some());
        assert!(source.as_library().is_some());
        assert!(source.as_favorites().is_some());

        let caps = source.capabilities();
        assert!(caps.search);
        assert!(caps.library);
        assert!(caps.favorites);
        assert!(!caps.lyrics);
        assert!(!caps.artwork);
        assert!(!caps.tag_editing);
        assert_eq!(
            serde_json::to_value(source.info()).unwrap()["caps"],
            json!({
                "search": true,
                "library": true,
                "favorites": true,
                "lyrics": false,
                "artwork": false,
                "tag_editing": false,
            })
        );

        // Every call below resolves on `FullSource` itself, not through `&dyn`.
        let hits = poll_once(source.search("anything", 5)).unwrap();
        assert_eq!(hits.tracks.len(), 1);
        assert_eq!(hits.albums.len(), 0);
        assert_eq!(hits.artists.len(), 0);

        let page = poll_once(source.albums(&AlbumQuery {
            sort: AlbumSort::Title,
            direction: SortDirection::Ascending,
            genres: Vec::new(),
            page: Page {
                offset: 0,
                limit: 10,
            },
        }))
        .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.items.len(), 1);

        let roots = poll_once(source.folder(
            None,
            Page {
                offset: 0,
                limit: 10,
            },
        ))
        .unwrap();
        assert_eq!(roots.total, 1);
        assert!(matches!(
            roots.items.as_slice(),
            [FolderEntry::Folder { .. }]
        ));
        assert_eq!(poll_once(source.genres(&[])).unwrap()[0].name, "fake");

        let favorites = poll_once(source.favorite_refs()).unwrap();
        assert_eq!(favorites.tracks.len(), 1);
        poll_once(source.set_track(&TrackRef::new("jf-a1b2c3", "5").unwrap(), true)).unwrap();
    }

    #[test]
    fn info_carries_status_message_and_activity() {
        let source = BareSource {
            key: SourceKey::new("local").unwrap(),
            status: SourceStatus {
                state: SourceState::Error,
                message: Some("a library drive is missing".into()),
            },
            activity: SourceActivity::Analysing { done: 2, total: 9 },
        };
        let info = source.info();
        assert_eq!(info.key, SourceKey::new("local").unwrap());
        assert_eq!(info.kind, SourceKind::Local);
        assert_eq!(info.name, "Local library");
        assert_eq!(info.state, SourceState::Error);
        assert_eq!(info.message.as_deref(), Some("a library drive is missing"));
        assert_eq!(
            info.activity,
            SourceActivity::Analysing { done: 2, total: 9 }
        );
        assert_eq!(info.caps, Capabilities::none());
    }

    #[test]
    fn track_summaries_keeps_order_and_reports_unknown_refs_as_none() {
        let source = BareSource::ready();
        let input = [
            TrackRef::parse("local:5").unwrap(),
            TrackRef::parse("local:6").unwrap(),
            TrackRef::parse("local:7").unwrap(),
        ];
        let summaries = poll_once(source.metadata().track_summaries(&input)).unwrap();
        assert_eq!(summaries.len(), input.len());
        assert_eq!(summaries[0].as_ref().unwrap().track, input[0]);
        assert_eq!(summaries[0].as_ref().unwrap().title, "Track 5");
        assert!(summaries[1].is_none());
        assert_eq!(summaries[2].as_ref().unwrap().track, input[2]);
        assert_eq!(summaries[2].as_ref().unwrap().title, "Track 7");
    }

    #[test]
    fn every_trait_is_object_safe_and_shared() {
        fn assert_send_sync<T: Send + Sync + ?Sized>() {}
        assert_send_sync::<dyn Playback>();
        assert_send_sync::<dyn Metadata>();
        assert_send_sync::<dyn Search>();
        assert_send_sync::<dyn Library>();
        assert_send_sync::<dyn Favorites>();
        assert_send_sync::<dyn Source>();
        assert_send_sync::<Arc<dyn Source>>();

        let source: Arc<dyn Source> = Arc::new(BareSource::ready());
        assert_eq!(source.key().as_str(), "local");
        assert!(source.as_search().is_none());
        assert!(source.as_library().is_none());
        assert!(source.as_favorites().is_none());
        assert_eq!(source.capabilities(), Capabilities::none());
        assert!(poll_once(source.metadata().track_summaries(&[]))
            .unwrap()
            .is_empty());
        assert_eq!(
            source
                .playback()
                .resolve(&TrackRef::tidal(1), Quality::High)
                .unwrap_err(),
            SourceError::Unsupported("the fake cannot play tidal:1".into())
        );
    }

    #[test]
    fn resolved_from_plan_repeats_the_plan_fields() {
        let plan = StreamPlan {
            init_url: None,
            segments: vec![Segment {
                url: "https://cdn.example/0.m4s".into(),
                start_ticks: 0,
                duration_ticks: 96_000,
            }],
            timescale: 96_000,
            codec: Some("flac".into()),
            sample_rate: Some(44_100),
            bit_depth: Some(16),
            bitrate_kbps: Some(900),
            quality: Some(Quality::Lossless),
            manifest_hash: Some(7),
            replay_gain: ReplayGain {
                track_gain_db: Some(-6.5),
                track_peak: Some(0.5),
                album_gain_db: None,
                album_peak: None,
            },
        };
        let resolved = Resolved::from_plan(plan.clone());
        assert_eq!(resolved.replay_gain, plan.replay_gain);
        assert_eq!(
            resolved.format,
            Some(AudioFormat {
                codec: Some("flac".into()),
                sample_rate: Some(44_100),
                bit_depth: Some(16),
                channels: None,
                bitrate_kbps: Some(900),
            })
        );
        match &resolved.stream {
            StreamSource::Segmented(embedded) => assert_eq!(embedded, &plan),
            other => panic!("expected a segmented plan, got {other:?}"),
        }

        let single = Resolved::from_plan(StreamPlan::single("https://cdn.example/a.mp4".into()));
        assert_eq!(single.format, None);
        assert_eq!(single.replay_gain, ReplayGain::default());
        assert!(matches!(single.stream, StreamSource::Segmented(_)));
    }
}
