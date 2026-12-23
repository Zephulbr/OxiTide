//! Request and result types for the generic library views (V2-D41) and search
//! (V2-D11), plus the traits that serve them.
//!
//! One set of pages is driven by these types for every source; a source's own
//! rich types stay on its own pages (V2-D25). Optional fields are omitted when
//! absent.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::SourceError;
use crate::refs::{AlbumRef, ArtRef, ArtistRef, TrackRef};
use crate::summary::{AlbumSummary, ArtistSummary, TrackSummary};

/// A window into a result set: `limit` items starting at `offset`. The app
/// clamps `limit` before calling a source, and a source may still return fewer
/// items than asked; [`Paged::total`] counts the whole result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Page {
    pub offset: u32,
    pub limit: u32,
}

/// One page plus the size of the whole result, so the UI paginates without a
/// second count query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paged<T> {
    pub items: Vec<T>,
    /// Matching items in the whole result, not just this page.
    pub total: u32,
}

/// Album-grid order (V2-D41).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlbumSort {
    Artist,
    Title,
    Year,
    RecentlyAdded,
}

/// Track-table order (V2-D41).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSort {
    Title,
    Artist,
    Album,
    RecentlyAdded,
}

/// The order a list is sorted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// The album grid's request: order, optional genres, one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumQuery {
    pub sort: AlbumSort,
    pub direction: SortDirection,
    /// Only albums with a track that has every one of these genres, by the names
    /// [`Library::genres`] gives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    pub page: Page,
}

/// Artist-list order. `Name` is the default; `RecentlyAdded` puts the artist
/// whose first track arrived last first (newest first, no direction).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtistSort {
    #[default]
    Name,
    RecentlyAdded,
}

/// The artist list's request, one page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistQuery {
    /// Adds featured and track-only artists to the album-artist list
    /// (V2-D41).
    pub include_track_artists: bool,
    /// The order; absent means by name, as before it existed.
    #[serde(default)]
    pub sort: ArtistSort,
    /// Only artists with a track that has every one of these genres, by the names
    /// [`Library::genres`] gives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    pub page: Page,
}

/// The track table's request: order, optional text filter, optional
/// artist/album scope, one page.
///
/// Given filters combine: a returned track matches every one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackQuery {
    pub sort: TrackSort,
    pub direction: SortDirection,
    /// Free text as the search box types it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// Only tracks by this artist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<ArtistRef>,
    /// Only tracks on this album.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<AlbumRef>,
    /// Only tracks that have every one of these genres, by the names [`Library::genres`] gives.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    pub page: Page,
}

/// One album page: its summary and the tracks in album order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumDetail {
    pub album: AlbumSummary,
    pub tracks: Vec<TrackSummary>,
}

/// One artist page: its summary and its albums. Its tracks are paged through
/// [`TrackQuery::artist`] instead of being embedded here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistDetail {
    pub artist: ArtistSummary,
    pub albums: Vec<AlbumSummary>,
}

/// One row of the folder browser: a folder to open, or a track to play.
///
/// The folder id is opaque to everything but the source that issued it.
// A folder listing is a one-off result of at most a few thousand rows, and a
// track row already owns its strings: the box this lint suggests would add an
// allocation per row without shrinking the payload.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FolderEntry {
    /// A folder, with what it holds when the source knows (its subfolders
    /// included): the tracks, their length, a picture (and four for a collage
    /// when it has that many), and the album when every track in it is on that
    /// one album.
    Folder {
        id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tracks: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_secs: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        art: Option<ArtRef>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        covers: Vec<ArtRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        album: Option<AlbumRef>,
    },
    Track(TrackSummary),
}

impl FolderEntry {
    /// A folder the source says nothing more about.
    pub fn folder(id: impl Into<String>, name: impl Into<String>) -> Self {
        FolderEntry::Folder {
            id: id.into(),
            name: name.into(),
            tracks: None,
            duration_secs: None,
            art: None,
            covers: Vec::new(),
            album: None,
        }
    }
}

/// What one source's search found (V2-D11). Every list is present; a kind
/// with no matches is an empty list, never `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHits {
    pub tracks: Vec<TrackSummary>,
    pub albums: Vec<AlbumSummary>,
    pub artists: Vec<ArtistSummary>,
    /// The genres whose name matched. Their tracks are not in `tracks`: a genre can hold most
    /// of a library. Empty for a source that has no genres to search.
    #[serde(default)]
    pub genres: Vec<GenreHit>,
    /// What the hits are for when nothing has what was typed: the name the source holds that is
    /// closest to it ("Metallica" for "metalica"). Absent when they answer the query itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected: Option<String>,
}

/// A genre of a library, with what each list finds for it: [`TrackQuery::genres`],
/// [`AlbumQuery::genres`] and [`ArtistQuery::genres`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenreHit {
    pub name: String,
    pub tracks: u32,
    pub albums: u32,
    /// The artist list as it is by default. Counted for the filters ([`Library::genres`]), not
    /// for a search, which runs with every letter and shows no artists of a genre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artists: Option<u32>,
    /// The artist list with [`ArtistQuery::include_track_artists`], as `artists`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_artists: Option<u32>,
}

/// The favorites a source holds, by ref (V2-D12 / V2-D25).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteRefs {
    pub tracks: Vec<TrackRef>,
    pub albums: Vec<AlbumRef>,
    pub artists: Vec<ArtistRef>,
}

/// One source's search, behind the source's own search tab (V2-D11).
#[async_trait]
pub trait Search: Send + Sync {
    /// The best `limit` hits for `query`, split by kind.
    async fn search(&self, query: &str, limit: u32) -> Result<SearchHits, SourceError>;
}

/// The generic library views (V2-D41): one set of pages serves Local now and
/// Jellyfin later.
#[async_trait]
pub trait Library: Send + Sync {
    /// Albums matching `query`.
    async fn albums(&self, query: &AlbumQuery) -> Result<Paged<AlbumSummary>, SourceError>;
    /// Album artists by default; `include_track_artists` widens the list.
    async fn artists(&self, query: &ArtistQuery) -> Result<Paged<ArtistSummary>, SourceError>;
    async fn tracks(&self, query: &TrackQuery) -> Result<Paged<TrackSummary>, SourceError>;
    async fn album(&self, album: &AlbumRef) -> Result<AlbumDetail, SourceError>;
    async fn artist(&self, artist: &ArtistRef) -> Result<ArtistDetail, SourceError>;
    /// The genres of the library by name, for the genre filters. With `within`, those of the
    /// tracks that have every one of these genres, without them: what a list narrowed to
    /// them can be narrowed to next.
    async fn genres(&self, within: &[String]) -> Result<Vec<GenreHit>, SourceError>;
    /// One page of the entries of folder `id`; `None` lists the source's
    /// roots.
    async fn folder(&self, id: Option<&str>, page: Page)
        -> Result<Paged<FolderEntry>, SourceError>;
}

/// Favorites, one interface for server-side likes (TIDAL) and app-side ones
/// (Local, V2-D12).
#[async_trait]
pub trait Favorites: Send + Sync {
    /// Everything currently favorited, as one whole-set snapshot. Fetch it
    /// once per session; the caller keeps it current after each `set_*`
    /// instead of re-reading the whole set.
    async fn favorite_refs(&self) -> Result<FavoriteRefs, SourceError>;
    async fn set_track(&self, track: &TrackRef, favorite: bool) -> Result<(), SourceError>;
    async fn set_album(&self, album: &AlbumRef, favorite: bool) -> Result<(), SourceError>;
    async fn set_artist(&self, artist: &ArtistRef, favorite: bool) -> Result<(), SourceError>;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn track() -> TrackSummary {
        TrackSummary::new(TrackRef::tidal(1), "Track", "Artist", 1)
    }

    fn album() -> AlbumSummary {
        AlbumSummary::new(AlbumRef::tidal(2), "Album", "Artist")
    }

    fn artist() -> ArtistSummary {
        ArtistSummary::new(ArtistRef::tidal(3), "Artist")
    }

    #[test]
    fn page_and_paged_pin_their_shape() {
        assert_eq!(
            serde_json::to_value(Page {
                offset: 40,
                limit: 100,
            })
            .unwrap(),
            json!({ "offset": 40, "limit": 100 })
        );
        assert_eq!(
            serde_json::to_value(Page {
                offset: 0,
                limit: 50,
            })
            .unwrap(),
            json!({ "offset": 0, "limit": 50 })
        );

        let paged = Paged {
            items: vec![artist()],
            total: 3,
        };
        assert_eq!(
            serde_json::to_value(&paged).unwrap(),
            json!({
                "items": [{ "artist": "tidal:3", "name": "Artist" }],
                "total": 3,
            })
        );
        assert_eq!(
            serde_json::from_value::<Paged<ArtistSummary>>(serde_json::to_value(paged).unwrap())
                .unwrap(),
            Paged {
                items: vec![artist()],
                total: 3,
            }
        );
    }

    #[test]
    fn sort_enums_use_snake_case_names() {
        for (sort, text) in [
            (AlbumSort::Artist, "\"artist\""),
            (AlbumSort::Title, "\"title\""),
            (AlbumSort::Year, "\"year\""),
            (AlbumSort::RecentlyAdded, "\"recently_added\""),
        ] {
            assert_eq!(serde_json::to_string(&sort).unwrap(), text);
            assert_eq!(serde_json::from_str::<AlbumSort>(text).unwrap(), sort);
        }
        for (sort, text) in [
            (TrackSort::Title, "\"title\""),
            (TrackSort::Artist, "\"artist\""),
            (TrackSort::Album, "\"album\""),
            (TrackSort::RecentlyAdded, "\"recently_added\""),
        ] {
            assert_eq!(serde_json::to_string(&sort).unwrap(), text);
            assert_eq!(serde_json::from_str::<TrackSort>(text).unwrap(), sort);
        }
        for (direction, text) in [
            (SortDirection::Ascending, "\"ascending\""),
            (SortDirection::Descending, "\"descending\""),
        ] {
            assert_eq!(serde_json::to_string(&direction).unwrap(), text);
            assert_eq!(
                serde_json::from_str::<SortDirection>(text).unwrap(),
                direction
            );
        }
        for bad in ["\"RecentlyAdded\"", "\"recently-added\"", "\"newest\""] {
            assert!(serde_json::from_str::<AlbumSort>(bad).is_err(), "{bad}");
            assert!(serde_json::from_str::<TrackSort>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn queries_pin_their_shape() {
        assert_eq!(
            serde_json::to_value(AlbumQuery {
                sort: AlbumSort::RecentlyAdded,
                direction: SortDirection::Descending,
                genres: vec!["Jazz".into(), "Live".into()],
                page: Page {
                    offset: 40,
                    limit: 100,
                },
            })
            .unwrap(),
            json!({
                "sort": "recently_added",
                "direction": "descending",
                "genres": ["Jazz", "Live"],
                "page": { "offset": 40, "limit": 100 },
            })
        );
        assert_eq!(
            serde_json::to_value(AlbumQuery {
                sort: AlbumSort::Year,
                direction: SortDirection::Ascending,
                genres: Vec::new(),
                page: Page {
                    offset: 0,
                    limit: 50,
                },
            })
            .unwrap(),
            json!({
                "sort": "year",
                "direction": "ascending",
                "page": { "offset": 0, "limit": 50 },
            })
        );
        assert_eq!(
            serde_json::to_value(ArtistQuery {
                include_track_artists: true,
                sort: ArtistSort::RecentlyAdded,
                genres: vec!["Jazz".into()],
                page: Page {
                    offset: 10,
                    limit: 5,
                },
            })
            .unwrap(),
            json!({
                "include_track_artists": true,
                "sort": "recently_added",
                "genres": ["Jazz"],
                "page": { "offset": 10, "limit": 5 },
            })
        );
        // A request from before the order existed (the phone page) reads as by name, and of
        // every genre.
        let read: ArtistQuery = serde_json::from_value(json!({
            "include_track_artists": false,
            "page": { "offset": 0, "limit": 5 },
        }))
        .unwrap();
        assert_eq!(read.sort, ArtistSort::Name);
        assert!(read.genres.is_empty());
        assert_eq!(
            serde_json::to_value(TrackQuery {
                sort: TrackSort::Album,
                direction: SortDirection::Ascending,
                filter: Some("prodigy".into()),
                artist: Some(ArtistRef::tidal(3)),
                album: Some(AlbumRef::tidal(2)),
                genres: vec!["Jazz".into(), "Live".into()],
                page: Page {
                    offset: 0,
                    limit: 50,
                },
            })
            .unwrap(),
            json!({
                "sort": "album",
                "direction": "ascending",
                "filter": "prodigy",
                "artist": "tidal:3",
                "album": "tidal:2",
                "genres": ["Jazz", "Live"],
                "page": { "offset": 0, "limit": 50 },
            })
        );

        let read: AlbumQuery = serde_json::from_value(json!({
            "sort": "title",
            "direction": "descending",
            "page": { "offset": 0, "limit": 25 },
        }))
        .unwrap();
        assert!(read.genres.is_empty());
        assert_eq!(read.sort, AlbumSort::Title);
        assert_eq!(read.direction, SortDirection::Descending);

        let read: TrackQuery = serde_json::from_value(json!({
            "sort": "title",
            "direction": "ascending",
            "page": { "offset": 0, "limit": 25 },
        }))
        .unwrap();
        assert_eq!(read.filter, None);
        assert_eq!(read.artist, None);
        assert_eq!(read.album, None);
        assert!(read.genres.is_empty());
        assert_eq!(read.sort, TrackSort::Title);
    }

    #[test]
    fn details_pin_their_shape() {
        let album_detail = AlbumDetail {
            album: album(),
            tracks: vec![track()],
        };
        assert_eq!(
            serde_json::to_value(&album_detail).unwrap(),
            json!({
                "album": {
                    "album": "tidal:2",
                    "title": "Album",
                    "artist": "Artist",
                    "compilation": false,
                },
                "tracks": [{
                    "track": "tidal:1",
                    "title": "Track",
                    "artist": "Artist",
                    "duration_secs": 1,
                    "available": true,
                }],
            })
        );
        assert_eq!(
            serde_json::from_value::<AlbumDetail>(serde_json::to_value(&album_detail).unwrap())
                .unwrap(),
            album_detail
        );

        let artist_detail = ArtistDetail {
            artist: artist(),
            albums: vec![album()],
        };
        assert_eq!(
            serde_json::to_value(&artist_detail).unwrap(),
            json!({
                "artist": { "artist": "tidal:3", "name": "Artist" },
                "albums": [{
                    "album": "tidal:2",
                    "title": "Album",
                    "artist": "Artist",
                    "compilation": false,
                }],
            })
        );
        assert_eq!(
            serde_json::from_value::<ArtistDetail>(serde_json::to_value(&artist_detail).unwrap())
                .unwrap(),
            artist_detail
        );
    }

    #[test]
    fn folder_entries_are_tagged_by_kind() {
        assert_eq!(
            serde_json::to_value(FolderEntry::folder("music/rock", "Rock")).unwrap(),
            json!({ "kind": "folder", "id": "music/rock", "name": "Rock" })
        );
        assert_eq!(
            serde_json::to_value(FolderEntry::Folder {
                id: "music/rock".into(),
                name: "Rock".into(),
                tracks: Some(12),
                duration_secs: Some(2400),
                art: None,
                covers: Vec::new(),
                album: Some(AlbumRef::tidal(3)),
            })
            .unwrap(),
            json!({
                "kind": "folder", "id": "music/rock", "name": "Rock",
                "tracks": 12, "duration_secs": 2400, "album": "tidal:3"
            })
        );
        // A collage's covers are listed only when there are some.
        let covers: Vec<ArtRef> = ["a", "b", "c", "d"]
            .iter()
            .map(|id| ArtRef::new("local", id).unwrap())
            .collect();
        let collage = FolderEntry::Folder {
            id: "music/rock".into(),
            name: "Rock".into(),
            tracks: Some(12),
            duration_secs: Some(2400),
            art: Some(covers[0].clone()),
            covers,
            album: None,
        };
        let value = serde_json::to_value(&collage).unwrap();
        assert_eq!(
            value["covers"],
            json!(["local:a", "local:b", "local:c", "local:d"])
        );
        assert_eq!(
            serde_json::from_value::<FolderEntry>(value).unwrap(),
            collage
        );
        let entry = FolderEntry::Track(track());
        assert_eq!(
            serde_json::to_value(&entry).unwrap(),
            json!({
                "kind": "track",
                "track": "tidal:1",
                "title": "Track",
                "artist": "Artist",
                "duration_secs": 1,
                "available": true,
            })
        );
        assert_eq!(
            serde_json::from_value::<FolderEntry>(serde_json::to_value(entry).unwrap()).unwrap(),
            FolderEntry::Track(track())
        );
        assert!(
            serde_json::from_value::<FolderEntry>(json!({ "kind": "root", "id": "x" })).is_err()
        );
    }

    #[test]
    fn search_hits_and_favorite_refs_keep_every_list() {
        assert_eq!(
            serde_json::to_value(SearchHits {
                tracks: vec![track()],
                albums: vec![album()],
                artists: vec![artist()],
                genres: vec![GenreHit {
                    name: "Pop Rock".into(),
                    tracks: 9,
                    albums: 1,
                    artists: None,
                    all_artists: None,
                }],
                corrected: None,
            })
            .unwrap(),
            json!({
                "tracks": [{
                    "track": "tidal:1",
                    "title": "Track",
                    "artist": "Artist",
                    "duration_secs": 1,
                    "available": true,
                }],
                "albums": [{
                    "album": "tidal:2",
                    "title": "Album",
                    "artist": "Artist",
                    "compilation": false,
                }],
                "artists": [{ "artist": "tidal:3", "name": "Artist" }],
                "genres": [{ "name": "Pop Rock", "tracks": 9, "albums": 1 }],
            })
        );
        assert_eq!(
            serde_json::to_value(SearchHits {
                tracks: Vec::new(),
                albums: Vec::new(),
                artists: Vec::new(),
                genres: Vec::new(),
                corrected: None,
            })
            .unwrap(),
            json!({ "tracks": [], "albums": [], "artists": [], "genres": [] })
        );
        assert_eq!(
            serde_json::to_value(SearchHits {
                tracks: Vec::new(),
                albums: Vec::new(),
                artists: Vec::new(),
                genres: Vec::new(),
                corrected: Some("Metallica".into()),
            })
            .unwrap()["corrected"],
            "Metallica"
        );

        assert_eq!(
            serde_json::to_value(GenreHit {
                name: "Jazz".into(),
                tracks: 9,
                albums: 1,
                artists: Some(1),
                all_artists: Some(2),
            })
            .unwrap(),
            json!({ "name": "Jazz", "tracks": 9, "albums": 1, "artists": 1, "all_artists": 2 })
        );

        let favorites = FavoriteRefs {
            tracks: vec![TrackRef::tidal(1), TrackRef::parse("local:f3k9a").unwrap()],
            albums: Vec::new(),
            artists: vec![ArtistRef::tidal(3)],
        };
        assert_eq!(
            serde_json::to_value(&favorites).unwrap(),
            json!({
                "tracks": ["tidal:1", "local:f3k9a"],
                "albums": [],
                "artists": ["tidal:3"],
            })
        );
        assert_eq!(
            serde_json::from_value::<FavoriteRefs>(serde_json::to_value(favorites).unwrap())
                .unwrap()
                .tracks
                .len(),
            2
        );
    }

    #[test]
    fn library_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Page>();
        assert_send_sync::<Paged<TrackSummary>>();
        assert_send_sync::<AlbumQuery>();
        assert_send_sync::<ArtistQuery>();
        assert_send_sync::<TrackQuery>();
        assert_send_sync::<AlbumDetail>();
        assert_send_sync::<ArtistDetail>();
        assert_send_sync::<FolderEntry>();
        assert_send_sync::<SearchHits>();
        assert_send_sync::<FavoriteRefs>();
    }
}
