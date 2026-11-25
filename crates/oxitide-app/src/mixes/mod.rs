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
//! removed, missing tracks forgotten) and [`MixService::note_plays`] (a finished play of a
//! local track, the history cleared) are debounced by the tag-health service's own
//! [`Debounce`](crate::sources::tag_health::Debounce): one pass runs once the notes have
//! been quiet, and at the latest after [`LONGEST_WAIT`](crate::sources::tag_health::LONGEST_WAIT).
//! A play note re-reads only the history and re-runs the rules over the rows already
//! read; an index note re-reads the index too. The first read computes on demand.
//!
//! The day changes with no scan or play, so every read compares the cache's day with
//! today's and re-runs the rules over the cached rows when they differ (cheap, in memory).
//!
//! Nothing here logs a tag value, a path, a mix id or a title part.

pub mod rules;

mod service;

pub use service::{MixHost, MixService, Timing};

use oxitide_core::{
    ArtRef, ArtistLink, ArtistRef, Page, Paged, SourceState, TrackRef, TrackSummary,
};
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use serde::Serialize;

use crate::state::AppState;
use rules::{MixKind, Shelf};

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
}

/// One mix, as Home lists it and as its page's header reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MixShelfDto {
    /// `recent`, `on_repeat`, `rediscover`, `never_played`, `genre:<normalised genre>`,
    /// `decade:<first year>`, `artist:<artist id>`. Stable for the same mix.
    pub id: String,
    /// `recent`, `on_repeat`, `rediscover`, `never_played`, `genre`, `decade`, `artist`.
    pub kind: &'static str,
    pub parts: MixPartsDto,
    /// How many tracks the mix plays (at most 100); also the `total` of its page.
    pub track_count: u32,
    /// Up to four distinct covers, in track order. Local art refs.
    pub covers: Vec<ArtRef>,
}

/// One page of a mix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MixPageDto {
    pub mix: MixShelfDto,
    /// The page's tracks as the Local lists return them (`TrackSummary`): the same rows
    /// `library_tracks` gives, so playing, availability and content blocking work as there.
    pub items: Paged<TrackSummary>,
}

fn local_ref<T>(
    make: impl FnOnce(&str, &str) -> Result<T, oxitide_core::RefError>,
    id: &str,
) -> Option<T> {
    make(LOCAL_SOURCE_KEY, id).ok()
}

fn dto_of(shelf: &Shelf) -> MixShelfDto {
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
        },
        track_count: u32::try_from(shelf.tracks.len()).unwrap_or(u32::MAX),
        covers: shelf
            .covers
            .iter()
            .filter_map(|id| local_ref(ArtRef::new, id))
            .collect(),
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

/// `local_mixes`: the shelves the library and history earn today, in Home's order. Empty
/// with Local off or not set up. Never blocks a runtime worker.
pub async fn shelves(state: &AppState) -> Result<Vec<MixShelfDto>, String> {
    let Some(source) = usable(state) else {
        return Ok(Vec::new());
    };
    let snapshot = on_plain_thread(move || {
        source
            .mixes()
            .and_then(|service| service.current(service::FIRST_PASS_WAIT))
    })
    .await?;
    Ok(snapshot
        .map(|snapshot| snapshot.shelves().iter().map(dto_of).collect())
        .unwrap_or_default())
}

/// `local_mix` / `local_artist_mix`: one mix and a page of its tracks.
pub async fn page(state: &AppState, id: String, page: Page) -> Result<MixPageDto, String> {
    if id.len() > MIX_ID_MAX_BYTES {
        return Err(format!("mix id must be at most {MIX_ID_MAX_BYTES} bytes"));
    }
    let Some(source) = usable(state) else {
        return Err(unknown_mix());
    };
    let reading = std::sync::Arc::clone(&source);
    let asked = id.clone();
    let mix = on_plain_thread(move || {
        reading
            .mixes()
            .and_then(|service| service.mix(&asked, service::FIRST_PASS_WAIT))
    })
    .await?;
    let Some(mix) = mix else {
        // An artist with too few tracks (or none) has an empty mix, not an error: an
        // artist page may ask before it knows. Any other id is simply not a mix.
        return empty_artist_page(&id).ok_or_else(unknown_mix);
    };

    let total = mix.tracks.len();
    let start = usize::try_from(page.offset)
        .unwrap_or(usize::MAX)
        .min(total);
    let end = start
        .saturating_add(usize::try_from(page.limit).unwrap_or(usize::MAX))
        .min(total);
    let refs: Vec<TrackRef> = mix.tracks[start..end]
        .iter()
        .filter_map(|id| local_ref(TrackRef::new, id))
        .collect();
    // The rows come from the Local source the way a Local list's do, so the explicit flags
    // are noted for content blocking and an unreachable file reads `available: false`.
    let rows = oxitide_core::Metadata::track_summaries(&*source, &refs)
        .await
        .map_err(|error| error.to_string())?;
    let items: Vec<TrackSummary> = rows.into_iter().flatten().collect();
    Ok(MixPageDto {
        mix: dto_of(&mix),
        items: Paged {
            items,
            total: u32::try_from(total).unwrap_or(u32::MAX),
        },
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
        },
        items: Paged {
            items: Vec::new(),
            total: 0,
        },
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

#[cfg(test)]
mod tests;
