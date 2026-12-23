//! The Local source's catalog (V2-D25): the engine's resolver, the shared
//! summaries, the generic library views and search, over `local.db`.
//!
//! The async trait methods hand their read to the catalog's reader thread and
//! await the answer (V2-D23), so no `rusqlite` call runs on an async runtime
//! thread. The trait methods are written with the boxed-future signatures
//! `#[async_trait]` expands to, because this crate does not depend on
//! `async-trait`.
//!
//! The catalog never computes an id: every track, album, artist and art ref
//! comes from what the index stores (V2-D6).

mod folder;
mod reader;
mod resolve;
mod transfer;

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, RwLock, RwLockReadGuard};

use oxitide_core::{
    AlbumDetail, AlbumQuery, AlbumRef, AlbumSummary, ArtRef, ArtistDetail, ArtistQuery, ArtistRef,
    ArtistSummary, FolderEntry, GenreHit, Library, Metadata, Page, Paged, Playback, Quality,
    Resolved, Search, SearchHits, SourceError, TrackQuery, TrackRef, TrackSummary,
};

use self::reader::Reader;
pub(crate) use self::resolve::relative_path;
use self::resolve::RootCache;
use crate::index::{FolderItem, FolderStats, Index, LocalLocation, LocalTrack};
use crate::volume::{LibraryRoot, VolumeId, VolumeLookup};

/// A boxed future with the lifetime an `#[async_trait]` method returns.
type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SourceError>> + Send + 'a>>;

/// The Local source's read side over one index.
///
/// `index` is shared with whoever else holds it (the scanner, T21). The
/// configured roots are set by the app; the folder browser lists them, and
/// they are the only place a library folder's volume identity is named.
pub struct LocalCatalog {
    index: Arc<Index>,
    resolved: RootCache,
    roots: RwLock<Vec<LibraryRoot>>,
    reader: Reader,
}

impl LocalCatalog {
    /// A catalog over `index`, resolving roots through `lookup`, with the
    /// configured library `roots`. Starts the reader thread.
    pub fn new(
        index: Arc<Index>,
        lookup: Arc<dyn VolumeLookup + Send + Sync>,
        roots: Vec<LibraryRoot>,
    ) -> io::Result<Self> {
        let reader = Reader::spawn(Arc::clone(&index))?;
        Ok(Self {
            index,
            resolved: RootCache::new(lookup),
            roots: RwLock::new(roots),
            reader,
        })
    }

    /// The index the catalog reads, for a background job of the app's that keeps
    /// its own rows there (looked-up pictures, V2-D44). Its methods block: call them
    /// off the async runtime.
    pub fn index(&self) -> Arc<Index> {
        Arc::clone(&self.index)
    }

    /// Replaces the configured library roots.
    pub fn set_roots(&self, roots: Vec<LibraryRoot>) {
        *self
            .roots
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = roots;
    }

    fn configured_roots(&self) -> RwLockReadGuard<'_, Vec<LibraryRoot>> {
        self.roots
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn root_of(&self, volume: &VolumeId, path_in_volume: &str) -> Option<LibraryRoot> {
        self.configured_roots()
            .iter()
            .find(|root| root.volume == *volume && root.path_in_volume == path_in_volume)
            .cloned()
    }

    /// The first page of the folder browser: the configured roots, in order, each
    /// with what it holds. The counts run on the reader thread (V2-D23).
    async fn root_entries(&self, page: Page) -> Result<Paged<FolderEntry>, SourceError> {
        let offset = usize::try_from(page.offset).unwrap_or(usize::MAX);
        let limit = usize::try_from(page.limit).unwrap_or(usize::MAX);
        // The roots' lock is let go before the await.
        let (total, shown) = {
            let roots = self.configured_roots();
            let total = u32::try_from(roots.len()).unwrap_or(u32::MAX);
            let shown: Vec<LibraryRoot> = roots.iter().skip(offset).take(limit).cloned().collect();
            (total, shown)
        };
        let listed = shown.clone();
        let stats = self
            .reader
            .run(move |index| {
                listed
                    .iter()
                    .map(|root| index.folder_stats(root, ""))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await?;
        let items = shown
            .iter()
            .zip(stats)
            .map(|(root, stats)| folder_entry(folder::encode(root, ""), root_name(root), stats))
            .collect();
        Ok(Paged { items, total })
    }

    /// One page of a folder: `None` lists the roots, an id lists that folder.
    async fn folder_page(
        &self,
        id: Option<&str>,
        page: Page,
    ) -> Result<Paged<FolderEntry>, SourceError> {
        let Some(id) = id else {
            return self.root_entries(page).await;
        };
        let target = folder::decode(id)
            .ok_or_else(|| SourceError::NotFound("not a local folder".to_owned()))?;
        let root = self
            .root_of(&target.volume, &target.path_in_volume)
            .ok_or_else(|| {
                SourceError::NotFound("that folder is no longer a library root".to_owned())
            })?;
        let listed = root.clone();
        let relative = target.folder;
        let listing = self
            .reader
            .run(move |index| index.folder_page(&root, &relative, page))
            .await?;
        let items = listing
            .items
            .into_iter()
            .map(|item| match item {
                FolderItem::Folder { name, path, stats } => {
                    folder_entry(folder::encode(&listed, &path), name, stats)
                }
                FolderItem::Track(track) => FolderEntry::Track(track),
            })
            .collect();
        Ok(Paged {
            items,
            total: listing.total,
        })
    }

    /// The locations whose files carry the image `art`, primary copies first
    /// (see [`Index::art_sources`]). The read runs on the reader thread (V2-D23).
    /// Their files are opened with [`LocalCatalog::art_file`] and read off the
    /// async runtime.
    pub async fn art_sources(
        &self,
        art: &ArtRef,
        limit: u32,
    ) -> Result<Vec<LocalLocation>, SourceError> {
        let art = art.clone();
        self.reader
            .run(move |index| index.art_sources(&art, limit))
            .await
    }

    /// One track with its copies, primary first and then the available ones (see
    /// [`Index::track`]). `None` for a track the index does not know, and for a ref
    /// of another source. The read runs on the reader thread (V2-D23), so an async
    /// caller never waits on `local.db` itself.
    pub async fn track_copies(&self, track: &TrackRef) -> Result<Option<LocalTrack>, SourceError> {
        let track = track.clone();
        self.reader.run(move |index| index.track(&track)).await
    }
}

/// A folder of the browser with what it holds. An empty folder (no keyed file
/// yet) says nothing beyond its name.
fn folder_entry(id: String, name: String, stats: FolderStats) -> FolderEntry {
    FolderEntry::Folder {
        id,
        name,
        tracks: Some(stats.tracks),
        duration_secs: (stats.tracks > 0).then_some(stats.duration_secs),
        art: stats.art,
        covers: stats.covers,
        album: stats.album,
    }
}

/// A root's name in the folder browser: its label when it had one, else its
/// last path segment, else its volume identity.
fn root_name(root: &LibraryRoot) -> String {
    root.label
        .clone()
        .filter(|label| !label.trim().is_empty())
        .or_else(|| {
            root.path_in_volume
                .rsplit('/')
                .find(|part| !part.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| root.volume.to_string())
}

impl Playback for LocalCatalog {
    fn resolve(&self, track: &TrackRef, _quality: Quality) -> Result<Resolved, SourceError> {
        self.resolve_track(track)
    }
}

impl Metadata for LocalCatalog {
    fn track_summaries<'life0, 'life1, 'async_trait>(
        &'life0 self,
        tracks: &'life1 [TrackRef],
    ) -> BoxFuture<'async_trait, Vec<Option<TrackSummary>>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let tracks = tracks.to_vec();
        Box::pin(async move {
            self.reader
                .run(move |index| index.track_summaries(&tracks))
                .await
        })
    }
}

impl Library for LocalCatalog {
    fn albums<'life0, 'life1, 'async_trait>(
        &'life0 self,
        query: &'life1 AlbumQuery,
    ) -> BoxFuture<'async_trait, Paged<AlbumSummary>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let query = query.clone();
        Box::pin(async move { self.reader.run(move |index| index.album_page(&query)).await })
    }

    fn artists<'life0, 'life1, 'async_trait>(
        &'life0 self,
        query: &'life1 ArtistQuery,
    ) -> BoxFuture<'async_trait, Paged<ArtistSummary>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let query = query.clone();
        Box::pin(async move {
            self.reader
                .run(move |index| index.artist_page(&query))
                .await
        })
    }

    fn tracks<'life0, 'life1, 'async_trait>(
        &'life0 self,
        query: &'life1 TrackQuery,
    ) -> BoxFuture<'async_trait, Paged<TrackSummary>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let query = query.clone();
        Box::pin(async move { self.reader.run(move |index| index.track_page(&query)).await })
    }

    fn album<'life0, 'life1, 'async_trait>(
        &'life0 self,
        album: &'life1 AlbumRef,
    ) -> BoxFuture<'async_trait, AlbumDetail>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let album = album.clone();
        Box::pin(async move {
            let text = album.to_string();
            self.reader
                .run(move |index| index.album_detail(&album))
                .await?
                .ok_or_else(|| SourceError::NotFound(format!("no local album {text}")))
        })
    }

    fn artist<'life0, 'life1, 'async_trait>(
        &'life0 self,
        artist: &'life1 ArtistRef,
    ) -> BoxFuture<'async_trait, ArtistDetail>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let artist = artist.clone();
        Box::pin(async move {
            let text = artist.to_string();
            self.reader
                .run(move |index| index.artist_detail(&artist))
                .await?
                .ok_or_else(|| SourceError::NotFound(format!("no local artist {text}")))
        })
    }

    fn genres<'life0, 'life1, 'async_trait>(
        &'life0 self,
        within: &'life1 [String],
    ) -> BoxFuture<'async_trait, Vec<GenreHit>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let within = within.to_vec();
        Box::pin(async move { self.reader.run(move |index| index.genres(&within)).await })
    }

    fn folder<'life0, 'life1, 'async_trait>(
        &'life0 self,
        id: Option<&'life1 str>,
        page: Page,
    ) -> BoxFuture<'async_trait, Paged<FolderEntry>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let id = id.map(str::to_owned);
        Box::pin(async move { self.folder_page(id.as_deref(), page).await })
    }
}

impl Search for LocalCatalog {
    fn search<'life0, 'life1, 'async_trait>(
        &'life0 self,
        query: &'life1 str,
        limit: u32,
    ) -> BoxFuture<'async_trait, SearchHits>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let query = query.to_owned();
        Box::pin(async move {
            self.reader
                .run(move |index| index.search_hits(&query, limit))
                .await
        })
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use oxitide_core::{AlbumSort, SortDirection};

    use super::*;
    use crate::audio_key::AudioKey;
    use crate::index::{ArtOrigin, KeyedLocation, LocationArt, LocationKey, NewLocation};
    use crate::tags::{art_ref, FileTags};
    use crate::volume::OsVolumeLookup;

    #[test]
    fn reads_leave_the_thread_that_runs_the_runtime() {
        let dir =
            std::env::temp_dir().join(format!("oxitide-catalog-thread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
        let root = LibraryRoot {
            volume: VolumeId::from_stored("linux-uuid:00000000-0000-0000-0000-000000000001"),
            path_in_volume: "Music".to_owned(),
            label: None,
        };
        let location = LocationKey {
            root: root.clone(),
            relative_path: "a.flac".to_owned(),
        };
        index
            .add_location(NewLocation {
                location: location.clone(),
                size: 1,
                mtime: 1,
                tags: FileTags {
                    title: Some("A".to_owned()),
                    ..FileTags::default()
                },
                art: None,
            })
            .unwrap();
        index
            .attach_audio_key(KeyedLocation {
                location,
                key: AudioKey::Packets(7),
                tags: FileTags::default(),
            })
            .unwrap();
        let catalog = LocalCatalog::new(index, Arc::new(OsVolumeLookup), vec![root]).unwrap();
        let track = AudioKey::Packets(7).track_ref();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // `block_on` runs the future on this thread, the runtime's thread.
        let runtime_thread = thread::current().id();
        runtime.block_on(async {
            let summaries = catalog.track_summaries(std::slice::from_ref(&track)).await;
            assert_eq!(summaries.unwrap()[0].as_ref().unwrap().title, "A");
            let albums = catalog
                .albums(&AlbumQuery {
                    sort: AlbumSort::Title,
                    direction: SortDirection::Ascending,
                    genres: Vec::new(),
                    page: Page {
                        offset: 0,
                        limit: 10,
                    },
                })
                .await
                .unwrap();
            assert_eq!(albums.total, 0, "the track has no album tag");
            catalog.search("a", 5).await.unwrap();
            let roots = catalog
                .folder(
                    None,
                    Page {
                        offset: 0,
                        limit: 5,
                    },
                )
                .await
                .unwrap();
            assert_eq!(roots.total, 1);
        });

        let observed = catalog.reader.observed();
        assert_eq!(
            observed.len(),
            4,
            "summaries, albums, search, and the root listing's counts: four jobs"
        );
        for thread in &observed {
            assert_eq!(
                *thread,
                catalog.reader.thread_id(),
                "a read left the reader thread"
            );
            assert_ne!(
                *thread, runtime_thread,
                "a read ran on the runtime's thread"
            );
        }
        drop(catalog);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn art_reads_leave_the_runtime_thread_too() {
        let dir = std::env::temp_dir().join(format!("oxitide-catalog-art-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let index = Arc::new(Index::open(dir.join("local.db")).unwrap().index);
        let root = LibraryRoot {
            volume: VolumeId::from_stored("linux-uuid:00000000-0000-0000-0000-00000000000a"),
            path_in_volume: "Music".to_owned(),
            label: None,
        };
        let cover = art_ref(b"cover");
        index
            .add_location(NewLocation {
                location: LocationKey {
                    root: root.clone(),
                    relative_path: "a.flac".to_owned(),
                },
                size: 1,
                mtime: 1,
                tags: FileTags::default(),
                art: Some(LocationArt {
                    art: cover.clone(),
                    origin: ArtOrigin::Folder,
                    size: 5,
                }),
            })
            .unwrap();
        let catalog = LocalCatalog::new(index, Arc::new(OsVolumeLookup), vec![root]).unwrap();

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let runtime_thread = thread::current().id();
        let found = runtime.block_on(catalog.art_sources(&cover, 4)).unwrap();
        assert_eq!(found.len(), 1);
        let observed = catalog.reader.observed();
        assert_eq!(
            observed,
            vec![catalog.reader.thread_id()],
            "the artwork read ran on the reader thread"
        );
        assert_ne!(observed[0], runtime_thread);
        drop(catalog);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
