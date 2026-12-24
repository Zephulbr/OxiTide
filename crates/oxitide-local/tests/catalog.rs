//! The Local catalog over a hand-built index: the library views' order, paging
//! and filters, copies listed with their own tags (V2-D6), folder ids, search
//! escaping, the summaries, and resolve against real temp files and a fake
//! volume table. Everything runs on temp directories; no audio is decoded.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oxitide_core::{
    AlbumQuery, AlbumRef, AlbumSort, ArtRef, ArtistLink, ArtistQuery, ArtistRef, AudioFormat,
    FolderEntry, Library, Metadata, Page, Playback, Quality, ReplayGain, Resolved, Search,
    SortDirection, SourceError, StreamSource, TrackQuery, TrackRef, TrackSort, TrackSummary,
};
use oxitide_local::audio_key::AudioKey;
use oxitide_local::catalog::LocalCatalog;
use oxitide_local::index::{
    ArtOrigin, ArtService, FetchedArt, FetchedKind, Index, KeyedLocation, LocationArt, LocationKey,
    NewLocation,
};
use oxitide_local::tags::{self, FileTags};
use oxitide_local::volume::{
    LibraryRoot, VolumeError, VolumeId, VolumeInfo, VolumeKind, VolumeLocation, VolumeLookup,
};
use rusqlite::{Connection, OpenFlags};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// A scratch directory removed when the test ends.
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "oxitide-catalog-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create the temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// A volume table the test can change between calls (a drive that unplugs or
/// comes back under another letter).
#[derive(Default)]
struct Volumes {
    table: Mutex<Vec<VolumeInfo>>,
}

impl Volumes {
    fn mount(&self, id: &str, mount_point: &Path) {
        self.unmount(id);
        self.table.lock().unwrap().push(VolumeInfo {
            id: Some(VolumeId::from_stored(id)),
            mount_point: mount_point.to_path_buf(),
            label: None,
            kind: VolumeKind::Internal,
        });
    }

    fn unmount(&self, id: &str) {
        self.table
            .lock()
            .unwrap()
            .retain(|volume| volume.id.as_ref().map(VolumeId::as_str) != Some(id));
    }
}

impl VolumeLookup for Volumes {
    fn volumes(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
        Ok(self.table.lock().unwrap().clone())
    }

    fn locate(&self, _path: &Path) -> Result<VolumeLocation, VolumeError> {
        Err(VolumeError::Unsupported)
    }
}

const VOLUME_ONE: &str = "win-guid:Volume{00000000-0000-0000-0000-000000000001}";
const VOLUME_TWO: &str = "win-guid:Volume{00000000-0000-0000-0000-000000000002}";

fn root(volume: &str, path_in_volume: &str) -> LibraryRoot {
    LibraryRoot {
        volume: VolumeId::from_stored(volume),
        path_in_volume: path_in_volume.to_owned(),
        label: None,
    }
}

fn location(root: &LibraryRoot, relative_path: &str) -> LocationKey {
    LocationKey {
        root: root.clone(),
        relative_path: relative_path.to_owned(),
    }
}

fn flac() -> AudioFormat {
    AudioFormat {
        codec: Some("flac".to_owned()),
        sample_rate: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        bitrate_kbps: None,
    }
}

/// One song's own tags: a title, its track artist and its track number.
fn song(title: &str, artist: &str, track: u32) -> FileTags {
    FileTags {
        title: Some(title.to_owned()),
        artist: Some(artist.to_owned()),
        artists: vec![artist.to_owned()],
        track_number: Some(track),
        disc_number: Some(1),
        format: flac(),
        duration: Duration::from_secs(200),
        ..FileTags::default()
    }
}

/// `tags` with its album, album artist, year and genres.
fn on_album(
    tags: FileTags,
    album: &str,
    album_artist: Option<&str>,
    year: u32,
    genres: &[&str],
) -> FileTags {
    FileTags {
        album: Some(album.to_owned()),
        album_artist: album_artist.map(str::to_owned),
        year: Some(year),
        genres: genres.iter().map(|genre| (*genre).to_owned()).collect(),
        ..tags
    }
}

/// Indexes one keyed file: its location, its tags and its audio key.
fn add(index: &Index, root: &LibraryRoot, relative_path: &str, tags: FileTags, key: u128) {
    let location = location(root, relative_path);
    index
        .add_location(NewLocation {
            location: location.clone(),
            size: 1_000,
            mtime: 1_000_000,
            tags: tags.clone(),
            art: None,
        })
        .expect("add the location");
    index
        .attach_audio_key(KeyedLocation {
            location,
            key: AudioKey::Packets(key),
            tags,
        })
        .expect("attach the audio key");
}

/// The track ref of audio key `key`.
fn track(key: u128) -> TrackRef {
    AudioKey::Packets(key).track_ref()
}

fn open_index(dir: &Path) -> Arc<Index> {
    Arc::new(
        Index::open(dir.join("local.db"))
            .expect("open the index")
            .index,
    )
}

fn album_ref(tags: &FileTags, folder: &str) -> AlbumRef {
    tags::album_ref(&tags.album_key(folder).expect("an album key"))
}

fn artist_ref(name: &str) -> ArtistRef {
    tags::artist_ref(&tags::artist_key(name, None).expect("an artist key"))
}

fn page(offset: u32, limit: u32) -> Page {
    Page { offset, limit }
}

fn album_query(
    sort: AlbumSort,
    direction: SortDirection,
    genre: Option<&str>,
    page: Page,
) -> AlbumQuery {
    AlbumQuery {
        sort,
        direction,
        genres: genre.map(str::to_owned).into_iter().collect(),
        page,
    }
}

fn track_query(
    sort: TrackSort,
    direction: SortDirection,
    filter: Option<&str>,
    artist: Option<ArtistRef>,
    album: Option<AlbumRef>,
    page: Page,
) -> TrackQuery {
    TrackQuery {
        sort,
        direction,
        filter: filter.map(str::to_owned),
        artist,
        album,
        genres: Vec::new(),
        page,
    }
}

/// The library every list test reads. Keys are audio keys; `Shared` is one
/// track (key 8) with two copies, on the album and on a compilation.
///
/// | file | album | album artist | year | genre | key |
/// |---|---|---|---|---|---|
/// | Alpha/01 One | Alpha | Artist A | 2001 | Rock | 1 |
/// | Alpha/02 Two | Alpha | Artist A | 2001 | Rock | 2 |
/// | Alpha/03 Three | Alpha | Artist A | 2001 | Rock | 3 |
/// | Alpha/04 Shared | Alpha | Artist A | 2001 | Rock | 8 |
/// | Beta/01 Four | Beta | artist b | 1999 | Rock; Pop | 4 |
/// | Beta/02 Five | Beta | artist b | 1999 | Rock; Pop | 5 |
/// | Beta/Live/Bonus | (none) | | | | 10 |
/// | Gamma/01 Six | Gamma | Artist C | 2010 | Jazz | 6 |
/// | loose/01 Seven | Delta (folder key) | (none) | 2005 | | 7 |
/// | Now 2001/07 Shared | Now 2001 | Various Artists | 2001 | Rock | 8 |
/// | top | (none) | | | | 9 |
/// | Pending/01 Pending | Pending | (none) | 2020 | | (indexing) |
struct Shelf {
    index: Arc<Index>,
    catalog: LocalCatalog,
    root: LibraryRoot,
    /// Kept so the directory lives as long as the shelf, and last: fields drop in
    /// order, and Windows does not delete a database that is still open.
    _dir: TempDir,
}

fn shelf() -> Shelf {
    let dir = TempDir::new("library");
    let index = open_index(dir.path());
    let root = root(VOLUME_ONE, "Music");
    let r = &root;
    let rock = &["Rock"][..];
    let i = &index;
    add(
        i,
        r,
        "Alpha/01 One.flac",
        on_album(
            song("One", "Artist A", 1),
            "Alpha",
            Some("Artist A"),
            2001,
            rock,
        ),
        1,
    );
    add(
        i,
        r,
        "Alpha/02 Two.flac",
        on_album(
            song("Two", "Artist A", 2),
            "Alpha",
            Some("Artist A"),
            2001,
            rock,
        ),
        2,
    );
    add(
        i,
        r,
        "Alpha/03 Three.flac",
        on_album(
            song("Three", "Artist A", 3),
            "Alpha",
            Some("Artist A"),
            2001,
            rock,
        ),
        3,
    );
    add(
        i,
        r,
        "Alpha/04 Shared.flac",
        on_album(
            song("Shared", "Artist A", 4),
            "Alpha",
            Some("Artist A"),
            2001,
            rock,
        ),
        8,
    );
    add(
        i,
        r,
        "Beta/01 Four.flac",
        on_album(
            song("Four", "artist b", 1),
            "Beta",
            Some("artist b"),
            1999,
            &["Rock", "Pop"],
        ),
        4,
    );
    add(
        i,
        r,
        "Beta/02 Five.flac",
        on_album(
            song("Five", "artist b", 2),
            "Beta",
            Some("artist b"),
            1999,
            &["Rock", "Pop"],
        ),
        5,
    );
    add(
        i,
        r,
        "Beta/Live/Bonus.flac",
        song("Bonus", "artist b", 1),
        10,
    );
    add(
        i,
        r,
        "Gamma/01 Six.flac",
        FileTags {
            artist: Some("Artist C, Guest".to_owned()),
            artists: vec!["Artist C".to_owned(), "Guest".to_owned()],
            ..on_album(
                song("Six", "Artist C", 1),
                "Gamma",
                Some("Artist C"),
                2010,
                &["Jazz"],
            )
        },
        6,
    );
    add(
        i,
        r,
        "loose/01 Seven.flac",
        on_album(song("Seven", "Unknown", 1), "Delta", None, 2005, &[]),
        7,
    );
    add(
        i,
        r,
        "Now 2001/07 Shared.flac",
        on_album(
            song("Shared (Comp)", "Artist A", 7),
            "Now 2001",
            Some("Various Artists"),
            2001,
            rock,
        ),
        8,
    );
    add(i, r, "top.flac", song("Top", "Artist A", 1), 9);
    // Indexed (tags read) but its audio key is not known yet: never listed as a
    // track or in an album.
    index
        .add_location(NewLocation {
            location: location(r, "Pending/01 Pending.flac"),
            size: 1_000,
            mtime: 1_000_000,
            tags: on_album(song("Pending", "Nobody", 1), "Pending", None, 2020, &[]),
            art: None,
        })
        .expect("add the indexing location");

    let volumes = Arc::new(Volumes::default());
    volumes.mount(VOLUME_ONE, &dir.path().join("mount-one"));
    let lookup: Arc<dyn VolumeLookup + Send + Sync> = volumes.clone();
    let catalog = LocalCatalog::new(Arc::clone(&index), lookup, vec![root.clone()])
        .expect("start the catalog");
    Shelf {
        _dir: dir,
        index,
        catalog,
        root,
    }
}

fn titles_of(tracks: &[TrackSummary]) -> Vec<String> {
    tracks.iter().map(|track| track.title.clone()).collect()
}

fn album_titles(albums: &[oxitide_core::AlbumSummary]) -> Vec<String> {
    albums.iter().map(|album| album.title.clone()).collect()
}

// ---------------------------------------------------------------------------
// Albums, artists and genres
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_album_grid_sorts_by_each_key() {
    let library = shelf();
    let catalog = &library.catalog;
    let all = |sort, direction| album_query(sort, direction, None, page(0, 100));

    let by_title = catalog
        .albums(&all(AlbumSort::Title, SortDirection::Ascending))
        .await
        .unwrap();
    assert_eq!(by_title.total, 5);
    assert_eq!(
        album_titles(&by_title.items),
        ["Alpha", "Beta", "Delta", "Gamma", "Now 2001"]
    );

    let by_artist = catalog
        .albums(&all(AlbumSort::Artist, SortDirection::Ascending))
        .await
        .unwrap();
    // Delta has no album artist and one track artist, so it sorts as Unknown's (UP-D5).
    assert_eq!(
        album_titles(&by_artist.items),
        ["Alpha", "Beta", "Gamma", "Delta", "Now 2001"]
    );

    let by_year = catalog
        .albums(&all(AlbumSort::Year, SortDirection::Ascending))
        .await
        .unwrap();
    assert_eq!(
        album_titles(&by_year.items),
        ["Beta", "Alpha", "Now 2001", "Delta", "Gamma"]
    );
    let years: Vec<_> = by_year.items.iter().map(|album| album.year).collect();
    assert_eq!(
        years,
        [Some(1999), Some(2001), Some(2001), Some(2005), Some(2010)]
    );

    let by_year_desc = catalog
        .albums(&all(AlbumSort::Year, SortDirection::Descending))
        .await
        .unwrap();
    assert_eq!(
        album_titles(&by_year_desc.items),
        ["Gamma", "Delta", "Now 2001", "Alpha", "Beta"]
    );

    let recent = catalog
        .albums(&all(AlbumSort::RecentlyAdded, SortDirection::Descending))
        .await
        .unwrap();
    assert_eq!(
        album_titles(&recent.items),
        ["Now 2001", "Delta", "Gamma", "Beta", "Alpha"]
    );
}

#[tokio::test]
async fn the_album_grid_pages_and_filters_by_genre_as_whole_genres() {
    let library = shelf();
    let catalog = &library.catalog;

    let second_page = catalog
        .albums(&album_query(
            AlbumSort::Title,
            SortDirection::Ascending,
            None,
            page(1, 2),
        ))
        .await
        .unwrap();
    assert_eq!(album_titles(&second_page.items), ["Beta", "Delta"]);
    assert_eq!(
        second_page.total, 5,
        "the total is the whole filtered result"
    );

    let rock = catalog
        .albums(&album_query(
            AlbumSort::Title,
            SortDirection::Ascending,
            Some("Rock"),
            page(0, 100),
        ))
        .await
        .unwrap();
    assert_eq!(album_titles(&rock.items), ["Alpha", "Beta", "Now 2001"]);
    assert_eq!(rock.total, 3);

    let pop = catalog
        .albums(&album_query(
            AlbumSort::Title,
            SortDirection::Ascending,
            Some("Pop"),
            page(0, 100),
        ))
        .await
        .unwrap();
    assert_eq!(
        album_titles(&pop.items),
        ["Beta"],
        "a genre inside a multi-genre text"
    );

    for (genre, expected) in [
        ("rock", 3),
        ("Ro", 0),
        ("Rock; Pop", 0),
        ("Polka", 0),
        ("  ", 5),
    ] {
        let result = catalog
            .albums(&album_query(
                AlbumSort::Title,
                SortDirection::Ascending,
                Some(genre),
                page(0, 100),
            ))
            .await
            .unwrap();
        assert_eq!(result.total, expected, "genre filter {genre:?}");
    }
}

async fn genre_names(catalog: &LocalCatalog, within: &[&str]) -> Vec<String> {
    let within: Vec<String> = within.iter().map(|name| (*name).to_owned()).collect();
    let hits = catalog.genres(&within).await.unwrap();
    hits.into_iter().map(|hit| hit.name).collect()
}

/// The shelf with two more albums whose genres are lists in one value, one of them with
/// another spelling of a genre.
fn shelf_with_lists() -> Shelf {
    let library = shelf();
    for (path, album, genre, key) in [
        ("Paranoid/01 Iron.flac", "Paranoid", "Pop, Rock, Metal", 21),
        ("Spectres/01 Godzilla.flac", "Spectres", "Metal/POP", 22),
    ] {
        let tags = song("Track", "Artist D", 1);
        add(
            &library.index,
            &library.root,
            path,
            on_album(tags, album, Some("Artist D"), 1970, &[genre]),
            key,
        );
    }
    library
}

#[tokio::test]
async fn a_value_that_lists_several_genres_is_in_each_of_them() {
    let library = shelf_with_lists();
    let catalog = &library.catalog;
    assert_eq!(
        genre_names(catalog, &[]).await,
        ["Jazz", "Metal", "Pop", "Rock"]
    );
    assert_eq!(genre_names(catalog, &["metal"]).await, ["Pop", "Rock"]);
    let pop = &catalog.genres(&[]).await.unwrap()[2];
    assert_eq!((pop.tracks, pop.albums), (4, 3));

    let mut of_metal = album_query(
        AlbumSort::Title,
        SortDirection::Ascending,
        Some("Metal"),
        page(0, 100),
    );
    let albums = catalog.albums(&of_metal).await.unwrap();
    assert_eq!(album_titles(&albums.items), ["Paranoid", "Spectres"]);
    // Several: the albums with a track that has every one of them.
    of_metal.genres.push("rock".to_owned());
    let albums = catalog.albums(&of_metal).await.unwrap();
    assert_eq!(album_titles(&albums.items), ["Paranoid"]);
    of_metal.genres = vec!["Pop, Rock, Metal".to_owned()];
    assert_eq!(catalog.albums(&of_metal).await.unwrap().total, 0);

    let mut pop = track_query(
        TrackSort::Album,
        SortDirection::Ascending,
        None,
        None,
        None,
        page(0, 100),
    );
    pop.genres = vec!["pop".to_owned()];
    let tracks = catalog.tracks(&pop).await.unwrap();
    assert_eq!(tracks.total, 4);
    assert_eq!(titles_of(&tracks.items), ["Four", "Five", "Track", "Track"]);
    // It combines with the other filters.
    pop.artist = Some(artist_ref("Artist D"));
    assert_eq!(catalog.tracks(&pop).await.unwrap().total, 2);
    // And with each other: every one of them.
    pop.genres = vec!["Pop".to_owned(), "Rock".to_owned()];
    assert_eq!(catalog.tracks(&pop).await.unwrap().total, 1);
    pop.genres = vec!["Polka".to_owned()];
    assert_eq!(catalog.tracks(&pop).await.unwrap().total, 0);
}

/// Whatever a genre says it has is what each list then shows, alone and beside another.
#[tokio::test]
async fn every_number_of_a_genre_is_the_length_of_the_list_it_gives() {
    let library = shelf_with_lists();
    let catalog = &library.catalog;
    let all = page(0, 100);
    for within in [vec![], vec!["Pop".to_owned()], vec!["metal".to_owned()]] {
        let hits = catalog.genres(&within).await.unwrap();
        assert!(!hits.is_empty(), "{within:?}");
        for hit in hits {
            let mut genres = within.clone();
            genres.push(hit.name.clone());
            let mut tracks = track_query(
                TrackSort::Title,
                SortDirection::Ascending,
                None,
                None,
                None,
                all,
            );
            tracks.genres = genres.clone();
            let mut albums = album_query(AlbumSort::Title, SortDirection::Ascending, None, all);
            albums.genres = genres.clone();
            let artists = ArtistQuery {
                include_track_artists: true,
                sort: oxitide_core::ArtistSort::Name,
                genres: genres.clone(),
                page: all,
            };
            let listed = [
                catalog.tracks(&tracks).await.unwrap().total,
                catalog.albums(&albums).await.unwrap().total,
                catalog.artists(&artists).await.unwrap().total,
            ];
            assert_eq!(
                [Some(hit.tracks), Some(hit.albums), hit.artists],
                listed.map(Some),
                "{genres:?}"
            );
        }
    }
}

#[tokio::test]
async fn the_artist_list_narrows_to_genres_as_its_default_and_whole_lists_have_them() {
    let library = shelf_with_lists();
    let names = |genres: &[&str], include_track_artists| {
        let catalog = &library.catalog;
        let query = ArtistQuery {
            include_track_artists,
            sort: oxitide_core::ArtistSort::Name,
            genres: genres.iter().map(|name| (*name).to_owned()).collect(),
            page: page(0, 100),
        };
        async move {
            let found = catalog.artists(&query).await.unwrap();
            let names: Vec<String> = found.items.into_iter().map(|artist| artist.name).collect();
            assert_eq!(found.total as usize, names.len());
            names
        }
    };
    assert_eq!(names(&["metal"], false).await, ["Artist D"]);
    assert_eq!(names(&["Metal", "Rock"], true).await, ["Artist D"]);
    assert_eq!(names(&["Polka"], true).await, [""; 0]);
    assert_eq!(names(&["  "], false).await.len(), 6);
    // A track artist who is no album artist is only in the whole list.
    let guests = |list: Vec<String>| list.iter().any(|name| name == "Guest");
    let mut found = 0;
    for genre in ["Jazz", "Pop", "Rock"] {
        assert!(!guests(names(&[genre], false).await), "{genre}");
        found += usize::from(guests(names(&[genre], true).await));
    }
    assert!(found > 0, "the shelf's guest has a genre");
}

#[tokio::test]
async fn a_search_names_the_genres_and_how_many_tracks_a_genre_list_then_has() {
    let library = shelf_with_lists();
    let catalog = &library.catalog;
    let hits = catalog.search("rock", 10).await.unwrap();
    assert!(hits.tracks.is_empty(), "a genre's tracks are not listed");
    let [rock] = &hits.genres[..] else {
        panic!("{:?}", hits.genres)
    };
    let mut query = track_query(
        TrackSort::Title,
        SortDirection::Ascending,
        None,
        None,
        None,
        page(0, 100),
    );
    query.genres = vec![rock.name.clone()];
    assert_eq!(rock.name, "Rock");
    assert_eq!(catalog.tracks(&query).await.unwrap().total, rock.tracks);

    assert_eq!(catalog.search("rock", 0).await.unwrap().genres, []);
    assert_eq!(catalog.search("shared", 10).await.unwrap().genres, []);
}

#[tokio::test]
async fn album_summaries_show_the_lowest_copy_and_the_most_common_art() {
    let library = shelf();
    let cover = tags::art_ref(b"alpha cover");
    let other = tags::art_ref(b"other cover");
    // Three tracks of Alpha carry the same cover; one carries another.
    for (name, key, art) in [
        ("Alpha/05 Extra.flac", 11_u128, &cover),
        ("Alpha/06 Extra.flac", 12, &cover),
        ("Alpha/07 Extra.flac", 13, &other),
    ] {
        let tags = on_album(
            song(name, "Artist A", 5),
            "Alpha",
            Some("Artist A"),
            2001,
            &["Rock"],
        );
        let location = location(&library.root, name);
        library
            .index
            .add_location(NewLocation {
                location: location.clone(),
                size: 1,
                mtime: 1,
                tags: tags.clone(),
                art: Some(LocationArt {
                    art: art.clone(),
                    origin: ArtOrigin::Embedded,
                    size: 11,
                }),
            })
            .unwrap();
        library
            .index
            .attach_audio_key(KeyedLocation {
                location,
                key: AudioKey::Packets(key),
                tags,
            })
            .unwrap();
    }

    let alpha = library
        .catalog
        .album(&album_ref(
            &on_album(song("", "", 0), "Alpha", Some("Artist A"), 0, &[]),
            "Alpha",
        ))
        .await
        .unwrap();
    assert_eq!(alpha.album.art, Some(cover));
    assert_eq!(alpha.album.track_count, Some(7));
}

/// Indexes one keyed file with an embedded cover.
fn add_with_art(library: &Shelf, relative_path: &str, tags: FileTags, key: u128, cover: &ArtRef) {
    let location = location(&library.root, relative_path);
    library
        .index
        .add_location(NewLocation {
            location: location.clone(),
            size: 1,
            mtime: 1,
            tags: tags.clone(),
            art: Some(LocationArt {
                art: cover.clone(),
                origin: ArtOrigin::Embedded,
                size: 11,
            }),
        })
        .unwrap();
    library
        .index
        .attach_audio_key(KeyedLocation {
            location,
            key: AudioKey::Packets(key),
            tags,
        })
        .unwrap();
}

/// A local file holds no artist photo, so an artist's picture is a cover of theirs
/// (TIDAL's album-cover fallback): their own albums before the ones they guest on,
/// then the image on most tracks. An artist with no covers has no picture.
#[tokio::test]
async fn an_artist_picture_is_the_cover_of_their_own_albums() {
    let library = shelf();
    let alpha = tags::art_ref(b"alpha cover");
    let guests = tags::art_ref(b"guests cover");
    for (name, key) in [
        ("Alpha/05 Extra.flac", 21_u128),
        ("Alpha/06 Extra.flac", 22),
    ] {
        let tags = on_album(
            song(name, "Artist A", 5),
            "Alpha",
            Some("Artist A"),
            2001,
            &[],
        );
        add_with_art(&library, name, tags, key, &alpha);
    }
    // Artist A is on more tracks of Guests, but only as a track artist.
    for (name, key) in [
        ("Guests/01.flac", 31_u128),
        ("Guests/02.flac", 32),
        ("Guests/03.flac", 33),
    ] {
        let tags = on_album(
            song(name, "Artist A", 1),
            "Guests",
            Some("Artist C"),
            2012,
            &[],
        );
        add_with_art(&library, name, tags, key, &guests);
    }

    let listed = library
        .catalog
        .artists(&ArtistQuery {
            include_track_artists: true,
            sort: oxitide_core::ArtistSort::Name,
            genres: Vec::new(),
            page: page(0, 100),
        })
        .await
        .unwrap();
    let picture = |name: &str| {
        listed
            .items
            .iter()
            .find(|artist| artist.name == name)
            .unwrap_or_else(|| panic!("{name} is listed"))
            .art
            .clone()
    };
    assert_eq!(picture("Artist A"), Some(alpha.clone()));
    assert_eq!(
        picture("Artist C"),
        Some(guests.clone()),
        "Gamma has no cover"
    );
    assert_eq!(picture("artist b"), None);

    let detail = library
        .catalog
        .artist(&artist_ref("Artist A"))
        .await
        .unwrap();
    assert_eq!(detail.artist.art, Some(alpha));
}

fn fetched(
    kind: FetchedKind,
    subject: &str,
    service: ArtService,
    art: Option<ArtRef>,
    checked_at: i64,
) -> FetchedArt {
    FetchedArt {
        kind,
        subject: subject.to_owned(),
        service,
        art,
        matched_by: Some("test".to_owned()),
        checked_at,
    }
}

/// An album none of whose files has an image is wanted until a service answered: a
/// found cover for good, a miss until it is old. The found cover is the album's and
/// its tracks' art until a file brings its own, and turning the service off takes it
/// away.
#[tokio::test]
async fn an_album_without_an_image_shows_the_cover_looked_up_for_it() {
    let library = shelf();
    let index = &library.index;
    let service = ArtService::MusicBrainz;
    let wanted = index.wanted_albums(service, 1_000, 100).unwrap();
    let titles: Vec<&str> = wanted.iter().map(|album| album.title.as_str()).collect();
    assert!(
        titles.contains(&"Alpha") && titles.contains(&"Gamma"),
        "{titles:?}"
    );
    assert!(
        !titles.contains(&"Pending"),
        "an album still indexing is not wanted"
    );
    let alpha = wanted.iter().find(|album| album.title == "Alpha").unwrap();
    assert_eq!(alpha.artist.as_deref(), Some("Artist A"));
    let alpha_id = alpha.id.clone();
    let gamma_id = wanted
        .iter()
        .find(|album| album.title == "Gamma")
        .unwrap()
        .id
        .clone();

    let cover = tags::art_ref(b"downloaded cover");
    index
        .record_fetched_art(fetched(
            FetchedKind::Album,
            &alpha_id,
            service,
            Some(cover.clone()),
            500,
        ))
        .unwrap();
    index
        .record_fetched_art(fetched(FetchedKind::Album, &gamma_id, service, None, 500))
        .unwrap();
    let ids = |retry_before| -> Vec<String> {
        index
            .wanted_albums(service, retry_before, 100)
            .unwrap()
            .into_iter()
            .map(|album| album.id)
            .collect()
    };
    assert!(!ids(400).contains(&alpha_id) && !ids(400).contains(&gamma_id));
    assert!(
        !ids(600).contains(&alpha_id),
        "a found cover is not looked up again"
    );
    assert!(ids(600).contains(&gamma_id), "an old miss is asked again");
    assert!(
        !index
            .wanted_albums(ArtService::Tidal, 600, 100)
            .unwrap()
            .is_empty(),
        "each service keeps its own rows"
    );
    assert_eq!(
        index.fetched_images().unwrap(),
        [cover.id().to_owned()].into_iter().collect()
    );

    let album = AlbumRef::new("local", &alpha_id).unwrap();
    let detail = library.catalog.album(&album).await.unwrap();
    assert_eq!(detail.album.art, Some(cover.clone()));
    assert!(detail
        .tracks
        .iter()
        .all(|track| track.art == Some(cover.clone())));

    // A file of the album brings its own image: that one wins.
    let own = tags::art_ref(b"the file's own cover");
    let tags = on_album(
        song("Extra", "Artist A", 9),
        "Alpha",
        Some("Artist A"),
        2001,
        &[],
    );
    add_with_art(&library, "Alpha/09 Extra.flac", tags, 41, &own);
    let detail = library.catalog.album(&album).await.unwrap();
    assert_eq!(detail.album.art, Some(own.clone()));

    assert_eq!(index.forget_fetched_art(service).unwrap(), 2);
    assert!(index.fetched_images().unwrap().is_empty());
    let detail = library.catalog.album(&album).await.unwrap();
    assert_eq!(
        detail
            .tracks
            .iter()
            .filter(|track| track.art.is_some())
            .count(),
        1,
        "only the file with its own image keeps one"
    );
}

/// A picture looked up for an artist comes before the stand-in cover, whatever source
/// it names, and goes when the service is turned off.
#[tokio::test]
async fn an_artist_picture_looked_up_on_a_service_comes_before_their_covers() {
    let library = shelf();
    let index = &library.index;
    let wanted = index.wanted_artists(ArtService::Tidal, 0, 100).unwrap();
    let names: Vec<&str> = wanted.iter().map(|artist| artist.name.as_str()).collect();
    let album_artists = ["Artist A", "artist b", "Artist C", "Various Artists"];
    let leading = &names[..album_artists.len()];
    assert!(
        album_artists.iter().all(|name| leading.contains(name)),
        "album artists come first: {names:?}"
    );
    let artist_a = wanted
        .iter()
        .find(|artist| artist.name == "Artist A")
        .unwrap();
    assert_eq!(artist_a.albums.first().map(String::as_str), Some("Alpha"));

    let picture = ArtRef::new("tidal", "0a1b2c3d-0000-4000-8000-000000000001").unwrap();
    index
        .record_fetched_art(fetched(
            FetchedKind::Artist,
            &artist_a.id,
            ArtService::Tidal,
            Some(picture.clone()),
            10,
        ))
        .unwrap();
    assert!(!index
        .wanted_artists(ArtService::Tidal, 100, 100)
        .unwrap()
        .iter()
        .any(|artist| artist.name == "Artist A"));
    assert!(
        index.fetched_images().unwrap().is_empty(),
        "a TIDAL picture is no download"
    );
    let detail = library
        .catalog
        .artist(&artist_ref("Artist A"))
        .await
        .unwrap();
    assert_eq!(detail.artist.art, Some(picture.clone()));
    assert_eq!(
        index
            .fetched_art(FetchedKind::Artist, &artist_a.id, ArtService::Tidal)
            .unwrap()
            .and_then(|row| row.art),
        Some(picture)
    );

    index.forget_fetched_art(ArtService::Tidal).unwrap();
    let detail = library
        .catalog
        .artist(&artist_ref("Artist A"))
        .await
        .unwrap();
    assert_eq!(detail.artist.art, None, "the shelf has no covers");
}

#[tokio::test]
async fn an_album_detail_lists_its_copies_with_their_own_tags() {
    let library = shelf();
    let alpha = library
        .catalog
        .album(&album_ref(
            &on_album(song("", "", 0), "Alpha", Some("Artist A"), 0, &[]),
            "Alpha",
        ))
        .await
        .unwrap();
    assert_eq!(alpha.album.title, "Alpha");
    assert_eq!(alpha.album.artist, "Artist A");
    assert_eq!(alpha.album.year, Some(2001));
    assert_eq!(alpha.album.track_count, Some(4));
    assert!(!alpha.album.compilation);
    assert_eq!(
        alpha.album.artists,
        [ArtistLink {
            artist: artist_ref("Artist A"),
            name: "Artist A".to_owned(),
        }]
    );
    assert_eq!(titles_of(&alpha.tracks), ["One", "Two", "Three", "Shared"]);
    let numbers: Vec<_> = alpha
        .tracks
        .iter()
        .map(|track| track.track_number)
        .collect();
    assert_eq!(numbers, [Some(1), Some(2), Some(3), Some(4)]);

    let compilation = library
        .catalog
        .album(&album_ref(
            &on_album(song("", "", 0), "Now 2001", Some("Various Artists"), 0, &[]),
            "Now 2001",
        ))
        .await
        .unwrap();
    assert!(compilation.album.compilation);
    assert_eq!(
        titles_of(&compilation.tracks),
        ["Shared (Comp)"],
        "the compilation's own tags"
    );
    assert_eq!(compilation.tracks[0].track_number, Some(7));
}

#[tokio::test]
async fn an_unknown_album_is_not_found() {
    let library = shelf();
    let missing = album_ref(
        &on_album(song("", "", 0), "Nope", Some("Nobody"), 0, &[]),
        "",
    );
    let error = library.catalog.album(&missing).await.unwrap_err();
    assert!(matches!(error, SourceError::NotFound(_)), "{error:?}");
    // The album of a file still indexing has no keyed copy, so it is not found.
    let indexing = album_ref(
        &on_album(song("", "", 0), "Pending", None, 0, &[]),
        "Pending",
    );
    assert!(matches!(
        library.catalog.album(&indexing).await,
        Err(SourceError::NotFound(_))
    ));
    let foreign = AlbumRef::tidal(1);
    assert!(matches!(
        library.catalog.album(&foreign).await,
        Err(SourceError::NotFound(_))
    ));
}

#[tokio::test]
async fn the_artist_list_is_album_artists_unless_track_artists_are_asked_for() {
    let library = shelf();
    let names = |query: ArtistQuery| {
        let catalog = &library.catalog;
        async move {
            let result = catalog.artists(&query).await.unwrap();
            (
                result
                    .items
                    .into_iter()
                    .map(|artist| artist.name)
                    .collect::<Vec<_>>(),
                result.total,
            )
        }
    };

    let (album_artists, total) = names(ArtistQuery {
        include_track_artists: false,
        sort: oxitide_core::ArtistSort::Name,
        genres: Vec::new(),
        page: page(0, 100),
    })
    .await;
    // Unknown is Delta's only track artist, and Delta has no album artist (UP-D5).
    // Guest shares Gamma with Artist C, its album artist, so stays a track artist.
    assert_eq!(
        album_artists,
        [
            "Artist A",
            "artist b",
            "Artist C",
            "Unknown",
            "Various Artists"
        ]
    );
    assert_eq!(total, 5);

    let (with_tracks, total) = names(ArtistQuery {
        include_track_artists: true,
        sort: oxitide_core::ArtistSort::Name,
        genres: Vec::new(),
        page: page(0, 100),
    })
    .await;
    assert_eq!(
        with_tracks,
        [
            "Artist A",
            "artist b",
            "Artist C",
            "Guest",
            "Unknown",
            "Various Artists"
        ]
    );
    assert_eq!(total, 6);

    let second = library
        .catalog
        .artists(&ArtistQuery {
            include_track_artists: false,
            sort: oxitide_core::ArtistSort::Name,
            genres: Vec::new(),
            page: page(2, 1),
        })
        .await
        .unwrap();
    assert_eq!(second.items[0].name, "Artist C");
    assert_eq!(second.total, 5);
}

/// The artists page's Date added: newest first by the day an artist's first track
/// arrived, so an artist who has been there all along stays put when a new album of
/// theirs arrives. Ties (the shelf's files, which carry no added time) go by name.
#[tokio::test]
async fn date_added_lists_the_artist_whose_first_track_arrived_last_first() {
    let library = shelf();
    let r = &library.root;
    let i = &library.index;
    add(
        i,
        r,
        "Middle/01 M.flac",
        on_album(
            song("M", "Middle", 1),
            "Middle Album",
            Some("Middle"),
            2020,
            &[],
        ),
        40,
    );
    add(
        i,
        r,
        "Newcomer/01 N.flac",
        on_album(
            song("N", "Newcomer", 1),
            "New Album",
            Some("Newcomer"),
            2021,
            &[],
        ),
        41,
    );
    add(
        i,
        r,
        "Later/01 Late.flac",
        on_album(
            song("Late", "Artist A", 1),
            "Later",
            Some("Artist A"),
            2022,
            &[],
        ),
        42,
    );
    i.note_added(vec![
        (location(r, "Middle/01 M.flac"), 1_000),
        (location(r, "Newcomer/01 N.flac"), 2_000),
        (location(r, "Later/01 Late.flac"), 3_000),
    ])
    .unwrap();

    let listed = library
        .catalog
        .artists(&ArtistQuery {
            include_track_artists: false,
            sort: oxitide_core::ArtistSort::RecentlyAdded,
            genres: Vec::new(),
            page: page(0, 100),
        })
        .await
        .unwrap();
    let names: Vec<_> = listed
        .items
        .iter()
        .map(|artist| artist.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Newcomer",
            "Middle",
            "Artist A",
            "artist b",
            "Artist C",
            "Unknown",
            "Various Artists"
        ]
    );
    assert_eq!(listed.total, 7);
}

/// UP-D5: an album with no album artist whose files all credit one artist is that
/// artist's album, shown, sorted and listed as theirs; one with several track
/// artists keeps no album artist. Nothing about the album's key or id changes.
#[tokio::test]
async fn an_album_without_an_album_artist_takes_its_sole_track_artist() {
    let library = shelf();
    let catalog = &library.catalog;
    let delta_tags = on_album(song("Seven", "Unknown", 1), "Delta", None, 2005, &[]);
    let delta = catalog
        .album(&album_ref(&delta_tags, "loose"))
        .await
        .unwrap();
    assert_eq!(delta.album.artist, "Unknown");
    assert_eq!(
        delta.album.artists,
        [ArtistLink {
            artist: artist_ref("Unknown"),
            name: "Unknown".to_owned(),
        }]
    );

    let unknown = catalog.artist(&artist_ref("Unknown")).await.unwrap();
    assert_eq!(album_titles(&unknown.albums), ["Delta"]);

    // Two track artists and no album artist: no one's album.
    let r = &library.root;
    add(
        &library.index,
        r,
        "Split/01 Left.flac",
        on_album(song("Left", "Left Artist", 1), "Split", None, 2015, &[]),
        20,
    );
    add(
        &library.index,
        r,
        "Split/02 Right.flac",
        on_album(song("Right", "Right Artist", 2), "Split", None, 2015, &[]),
        21,
    );
    let split_tags = on_album(song("Left", "Left Artist", 1), "Split", None, 2015, &[]);
    let split = catalog
        .album(&album_ref(&split_tags, "Split"))
        .await
        .unwrap();
    assert_eq!(split.album.artist, "");
    assert!(split.album.artists.is_empty());
    let left = catalog.artist(&artist_ref("Left Artist")).await.unwrap();
    assert!(left.albums.is_empty());
    let listed = catalog
        .artists(&ArtistQuery {
            include_track_artists: false,
            sort: oxitide_core::ArtistSort::Name,
            genres: Vec::new(),
            page: page(0, 100),
        })
        .await
        .unwrap();
    assert!(!listed
        .items
        .iter()
        .any(|artist| artist.name == "Left Artist"));
}

#[tokio::test]
async fn an_artist_detail_lists_the_albums_they_are_the_album_artist_of() {
    let library = shelf();
    let artist = library
        .catalog
        .artist(&artist_ref("Artist A"))
        .await
        .unwrap();
    assert_eq!(artist.artist.name, "Artist A");
    assert_eq!(artist.artist.art, None);
    assert_eq!(album_titles(&artist.albums), ["Alpha"]);

    let missing = library.catalog.artist(&artist_ref("Nobody")).await;
    assert!(matches!(missing, Err(SourceError::NotFound(_))));
}

#[tokio::test]
async fn genres_are_each_name_once_sorted_without_case() {
    let library = shelf();
    assert_eq!(
        genre_names(&library.catalog, &[]).await,
        ["Jazz", "Pop", "Rock"]
    );
}

// ---------------------------------------------------------------------------
// Tracks
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_track_read_lists_its_copies_primary_first_and_is_none_for_an_unknown_track() {
    let library = shelf();
    let shared = library
        .catalog
        .track_copies(&track(8))
        .await
        .unwrap()
        .expect("the shared track is indexed");
    assert_eq!(shared.locations.len(), 2, "both copies are listed");
    assert!(shared.locations[0].primary, "the primary copy comes first");
    assert_eq!(shared.format.codec.as_deref(), Some("flac"));
    assert!(
        library
            .catalog
            .track_copies(&track(999))
            .await
            .unwrap()
            .is_none(),
        "a track the index does not know is None, not an error"
    );
}

#[tokio::test]
async fn a_plain_track_list_has_one_row_per_track_from_its_primary_copy() {
    let library = shelf();
    let all = library
        .catalog
        .tracks(&track_query(
            TrackSort::Title,
            SortDirection::Ascending,
            None,
            None,
            None,
            page(0, 100),
        ))
        .await
        .unwrap();
    assert_eq!(
        titles_of(&all.items),
        ["Bonus", "Five", "Four", "One", "Seven", "Shared", "Six", "Three", "Top", "Two"],
        "ten tracks; Shared once, with the title of its primary copy"
    );
    assert_eq!(all.total, 10, "the indexing file is not a track");

    let middle = library
        .catalog
        .tracks(&track_query(
            TrackSort::Title,
            SortDirection::Ascending,
            None,
            None,
            None,
            page(2, 3),
        ))
        .await
        .unwrap();
    assert_eq!(titles_of(&middle.items), ["Four", "One", "Seven"]);
    assert_eq!(middle.total, 10);
}

#[tokio::test]
async fn a_track_list_sorts_by_album_year_with_tracks_of_no_year_last() {
    let library = shelf();
    let by_year = |direction| {
        let query = track_query(TrackSort::Year, direction, None, None, None, page(0, 100));
        let catalog = &library.catalog;
        async move { titles_of(&catalog.tracks(&query).await.unwrap().items) }
    };
    assert_eq!(
        by_year(SortDirection::Ascending).await,
        ["Four", "Five", "One", "Two", "Three", "Shared", "Seven", "Six", "Bonus", "Top"],
        "Beta 1999, Alpha 2001, Delta 2005, Gamma 2010, then the two with no year"
    );
    let newest_first = by_year(SortDirection::Descending).await;
    assert_eq!(newest_first[0], "Six");
    let mut last = newest_first[8..].to_vec();
    last.sort();
    assert_eq!(last, ["Bonus", "Top"], "no year is last here too");
}

#[tokio::test]
async fn a_track_list_sorts_by_artist_then_title_and_by_recent_addition() {
    let library = shelf();
    let by_artist = library
        .catalog
        .tracks(&track_query(
            TrackSort::Artist,
            SortDirection::Ascending,
            None,
            None,
            None,
            page(0, 3),
        ))
        .await
        .unwrap();
    assert_eq!(by_artist.total, 10);
    assert_eq!(
        titles_of(&by_artist.items),
        ["One", "Shared", "Three"],
        "artist A's primary copies, by title"
    );

    // Tracks are rowed in the order their first copy was indexed: Top was the
    // last track added, then Seven.
    let recent = library
        .catalog
        .tracks(&track_query(
            TrackSort::RecentlyAdded,
            SortDirection::Descending,
            None,
            None,
            None,
            page(0, 2),
        ))
        .await
        .unwrap();
    assert_eq!(titles_of(&recent.items), ["Top", "Seven"]);
}

#[tokio::test]
async fn a_text_filter_matches_words_as_prefixes_and_scopes_to_the_copy() {
    let library = shelf();
    let filtered = |filter: &str| {
        let catalog = &library.catalog;
        let filter = filter.to_owned();
        async move {
            catalog
                .tracks(&track_query(
                    TrackSort::Title,
                    SortDirection::Ascending,
                    Some(&filter),
                    None,
                    None,
                    page(0, 100),
                ))
                .await
                .unwrap()
        }
    };
    assert_eq!(
        titles_of(&filtered("shar").await.items),
        ["Shared"],
        "a prefix of a word"
    );
    assert_eq!(
        titles_of(&filtered("comp").await.items),
        ["Shared"],
        "a word of the copy's own tags"
    );
    assert_eq!(filtered("nothing-matches").await.total, 0);
    assert_eq!(
        filtered("   ").await.total,
        10,
        "no word to match means no filter"
    );
}

#[tokio::test]
async fn an_artist_or_album_scope_lists_copies_with_their_own_tags() {
    let library = shelf();
    let by_artist = library
        .catalog
        .tracks(&track_query(
            TrackSort::Title,
            SortDirection::Ascending,
            None,
            Some(artist_ref("Artist A")),
            None,
            page(0, 100),
        ))
        .await
        .unwrap();
    assert_eq!(
        titles_of(&by_artist.items),
        ["One", "Shared", "Shared (Comp)", "Three", "Top", "Two"],
        "the song appears once per copy an artist is credited on"
    );
    assert_eq!(by_artist.total, 6);

    let by_album = library
        .catalog
        .tracks(&track_query(
            TrackSort::Title,
            SortDirection::Ascending,
            None,
            None,
            Some(album_ref(
                &on_album(song("", "", 0), "Alpha", Some("Artist A"), 0, &[]),
                "Alpha",
            )),
            page(0, 100),
        ))
        .await
        .unwrap();
    assert_eq!(
        titles_of(&by_album.items),
        ["One", "Shared", "Three", "Two"]
    );

    let recent_in_album = library
        .catalog
        .tracks(&track_query(
            TrackSort::RecentlyAdded,
            SortDirection::Descending,
            None,
            None,
            Some(album_ref(
                &on_album(song("", "", 0), "Alpha", Some("Artist A"), 0, &[]),
                "Alpha",
            )),
            page(0, 100),
        ))
        .await
        .unwrap();
    assert_eq!(
        titles_of(&recent_in_album.items),
        ["Shared", "Three", "Two", "One"],
        "recently added orders a scoped list by its copies' track rows"
    );

    let guest = library
        .catalog
        .tracks(&track_query(
            TrackSort::Title,
            SortDirection::Ascending,
            None,
            Some(artist_ref("Guest")),
            None,
            page(0, 100),
        ))
        .await
        .unwrap();
    assert_eq!(titles_of(&guest.items), ["Six"]);
}

#[tokio::test]
async fn a_track_summary_takes_its_primary_copys_tags_and_its_album_ref() {
    let library = shelf();
    let shared = track(8);
    let summaries = library
        .catalog
        .track_summaries(&[track(10), TrackRef::tidal(1), shared.clone()])
        .await
        .unwrap();
    assert_eq!(summaries.len(), 3, "one entry per input, in order");
    assert!(summaries[1].is_none(), "a TIDAL ref is not a local track");
    let bonus = summaries[0].as_ref().unwrap();
    assert_eq!(bonus.title, "Bonus");
    assert_eq!(bonus.album, None);
    assert_eq!(bonus.album_ref, None);

    let shared_summary = summaries[2].as_ref().unwrap();
    assert_eq!(shared_summary.track, shared);
    assert_eq!(
        shared_summary.title, "Shared",
        "the album copy sorts first, so it is primary"
    );
    assert_eq!(shared_summary.album.as_deref(), Some("Alpha"));
    assert_eq!(
        shared_summary.album_ref,
        Some(album_ref(
            &on_album(song("", "", 0), "Alpha", Some("Artist A"), 0, &[]),
            "Alpha"
        ))
    );
    assert_eq!(shared_summary.artist, "Artist A");
    assert_eq!(shared_summary.track_number, Some(4));
    assert_eq!(shared_summary.year, Some(2001));
    assert_eq!(shared_summary.duration_secs, 200);
    assert_eq!(shared_summary.format, Some(flac()));
    assert!(shared_summary.available);
    assert_eq!(shared_summary.explicit, None);
    assert_eq!(shared_summary.art, None);
    assert_eq!(
        shared_summary.artists,
        [ArtistLink {
            artist: artist_ref("Artist A"),
            name: "Artist A".to_owned(),
        }]
    );

    let unknown = library
        .catalog
        .track_summaries(&[track(999)])
        .await
        .unwrap();
    assert_eq!(unknown, [None], "a ref the index does not know is None");
}

/// A page's rows are read together, a summary by itself: both say the same, credits in tag
/// order and covers included, whatever the page's order and size.
#[tokio::test]
async fn a_page_of_tracks_says_what_each_summary_says() {
    let library = shelf();
    let mut several = song("Several", "One, Two and Three", 1);
    several.artists = ["Zeta", "Alpha", "Mid"].map(str::to_owned).to_vec();
    several.album_artist = Some("Alpha".to_owned());
    add_with_art(
        &library,
        "Several/01.flac",
        several,
        900,
        &ArtRef::new("local", "0123456789abcdef0123456789abcdef").unwrap(),
    );
    let mut nobody = song("Nobody", "", 1);
    nobody.artists = Vec::new();
    add(&library.index, &library.root, "Nobody/01.flac", nobody, 901);

    for direction in [SortDirection::Ascending, SortDirection::Descending] {
        let rows = async |offset, limit| {
            let page = page(offset, limit);
            let query = track_query(TrackSort::Title, direction, None, None, None, page);
            library.catalog.tracks(&query).await.unwrap()
        };
        let all = rows(0, 1_000).await;
        assert_eq!(all.items.len() as u32, all.total);
        let refs: Vec<TrackRef> = all.items.iter().map(|row| row.track.clone()).collect();
        let alone = library.catalog.track_summaries(&refs).await.unwrap();
        assert_eq!(
            all.items.iter().cloned().map(Some).collect::<Vec<_>>(),
            alone
        );

        let mut paged = Vec::new();
        while (paged.len() as u32) < all.total {
            paged.extend(rows(paged.len() as u32, 3).await.items);
        }
        assert_eq!(paged, all.items);

        let of = |title: &str| all.items.iter().find(|row| row.title == title).unwrap();
        let credits = |title| -> Vec<&str> {
            of(title)
                .artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect()
        };
        assert_eq!(credits("Several"), ["Zeta", "Alpha", "Mid"]);
        assert!(of("Several").art.is_some());
        assert_eq!(credits("Nobody"), [""; 0]);
    }
}

#[tokio::test]
async fn a_title_less_file_is_named_after_its_file() {
    let library = shelf();
    add(
        &library.index,
        &library.root,
        "Loose/03 Untitled Take.flac",
        FileTags {
            title: None,
            ..song("", "Anon", 3)
        },
        20,
    );
    let summary = library.catalog.track_summaries(&[track(20)]).await.unwrap();
    assert_eq!(summary[0].as_ref().unwrap().title, "03 Untitled Take");
    assert_eq!(summary[0].as_ref().unwrap().artist, "Anon");
}

// ---------------------------------------------------------------------------
// Folders
// ---------------------------------------------------------------------------

/// A folder id built the way the browser builds one, so a test can also build
/// a damaged one.
fn folder_id(volume: &str, path: &str, folder: &str) -> String {
    let hex = |text: &str| {
        text.bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    format!("{}.{}.{}", hex(volume), hex(path), hex(folder))
}

fn names(entries: &[FolderEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            FolderEntry::Folder { name, .. } => format!("/{name}"),
            FolderEntry::Track(track) => track.title.clone(),
        })
        .collect()
}

async fn list(
    catalog: &LocalCatalog,
    id: Option<&str>,
    page: Page,
) -> oxitide_core::Paged<FolderEntry> {
    catalog.folder(id, page).await.unwrap()
}

#[tokio::test]
async fn the_folder_browser_lists_roots_then_folders_then_files() {
    let library = shelf();
    let roots = list(&library.catalog, None, page(0, 10)).await;
    assert_eq!(roots.total, 1);
    let FolderEntry::Folder {
        id: root_id,
        name,
        tracks,
        ..
    } = &roots.items[0]
    else {
        panic!("a root is a folder: {:?}", roots.items);
    };
    assert_eq!(name, "Music", "the last segment of the root's path");
    assert_eq!(*tracks, Some(11), "every keyed file under the root");

    let top = list(&library.catalog, Some(root_id), page(0, 100)).await;
    assert_eq!(
        names(&top.items),
        [
            "/Alpha",
            "/Beta",
            "/Gamma",
            "/loose",
            "/Now 2001",
            "/Pending",
            "Top"
        ]
    );
    assert_eq!(top.total, 7);

    let tail = list(&library.catalog, Some(root_id), page(5, 10)).await;
    assert_eq!(
        names(&tail.items),
        ["/Pending", "Top"],
        "paging crosses from folders to files"
    );
    assert_eq!(tail.total, 7);
}

#[tokio::test]
async fn a_folder_lists_its_subfolders_and_its_own_files_only() {
    let library = shelf();

    let beta = list(
        &library.catalog,
        Some(&folder_id(VOLUME_ONE, "Music", "Beta")),
        page(0, 100),
    )
    .await;
    assert_eq!(names(&beta.items), ["/Live", "Four", "Five"]);
    assert_eq!(beta.total, 3);

    let FolderEntry::Folder { id: live_id, .. } = &beta.items[0] else {
        panic!("Live is a folder");
    };
    let live = list(&library.catalog, Some(live_id), page(0, 100)).await;
    assert_eq!(names(&live.items), ["Bonus"]);

    let alpha = list(
        &library.catalog,
        Some(&folder_id(VOLUME_ONE, "Music", "Alpha")),
        page(0, 100),
    )
    .await;
    assert_eq!(names(&alpha.items), ["One", "Two", "Three", "Shared"]);

    let comp = list(
        &library.catalog,
        Some(&folder_id(VOLUME_ONE, "Music", "Now 2001")),
        page(0, 100),
    )
    .await;
    assert_eq!(
        names(&comp.items),
        ["Shared (Comp)"],
        "a folder shows the copy in it"
    );

    let pending = list(
        &library.catalog,
        Some(&folder_id(VOLUME_ONE, "Music", "Pending")),
        page(0, 100),
    )
    .await;
    assert!(
        pending.items.is_empty(),
        "an indexing file has no ref, so it is not listed"
    );
    assert_eq!(pending.total, 0);
}

/// The Folders page (UP plan T5): a folder says what it holds, its subfolders
/// included, and names its album when every file in it is on that one.
#[tokio::test]
async fn a_folder_says_how_many_tracks_it_holds_and_its_album_when_it_has_one() {
    let library = shelf();
    let root = list(
        &library.catalog,
        Some(&folder_id(VOLUME_ONE, "Music", "")),
        page(0, 100),
    )
    .await;
    let folder = |name: &str| {
        root.items
            .iter()
            .find_map(|item| match item {
                FolderEntry::Folder {
                    name: listed,
                    tracks,
                    duration_secs,
                    album,
                    ..
                } if listed == name => Some((*tracks, *duration_secs, album.clone())),
                _ => None,
            })
            .expect("listed")
    };
    let alpha_tags = on_album(
        song("One", "Artist A", 1),
        "Alpha",
        Some("Artist A"),
        2001,
        &[],
    );
    assert_eq!(
        folder("Alpha"),
        (Some(4), Some(800), Some(album_ref(&alpha_tags, "Alpha")))
    );
    // Beta's Live/Bonus is on no album: Beta is not one album, and counts its subfolder.
    assert_eq!(folder("Beta"), (Some(3), Some(600), None));
    // Only a file still indexing: nothing keyed, nothing to say.
    assert_eq!(folder("Pending"), (Some(0), None, None));
}

#[tokio::test]
async fn folder_ids_that_cannot_name_a_folder_are_not_found() {
    let library = shelf();
    let ids = [
        "zz".to_owned(),
        String::new(),
        "6d.6d".to_owned(),
        folder_id(VOLUME_ONE, "Music", ".."),
        folder_id(VOLUME_ONE, "Music", "Alpha/../Beta"),
        folder_id(VOLUME_ONE, "Elsewhere", ""),
        folder_id(VOLUME_TWO, "Music", ""),
    ];
    for id in ids {
        let result = library.catalog.folder(Some(&id), page(0, 10)).await;
        assert!(
            matches!(result, Err(SourceError::NotFound(_))),
            "{id:?}: {result:?}"
        );
    }
}

#[tokio::test]
async fn a_root_removed_from_the_configuration_is_not_found_until_it_returns() {
    let library = shelf();
    let root_id = folder_id(VOLUME_ONE, "Music", "");
    library.catalog.set_roots(Vec::new());
    assert!(matches!(
        library.catalog.folder(Some(&root_id), page(0, 10)).await,
        Err(SourceError::NotFound(_))
    ));
    let roots = list(&library.catalog, None, page(0, 10)).await;
    assert_eq!(roots.total, 0);

    library.catalog.set_roots(vec![library.root.clone()]);
    assert_eq!(
        list(&library.catalog, Some(&root_id), page(0, 100))
            .await
            .total,
        7
    );
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_search_returns_tracks_then_their_albums_and_artists() {
    let library = shelf();
    let hits = library.catalog.search("shared", 10).await.unwrap();
    assert_eq!(titles_of(&hits.tracks), ["Shared"]);
    let mut albums = album_titles(&hits.albums);
    albums.sort();
    assert_eq!(
        albums,
        ["Alpha", "Now 2001"],
        "the albums of the two copies that matched"
    );
    let artists: Vec<_> = hits
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect();
    assert_eq!(artists, ["Artist A"]);

    let guest = library.catalog.search("guest", 10).await.unwrap();
    assert_eq!(titles_of(&guest.tracks), ["Six"]);
    assert_eq!(album_titles(&guest.albums), ["Gamma"]);
    assert!(guest.artists.iter().any(|artist| artist.name == "Guest"));

    let by_album_title = library.catalog.search("gam", 10).await.unwrap();
    assert_eq!(
        titles_of(&by_album_title.tracks),
        ["Six"],
        "a prefix of the album's title"
    );
}

#[tokio::test]
async fn a_search_that_finds_nothing_answers_for_the_closest_name_and_says_which() {
    let library = shelf_with_lists();
    let catalog = &library.catalog;
    // A title, an album and an artist, each with a mistake.
    for (typed, meant, title) in [
        ("shraed", "Shared", "Shared"),
        ("paranoyd", "Paranoid", "Track"),
        ("gammma", "Gamma", "Six"),
    ] {
        let hits = catalog.search(typed, 10).await.unwrap();
        assert_eq!(hits.corrected.as_deref(), Some(meant), "{typed}");
        assert_eq!(titles_of(&hits.tracks), [title], "{typed}");
        // The same hits as for the name itself.
        let right = catalog.search(meant, 10).await.unwrap();
        assert_eq!(right.corrected, None);
        assert_eq!((hits.tracks, hits.albums), (right.tracks, right.albums));
    }
    // A genre has no tracks of its own name, and is found all the same.
    let metal = catalog.search("mettal", 10).await.unwrap();
    assert_eq!(metal.corrected.as_deref(), Some("Metal"));
    assert_eq!(metal.genres[0].name, "Metal");

    let nothing = catalog.search("xylophone", 10).await.unwrap();
    assert_eq!((nothing.corrected, nothing.tracks.len()), (None, 0));
    let none_asked = catalog.search("shraed", 0).await.unwrap();
    assert_eq!(none_asked.corrected, None);
}

#[tokio::test]
async fn a_search_is_capped_at_its_limit_in_each_list() {
    let library = shelf();
    let hits = library.catalog.search("artist", 1).await.unwrap();
    assert!(hits.tracks.len() <= 1);
    assert!(hits.albums.len() <= 1);
    assert!(hits.artists.len() <= 1);
    assert_eq!(hits.tracks.len(), 1, "some track matches");
    let none = library.catalog.search("artist", 0).await.unwrap();
    assert!(none.tracks.is_empty() && none.albums.is_empty() && none.artists.is_empty());
}

#[tokio::test]
async fn search_text_is_never_fts_syntax() {
    let library = shelf();
    // Each is user text a search box can receive. None may fail, and none is
    // read as an operator.
    for text in [
        "\"",
        "\"\"\"",
        "shared\" OR \"x",
        "*",
        "NEAR(shared)",
        "shared NEAR top",
        "AND",
        "NOT shared",
        "shared -one",
        "-",
        "a:b",
        "^shared",
        "shared)",
        "(",
        "",
        "   ",
    ] {
        let result = library.catalog.search(text, 10).await;
        assert!(result.is_ok(), "{text:?} failed: {result:?}");
    }
    let quote_only = library.catalog.search("\"", 10).await.unwrap();
    assert!(quote_only.tracks.is_empty());
    let operators = library.catalog.search("NEAR(shared)", 10).await.unwrap();
    assert!(
        operators.tracks.is_empty(),
        "NEAR is a word here, not an operator"
    );
    let dash = library.catalog.search("-shared", 10).await.unwrap();
    assert_eq!(
        titles_of(&dash.tracks),
        ["Shared"],
        "a leading dash is punctuation"
    );
    let or_words = library.catalog.search("shared\" OR \"x", 10).await.unwrap();
    assert!(
        or_words.tracks.is_empty(),
        "OR is a word, so every word must match"
    );
    let star = library.catalog.search("*", 10).await.unwrap();
    assert!(star.tracks.is_empty() && star.albums.is_empty() && star.artists.is_empty());
}

// ---------------------------------------------------------------------------
// Resolve
// ---------------------------------------------------------------------------

/// Two volumes, each with a copy of one track, and the real files behind them.
struct Copies {
    catalog: LocalCatalog,
    volumes: Arc<Volumes>,
    /// Last: fields drop in order, and Windows does not delete an open database.
    dir: TempDir,
}

const RELATIVE: &str = "Album/01 Song.flac";

fn copies(name: &str) -> Copies {
    let dir = TempDir::new(name);
    let index = open_index(dir.path());
    let primary = root(VOLUME_ONE, "Music");
    let backup = root(VOLUME_TWO, "Backup");
    let key = 1;
    let primary_tags = FileTags {
        replay_gain: ReplayGain {
            track_gain_db: Some(-6.5),
            track_peak: Some(0.9),
            album_gain_db: None,
            album_peak: None,
        },
        ..on_album(
            song("Song", "Artist", 1),
            "Album",
            Some("Artist"),
            2020,
            &[],
        )
    };
    let backup_tags = FileTags {
        replay_gain: ReplayGain {
            track_gain_db: Some(-3.0),
            track_peak: None,
            album_gain_db: None,
            album_peak: None,
        },
        ..primary_tags.clone()
    };
    add(&index, &primary, RELATIVE, primary_tags, key);
    add(&index, &backup, RELATIVE, backup_tags, key);
    let volumes = Arc::new(Volumes::default());
    volumes.mount(VOLUME_ONE, &dir.path().join("one"));
    volumes.mount(VOLUME_TWO, &dir.path().join("two"));
    let lookup: Arc<dyn VolumeLookup + Send + Sync> = volumes.clone();
    let catalog = LocalCatalog::new(
        Arc::clone(&index),
        lookup,
        vec![primary.clone(), backup.clone()],
    )
    .expect("start the catalog");
    Copies {
        dir,
        catalog,
        volumes,
    }
}

impl Copies {
    fn file_under(&self, mount: &str, root_path: &str) -> PathBuf {
        self.dir.path().join(mount).join(root_path).join(RELATIVE)
    }

    fn write(&self, mount: &str, root_path: &str) -> PathBuf {
        let path = self.file_under(mount, root_path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"not really audio").unwrap();
        path
    }

    /// Every copy of track 1 with its `available` flag, read from the table:
    /// `Index::track` leaves out an unavailable copy that is not primary.
    fn copy_states(&self) -> Vec<(String, bool)> {
        let connection = Connection::open_with_flags(
            self.dir.path().join("local.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = connection
            .prepare("SELECT volume_id, available FROM locations ORDER BY volume_id")
            .unwrap();
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            })
            .unwrap();
        rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
    }
}

fn file_path(resolved: Resolved) -> PathBuf {
    match resolved.stream {
        StreamSource::File(path) => path,
        other => panic!("expected a file, got {other:?}"),
    }
}

#[tokio::test]
async fn resolve_plays_the_primary_copy_with_its_own_gain_and_the_track_format() {
    let copies = copies("primary");
    let primary_file = copies.write("one", "Music");
    copies.write("two", "Backup");
    let resolved = copies.catalog.resolve(&track(1), Quality::High).unwrap();
    assert_eq!(file_path(resolved.clone()), primary_file);
    assert_eq!(
        resolved.replay_gain.track_gain_db,
        Some(-6.5),
        "the primary's tags"
    );
    assert_eq!(resolved.format, Some(flac()));
}

#[tokio::test]
async fn resolve_falls_back_to_an_available_copy_and_marks_the_vanished_one() {
    let copies = copies("fallback");
    let primary_file = copies.write("one", "Music");
    let backup_file = copies.write("two", "Backup");
    fs::remove_file(&primary_file).unwrap();

    let resolved = copies.catalog.resolve(&track(1), Quality::High).unwrap();
    assert_eq!(file_path(resolved.clone()), backup_file);
    assert_eq!(
        resolved.replay_gain.track_gain_db,
        Some(-3.0),
        "the copy's own gain"
    );
    assert_eq!(
        copies.copy_states(),
        [
            (VOLUME_ONE.to_owned(), false),
            (VOLUME_TWO.to_owned(), true)
        ],
        "the vanished primary is marked unavailable, the copy is not"
    );

    let summary = copies.catalog.track_summaries(&[track(1)]).await.unwrap();
    assert!(
        summary[0].as_ref().unwrap().available,
        "the track still has a playable copy"
    );
}

#[tokio::test]
async fn resolve_names_the_track_when_no_copy_is_left() {
    let copies = copies("none-left");
    let primary = copies.write("one", "Music");
    let backup = copies.write("two", "Backup");
    fs::remove_file(&primary).unwrap();
    // The first play marks the primary and plays the backup.
    assert_eq!(
        file_path(copies.catalog.resolve(&track(1), Quality::High).unwrap()),
        backup
    );
    fs::remove_file(&backup).unwrap();

    let error = copies
        .catalog
        .resolve(&track(1), Quality::High)
        .unwrap_err();
    assert!(
        matches!(&error, SourceError::Unavailable(message) if message.contains("local:")),
        "the error names the track: {error:?}"
    );
    assert_eq!(
        copies.copy_states(),
        [
            (VOLUME_ONE.to_owned(), false),
            (VOLUME_TWO.to_owned(), false)
        ]
    );
    let summary = copies.catalog.track_summaries(&[track(1)]).await.unwrap();
    assert!(
        !summary[0].as_ref().unwrap().available,
        "no copy is available any more"
    );
}

#[tokio::test]
async fn an_absent_volume_is_skipped_without_marking_its_copy() {
    let copies = copies("absent");
    copies.write("one", "Music");
    let backup_file = copies.write("two", "Backup");
    copies.volumes.unmount(VOLUME_ONE);

    assert_eq!(
        file_path(copies.catalog.resolve(&track(1), Quality::High).unwrap()),
        backup_file
    );
    assert_eq!(
        copies.copy_states(),
        [(VOLUME_ONE.to_owned(), true), (VOLUME_TWO.to_owned(), true)],
        "an absent drive is not a vanished file: nothing is written"
    );

    copies
        .volumes
        .mount(VOLUME_ONE, &copies.dir.path().join("one"));
    assert_eq!(
        file_path(copies.catalog.resolve(&track(1), Quality::High).unwrap()),
        copies.file_under("one", "Music"),
        "the primary plays again once its drive is back"
    );
}

#[tokio::test]
async fn a_cached_root_is_looked_up_again_when_its_file_moves() {
    let copies = copies("moved-root");
    let first_home = copies.write("one", "Music");
    copies.write("two", "Backup");
    assert_eq!(
        file_path(copies.catalog.resolve(&track(1), Quality::High).unwrap()),
        first_home
    );

    // The drive comes back under another mount point with the same files.
    let new_mount = copies.dir.path().join("one-moved");
    fs::create_dir_all(new_mount.join("Music").join("Album")).unwrap();
    fs::rename(
        &first_home,
        new_mount.join("Music").join("Album").join("01 Song.flac"),
    )
    .unwrap();
    copies.volumes.mount(VOLUME_ONE, &new_mount);

    let moved = copies.catalog.resolve(&track(1), Quality::High).unwrap();
    assert_eq!(
        file_path(moved),
        new_mount.join("Music").join("Album").join("01 Song.flac"),
        "the miss refreshed the cached root"
    );
    assert_eq!(
        copies.copy_states(),
        [(VOLUME_ONE.to_owned(), true), (VOLUME_TWO.to_owned(), true)],
        "a file found after a refresh is not marked"
    );
}

#[tokio::test]
async fn resolve_refuses_refs_it_cannot_serve() {
    let copies = copies("refuse");
    assert!(matches!(
        copies.catalog.resolve(&track(999), Quality::High),
        Err(SourceError::Unavailable(_))
    ));
    assert!(matches!(
        copies.catalog.resolve(&TrackRef::tidal(1), Quality::High),
        Err(SourceError::NotFound(_))
    ));
}

#[tokio::test]
async fn marking_a_vanished_copy_changes_only_its_flag() {
    let copies = copies("only-flag");
    let primary_file = copies.write("one", "Music");
    copies.write("two", "Backup");
    let dump = |sql: &str| {
        let connection = Connection::open_with_flags(
            copies.dir.path().join("local.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut statement = connection.prepare(sql).unwrap();
        let columns = statement.column_count();
        let rows = statement
            .query_map([], |row| {
                (0..columns)
                    .map(|column| {
                        Ok(match row.get_ref(column)? {
                            rusqlite::types::ValueRef::Null => "NULL".to_owned(),
                            rusqlite::types::ValueRef::Integer(v) => v.to_string(),
                            rusqlite::types::ValueRef::Real(v) => v.to_string(),
                            rusqlite::types::ValueRef::Text(t) => {
                                String::from_utf8_lossy(t).into_owned()
                            }
                            rusqlite::types::ValueRef::Blob(b) => format!("blob:{}", b.len()),
                        })
                    })
                    .collect::<rusqlite::Result<Vec<String>>>()
            })
            .unwrap();
        rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
    };
    // Every table that is derived from the locations, and the locations without
    // their flag.
    let derived = [
        "SELECT id, title, album_artist, compilation FROM albums ORDER BY id",
        "SELECT id, name FROM artists ORDER BY id",
        "SELECT id, origin, size FROM art ORDER BY id",
        "SELECT id, codec, duration_ms, primary_location FROM tracks ORDER BY id",
        "SELECT rowid, title, artists, album FROM locations_fts ORDER BY rowid",
        "SELECT volume_id, root_path, relative_path, track_id, title, album_id, art_id
         FROM locations ORDER BY volume_id, root_path, relative_path",
    ];
    let before: Vec<_> = derived.iter().map(|sql| dump(sql)).collect();
    let flags_before = dump("SELECT available FROM locations ORDER BY volume_id");

    fs::remove_file(primary_file).unwrap();
    copies.catalog.resolve(&track(1), Quality::High).unwrap();

    let after: Vec<_> = derived.iter().map(|sql| dump(sql)).collect();
    assert_eq!(before, after, "nothing derived from the locations changed");
    let flags_after = dump("SELECT available FROM locations ORDER BY volume_id");
    assert_ne!(flags_before, flags_after, "the one flag changed");
    assert_eq!(flags_after.iter().filter(|row| row[0] == "0").count(), 1);
}

// ---------------------------------------------------------------------------
// Measurement
// ---------------------------------------------------------------------------

/// Builds a 20,000-location library and times each query the S15 budgets name.
/// Run once: `cargo test -p oxitide-local --release -- --ignored --nocapture`.
/// The numbers are one machine's, not budget results.
#[tokio::test]
#[ignore = "a measurement: run with --release -- --ignored --nocapture"]
async fn twenty_thousand_locations_query_times() {
    use std::time::Instant;

    let dir = TempDir::new("twenty-thousand");
    let index = open_index(dir.path());
    let root = root(VOLUME_ONE, "Music");
    let started = Instant::now();
    let mut batch = Vec::with_capacity(500);
    for n in 0..20_000_u32 {
        // Album k (ten tracks each) belongs to artist k / 10, so an album's
        // tracks share one album artist.
        let artist = format!("Artist {:03}", n / 100);
        let album = format!("Album {:04}", n / 10);
        let genre = ["Rock", "Jazz", "Pop", "Folk"][(n % 4) as usize];
        let tags = FileTags {
            year: Some(1960 + n % 60),
            genres: vec![genre.to_owned()],
            album_artist: Some(artist.clone()),
            ..on_album(
                song(&format!("Track {n:05}"), &artist, n % 10 + 1),
                &album,
                Some(&artist),
                1960 + n % 60,
                &[genre],
            )
        };
        let relative = format!("{artist}/{album}/{:02} Track {n:05}.flac", n % 10 + 1);
        let location = location(&root, &relative);
        batch.push((location, tags, n));
        if batch.len() == 500 {
            flush(&index, &mut batch);
        }
    }
    flush(&index, &mut batch);
    println!("built 20,000 locations in {:?}", started.elapsed());

    let volumes = Arc::new(Volumes::default());
    volumes.mount(VOLUME_ONE, &dir.path().join("mount"));
    let lookup: Arc<dyn VolumeLookup + Send + Sync> = volumes.clone();
    let catalog = LocalCatalog::new(Arc::clone(&index), lookup, vec![root.clone()]).unwrap();

    let time = |label: &str, started: Instant, rows: u32| {
        println!(
            "{label:<48} {:>8.2} ms  ({rows} rows)",
            started.elapsed().as_secs_f64() * 1_000.0
        );
    };
    let started = Instant::now();
    let filtered = catalog
        .tracks(&track_query(
            TrackSort::Title,
            SortDirection::Ascending,
            Some("track 0"),
            None,
            None,
            page(0, 100),
        ))
        .await
        .unwrap();
    time(
        "tracks: text filter 'track 0' (half the library)",
        started,
        filtered.total,
    );

    for (label, text) in [
        (
            "tracks: text filter 'artist 010' (100 tracks)",
            "artist 010",
        ),
        (
            "tracks: text filter 'track 04242' (one track)",
            "track 04242",
        ),
    ] {
        let started = Instant::now();
        let narrow = catalog
            .tracks(&track_query(
                TrackSort::Title,
                SortDirection::Ascending,
                Some(text),
                None,
                None,
                page(0, 100),
            ))
            .await
            .unwrap();
        time(label, started, narrow.total);
    }

    let started = Instant::now();
    let sorted = catalog
        .tracks(&track_query(
            TrackSort::Artist,
            SortDirection::Descending,
            None,
            None,
            None,
            page(5_000, 100),
        ))
        .await
        .unwrap();
    time(
        "tracks: sort by artist, page of 100 at 5,000",
        started,
        sorted.total,
    );

    // What a filter or a sort on the Tracks page waits for, by the size of its pages.
    for size in [200, 500, 1_000, 2_000, 5_000, 20_000] {
        let started = Instant::now();
        let mut loaded = 0;
        while loaded < 20_000 {
            let page = catalog
                .tracks(&track_query(
                    TrackSort::Title,
                    SortDirection::Ascending,
                    None,
                    None,
                    None,
                    page(loaded, size),
                ))
                .await
                .unwrap();
            loaded += page.items.len() as u32;
        }
        time(
            &format!("tracks: every row, {size} at a time"),
            started,
            loaded,
        );
    }

    let started = Instant::now();
    let by_year = catalog
        .albums(&album_query(
            AlbumSort::Year,
            SortDirection::Ascending,
            None,
            page(0, 100),
        ))
        .await
        .unwrap();
    time(
        "albums: sort by year, first page of 100",
        started,
        by_year.total,
    );

    let started = Instant::now();
    let by_title = catalog
        .albums(&album_query(
            AlbumSort::Title,
            SortDirection::Ascending,
            Some("Jazz"),
            page(0, 100),
        ))
        .await
        .unwrap();
    time(
        "albums: genre filter + sort by title",
        started,
        by_title.total,
    );

    let started = Instant::now();
    let genres = catalog.genres(&[]).await.unwrap();
    time(
        "genres: with their tracks, albums and artists",
        started,
        genres.len() as u32,
    );

    let started = Instant::now();
    let artists = catalog
        .artists(&ArtistQuery {
            include_track_artists: true,
            sort: oxitide_core::ArtistSort::Name,
            genres: Vec::new(),
            page: page(0, 100),
        })
        .await
        .unwrap();
    time("artists: all credits, first page", started, artists.total);

    let started = Instant::now();
    let album = catalog
        .album(&album_ref(
            &on_album(song("", "", 0), "Album 0042", Some("Artist 004"), 0, &[]),
            "",
        ))
        .await
        .unwrap();
    time(
        "album detail: ten copies",
        started,
        album.tracks.len() as u32,
    );

    let started = Instant::now();
    let folder = catalog
        .folder(
            Some(&folder_id(VOLUME_ONE, "Music", "Artist 004")),
            page(0, 100),
        )
        .await
        .unwrap();
    time(
        "folder: an artist folder, page of 100",
        started,
        folder.total,
    );

    let started = Instant::now();
    let search = catalog.search("track 00042", 50).await.unwrap();
    time(
        "search: one track, limit 50",
        started,
        search.tracks.len() as u32,
    );

    let started = Instant::now();
    let search = catalog.search("rock", 50).await.unwrap();
    time(
        "search: common word, limit 50",
        started,
        search.tracks.len() as u32,
    );

    let started = Instant::now();
    let search = catalog.search("artits 0100 trakc", 50).await.unwrap();
    time(
        "search: nothing found, the closest name looked for",
        started,
        search.tracks.len() as u32,
    );

    let started = Instant::now();
    let summaries = catalog
        .track_summaries(&(0..100).map(track).collect::<Vec<_>>())
        .await
        .unwrap();
    time("summaries: 100 refs", started, summaries.len() as u32);
    drop(catalog);
}

/// Writes one burst of locations and keys, the way the scanner batches them.
fn flush(index: &Index, batch: &mut Vec<(LocationKey, FileTags, u32)>) {
    let files: Vec<NewLocation> = batch
        .iter()
        .map(|(location, tags, _)| NewLocation {
            location: location.clone(),
            size: 1_000,
            mtime: 1_000_000,
            tags: tags.clone(),
            art: None,
        })
        .collect();
    index.add_locations(files).expect("add a burst");
    let keyed: Vec<KeyedLocation> = batch
        .iter()
        .map(|(location, tags, n)| KeyedLocation {
            location: location.clone(),
            key: AudioKey::Packets(u128::from(*n)),
            tags: tags.clone(),
        })
        .collect();
    index.attach_audio_keys(keyed).expect("attach a burst");
    batch.clear();
}
