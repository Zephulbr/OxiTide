//! The pass over a real index with fake services: what is asked, what is kept, what a
//! failure and a setting turned off do.

use std::sync::Mutex;

use oxitide_core::Library;
use oxitide_local::audio_key::AudioKey;
use oxitide_local::index::{KeyedLocation, LocationKey, NewLocation};
use oxitide_local::tags::FileTags;
use oxitide_local::volume::{LibraryRoot, VolumeId};

use super::*;

struct Host {
    index: Arc<Index>,
    settings: Mutex<FetchSettings>,
    pictures: Option<Arc<dyn PictureLookup>>,
}

impl FetchHost for Host {
    fn settings(&self) -> FetchSettings {
        *self.settings.lock().unwrap()
    }
    fn index(&self) -> Option<Arc<Index>> {
        Some(Arc::clone(&self.index))
    }
    fn pictures(&self) -> Option<Arc<dyn PictureLookup>> {
        self.pictures.clone()
    }
    fn changed(&self) {}
}

/// Pictures for the artists named in `known`, a failure for `failing`.
struct FakePictures {
    known: Vec<(&'static str, &'static str)>,
    failing: Option<&'static str>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl PictureLookup for FakePictures {
    async fn artist_picture(&self, artist: &WantedArtist) -> Result<Found<ArtRef>, Unavailable> {
        self.asked.lock().unwrap().push(artist.name.clone());
        if self.failing == Some(artist.name.as_str()) {
            return Err(Unavailable("offline".into()));
        }
        Ok(
            match self.known.iter().find(|(name, _)| *name == artist.name) {
                Some((_, uuid)) => Found::Match {
                    value: ArtRef::new("tidal", uuid).unwrap(),
                    matched_by: "fake",
                },
                None => Found::NoMatch,
            },
        )
    }
}

/// A cover for the albums titled in `known`.
struct FakeCovers {
    known: Vec<(&'static str, &'static [u8])>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl CoverLookup for FakeCovers {
    async fn album_cover(&self, album: &WantedAlbum) -> Result<Found<Vec<u8>>, Unavailable> {
        self.asked.lock().unwrap().push(album.title.clone());
        Ok(
            match self.known.iter().find(|(title, _)| *title == album.title) {
                Some((_, bytes)) => Found::Match {
                    value: bytes.to_vec(),
                    matched_by: "fake",
                },
                None => Found::NoMatch,
            },
        )
    }
}

fn root() -> LibraryRoot {
    LibraryRoot {
        volume: VolumeId::from_stored("win-guid:Volume{00000000-0000-0000-0000-00000000f00d}"),
        path_in_volume: "Music".into(),
        label: None,
    }
}

/// Indexes one keyed file of `album` by `artist`, without an image.
fn add(index: &Index, path: &str, artist: &str, album: &str, key: u128) {
    let tags = FileTags {
        title: Some(path.into()),
        artist: Some(artist.into()),
        artists: vec![artist.into()],
        album: Some(album.into()),
        album_artist: Some(artist.into()),
        ..FileTags::default()
    };
    let location = LocationKey {
        root: root(),
        relative_path: path.into(),
    };
    index
        .add_location(NewLocation {
            location: location.clone(),
            size: 1,
            mtime: 1,
            tags: tags.clone(),
            art: None,
        })
        .unwrap();
    index
        .attach_audio_key(KeyedLocation {
            location,
            key: AudioKey::Packets(key),
            tags,
        })
        .unwrap();
}

struct Fixture {
    host: Arc<Host>,
    store: ImageStore,
    /// Last: fields drop in order, and Windows does not delete an open database.
    _dir: Folder,
}

struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(
    name: &str,
    settings: FetchSettings,
    pictures: Option<Arc<dyn PictureLookup>>,
) -> Fixture {
    let dir = crate::test_dirs::scratch_path(name);
    std::fs::create_dir_all(&dir).unwrap();
    let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
    add(&index, "Kansas/01.flac", "Kansas", "Leftoverture", 1);
    add(&index, "Kansas/02.flac", "Kansas", "Leftoverture", 2);
    add(&index, "Warrant/01.flac", "Warrant", "Cherry Pie", 3);
    let store = store::in_data_root(&dir);
    Fixture {
        host: Arc::new(Host {
            index,
            settings: Mutex::new(settings),
            pictures,
        }),
        store,
        _dir: Folder(dir),
    }
}

fn at_1000() -> i64 {
    1_000
}

fn later() -> i64 {
    1_000 + RETRY_MISS_SECS + 1
}

fn both() -> FetchSettings {
    FetchSettings {
        artist_pictures: true,
        missing_covers: true,
    }
}

async fn artist_art(index: &Arc<Index>, name: &str) -> Option<ArtRef> {
    let catalog = oxitide_local::catalog::LocalCatalog::new(
        Arc::clone(index),
        Arc::new(oxitide_local::volume::OsVolumeLookup),
        vec![root()],
    )
    .unwrap();
    let artists = catalog
        .artists(&oxitide_core::ArtistQuery {
            include_track_artists: true,
            sort: oxitide_core::ArtistSort::Name,
            genres: Vec::new(),
            page: oxitide_core::Page {
                offset: 0,
                limit: 10,
            },
        })
        .await
        .unwrap();
    artists
        .items
        .into_iter()
        .find(|artist| artist.name == name)
        .and_then(|artist| artist.art)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pass_keeps_what_it_found_and_does_not_ask_again() {
    let pictures = Arc::new(FakePictures {
        known: vec![("Kansas", "aaaaaaaa-0000-4000-8000-000000000001")],
        failing: None,
        asked: Mutex::new(Vec::new()),
    });
    let fixture = fixture("fetch-pass", both(), Some(pictures.clone()));
    let host: Arc<dyn FetchHost> = fixture.host.clone();
    let covers = FakeCovers {
        known: vec![("Leftoverture", b"leftoverture cover")],
        asked: Mutex::new(Vec::new()),
    };

    let report = run_pass(&host, &covers, &fixture.store, at_1000).await;
    assert_eq!(
        (report.pictures, report.covers, report.misses),
        (1, 1, 2),
        "{report:?}"
    );
    assert_eq!(
        artist_art(&fixture.host.index, "Kansas").await,
        Some(ArtRef::new("tidal", "aaaaaaaa-0000-4000-8000-000000000001").unwrap())
    );
    let cover = oxitide_local::tags::art_ref(b"leftoverture cover");
    assert_eq!(
        fixture.store.read(&cover).as_deref(),
        Some(&b"leftoverture cover"[..])
    );

    // The same moment: nothing is due. A month on, only the misses are asked again.
    let again = run_pass(&host, &covers, &fixture.store, at_1000).await;
    assert_eq!(again, PassReport::default());
    pictures.asked.lock().unwrap().clear();
    covers.asked.lock().unwrap().clear();
    run_pass(&host, &covers, &fixture.store, later).await;
    assert_eq!(*pictures.asked.lock().unwrap(), vec!["Warrant".to_owned()]);
    assert_eq!(*covers.asked.lock().unwrap(), vec!["Cherry Pie".to_owned()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_service_stops_the_pass_without_recording_a_miss() {
    let pictures = Arc::new(FakePictures {
        known: vec![],
        failing: Some("Kansas"),
        asked: Mutex::new(Vec::new()),
    });
    let fixture = fixture("fetch-fail", both(), Some(pictures.clone()));
    let host: Arc<dyn FetchHost> = fixture.host.clone();
    let covers = FakeCovers {
        known: vec![],
        asked: Mutex::new(Vec::new()),
    };
    let report = run_pass(&host, &covers, &fixture.store, at_1000).await;
    assert_eq!(report.unavailable.as_deref(), Some("offline"));
    assert!(
        covers.asked.lock().unwrap().is_empty(),
        "the pass ended at the failure"
    );
    let wanted = fixture
        .host
        .index
        .wanted_artists(ArtService::Tidal, at_1000(), 10)
        .unwrap();
    assert_eq!(
        wanted.len(),
        2,
        "Kansas is still wanted: a failure is no miss"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turning_a_service_off_forgets_its_pictures_and_deletes_its_downloads() {
    let pictures = Arc::new(FakePictures {
        known: vec![("Kansas", "aaaaaaaa-0000-4000-8000-000000000001")],
        failing: None,
        asked: Mutex::new(Vec::new()),
    });
    let fixture = fixture("fetch-off", both(), Some(pictures));
    let host: Arc<dyn FetchHost> = fixture.host.clone();
    let covers = FakeCovers {
        known: vec![("Leftoverture", b"leftoverture cover")],
        asked: Mutex::new(Vec::new()),
    };
    run_pass(&host, &covers, &fixture.store, at_1000).await;
    let cover = oxitide_local::tags::art_ref(b"leftoverture cover");
    assert!(fixture.store.read(&cover).is_some());

    *fixture.host.settings.lock().unwrap() = FetchSettings::default();
    let report = run_pass(&host, &covers, &fixture.store, at_1000).await;
    assert_eq!(
        report.forgotten, 4,
        "two pictures' rows and two covers' rows"
    );
    assert_eq!(report.swept, 1);
    assert!(fixture.store.read(&cover).is_none());
    assert_eq!(artist_art(&fixture.host.index, "Kansas").await, None);
    assert!(report.changed());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_tidal_only_the_covers_are_looked_up() {
    let fixture = fixture("fetch-no-tidal", both(), None);
    let host: Arc<dyn FetchHost> = fixture.host.clone();
    let covers = FakeCovers {
        known: vec![],
        asked: Mutex::new(Vec::new()),
    };
    let report = run_pass(&host, &covers, &fixture.store, at_1000).await;
    assert_eq!(
        (report.pictures, report.misses),
        (0, 2),
        "two albums missed"
    );
    assert_eq!(
        fixture
            .host
            .index
            .wanted_artists(ArtService::Tidal, at_1000(), 10)
            .unwrap()
            .len(),
        2
    );
}
