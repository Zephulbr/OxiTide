//! Typed references over the one string form `<source>:<id>` (V2-D19).
//!
//! A ref keeps its canonical string and the byte index of its first colon, so
//! cloning is a refcount bump and equality, ordering and hashing compare the
//! string. The kind parameter is a zero-sized marker: a [`TrackRef`] and an
//! [`AlbumRef`] cannot be mixed.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::str::FromStr;
use std::sync::Arc;

use serde::de::{Error as _, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// The source 1.x data implies when it only carries a number.
const TIDAL: &str = "tidal";
/// Absolute image URLs: valid in a ref, never a source instance (V2-D19).
const URL: &str = "url";
/// App-owned items: OxiTide playlists (V2-D21).
const OXITIDE: &str = "oxitide";
/// The longest source key: `[a-z][a-z0-9-]{0,31}`.
const MAX_SOURCE_LEN: usize = 32;

/// Whether `key` can name a source instance: `[a-z][a-z0-9-]{0,31}`.
/// `http` and `https` never can, because a ref with that prefix would be
/// ambiguous with the absolute URLs 1.x wrote.
pub fn is_valid_source_key(key: &str) -> bool {
    if key.is_empty() || key.len() > MAX_SOURCE_LEN || key == "http" || key == "https" {
        return false;
    }
    let Some((&first, rest)) = key.as_bytes().split_first() else {
        return false;
    };
    first.is_ascii_lowercase()
        && rest
            .iter()
            .all(|&byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Whether `key` is reserved: valid in a ref, but never names a source
/// instance. The registry must reject it when a source is registered.
pub fn is_reserved_source(key: &str) -> bool {
    key == URL || key == OXITIDE
}

mod sealed {
    /// What a kind decides beyond its name: which 1.x shapes are readable.
    pub trait Sealed {
        /// The alias shown in `Debug`.
        const NAME: &'static str;
        /// 1.x wrote the id as a JSON number and as a decimal string.
        const LEGACY_NUMBER: bool = false;
        /// 1.x artwork and playlist ids were bare dashed UUIDs.
        const LEGACY_UUID: bool = false;
        /// 1.x mix covers were absolute image URLs.
        const LEGACY_URL: bool = false;
    }
}

/// A ref kind, named by the zero-sized markers in [`kind`]. Sealed: a ref is
/// only ever a track, album, artist, playlist or artwork ref.
pub trait RefKind: sealed::Sealed + 'static {}

/// The marker types naming each kind of ref.
pub mod kind {
    /// A playable track.
    #[derive(Debug, Clone, Copy)]
    pub struct Track;
    /// An album.
    #[derive(Debug, Clone, Copy)]
    pub struct Album;
    /// An artist.
    #[derive(Debug, Clone, Copy)]
    pub struct Artist;
    /// A playlist, TIDAL's or an app-owned one (V2-D21).
    #[derive(Debug, Clone, Copy)]
    pub struct Playlist;
    /// Cover artwork.
    #[derive(Debug, Clone, Copy)]
    pub struct Art;
}

impl sealed::Sealed for kind::Track {
    const NAME: &'static str = "TrackRef";
    const LEGACY_NUMBER: bool = true;
}

impl RefKind for kind::Track {}

impl sealed::Sealed for kind::Album {
    const NAME: &'static str = "AlbumRef";
    const LEGACY_NUMBER: bool = true;
}

impl RefKind for kind::Album {}

impl sealed::Sealed for kind::Artist {
    const NAME: &'static str = "ArtistRef";
    const LEGACY_NUMBER: bool = true;
}

impl RefKind for kind::Artist {}

impl sealed::Sealed for kind::Playlist {
    const NAME: &'static str = "PlaylistRef";
    const LEGACY_UUID: bool = true;
}

impl RefKind for kind::Playlist {}

impl sealed::Sealed for kind::Art {
    const NAME: &'static str = "ArtRef";
    const LEGACY_UUID: bool = true;
    const LEGACY_URL: bool = true;
}

impl RefKind for kind::Art {}

/// The ref of a track.
pub type TrackRef = Ref<kind::Track>;
/// The ref of an album.
pub type AlbumRef = Ref<kind::Album>;
/// The ref of an artist.
pub type ArtistRef = Ref<kind::Artist>;
/// The ref of a playlist.
pub type PlaylistRef = Ref<kind::Playlist>;
/// The ref of cover artwork.
pub type ArtRef = Ref<kind::Art>;

/// Why a string is not a ref.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RefError {
    /// The part before the first colon is not a source key.
    #[error("invalid source key: {0:?}")]
    SourceKey(String),
    /// The id is everything after the first colon and cannot be empty.
    #[error("empty ref id")]
    EmptyId,
    /// The string has no colon, so it carries no source.
    #[error("not a reference (no source): {0:?}")]
    Malformed(String),
}

/// A typed `<source>:<id>` reference.
///
/// Equality, ordering, hashing and `Display` use the canonical string.
/// Deserialization also reads the 1.x shapes (V2-D34); serialization always
/// writes the canonical form.
pub struct Ref<K: RefKind> {
    raw: Arc<str>,
    /// Byte index of the first colon. It is a char boundary because a source
    /// key is ASCII.
    colon: u16,
    _kind: PhantomData<fn() -> K>,
}

impl<K: RefKind> Ref<K> {
    /// Build a ref from its two parts. `id` may contain colons; it may not be
    /// empty.
    pub fn new(source: &str, id: &str) -> Result<Self, RefError> {
        if !is_valid_source_key(source) {
            return Err(RefError::SourceKey(source.to_owned()));
        }
        if id.is_empty() {
            return Err(RefError::EmptyId);
        }
        Ok(Self::from_valid(source, id))
    }

    /// Parse the canonical `<source>:<id>` form. Unlike [`Ref::from_legacy_str`]
    /// it accepts no 1.x shape.
    pub fn parse(text: &str) -> Result<Self, RefError> {
        let Some((source, id)) = text.split_once(':') else {
            return Err(RefError::Malformed(text.to_owned()));
        };
        if !is_valid_source_key(source) {
            return Err(RefError::SourceKey(source.to_owned()));
        }
        if id.is_empty() {
            return Err(RefError::EmptyId);
        }
        Ok(Self {
            raw: Arc::from(text),
            colon: source.len() as u16,
            _kind: PhantomData,
        })
    }

    /// Read a 2.0 ref or a 1.x id string for this kind (V2-D34): a bare
    /// decimal id for tracks, albums and artists, a dashed UUID for artwork
    /// and playlists, and an absolute `http(s)` URL for artwork. Anything
    /// else is `None`.
    pub fn from_legacy_str(text: &str) -> Option<Self> {
        if let Ok(reference) = Self::parse(text) {
            return Some(reference);
        }
        if K::LEGACY_NUMBER && is_ascii_number(text) {
            return Some(Self::from_valid(TIDAL, text));
        }
        if K::LEGACY_UUID && is_dashed_uuid(text) {
            // Keep the case 1.x wrote: reads never rewrite a value, and the
            // UI's ref helpers build the same string for the same input.
            return Some(Self::from_valid(TIDAL, text));
        }
        if K::LEGACY_URL && is_absolute_http_url(text) {
            return Some(Self::from_valid(URL, text));
        }
        None
    }

    /// The source key.
    pub fn source(&self) -> &str {
        &self.raw[..usize::from(self.colon)]
    }

    /// The id: everything after the first colon.
    pub fn id(&self) -> &str {
        &self.raw[usize::from(self.colon) + 1..]
    }

    /// The canonical string.
    pub fn as_str(&self) -> &str {
        &self.raw
    }

    /// Whether this ref names `source`.
    pub fn is_source(&self, source: &str) -> bool {
        self.source() == source
    }

    /// A 1.x bare numeric id. Only track, album and artist ids were written
    /// as numbers; the other kinds return `None`.
    fn from_legacy_number(number: u64) -> Option<Self> {
        if K::LEGACY_NUMBER {
            Some(Self::tidal_number(number))
        } else {
            None
        }
    }

    /// `tidal:<id>`, already known to be a valid ref.
    fn tidal_number(id: u64) -> Self {
        Self::from_valid(TIDAL, &id.to_string())
    }

    /// The numeric id of a `tidal` ref, if it has one.
    fn numeric_tidal_id(&self) -> Option<u64> {
        let id = self.id();
        if self.is_source(TIDAL) && is_ascii_number(id) {
            id.parse().ok()
        } else {
            None
        }
    }

    /// Build the canonical string from parts that are already known valid.
    fn from_valid(source: &str, id: &str) -> Self {
        let mut raw = String::with_capacity(source.len() + 1 + id.len());
        raw.push_str(source);
        raw.push(':');
        raw.push_str(id);
        Self {
            raw: Arc::from(raw),
            colon: source.len() as u16,
            _kind: PhantomData,
        }
    }
}

impl Ref<kind::Track> {
    /// The ref of TIDAL track `id`.
    pub fn tidal(id: u64) -> Self {
        Self::tidal_number(id)
    }

    /// The TIDAL track id, when this is a `tidal` ref with a numeric id.
    pub fn tidal_id(&self) -> Option<u64> {
        self.numeric_tidal_id()
    }
}

impl Ref<kind::Album> {
    /// The ref of TIDAL album `id`.
    pub fn tidal(id: u64) -> Self {
        Self::tidal_number(id)
    }

    /// The TIDAL album id, when this is a `tidal` ref with a numeric id.
    pub fn tidal_id(&self) -> Option<u64> {
        self.numeric_tidal_id()
    }
}

impl Ref<kind::Artist> {
    /// The ref of TIDAL artist `id`.
    pub fn tidal(id: u64) -> Self {
        Self::tidal_number(id)
    }

    /// The TIDAL artist id, when this is a `tidal` ref with a numeric id.
    pub fn tidal_id(&self) -> Option<u64> {
        self.numeric_tidal_id()
    }
}

impl<K: RefKind> Clone for Ref<K> {
    fn clone(&self) -> Self {
        Self {
            raw: Arc::clone(&self.raw),
            colon: self.colon,
            _kind: PhantomData,
        }
    }
}

impl<K: RefKind> PartialEq for Ref<K> {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl<K: RefKind> Eq for Ref<K> {}

impl<K: RefKind> PartialOrd for Ref<K> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<K: RefKind> Ord for Ref<K> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.raw.cmp(&other.raw)
    }
}

impl<K: RefKind> Hash for Ref<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}

impl<K: RefKind> fmt::Display for Ref<K> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.raw)
    }
}

impl<K: RefKind> fmt::Debug for Ref<K> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple(K::NAME).field(&self.raw).finish()
    }
}

impl<K: RefKind> FromStr for Ref<K> {
    type Err = RefError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl<K: RefKind> Serialize for Ref<K> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.raw)
    }
}

impl<'de, K: RefKind> Deserialize<'de> for Ref<K> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(RefVisitor(PhantomData))
    }
}

struct RefVisitor<K: RefKind>(PhantomData<fn() -> K>);

impl<'de, K: RefKind> Visitor<'de> for RefVisitor<K> {
    type Value = Ref<K>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} as a ref string or a 1.x id", K::NAME)
    }

    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ref::from_legacy_str(value)
            .ok_or_else(|| E::custom(format!("not a {}: {value:?}", K::NAME)))
    }

    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ref::from_legacy_number(value)
            .ok_or_else(|| E::custom(format!("not a {}: {value}", K::NAME)))
    }

    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
        let number =
            u64::try_from(value).map_err(|_| E::custom(format!("not a {}: {value}", K::NAME)))?;
        self.visit_u64(number)
    }
}

/// A credited artist: a ref plus the name shown when the link was made.
///
/// Serialized as `{ "ref": "<ref>", "name": "<name>" }`; also reads the 1.x
/// `{ "id": <number>, "name": … }` shape.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct ArtistLink {
    /// The artist.
    #[serde(rename = "ref")]
    pub artist: ArtistRef,
    /// The name at the time the link was made.
    pub name: String,
}

impl<'de> Deserialize<'de> for ArtistLink {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct RawLink {
            #[serde(rename = "ref", default)]
            reference: Option<RawArtistId>,
            #[serde(default)]
            id: Option<RawArtistId>,
            #[serde(default)]
            name: String,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawArtistId {
            Number(u64),
            Text(String),
        }

        let raw = RawLink::deserialize(deserializer)?;
        let artist = match raw.reference.or(raw.id) {
            Some(RawArtistId::Number(number)) => ArtistRef::from_legacy_number(number),
            Some(RawArtistId::Text(text)) => ArtistRef::from_legacy_str(&text),
            None => None,
        }
        .ok_or_else(|| D::Error::custom("artist link without a readable id"))?;
        Ok(ArtistLink {
            artist,
            name: raw.name,
        })
    }
}

/// Serde helpers for optional ref fields, where a 1.x value that is not
/// readable must become `None` instead of failing the whole record (V2-D34:
/// "anything else → `None`"). The field still needs `#[serde(default)]` so a
/// missing key reads as `None` too.
pub mod lenient {
    use serde::de::IgnoredAny;
    use serde::{Deserialize, Deserializer};

    use crate::refs::{Ref, RefKind};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum LenientValue {
        Text(String),
        Number(u64),
        Other(IgnoredAny),
    }

    fn deserialize_opt<'de, K, D>(deserializer: D) -> Result<Option<Ref<K>>, D::Error>
    where
        K: RefKind,
        D: Deserializer<'de>,
    {
        Ok(match Option::<LenientValue>::deserialize(deserializer)? {
            Some(LenientValue::Text(text)) => Ref::from_legacy_str(&text),
            Some(LenientValue::Number(number)) => Ref::from_legacy_number(number),
            Some(LenientValue::Other(_)) | None => None,
        })
    }

    /// `Option<ArtRef>` where an unreadable value is `None`.
    pub mod opt_art {
        use serde::{Deserializer, Serialize, Serializer};

        use crate::refs::{kind, ArtRef};

        use super::deserialize_opt;

        pub fn serialize<S: Serializer>(
            value: &Option<ArtRef>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            value.serialize(serializer)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<ArtRef>, D::Error> {
            deserialize_opt::<kind::Art, D>(deserializer)
        }
    }

    /// `Option<AlbumRef>` where an unreadable value is `None`.
    pub mod opt_album {
        use serde::{Deserializer, Serialize, Serializer};

        use crate::refs::{kind, AlbumRef};

        use super::deserialize_opt;

        pub fn serialize<S: Serializer>(
            value: &Option<AlbumRef>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            value.serialize(serializer)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<AlbumRef>, D::Error> {
            deserialize_opt::<kind::Album, D>(deserializer)
        }
    }
}

fn is_ascii_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_dashed_uuid(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, &byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn is_absolute_http_url(text: &str) -> bool {
    text.starts_with("http://") || text.starts_with("https://")
}

#[cfg(test)]
mod tests {
    use std::collections::hash_map::DefaultHasher;
    use std::collections::{BTreeMap, HashMap};
    use std::hash::{Hash, Hasher};

    use serde_json::json;

    use super::*;

    const UUID: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";

    fn hash_of(value: &impl Hash) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    /// The shared test-vector table (also implemented in the UI, T5).
    #[test]
    fn parses_the_shared_vectors() {
        let track = TrackRef::parse("tidal:77646170").unwrap();
        assert_eq!((track.source(), track.id()), ("tidal", "77646170"));
        assert_eq!(track.tidal_id(), Some(77646170));

        assert_eq!(
            serde_json::from_value::<TrackRef>(json!(77646170)).unwrap(),
            track
        );
        assert_eq!(
            serde_json::from_value::<TrackRef>(json!("77646170")).unwrap(),
            track
        );

        let local = TrackRef::parse("local:f3k9a").unwrap();
        assert_eq!((local.source(), local.id()), ("local", "f3k9a"));
        assert_eq!(local.tidal_id(), None);

        let server = TrackRef::parse("jf-a1b2c3:item:with:colons").unwrap();
        assert_eq!(server.source(), "jf-a1b2c3");
        assert_eq!(server.id(), "item:with:colons");

        let art = serde_json::from_value::<ArtRef>(json!(UUID)).unwrap();
        assert_eq!(art.as_str(), format!("tidal:{UUID}"));

        let url_art =
            serde_json::from_value::<ArtRef>(json!("https://images.tidal.com/x/y.jpg")).unwrap();
        assert_eq!(url_art.as_str(), "url:https://images.tidal.com/x/y.jpg");

        let url_ref = ArtRef::parse("url:https://images.tidal.com/x/y.jpg").unwrap();
        assert_eq!(url_ref.source(), "url");
        assert_eq!(url_ref.id(), "https://images.tidal.com/x/y.jpg");

        let playlist = serde_json::from_value::<PlaylistRef>(json!(UUID)).unwrap();
        assert_eq!(playlist.as_str(), format!("tidal:{UUID}"));

        let app_playlist =
            PlaylistRef::parse("oxitide:6f1c2f2e-5d0b-4e6a-9d3c-2b8a1f4c7e90").unwrap();
        assert_eq!(app_playlist.source(), "oxitide");

        // A UUID is not a track id, even though it is an art and playlist id.
        assert!(TrackRef::parse(UUID).is_err());
        assert!(serde_json::from_value::<TrackRef>(json!(UUID)).is_err());
    }

    fn assert_rejects<K: RefKind>() {
        for bad in [
            "",
            ":x",
            "tidal:",
            "Tidal:1",
            "1bad:x",
            "http:x",
            "not a ref",
        ] {
            assert!(
                Ref::<K>::parse(bad).is_err(),
                "{bad:?} parsed as {}",
                K::NAME
            );
            assert!(
                Ref::<K>::from_legacy_str(bad).is_none(),
                "{bad:?} read as a legacy {}",
                K::NAME
            );
        }
    }

    #[test]
    fn rejects_the_shared_error_vectors_for_every_kind() {
        assert_rejects::<kind::Track>();
        assert_rejects::<kind::Album>();
        assert_rejects::<kind::Artist>();
        assert_rejects::<kind::Playlist>();
        assert_rejects::<kind::Art>();
    }

    #[test]
    fn reads_bare_numbers_as_tidal_ids() {
        assert_eq!(
            serde_json::from_value::<TrackRef>(json!(77646170)).unwrap(),
            TrackRef::tidal(77646170)
        );
        assert_eq!(
            serde_json::from_value::<AlbumRef>(json!(34)).unwrap(),
            AlbumRef::tidal(34)
        );
        assert_eq!(
            serde_json::from_value::<ArtistRef>(json!(56)).unwrap(),
            ArtistRef::tidal(56)
        );
        assert_eq!(
            serde_json::from_value::<TrackRef>(json!("77646170")).unwrap(),
            TrackRef::tidal(77646170)
        );

        // Numbers are not art or playlist ids.
        assert!(serde_json::from_value::<ArtRef>(json!(42)).is_err());
        assert!(serde_json::from_value::<PlaylistRef>(json!(42)).is_err());
        // Nor are negative or fractional ones.
        assert!(serde_json::from_value::<TrackRef>(json!(-1)).is_err());
        assert!(serde_json::from_value::<TrackRef>(json!(1.5)).is_err());
    }

    #[test]
    fn art_reads_legacy_uuids_and_absolute_urls() {
        let upper = UUID.to_ascii_uppercase();
        let upper_art = serde_json::from_value::<ArtRef>(json!(upper)).unwrap();
        assert_eq!(upper_art, ArtRef::parse(&format!("tidal:{upper}")).unwrap());
        assert_ne!(
            upper_art,
            ArtRef::parse(&format!("tidal:{UUID}")).unwrap(),
            "reads must keep the case 1.x wrote"
        );
        assert_eq!(
            serde_json::from_value::<ArtRef>(json!("http://images.tidal.com/x.jpg")).unwrap(),
            ArtRef::parse("url:http://images.tidal.com/x.jpg").unwrap()
        );
        assert_eq!(
            serde_json::from_value::<ArtRef>(json!("https://images.tidal.com/x/y.jpg")).unwrap(),
            ArtRef::parse("url:https://images.tidal.com/x/y.jpg").unwrap()
        );

        assert!(serde_json::from_value::<ArtRef>(json!("77646170")).is_err());
        assert!(serde_json::from_value::<ArtRef>(json!("not a uuid")).is_err());
        // `http:x` has no `//`, so it is neither a URL nor a valid ref.
        assert!(serde_json::from_value::<ArtRef>(json!("http:x")).is_err());
    }

    #[test]
    fn legacy_uuids_keep_the_case_they_were_written_with() {
        let upper = UUID.to_ascii_uppercase();

        let upper_art = ArtRef::from_legacy_str(&upper).unwrap();
        assert_eq!(upper_art.as_str(), format!("tidal:{upper}"));
        assert_ne!(
            upper_art,
            ArtRef::from_legacy_str(UUID).unwrap(),
            "the UI's artRefFromLegacy keeps the case too"
        );

        let upper_playlist = PlaylistRef::from_legacy_str(&upper).unwrap();
        assert_eq!(upper_playlist.as_str(), format!("tidal:{upper}"));
        assert_ne!(upper_playlist, PlaylistRef::from_legacy_str(UUID).unwrap());
    }

    #[test]
    fn playlists_read_legacy_uuids_only() {
        assert_eq!(
            serde_json::from_value::<PlaylistRef>(json!(UUID)).unwrap(),
            PlaylistRef::parse(&format!("tidal:{UUID}")).unwrap()
        );
        assert!(serde_json::from_value::<PlaylistRef>(json!("77646170")).is_err());
        assert!(serde_json::from_value::<PlaylistRef>(json!("https://x/y")).is_err());
    }

    #[test]
    fn legacy_reading_is_per_kind() {
        assert_eq!(
            TrackRef::from_legacy_str("77646170"),
            Some(TrackRef::tidal(77646170))
        );
        assert_eq!(TrackRef::from_legacy_str(UUID), None);
        assert_eq!(TrackRef::from_legacy_str("https://x/y.jpg"), None);

        assert_eq!(AlbumRef::from_legacy_str("34"), Some(AlbumRef::tidal(34)));
        assert_eq!(
            ArtistRef::from_legacy_str("tidal:56"),
            Some(ArtistRef::tidal(56))
        );

        assert_eq!(
            ArtRef::from_legacy_str(UUID),
            Some(ArtRef::parse(&format!("tidal:{UUID}")).unwrap())
        );
        assert_eq!(
            ArtRef::from_legacy_str(&UUID.to_ascii_uppercase()),
            Some(ArtRef::parse(&format!("tidal:{}", UUID.to_ascii_uppercase())).unwrap())
        );
        assert_eq!(ArtRef::from_legacy_str("77646170"), None);
        assert_eq!(ArtRef::from_legacy_str("HTTP://x/y.jpg"), None);

        assert_eq!(
            PlaylistRef::from_legacy_str(UUID),
            Some(PlaylistRef::parse(&format!("tidal:{UUID}")).unwrap())
        );
        assert_eq!(PlaylistRef::from_legacy_str("77646170"), None);
        assert_eq!(PlaylistRef::from_legacy_str("http://x/y.jpg"), None);
    }

    #[test]
    fn refs_are_json_map_keys() {
        let mut flags = BTreeMap::new();
        flags.insert(TrackRef::tidal(2), "two".to_owned());
        flags.insert(TrackRef::tidal(10), "ten".to_owned());
        flags.insert(TrackRef::parse("local:f3k9a").unwrap(), "local".to_owned());
        let text = serde_json::to_string(&flags).unwrap();
        assert_eq!(
            text,
            r#"{"local:f3k9a":"local","tidal:10":"ten","tidal:2":"two"}"#
        );
        assert_eq!(
            serde_json::from_str::<BTreeMap<TrackRef, String>>(&text).unwrap(),
            flags
        );

        // 1.x `track_flags.json` keys were bare numbers.
        let legacy: BTreeMap<TrackRef, u32> =
            serde_json::from_str(r#"{"77646170":1,"local:f3k9a":2}"#).unwrap();
        assert_eq!(legacy.get(&TrackRef::tidal(77646170)), Some(&1));
        assert_eq!(
            legacy.get(&TrackRef::parse("local:f3k9a").unwrap()),
            Some(&2)
        );

        // Palette keys were bare image UUIDs.
        let palettes: BTreeMap<ArtRef, u32> =
            serde_json::from_str(&format!(r#"{{"{UUID}":1,"url:https://x/y.jpg":2}}"#)).unwrap();
        assert_eq!(
            palettes.get(&ArtRef::parse(&format!("tidal:{UUID}")).unwrap()),
            Some(&1)
        );

        let mut playlists: HashMap<PlaylistRef, u32> = HashMap::new();
        playlists.insert(
            PlaylistRef::parse("oxitide:6f1c2f2e-5d0b-4e6a-9d3c-2b8a1f4c7e90").unwrap(),
            1,
        );
        let text = serde_json::to_string(&playlists).unwrap();
        assert_eq!(
            serde_json::from_str::<HashMap<PlaylistRef, u32>>(&text).unwrap(),
            playlists
        );
    }

    #[test]
    fn equality_hashing_and_ordering_follow_the_string() {
        let parsed = TrackRef::parse("tidal:1").unwrap();
        let built = TrackRef::new("tidal", "1").unwrap();
        assert_eq!(parsed, built);
        assert_eq!(hash_of(&parsed), hash_of(&built));
        assert_eq!(parsed.to_string(), "tidal:1");
        assert_eq!(format!("{parsed:?}"), "TrackRef(\"tidal:1\")");
        assert_eq!(parsed.as_str(), "tidal:1");

        let mut sorted = [
            TrackRef::tidal(2),
            TrackRef::tidal(10),
            TrackRef::parse("local:a").unwrap(),
        ];
        sorted.sort();
        assert_eq!(
            sorted.iter().map(TrackRef::as_str).collect::<Vec<_>>(),
            ["local:a", "tidal:10", "tidal:2"]
        );
    }

    #[test]
    fn tidal_helpers_only_accept_numeric_tidal_ids() {
        assert_eq!(TrackRef::tidal(0).tidal_id(), Some(0));
        assert_eq!(TrackRef::parse("tidal:x").unwrap().tidal_id(), None);
        assert_eq!(TrackRef::parse("local:1").unwrap().tidal_id(), None);
        assert_eq!(
            TrackRef::parse("tidal:99999999999999999999999")
                .unwrap()
                .tidal_id(),
            None,
            "an id that does not fit u64 is not numeric"
        );
        assert_eq!(AlbumRef::tidal(34).tidal_id(), Some(34));
        assert_eq!(ArtistRef::tidal(56).tidal_id(), Some(56));
    }

    #[test]
    fn new_validates_both_parts() {
        assert_eq!(
            TrackRef::new("jf-a1b2c3", "item:with:colons").unwrap(),
            TrackRef::parse("jf-a1b2c3:item:with:colons").unwrap()
        );
        assert!(matches!(
            TrackRef::new("http", "1"),
            Err(RefError::SourceKey(_))
        ));
        assert_eq!(TrackRef::new("tidal", ""), Err(RefError::EmptyId));
        assert!(matches!(
            Ref::<kind::Art>::parse(""),
            Err(RefError::Malformed(_))
        ));
    }

    #[test]
    fn source_keys_follow_the_grammar() {
        let longest = "a".repeat(MAX_SOURCE_LEN);
        for valid in [
            "tidal",
            "local",
            "jf-a1b2c3",
            "a",
            "url",
            "oxitide",
            "a-0-b",
            longest.as_str(),
        ] {
            assert!(is_valid_source_key(valid), "{valid:?} should be valid");
        }
        for invalid in [
            "", "Tidal", "1tidal", "-tidal", "tidal_", "tidal.", "http", "https",
        ] {
            assert!(
                !is_valid_source_key(invalid),
                "{invalid:?} should be invalid"
            );
        }
        assert!(!is_valid_source_key(&"a".repeat(MAX_SOURCE_LEN + 1)));

        assert!(is_reserved_source("url"));
        assert!(is_reserved_source("oxitide"));
        assert!(!is_reserved_source("tidal"));
        assert!(!is_reserved_source("URL"));

        let ref_with_server = TrackRef::parse("jf-a1b2c3:item:with:colons").unwrap();
        assert!(ref_with_server.is_source("jf-a1b2c3"));
        assert!(!ref_with_server.is_source("tidal"));
    }

    #[test]
    fn ref_errors_name_the_problem() {
        assert_eq!(
            TrackRef::parse("http:x").unwrap_err().to_string(),
            "invalid source key: \"http\""
        );
        assert_eq!(
            TrackRef::parse("not a ref").unwrap_err().to_string(),
            "not a reference (no source): \"not a ref\""
        );
        assert_eq!(
            TrackRef::parse("tidal:").unwrap_err().to_string(),
            "empty ref id"
        );
        let error: &dyn std::error::Error = &TrackRef::parse("Tidal:1").unwrap_err();
        assert!(error.to_string().contains("Tidal"));
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Sample {
        track_id: TrackRef,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        album_id: Option<AlbumRef>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        artist_refs: Vec<ArtistLink>,
    }

    fn sample() -> Sample {
        Sample {
            track_id: TrackRef::tidal(12),
            album_id: Some(AlbumRef::tidal(34)),
            artist_refs: vec![ArtistLink {
                artist: ArtistRef::tidal(56),
                name: "A".into(),
            }],
        }
    }

    #[test]
    fn writes_the_v2_ref_form() {
        assert_eq!(
            serde_json::to_value(sample()).unwrap(),
            json!({
                "track_id": "tidal:12",
                "album_id": "tidal:34",
                "artist_refs": [{ "ref": "tidal:56", "name": "A" }],
            })
        );
    }

    #[test]
    fn reads_what_it_writes() {
        let text = serde_json::to_string(&sample()).unwrap();
        assert_eq!(serde_json::from_str::<Sample>(&text).unwrap(), sample());
    }

    #[test]
    fn reads_the_bare_number_shapes_of_older_files() {
        let legacy = json!({
            "track_id": 12,
            "album_id": 34,
            "artist_refs": [{ "id": 56, "name": "A" }],
        });
        assert_eq!(serde_json::from_value::<Sample>(legacy).unwrap(), sample());

        let without = json!({ "track_id": "12" });
        let read = serde_json::from_value::<Sample>(without).unwrap();
        assert_eq!((read.album_id, read.artist_refs.len()), (None, 0));
        assert_eq!(read.track_id, TrackRef::tidal(12));
    }

    #[test]
    fn reads_any_source_in_v2_records() {
        let record = json!({
            "track_id": "local:f3k9a",
            "album_id": "jf-a1b2c3:album:7",
            "artist_refs": [{ "ref": "local:artist-1", "name": "A" }],
        });
        let read = serde_json::from_value::<Sample>(record).unwrap();
        assert_eq!(read.track_id, TrackRef::parse("local:f3k9a").unwrap());
        assert_eq!(read.album_id.unwrap().source(), "jf-a1b2c3");
        assert_eq!(read.artist_refs[0].artist.source(), "local");
    }

    #[test]
    fn rejects_structurally_broken_ids() {
        for bad in [
            json!({ "track_id": "not a ref" }),
            json!({ "track_id": "Tidal:1" }),
            json!({ "track_id": "" }),
            json!({ "track_id": true }),
            json!({ "track_id": [12] }),
            json!({ "track_id": null }),
        ] {
            assert!(serde_json::from_value::<Sample>(bad).is_err());
        }

        let no_id = json!({ "track_id": 1, "artist_refs": [{ "name": "A" }] });
        assert!(serde_json::from_value::<Sample>(no_id).is_err());
    }

    #[test]
    fn artist_link_writes_the_v2_shape() {
        let link = ArtistLink {
            artist: ArtistRef::tidal(56),
            name: "A".into(),
        };
        assert_eq!(
            serde_json::to_value(&link).unwrap(),
            json!({ "ref": "tidal:56", "name": "A" })
        );
    }

    #[test]
    fn artist_link_reads_both_shapes() {
        let expected = ArtistLink {
            artist: ArtistRef::tidal(56),
            name: "A".into(),
        };
        for value in [
            json!({ "ref": "tidal:56", "name": "A" }),
            json!({ "id": 56, "name": "A" }),
            json!({ "id": "56", "name": "A" }),
            json!({ "id": "tidal:56", "name": "A" }),
        ] {
            assert_eq!(
                serde_json::from_value::<ArtistLink>(value).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn artist_link_defaults_a_missing_name_and_prefers_ref() {
        let link: ArtistLink = serde_json::from_value(json!({ "ref": "tidal:56" })).unwrap();
        assert_eq!(link.name, "");

        let both: ArtistLink =
            serde_json::from_value(json!({ "ref": "tidal:57", "id": 56, "name": "A" })).unwrap();
        assert_eq!(both.artist, ArtistRef::tidal(57));
    }

    #[test]
    fn artist_link_needs_a_readable_id() {
        for bad in [
            json!({ "name": "A" }),
            json!({ "ref": "not a ref" }),
            json!({ "id": true }),
            json!({ "ref": null }),
        ] {
            assert!(serde_json::from_value::<ArtistLink>(bad).is_err());
        }
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct LenientRecord {
        #[serde(default, with = "lenient::opt_art")]
        cover: Option<ArtRef>,
        #[serde(default, with = "lenient::opt_album")]
        album: Option<AlbumRef>,
    }

    #[test]
    fn lenient_readers_accept_the_legacy_shapes() {
        let read: LenientRecord = serde_json::from_value(json!({
            "cover": UUID,
            "album": 34,
        }))
        .unwrap();
        assert_eq!(
            read.cover,
            Some(ArtRef::parse(&format!("tidal:{UUID}")).unwrap())
        );
        assert_eq!(read.album, Some(AlbumRef::tidal(34)));

        let read: LenientRecord =
            serde_json::from_value(json!({ "cover": "https://images.tidal.com/x/y.jpg" })).unwrap();
        assert_eq!(
            read.cover.unwrap().as_str(),
            "url:https://images.tidal.com/x/y.jpg"
        );
    }

    #[test]
    fn lenient_readers_drop_unreadable_values() {
        for value in [
            json!({ "cover": 42, "album": UUID }),
            json!({ "cover": "77646170", "album": "not a ref" }),
            json!({ "cover": { "nested": true }, "album": [1, 2] }),
            json!({ "cover": true, "album": 1.5 }),
            json!({ "cover": "-1", "album": -1 }),
        ] {
            let read: LenientRecord = serde_json::from_value(value).unwrap();
            assert_eq!((read.cover, read.album), (None, None));
        }
    }

    #[test]
    fn lenient_readers_read_null_and_missing_as_none() {
        for value in [json!({}), json!({ "cover": null, "album": null })] {
            let read: LenientRecord = serde_json::from_value(value).unwrap();
            assert_eq!((read.cover, read.album), (None, None));
        }
    }

    #[test]
    fn lenient_writers_keep_the_canonical_form() {
        let record = LenientRecord {
            cover: Some(ArtRef::parse(&format!("tidal:{UUID}")).unwrap()),
            album: Some(AlbumRef::tidal(34)),
        };
        assert_eq!(
            serde_json::to_value(&record).unwrap(),
            json!({ "cover": format!("tidal:{UUID}"), "album": "tidal:34" })
        );
        assert_eq!(
            serde_json::to_value(LenientRecord {
                cover: None,
                album: None,
            })
            .unwrap(),
            json!({ "cover": null, "album": null })
        );
        let text = serde_json::to_string(&record).unwrap();
        assert_eq!(
            serde_json::from_str::<LenientRecord>(&text).unwrap(),
            record
        );
    }

    #[test]
    fn refs_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TrackRef>();
        assert_send_sync::<AlbumRef>();
        assert_send_sync::<ArtistRef>();
        assert_send_sync::<PlaylistRef>();
        assert_send_sync::<ArtRef>();
        assert_send_sync::<ArtistLink>();
    }
}
