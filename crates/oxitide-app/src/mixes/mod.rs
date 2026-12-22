//! Local mixes (V2-D15, M6 T44): the shelves of tracks the library and the history make,
//! rule by rule, with no network and nothing sent anywhere.
//!
//! `rules` holds the pure functions. This module holds what makes them a feature: the
//! cached inputs and answers, the recompute after a scan or a finished play, and the two
//! reads the commands make.
//!
//! # Threads
//!
//! One plain thread (`oxitide-mixes`) reads the index and runs the rules. The index is
//! read on **its own read-only connection** (`oxitide_local::mixes::read`), so the library
//! views are never held up, at normal priority, never on a runtime worker and never on the
//! scan thread. The thread holds the index only while a pass runs; the cache holds rows,
//! never an `Arc<Index>`, so removing Local can delete `local.db` (`MixService::pause`
//! waits for a pass in flight).
//!
//! # Recompute
//!
//! [`MixService::note_index`] (a scan that changed something, a tag job, a restore, a folder
//! removed, missing tracks forgotten) and [`MixService::note_plays`] (a finished play of
//! any source, the history cleared) are debounced by the tag-health service's own
//! [`Debounce`](crate::sources::tag_health::Debounce): one pass runs once the notes have
//! been quiet, and at the latest after [`LONGEST_WAIT`](crate::sources::tag_health::LONGEST_WAIT).
//! A play note re-reads only the history and re-runs the rules over the rows already
//! read; an index note re-reads the index too. The first read computes on demand.
//!
//! The day changes with no scan or play, so every read compares the cache's day with
//! today's and re-runs the rules over the cached rows when they differ (cheap, in memory).
//! The day starts at `[local] mixes_day_start_hour` on the local clock (`rules::day_of`;
//! the offset comes from the OS, `clock.rs`).
//!
//! # Sound mixes
//!
//! The feature-based mixes (`features.rs`, `flow.rs`, `sound.rs`) read every
//! current-version analysis with the rows (`features::read`, its own read-only
//! connection, one row parsed at a time). A pass re-reads them with the index; besides,
//! [`sound_shelves`] compares the analysed count (`analysis::counts`) with the count the
//! shelves were made with and asks a pass that re-reads only the analyses once it moved
//! `sound::ANALYSED_STEP` or crossed `sound::SOUND_MIN_ANALYSED`. Nothing hooks into the
//! analysis job or listens to its event: the UI re-reads on `local_analysis_changed`.
//!
//! Nothing here logs a tag value, a path, a mix id or a title part.

mod clock;
pub mod features;
pub mod flow;
pub mod rules;
pub mod sound;

mod service;

pub use clock::local_utc_offset;
pub use service::{Analyses, MixHost, MixService, Timing};

use oxitide_core::{
    ArtRef, ArtistLink, ArtistRef, Page, Paged, SourceState, TrackRef, TrackSummary,
};
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use serde::{Deserialize, Serialize};

use crate::state::AppState;
use rules::{MixKind, Shelf};
use service::MixAnswer;

/// The event sent after each recompute that changed the shelves: no payload to read, the
/// UI asks `local_mixes` again. (One of T45's Home refreshes; the phone does not get it.)
pub const LOCAL_MIXES_CHANGED_EVENT: &str = "local_mixes_changed";

/// The longest mix id a read takes, in bytes: a genre key is a tag's text.
pub const MIX_ID_MAX_BYTES: usize = 256;

/// What a mix's title is made of. The UI words the sentence ("More from {artist}",
/// "{genre} mix", "The {decade}s").
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MixPartsDto {
    /// A genre mix: the genre as most of its files spell it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    /// A decade mix: the first year, `1990`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decade: Option<u32>,
    /// An artist mix: the artist, linkable (`{ref, name}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<ArtistLink>,
    /// A *Similar vibe* mix: its seed (`{ref, title, artist}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<MixSeedDto>,
    /// A flow mix: its band, `calm`, `steady` or `lively`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band: Option<&'static str>,
}

/// The seed of a *Similar vibe* mix, as its title names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MixSeedDto {
    #[serde(rename = "ref")]
    pub track: TrackRef,
    /// Empty when the track's row could not be read.
    pub title: String,
    /// The display string (the names joined for one line); empty as `title`.
    pub artist: String,
}

/// One mix, as Home lists it and as its page's header reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MixShelfDto {
    /// `recent`, `on_repeat`, `rediscover`, `never_played`, `genre:<normalised genre>`,
    /// `decade:<first year>`, `artist:<artist id>`, `similar:<track id>`,
    /// `flow:<band>`. Stable for the same mix.
    pub id: String,
    /// `recent`, `on_repeat`, `rediscover`, `never_played`, `genre`, `decade`, `artist`,
    /// `similar`, `flow`.
    pub kind: &'static str,
    pub parts: MixPartsDto,
    /// How many tracks the mix plays (at most 100); also the `total` of its page.
    pub track_count: u32,
    /// Up to four distinct covers, in track order. Local art refs.
    pub covers: Vec<ArtRef>,
    /// The artists most of its tracks are by, at most three.
    pub artists: Vec<String>,
    /// An artist mix: the picture looked up for the artist (V2-D44), when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<ArtRef>,
}

/// One page of a mix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MixPageDto {
    pub mix: MixShelfDto,
    /// The page's tracks as the Local lists return them (`TrackSummary`): the same rows
    /// `library_tracks` gives, so playing, availability and content blocking work as there.
    pub items: Paged<TrackSummary>,
    /// Why the mix has no tracks, when it is a *Similar vibe* mix that cannot be made:
    /// `seed_not_analysed`, `too_few` or `analysis_off`. `None` (null) otherwise, also for
    /// an artist mix with too few tracks.
    pub reason: Option<&'static str>,
}

/// The sound shelves on Home (`local_sound_mixes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SoundMixesDto {
    /// *Similar vibe* shelves (best seed first), then the flow mixes (`calm`, `steady`,
    /// `lively`). Empty until `needed` tracks are analysed.
    pub shelves: Vec<MixShelfDto>,
    /// How many tracks have an analysis of this version.
    pub analysed: u64,
    /// How many the shelves need (`sound::SOUND_MIN_ANALYSED`).
    pub needed: u64,
}

/// The order `local_mix` pages a mix in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MixOrder {
    /// The mix's own order (today's).
    #[default]
    Mix,
    /// The whole mix flow-ordered (`flow.rs`), then paged. A *Similar vibe* or flow mix
    /// is already in flow order.
    Flow,
}

fn local_ref<T>(
    make: impl FnOnce(&str, &str) -> Result<T, oxitide_core::RefError>,
    id: &str,
) -> Option<T> {
    make(LOCAL_SOURCE_KEY, id).ok()
}

/// A shelf's DTO. `seed` is the row of a *Similar vibe* mix's seed, when it was read.
fn dto_of(shelf: &Shelf, seed: Option<&TrackSummary>) -> MixShelfDto {
    MixShelfDto {
        id: shelf.id.clone(),
        kind: shelf.kind.as_str(),
        parts: MixPartsDto {
            genre: shelf.parts.genre.clone(),
            decade: shelf.parts.decade,
            artist: shelf.parts.artist.as_ref().and_then(|(id, name)| {
                local_ref(ArtistRef::new, id).map(|artist| ArtistLink {
                    artist,
                    name: name.clone(),
                })
            }),
            track: shelf.parts.track.as_ref().and_then(|id| {
                local_ref(TrackRef::new, id).map(|track| MixSeedDto {
                    title: seed.map(|row| row.title.clone()).unwrap_or_default(),
                    artist: seed.map(|row| row.artist.clone()).unwrap_or_default(),
                    track,
                })
            }),
            band: shelf.parts.band.map(rules::Band::as_str),
        },
        track_count: u32::try_from(shelf.tracks.len()).unwrap_or(u32::MAX),
        covers: shelf
            .covers
            .iter()
            .filter_map(|id| local_ref(ArtRef::new, id))
            .collect(),
        artists: shelf.artists.clone(),
        picture: None,
    }
}

/// Now, in Unix seconds.
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .unwrap_or(0)
}

/// Why a mix read failed. The messages name no tag value.
pub fn unknown_mix() -> String {
    "that mix is not in the library any more".to_owned()
}

/// The service when Local is on and open; `None` with Local off, not set up, still opening
/// or released.
fn usable(state: &AppState) -> Option<std::sync::Arc<crate::sources::local::LocalSource>> {
    let source = state.sources.local()?;
    let ready = state
        .sources
        .info(LOCAL_SOURCE_KEY)
        .is_some_and(|info| matches!(info.state, SourceState::Ready | SourceState::Unavailable));
    (ready && source.mixes().is_some()).then_some(source)
}

/// `local_mixes`: the shelves the library and history earn today, in Home's order, then the
/// artist mixes. Empty with Local off or not set up. Never blocks a runtime worker.
pub async fn shelves(state: &AppState) -> Result<Vec<MixShelfDto>, String> {
    let Some(source) = usable(state) else {
        return Ok(Vec::new());
    };
    on_plain_thread(move || {
        let Some(snapshot) = source
            .mixes()
            .and_then(|service| service.current(service::FIRST_PASS_WAIT))
        else {
            return Vec::new();
        };
        let mut found: Vec<MixShelfDto> = snapshot
            .shelves()
            .iter()
            .map(|shelf| dto_of(shelf, None))
            .collect();
        let pictures = artist_pictures(&source, snapshot.artist_shelves());
        found.extend(snapshot.artist_shelves().iter().map(|shelf| {
            let artist = shelf.parts.artist.as_ref().map(|(id, _)| id);
            MixShelfDto {
                picture: pictures
                    .iter()
                    .find(|(id, _)| Some(id) == artist)
                    .map(|(_, art)| art.clone()),
                ..dto_of(shelf, None)
            }
        }));
        found
    })
    .await
}

/// The pictures looked up for the artists of `shelves`, by artist id. Read when asked, not
/// with the pass: a lookup that ends changes no shelf. A failed read leaves them out.
fn artist_pictures(
    source: &crate::sources::local::LocalSource,
    shelves: &[Shelf],
) -> Vec<(String, ArtRef)> {
    let ids: Vec<String> = shelves
        .iter()
        .filter_map(|shelf| shelf.parts.artist.as_ref().map(|(id, _)| id.clone()))
        .collect();
    if ids.is_empty() {
        return Vec::new();
    }
    source
        .host()
        .and_then(|host| host.index())
        .and_then(|index| oxitide_local::mixes::artist_pictures(&index, &ids).ok())
        .unwrap_or_default()
}

/// `local_sound_mixes`: the sound shelves Home lists, and the analysed count for its "N of
/// M" line. Recomputes when the analysed count moved enough (see the module doc). Empty
/// (`analysed` 0) with Local off or not set up. Never blocks a runtime worker.
pub async fn sound_shelves(state: &AppState) -> Result<SoundMixesDto, String> {
    let needed = sound::SOUND_MIN_ANALYSED as u64;
    let empty = SoundMixesDto {
        shelves: Vec::new(),
        analysed: 0,
        needed,
    };
    let Some(source) = usable(state) else {
        return Ok(empty);
    };
    let reading = std::sync::Arc::clone(&source);
    let answer = on_plain_thread(move || {
        reading
            .mixes()
            .and_then(|service| service.sound(service::FIRST_PASS_WAIT))
    })
    .await?;
    let Some((snapshot, analysed)) = answer else {
        return Ok(empty);
    };
    let seeds = seed_rows(&source, snapshot.sound_shelves()).await;
    Ok(SoundMixesDto {
        shelves: snapshot
            .sound_shelves()
            .iter()
            .map(|shelf| dto_of(shelf, seed_of(shelf, &seeds)))
            .collect(),
        analysed,
        needed,
    })
}

/// The rows of the *Similar vibe* seeds among `shelves`. A read that fails leaves the
/// titles empty rather than the shelves out.
async fn seed_rows(
    source: &crate::sources::local::LocalSource,
    shelves: &[Shelf],
) -> Vec<TrackSummary> {
    let refs: Vec<TrackRef> = shelves
        .iter()
        .filter_map(|shelf| shelf.parts.track.as_deref())
        .filter_map(|id| local_ref(TrackRef::new, id))
        .collect();
    if refs.is_empty() {
        return Vec::new();
    }
    oxitide_core::Metadata::track_summaries(source, &refs)
        .await
        .map(|rows| rows.into_iter().flatten().collect())
        .unwrap_or_default()
}

fn seed_of<'a>(shelf: &Shelf, rows: &'a [TrackSummary]) -> Option<&'a TrackSummary> {
    let seed = shelf.parts.track.as_deref()?;
    rows.iter().find(|row| row.track.id() == seed)
}

/// `local_mix` / `local_artist_mix` / `local_similar_mix`: one mix and a page of its
/// tracks, in the asked order.
pub async fn page(
    state: &AppState,
    id: String,
    page: Page,
    order: MixOrder,
) -> Result<MixPageDto, String> {
    if id.len() > MIX_ID_MAX_BYTES {
        return Err(format!("mix id must be at most {MIX_ID_MAX_BYTES} bytes"));
    }
    let Some(source) = usable(state) else {
        return Err(unknown_mix());
    };
    let reading = std::sync::Arc::clone(&source);
    let asked = id.clone();
    let found = on_plain_thread(move || {
        reading
            .mixes()
            .and_then(|service| service.mix(&asked, service::FIRST_PASS_WAIT))
            .map(|(answer, snapshot)| {
                let tracks = match (order, answer.shelf.kind) {
                    (MixOrder::Flow, kind) if kind != MixKind::Similar && kind != MixKind::Flow => {
                        sound::flow_order_ids(&answer.shelf.tracks, snapshot.sound())
                    }
                    _ => answer.shelf.tracks.clone(),
                };
                (answer, tracks)
            })
    })
    .await?;
    let Some((MixAnswer { shelf: mix, reason }, tracks)) = found else {
        // An artist with too few tracks (or none) has an empty mix, not an error: an
        // artist page may ask before it knows. Any other id is simply not a mix.
        return empty_artist_page(&id).ok_or_else(unknown_mix);
    };

    let total = tracks.len();
    let start = usize::try_from(page.offset)
        .unwrap_or(usize::MAX)
        .min(total);
    let end = start
        .saturating_add(usize::try_from(page.limit).unwrap_or(usize::MAX))
        .min(total);
    let refs: Vec<TrackRef> = tracks[start..end]
        .iter()
        .filter_map(|id| local_ref(TrackRef::new, id))
        .collect();
    // The rows come from the Local source the way a Local list's do, so the explicit flags
    // are noted for content blocking and an unreachable file reads `available: false`.
    let rows = oxitide_core::Metadata::track_summaries(&*source, &refs)
        .await
        .map_err(|error| error.to_string())?;
    let items: Vec<TrackSummary> = rows.into_iter().flatten().collect();
    let seeds = if mix.kind == MixKind::Similar {
        seed_rows(&source, std::slice::from_ref(&mix)).await
    } else {
        Vec::new()
    };
    Ok(MixPageDto {
        mix: dto_of(&mix, seed_of(&mix, &seeds)),
        items: Paged {
            items,
            total: u32::try_from(total).unwrap_or(u32::MAX),
        },
        reason: reason.map(sound::EmptyReason::as_str),
    })
}

/// The page of an artist mix that has no tracks: its header with a count of 0.
fn empty_artist_page(id: &str) -> Option<MixPageDto> {
    let artist = local_ref(ArtistRef::new, id.strip_prefix("artist:")?)?;
    Some(MixPageDto {
        mix: MixShelfDto {
            id: id.to_owned(),
            kind: MixKind::Artist.as_str(),
            parts: MixPartsDto {
                artist: Some(ArtistLink {
                    artist,
                    name: String::new(),
                }),
                ..MixPartsDto::default()
            },
            track_count: 0,
            covers: Vec::new(),
            artists: Vec::new(),
            picture: None,
        },
        items: Paged {
            items: Vec::new(),
            total: 0,
        },
        reason: None,
    })
}

/// Runs blocking work on a plain thread and waits for it.
async fn on_plain_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    crate::library::admin::on_plain_thread(work).await
}

/// The id of the artist mix of `artist` (a Local artist ref).
pub fn artist_mix_id(artist: &ArtistRef) -> Result<String, String> {
    if !artist.is_source(LOCAL_SOURCE_KEY) {
        return Err("only a local artist has a mix".to_owned());
    }
    Ok(format!("artist:{}", artist.id()))
}

/// The id of the *Similar vibe* mix of `track` (a Local track ref).
pub fn similar_mix_id(track: &TrackRef) -> Result<String, String> {
    sound::similar_id_of(track)
}

/// `local_mixes_day_start`: saves the hour the mixes' day starts at and re-makes the
/// shelves for the day as it now falls. A config writer: the caller holds the config's
/// order (a sync command).
pub fn set_day_start(state: &AppState, hour: u32) -> Result<(), String> {
    set_day_start_with(state, hour, crate::config::Config::save)
}

/// [`set_day_start`] with its own save (tests never write the real config).
fn set_day_start_with(
    state: &AppState,
    hour: u32,
    save: impl FnOnce(&crate::config::Config) -> Result<(), String>,
) -> Result<(), String> {
    if hour > 23 {
        return Err("the hour must be 0 to 23".to_owned());
    }
    let mut config = state.config();
    config.local.mixes_day_start_hour = hour;
    save(&config)?;
    state.set_config(config);
    if let Some(service) = state
        .sources
        .local()
        .as_deref()
        .and_then(|local| local.mixes())
    {
        service.note_day();
    }
    Ok(())
}

#[cfg(test)]
mod tests;
