//! The feature-based local mixes (V2-D15): *Similar vibe* from a seed track and the flow
//! mixes, over the stored analyses. Pure functions over the index rows, the plays and the
//! parsed features, like `rules.rs`.
//!
//! # Similar vibe
//!
//! `similar:<track id>`: the seed, then its nearest analysed tracks by [`distance`]
//! within [`SIMILAR_MAX_DISTANCE`], at most [`SIMILAR_LENGTH`] tracks in all, at most
//! [`SIMILAR_PER_ALBUM`] per album and [`SIMILAR_PER_ARTIST`] per credited artist (the
//! seed counts), flow-ordered from the seed. With fewer than [`SIMILAR_MIN_NEIGHBOURS`]
//! neighbours it is empty, with a reason ([`EmptyReason`]).
//!
//! Home lists up to [`SIMILAR_SHELVES`] of them, seeded from the most played analysed
//! tracks of the last [`SEED_DAYS`] days (completed plays; one seed per artist; the day's
//! shuffle breaks ties). A seed whose mix is empty is passed over for the next one, at
//! most [`SEED_TRIES`] seeds in all.
//!
//! # Flow mixes
//!
//! `flow:<band>`: the analysed library ranked by an intensity score (the mean of the
//! level's and the tempo's z-scores; the level's alone for a track with no tempo; the
//! tempo is `log2` of the BPM, not folded, since a fast track is livelier than a slow
//! one) and cut at its terciles: the quietest third is `calm`, the middle `steady`, the
//! rest `lively`. The cuts are the library's own quantiles, so a quiet library still gets
//! three bands. A band under [`MIN_BAND_TRACKS`] is left out. Each mix is up to
//! [`FLOW_LENGTH`] of its band's tracks, picked by the day's shuffle of `flow:<band>`,
//! flow-ordered from the first pick.
//!
//! None of the sound shelves shows until [`SOUND_MIN_ANALYSED`] tracks of the library
//! are analysed.

use std::collections::HashMap;

use oxitide_local::mixes::MixTrack;

use super::features::{distance, MixFeatures, Scales};
use super::flow;
use super::rules::{
    rank, seed, shelf, shuffled, Band, MixKind, Parts, Play, Shelf, DAY_SECS, MIX_LENGTH,
};
use oxitide_core::TrackRef;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;

/// The most tracks a *Similar vibe* mix holds, the seed included.
pub const SIMILAR_LENGTH: usize = 50;
/// The fewest neighbours (besides the seed) a *Similar vibe* mix needs.
pub const SIMILAR_MIN_NEIGHBOURS: usize = 10;
/// The farthest a neighbour may be from the seed, in [`distance`]'s standardised units
/// (two tracks drawn at random are about 1.4 apart).
pub const SIMILAR_MAX_DISTANCE: f64 = 1.0;
/// At most this many tracks of one album in a *Similar vibe* mix.
pub const SIMILAR_PER_ALBUM: usize = 2;
/// At most this many tracks crediting one artist in a *Similar vibe* mix.
pub const SIMILAR_PER_ARTIST: usize = 4;
/// Home's *Similar vibe* shelves.
pub const SIMILAR_SHELVES: usize = 2;
/// Home's seeds come from the completed plays of this many days.
pub const SEED_DAYS: i64 = 14;
/// The most seeds Home tries for its *Similar vibe* shelves.
pub const SEED_TRIES: usize = 8;
/// The most tracks a flow mix holds.
pub const FLOW_LENGTH: usize = 50;
/// The fewest analysed tracks a flow band needs.
pub const MIN_BAND_TRACKS: usize = 25;
/// The sound shelves need this many analysed tracks in the library.
pub const SOUND_MIN_ANALYSED: usize = 100;
/// `local_sound_mixes` recomputes once the analysed count moved this far from the one
/// the shelves were made with (or crossed [`SOUND_MIN_ANALYSED`]).
pub const ANALYSED_STEP: u64 = 25;

/// Why a mix has no tracks. The UI words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyReason {
    /// The seed is not analysed yet; the analysis is on, so it will be.
    SeedNotAnalysed,
    /// Too few tracks are close enough.
    TooFew,
    /// The seed is not analysed and *Analyse library* is off.
    AnalysisOff,
}

impl EmptyReason {
    pub fn as_str(self) -> &'static str {
        match self {
            EmptyReason::SeedNotAnalysed => "seed_not_analysed",
            EmptyReason::TooFew => "too_few",
            EmptyReason::AnalysisOff => "analysis_off",
        }
    }
}

/// The library's parsed analyses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoundLibrary {
    /// By track id.
    pub features: HashMap<String, MixFeatures>,
    /// Over every parsed analysis.
    pub scales: Scales,
    /// The current-version rows read (parsed or not): what `analysis::counts` compares
    /// against.
    pub rows: u64,
}

impl SoundLibrary {
    pub fn new(rows: u64, features: Vec<(String, MixFeatures)>) -> Self {
        let scales = Scales::of(features.iter().map(|(_, f)| f));
        Self {
            features: features.into_iter().collect(),
            scales,
            rows,
        }
    }

    pub fn of(&self, track: &str) -> Option<&MixFeatures> {
        self.features.get(track)
    }

    /// How many of `tracks` are analysed.
    pub fn analysed_in(&self, tracks: &[MixTrack]) -> usize {
        tracks
            .iter()
            .filter(|track| self.features.contains_key(&track.track))
            .count()
    }
}

/// Whether `local_sound_mixes` should recompute: the analysed count moved
/// [`ANALYSED_STEP`] or more from `last` (the count the shelves were made with), or
/// crossed [`SOUND_MIN_ANALYSED`] either way.
pub fn needs_recompute(last: u64, now: u64) -> bool {
    let needed = SOUND_MIN_ANALYSED as u64;
    now.abs_diff(last) >= ANALYSED_STEP || ((last < needed) != (now < needed))
}

/// The answer for a *Similar vibe* id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Similar {
    /// The seed is not in the library.
    Missing,
    /// The mix's header with no tracks, and why.
    Empty(Shelf, EmptyReason),
    Mix(Shelf),
}

/// The id of the *Similar vibe* mix of a track id.
pub fn similar_id(track: &str) -> String {
    format!("similar:{track}")
}

fn similar_parts(seed: &str) -> Parts {
    Parts {
        track: Some(seed.to_owned()),
        ..Parts::default()
    }
}

/// *Similar vibe* of `seed` (a track id); see the module doc.
pub fn similar(
    tracks: &[MixTrack],
    sound: &SoundLibrary,
    seed: &str,
    analysis_on: bool,
) -> Similar {
    let Some(seed_row) = tracks.iter().find(|track| track.track == seed) else {
        return Similar::Missing;
    };
    let empty = |reason| {
        Similar::Empty(
            Shelf {
                id: similar_id(seed),
                kind: MixKind::Similar,
                parts: similar_parts(seed),
                tracks: Vec::new(),
                covers: Vec::new(),
                artists: Vec::new(),
            },
            reason,
        )
    };
    let Some(seed_features) = sound.of(seed) else {
        return empty(if analysis_on {
            EmptyReason::SeedNotAnalysed
        } else {
            EmptyReason::AnalysisOff
        });
    };

    let mut near: Vec<(f64, &MixTrack, &MixFeatures)> = tracks
        .iter()
        .filter(|track| track.track != seed)
        .filter_map(|track| {
            let features = sound.of(&track.track)?;
            let apart = distance(seed_features, features, &sound.scales);
            (apart <= SIMILAR_MAX_DISTANCE).then_some((apart, track, features))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.track.cmp(&b.1.track)));

    let mut caps = Caps::default();
    caps.take(seed_row);
    let mut members: Vec<(&MixTrack, &MixFeatures)> = vec![(seed_row, seed_features)];
    for (_, track, features) in near {
        if members.len() >= SIMILAR_LENGTH {
            break;
        }
        if caps.fits(track) {
            caps.take(track);
            members.push((track, features));
        }
    }
    if members.len() - 1 < SIMILAR_MIN_NEIGHBOURS {
        return empty(EmptyReason::TooFew);
    }
    let ordered = flow_ordered(&members);
    Similar::Mix(shelf(
        similar_id(seed),
        MixKind::Similar,
        similar_parts(seed),
        &ordered,
    ))
}

/// The album and artist caps of a *Similar vibe* mix, as it fills.
#[derive(Default)]
struct Caps<'a> {
    per_album: HashMap<&'a str, usize>,
    per_artist: HashMap<&'a str, usize>,
}

impl<'a> Caps<'a> {
    /// Whether `track` stays under every cap: its album's (a track with no album has
    /// none) and each credited artist's.
    fn fits(&self, track: &MixTrack) -> bool {
        let album_ok = track.album.as_deref().is_none_or(|album| {
            self.per_album.get(album).copied().unwrap_or(0) < SIMILAR_PER_ALBUM
        });
        album_ok
            && track.artists.iter().all(|credit| {
                self.per_artist
                    .get(credit.id.as_str())
                    .copied()
                    .unwrap_or(0)
                    < SIMILAR_PER_ARTIST
            })
    }

    fn take(&mut self, track: &'a MixTrack) {
        if let Some(album) = track.album.as_deref() {
            *self.per_album.entry(album).or_default() += 1;
        }
        for credit in &track.artists {
            *self.per_artist.entry(credit.id.as_str()).or_default() += 1;
        }
    }
}

/// `members` (all analysed) in flow order from the first.
fn flow_ordered<'a>(members: &[(&'a MixTrack, &MixFeatures)]) -> Vec<&'a MixTrack> {
    let items: Vec<Option<&MixFeatures>> = members.iter().map(|(_, f)| Some(*f)).collect();
    flow::order(&items)
        .into_iter()
        .map(|at| members[at].0)
        .collect()
}

/// `tracks` (ids, in the mix's order) in flow order: the first analysed one starts, the
/// unanalysed ones go last in their order (see `flow::order`).
pub fn flow_order_ids(tracks: &[String], sound: &SoundLibrary) -> Vec<String> {
    let items: Vec<Option<&MixFeatures>> = tracks.iter().map(|id| sound.of(id)).collect();
    flow::order(&items)
        .into_iter()
        .map(|at| tracks[at].clone())
        .collect()
}

/// Home's seeds, best first: analysed tracks with completed plays in the last
/// [`SEED_DAYS`] days, the most such plays first, ties by the day's shuffle, one per
/// artist (the first credited; a track with none is its own).
pub fn seeds<'a>(
    tracks: &'a [MixTrack],
    plays: &[Play],
    sound: &SoundLibrary,
    now: i64,
    day: i64,
) -> Vec<&'a MixTrack> {
    let since = now - SEED_DAYS * DAY_SECS;
    let mut counts: HashMap<&str, u32> = HashMap::new();
    for play in plays {
        if play.completed && play.at >= since && play.track.is_source(LOCAL_SOURCE_KEY) {
            *counts.entry(play.track.id()).or_default() += 1;
        }
    }
    let tie = seed(day, "similar");
    let mut ranked: Vec<(&MixTrack, u32)> = tracks
        .iter()
        .filter(|track| sound.of(&track.track).is_some())
        .filter_map(|track| Some((track, *counts.get(track.track.as_str())?)))
        .collect();
    ranked.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| rank(tie, &a.0.track).cmp(&rank(tie, &b.0.track)))
            .then_with(|| a.0.track.cmp(&b.0.track))
    });
    let mut artists: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for (track, _) in ranked {
        if let Some(artist) = track.artists.first() {
            if artists.contains(&artist.id.as_str()) {
                continue;
            }
            artists.push(&artist.id);
        }
        out.push(track);
    }
    out
}

/// The analysed tracks of each band, in intensity order (see the module doc). A band
/// under [`MIN_BAND_TRACKS`] is left out; the result is in band order.
pub fn bands<'a>(tracks: &'a [MixTrack], sound: &SoundLibrary) -> Vec<(Band, Vec<&'a MixTrack>)> {
    let analysed: Vec<(&MixTrack, &MixFeatures)> = tracks
        .iter()
        .filter_map(|track| Some((track, sound.of(&track.track)?)))
        .collect();
    if analysed.is_empty() {
        return Vec::new();
    }
    let stats = |values: &[f64]| -> (f64, f64) {
        if values.is_empty() {
            return (0.0, 1.0);
        }
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let var = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64;
        let sd = var.sqrt();
        (mean, if sd.is_finite() && sd > 1e-6 { sd } else { 1.0 })
    };
    let levels: Vec<f64> = analysed.iter().map(|(_, f)| f.level_db).collect();
    let tempos: Vec<f64> = analysed
        .iter()
        .filter_map(|(_, f)| f.tempo.map(f64::log2))
        .collect();
    let (level_mean, level_sd) = stats(&levels);
    let (tempo_mean, tempo_sd) = stats(&tempos);
    let mut scored: Vec<(f64, &MixTrack)> = analysed
        .iter()
        .map(|(track, f)| {
            let level = (f.level_db - level_mean) / level_sd;
            let score = match f.tempo {
                Some(bpm) => (level + (bpm.log2() - tempo_mean) / tempo_sd) / 2.0,
                None => level,
            };
            (score, *track)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.track.cmp(&b.1.track)));
    let n = scored.len();
    let cuts = [0, n / 3, 2 * n / 3, n];
    Band::ALL
        .iter()
        .enumerate()
        .filter_map(|(at, band)| {
            let members: Vec<&MixTrack> = scored[cuts[at]..cuts[at + 1]]
                .iter()
                .map(|(_, track)| *track)
                .collect();
            (members.len() >= MIN_BAND_TRACKS).then_some((*band, members))
        })
        .collect()
}

/// The id of a band's flow mix.
pub fn flow_id(band: Band) -> String {
    format!("flow:{}", band.as_str())
}

/// One band's flow mix on `day`.
fn flow_mix(band: Band, members: Vec<&MixTrack>, sound: &SoundLibrary, day: i64) -> Shelf {
    let id = flow_id(band);
    let mut picked = shuffled(members, seed(day, &id));
    picked.truncate(FLOW_LENGTH.min(MIX_LENGTH));
    let members: Vec<(&MixTrack, &MixFeatures)> = picked
        .into_iter()
        .filter_map(|track| Some((track, sound.of(&track.track)?)))
        .collect();
    let ordered = flow_ordered(&members);
    shelf(
        id,
        MixKind::Flow,
        Parts {
            band: Some(band),
            ..Parts::default()
        },
        &ordered,
    )
}

/// Every sound shelf the library earns on this day, in Home's order: the *Similar vibe*
/// shelves (best seed first), then the flow mixes (`calm`, `steady`, `lively`). Empty
/// under [`SOUND_MIN_ANALYSED`] analysed tracks.
pub fn compute(
    tracks: &[MixTrack],
    plays: &[Play],
    sound: &SoundLibrary,
    now: i64,
    day: i64,
) -> Vec<Shelf> {
    if sound.analysed_in(tracks) < SOUND_MIN_ANALYSED {
        return Vec::new();
    }
    let mut shelves = Vec::new();
    for seed in seeds(tracks, plays, sound, now, day)
        .into_iter()
        .take(SEED_TRIES)
    {
        if shelves.len() >= SIMILAR_SHELVES {
            break;
        }
        if let Similar::Mix(mix) = similar(tracks, sound, &seed.track, true) {
            shelves.push(mix);
        }
    }
    for (band, members) in bands(tracks, sound) {
        shelves.push(flow_mix(band, members, sound, day));
    }
    shelves
}

/// The seed of a *Similar vibe* id, when it is one.
pub fn similar_seed(id: &str) -> Option<&str> {
    id.strip_prefix("similar:").filter(|seed| !seed.is_empty())
}

/// A local track ref's *Similar vibe* id.
pub fn similar_id_of(track: &TrackRef) -> Result<String, String> {
    if !track.is_source(LOCAL_SOURCE_KEY) {
        return Err("only a local track has a similar mix".to_owned());
    }
    Ok(similar_id(track.id()))
}

#[cfg(test)]
mod tests;
