//! Pictures looked up for the Local library (V2-D44): artist pictures from TIDAL and
//! covers from MusicBrainz / the Cover Art Archive for albums whose files have none.
//!
//! Both are off by default (`[local] fetch_artist_pictures`, `fetch_missing_covers`):
//! TIDAL gets the library's artist names (their albums are compared here), MusicBrainz
//! the titles and artists of the albums without a cover.
//!
//! The job runs in the background, never as part of a scan: woken when the library
//! opens or a scan ends, when a setting changes and when TIDAL signs in, and every few
//! hours otherwise. A pass asks one item at a time and records each answer in
//! `local.db` (`fetched_art`), so it resumes where it stopped; a miss is asked again
//! after [`RETRY_MISS_SECS`]. A service that fails (offline, rate limited) ends the
//! pass and the job tries again later; a failure is never recorded as a miss.
//!
//! Turning a setting off forgets what that service found, and the downloaded covers no
//! row names any more are deleted.

mod musicbrainz;
pub mod store;
mod tidal;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use oxitide_core::ArtRef;
use oxitide_local::index::{ArtService, FetchedArt, FetchedKind, Index, WantedAlbum, WantedArtist};
use tokio::sync::Notify;

pub use musicbrainz::MusicBrainzCovers;
pub use store::ImageStore;
pub use tidal::TidalPictures;

/// A miss is asked again after 30 days: the service may have the picture by then.
pub const RETRY_MISS_SECS: i64 = 30 * 24 * 60 * 60;
/// How many wanted items one index read lists.
const BATCH: u32 = 50;
/// Wake-ups closer together than this are one pass (a scan's end and a setting).
const SETTLE: Duration = Duration::from_secs(4);
/// After a service failed, the job waits this long unless something wakes it.
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(15 * 60);
/// With nothing to wake it, the job looks again this often (misses come due).
const IDLE_RECHECK: Duration = Duration::from_secs(6 * 60 * 60);

/// Which lookups are on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FetchSettings {
    pub artist_pictures: bool,
    pub missing_covers: bool,
}

impl FetchSettings {
    fn wants(self, service: ArtService) -> bool {
        match service {
            ArtService::Tidal => self.artist_pictures,
            ArtService::MusicBrainz => self.missing_covers,
        }
    }
}

/// A lookup's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found<T> {
    Match { value: T, matched_by: &'static str },
    NoMatch,
}

/// The service could not answer now (offline, an error status, rate limited): the
/// pass stops and nothing is recorded for the item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable(pub String);

/// Finds an artist's picture.
#[async_trait]
pub trait PictureLookup: Send + Sync {
    async fn artist_picture(&self, artist: &WantedArtist) -> Result<Found<ArtRef>, Unavailable>;
}

/// Finds the picture bytes of an album's cover.
#[async_trait]
pub trait CoverLookup: Send + Sync {
    async fn album_cover(&self, album: &WantedAlbum) -> Result<Found<Vec<u8>>, Unavailable>;
}

/// What the job reads through the app.
pub trait FetchHost: Send + Sync {
    fn settings(&self) -> FetchSettings;
    /// The open index, for one call: it is not held across a lookup, so removing
    /// Local can delete `local.db` while a pass waits on the network.
    fn index(&self) -> Option<Arc<Index>>;
    /// The artist-picture lookup, when TIDAL is signed in.
    fn pictures(&self) -> Option<Arc<dyn PictureLookup>>;
    /// Pictures were found or forgotten: the library views show them when they
    /// next load.
    fn changed(&self);
}

/// What a pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PassReport {
    pub pictures: u32,
    pub covers: u32,
    pub misses: u32,
    pub forgotten: usize,
    pub swept: usize,
    /// Why a service stopped the pass early, if one did.
    pub unavailable: Option<String>,
}

impl PassReport {
    fn changed(&self) -> bool {
        self.pictures + self.covers > 0 || self.forgotten > 0
    }
}

/// The HTTP client for MusicBrainz and the Cover Art Archive: the app's certificate
/// trust, a deadline per request, and redirects followed (the archive answers a cover
/// with a redirect to where it is stored).
pub fn http_client() -> reqwest::Client {
    oxitide_tidal::build_client(|builder| {
        builder
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .pool_idle_timeout(Duration::from_secs(30))
    })
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Runs `work` against the open index on the blocking pool. `None` when the library is
/// not open (or the work panicked); an index error is logged and is `None` too.
async fn with_index<T, F>(host: &Arc<dyn FetchHost>, work: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(&Index) -> Result<T, oxitide_local::index::Error> + Send + 'static,
{
    let host = Arc::clone(host);
    let outcome = tokio::task::spawn_blocking(move || {
        let index = host.index()?;
        match work(&index) {
            Ok(value) => Some(value),
            Err(error) => {
                tracing::warn!("looked-up pictures: the local index failed: {error}");
                None
            }
        }
    })
    .await;
    outcome.ok().flatten()
}

/// One pass: forget what a service turned off found, delete downloads no row names,
/// then look up every wanted artist and album, one at a time, for the services that
/// are on. `now` gives Unix seconds.
pub async fn run_pass(
    host: &Arc<dyn FetchHost>,
    covers: &dyn CoverLookup,
    store: &ImageStore,
    now: fn() -> i64,
) -> PassReport {
    let mut report = PassReport::default();
    let settings = host.settings();
    for service in [ArtService::Tidal, ArtService::MusicBrainz] {
        if !settings.wants(service) {
            report.forgotten += with_index(host, move |index| index.forget_fetched_art(service))
                .await
                .unwrap_or(0);
        }
    }
    if let Some(keep) = with_index(host, |index| index.fetched_images()).await {
        let store = store.clone();
        report.swept = tokio::task::spawn_blocking(move || store.sweep(&keep))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(0);
    }

    if settings.artist_pictures {
        if let Some(pictures) = host.pictures() {
            artist_pictures(host, pictures.as_ref(), now, &mut report).await;
        }
    }
    if report.unavailable.is_none() && host.settings().missing_covers {
        album_covers(host, covers, store, now, &mut report).await;
    }
    report
}

async fn artist_pictures(
    host: &Arc<dyn FetchHost>,
    pictures: &dyn PictureLookup,
    now: fn() -> i64,
    report: &mut PassReport,
) {
    loop {
        let retry_before = now() - RETRY_MISS_SECS;
        let Some(batch) = with_index(host, move |index| {
            index.wanted_artists(ArtService::Tidal, retry_before, BATCH)
        })
        .await
        else {
            return;
        };
        if batch.is_empty() {
            return;
        }
        for artist in batch {
            if !host.settings().artist_pictures {
                return;
            }
            let found = match pictures.artist_picture(&artist).await {
                Ok(found) => found,
                Err(Unavailable(reason)) => {
                    report.unavailable = Some(reason);
                    return;
                }
            };
            let (art, matched_by) = match found {
                Found::Match { value, matched_by } => {
                    report.pictures += 1;
                    (Some(value), Some(matched_by.to_owned()))
                }
                Found::NoMatch => {
                    report.misses += 1;
                    (None, None)
                }
            };
            let row = FetchedArt {
                kind: FetchedKind::Artist,
                subject: artist.id,
                service: ArtService::Tidal,
                art,
                matched_by,
                checked_at: now(),
            };
            if with_index(host, move |index| index.record_fetched_art(row))
                .await
                .is_none()
            {
                return;
            }
        }
    }
}

async fn album_covers(
    host: &Arc<dyn FetchHost>,
    covers: &dyn CoverLookup,
    store: &ImageStore,
    now: fn() -> i64,
    report: &mut PassReport,
) {
    loop {
        let retry_before = now() - RETRY_MISS_SECS;
        let Some(batch) = with_index(host, move |index| {
            index.wanted_albums(ArtService::MusicBrainz, retry_before, BATCH)
        })
        .await
        else {
            return;
        };
        if batch.is_empty() {
            return;
        }
        for album in batch {
            if !host.settings().missing_covers {
                return;
            }
            let found = match covers.album_cover(&album).await {
                Ok(found) => found,
                Err(Unavailable(reason)) => {
                    report.unavailable = Some(reason);
                    return;
                }
            };
            let (art, matched_by) = match found {
                Found::Match { value, matched_by } => {
                    let saving = store.clone();
                    let saved = tokio::task::spawn_blocking(move || saving.save(&value)).await;
                    match saved {
                        Ok(Ok(art)) => {
                            report.covers += 1;
                            (Some(art), Some(matched_by.to_owned()))
                        }
                        Ok(Err(error)) => {
                            report.unavailable =
                                Some(format!("a cover could not be saved: {error}"));
                            return;
                        }
                        Err(_) => return,
                    }
                }
                Found::NoMatch => {
                    report.misses += 1;
                    (None, None)
                }
            };
            let row = FetchedArt {
                kind: FetchedKind::Album,
                subject: album.id,
                service: ArtService::MusicBrainz,
                art,
                matched_by,
                checked_at: now(),
            };
            if with_index(host, move |index| index.record_fetched_art(row))
                .await
                .is_none()
            {
                return;
            }
        }
    }
}

/// The background job: one task on the async runtime, woken by [`ArtFetcher::wake`].
pub struct ArtFetcher {
    wake: Arc<Notify>,
    stopped: Arc<AtomicBool>,
}

impl ArtFetcher {
    /// Starts the job. It waits for the first wake (the library opening) before its
    /// first pass.
    pub fn start(
        host: Arc<dyn FetchHost>,
        covers: Arc<dyn CoverLookup>,
        store: ImageStore,
    ) -> Self {
        let wake = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));
        let (signal, stop) = (Arc::clone(&wake), Arc::clone(&stopped));
        tauri::async_runtime::spawn(async move {
            let mut pause = IDLE_RECHECK;
            loop {
                tokio::select! {
                    () = signal.notified() => {}
                    () = tokio::time::sleep(pause) => {}
                }
                tokio::time::sleep(SETTLE).await;
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let report = run_pass(&host, covers.as_ref(), &store, unix_now).await;
                if report != PassReport::default() {
                    tracing::info!(
                        pictures = report.pictures,
                        covers = report.covers,
                        misses = report.misses,
                        forgotten = report.forgotten,
                        swept = report.swept,
                        "looked-up pictures: pass done"
                    );
                }
                if report.changed() {
                    host.changed();
                }
                pause = match &report.unavailable {
                    Some(reason) => {
                        tracing::info!("looked-up pictures: paused: {reason}");
                        RETRY_AFTER_FAILURE
                    }
                    None => IDLE_RECHECK,
                };
            }
        });
        Self { wake, stopped }
    }

    /// Asks for a pass soon. Wakes close together are one pass.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Ends the job after its current lookup.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.wake.notify_one();
    }
}

#[cfg(test)]
mod tests;
