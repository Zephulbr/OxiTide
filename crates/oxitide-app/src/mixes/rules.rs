//! The shelf rules of the local mixes (V2-D15), as pure functions.
//!
//! Every function takes plain values (the index rows, the plays, a "now" in Unix
//! seconds) and returns plain values: nothing here reads a database, a file or a clock,
//! so each rule is tested on hand-built inputs around a fixed "now".
//!
//! # What is a play
//!
//! A [`Play`] is one history record (V2-D15: a play is recorded at 30 s listened, so a
//! skipped track leaves none). A play of another source counts for the library's own copy of
//! the song ([`matched_plays`]: the same title and artist, compared here, on this PC), so a
//! listener who streams most of the time still has an *On repeat*. A record whose track is no
//! longer in the index is skipped: the rules start from the library's tracks and look the
//! plays up, never the other way round.
//!
//! # Thresholds
//!
//! All of them are constants below. A shelf with fewer candidates than its minimum is
//! left out ([`compute`] returns no shelf for it), never shown empty.
//!
//! # Order
//!
//! **Recently added** keeps its meaning in its order (newest first, an album's tracks
//! together in album order). Every other mix is *stable, not frozen*: its members and
//! their order come from a seeded shuffle of the day and the mix id ([`seed`]), so
//! reopening a mix today shows the same list and tomorrow's is another. The day starts at
//! an hour the user picks, on the local wall clock ([`day_of`]). The seed is
//! computed here and never leaves the process. **The artist mix** is ordered the way the
//! brief words it: the tracks the user has played least come first, ties broken by the
//! same seeded shuffle.

use std::collections::{BTreeMap, HashMap};

use oxitide_core::TrackRef;
use oxitide_local::audio_key::LOCAL_SOURCE_KEY;
use oxitide_local::health::{listed_genres, loose_name};
use oxitide_local::mixes::MixTrack;
use sha2::{Digest, Sha256};

/// Seconds in a day.
pub const DAY_SECS: i64 = 86_400;
/// The most tracks one mix holds.
pub const MIX_LENGTH: usize = 100;
/// The fewest tracks a shelf needs to show: *Recently added*, *On repeat*, *Rediscover*,
/// *Never played*.
pub const MIN_SHELF_TRACKS: usize = 10;
/// The fewest tracks a *Genre* or *Decade* mix needs. These split the whole library, so
/// a small group is noise.
pub const MIN_GROUP_TRACKS: usize = 25;
/// The fewest artists of a *Genre* mix, and the most of its tracks (of 100) one of them may
/// have: a genre that is one band is that band's own mix.
pub const MIN_GENRE_ARTISTS: usize = 3;
pub const MAX_GENRE_SHARE: usize = 60;
/// *Recently added* needs a track added this long after the library's first: the first scan
/// adds everything at once, and nothing in it is more recent than the rest.
pub const FIRST_SCAN_SECS: i64 = DAY_SECS;
/// The most artist mixes the Mixes page lists.
pub const MAX_ARTIST_SHELVES: usize = 12;
/// How many artists a mix names.
pub const NAMED_ARTISTS: usize = 3;
/// The most *Genre* shelves, the largest genres first.
pub const MAX_GENRE_SHELVES: usize = 12;
/// *On repeat* counts completed plays in this many days before "now".
pub const ON_REPEAT_DAYS: i64 = 30;
/// The fewest completed plays in that window for a track to be *On repeat*.
pub const ON_REPEAT_MIN_PLAYS: u32 = 2;
/// *Rediscover* wants a track whose last play is older than this many days.
pub const REDISCOVER_QUIET_DAYS: i64 = 60;
/// The fewest plays in all for a track to be *Rediscover* ("played often before").
pub const REDISCOVER_MIN_PLAYS: u32 = 3;
/// The fewest tracks of an artist for its mix.
pub const MIN_ARTIST_TRACKS: usize = 3;
/// How many distinct covers a shelf carries.
pub const COVER_COUNT: usize = 4;
/// The years a *Decade* mix accepts; a tag of `0` or `9999` is not a decade.
const YEARS: std::ops::RangeInclusive<u32> = 1900..=2100;

/// One finished play of a track, from the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    pub track: TrackRef,
    /// When it started, in Unix seconds.
    pub at: i64,
    /// Listened to the end (or 90%).
    pub completed: bool,
}

/// One finished play of another source's track: what the history says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherPlay {
    pub title: String,
    /// The first credited artist.
    pub artist: String,
    pub at: i64,
    pub completed: bool,
}

/// Notes a title can carry that leave the recording what it is: "(2011 Remaster)",
/// "[Mono Version]", "(feat. …)". A live take, a remix or a demo is another recording.
const SAME_RECORDING: [&str; 9] = [
    "remaster", "version", "mono", "stereo", "deluxe", "bonus", "feat", "ft", "explicit",
];
/// Words that make it another recording whatever else the note says ("Live Version").
const OTHER_RECORDING: [&str; 6] = [
    "live",
    "acoustic",
    "demo",
    "remix",
    "instrumental",
    "karaoke",
];

/// Whether a note after a title says nothing about which recording it is.
fn same_recording(note: &str) -> bool {
    let words: Vec<&str> = note.split_whitespace().collect();
    let has = |list: &[&str]| {
        words
            .iter()
            .any(|word| list.iter().any(|known| word.starts_with(known)))
    };
    has(&SAME_RECORDING) && !has(&OTHER_RECORDING)
}

/// A song title without such notes and without its spelling, for comparing across sources.
fn song_key(title: &str) -> String {
    let mut kept = String::with_capacity(title.len());
    let mut rest = title;
    while let Some(open) = rest.find(['(', '[']) {
        let Some(length) = rest[open..].find([')', ']']) else {
            break;
        };
        let end = open + length + 1;
        kept.push_str(&rest[..open]);
        if !same_recording(&loose_name(&rest[open + 1..end - 1])) {
            kept.push_str(&rest[open..end]);
        }
        rest = &rest[end..];
    }
    kept.push_str(rest);
    // "Song - 2011 Remaster".
    let text = match kept.rsplit_once(" - ") {
        Some((song, note)) if same_recording(&loose_name(note)) => song.to_owned(),
        _ => kept,
    };
    loose_name(&text)
}

/// The plays of other sources that are of a song in the library, as plays of its local copy:
/// the same title ([`song_key`]) by one of the artists the file credits. A song kept on
/// several albums counts for the one that is no compilation, then the oldest.
pub fn matched_plays(tracks: &[MixTrack], others: &[OtherPlay]) -> Vec<Play> {
    if others.is_empty() {
        return Vec::new();
    }
    let mut songs: HashMap<(String, String), &MixTrack> = HashMap::new();
    let rank = |track: &MixTrack| {
        (
            track.compilation,
            track.year.unwrap_or(u32::MAX),
            track.track.clone(),
        )
    };
    for track in tracks {
        let Some(title) = track
            .title
            .as_deref()
            .map(song_key)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        for artist in &track.artists {
            let place = songs
                .entry((title.clone(), loose_name(&artist.name)))
                .or_insert(track);
            if rank(track) < rank(place) {
                *place = track;
            }
        }
    }
    // A history has the same few thousand songs over and over: each is looked up once.
    let mut seen: HashMap<(&str, &str), Option<TrackRef>> = HashMap::new();
    others
        .iter()
        .filter_map(|play| {
            let track = seen
                .entry((play.title.as_str(), play.artist.as_str()))
                .or_insert_with(|| {
                    let key = (song_key(&play.title), loose_name(&play.artist));
                    let found = songs.get(&key)?;
                    TrackRef::new(LOCAL_SOURCE_KEY, &found.track).ok()
                });
            Some(Play {
                track: track.clone()?,
                at: play.at,
                completed: play.completed,
            })
        })
        .collect()
}

/// What the plays say about one local track.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    /// Records of the track, completed or not.
    pub plays: u32,
    /// Completed records in the [`ON_REPEAT_DAYS`] before "now".
    pub recent_completed: u32,
    /// The newest record's start; `0` with none.
    pub last: i64,
}

/// The plays of local tracks, counted once for all the rules.
#[derive(Debug, Default)]
pub struct PlayStats {
    by_track: HashMap<String, Tally>,
}

impl PlayStats {
    /// Counts `plays` as of `now`. A play still under another source's ref is ignored.
    pub fn new(plays: &[Play], now: i64) -> Self {
        let window_start = now - ON_REPEAT_DAYS * DAY_SECS;
        let mut by_track: HashMap<String, Tally> = HashMap::new();
        for play in plays {
            if !play.track.is_source(LOCAL_SOURCE_KEY) {
                continue;
            }
            let tally = by_track.entry(play.track.id().to_owned()).or_default();
            tally.plays += 1;
            tally.last = tally.last.max(play.at);
            if play.completed && play.at >= window_start {
                tally.recent_completed += 1;
            }
        }
        Self { by_track }
    }

    /// The tally of a track; all zero when it has no record.
    pub fn of(&self, track: &str) -> Tally {
        self.by_track.get(track).copied().unwrap_or_default()
    }

    fn has_record(&self, track: &str) -> bool {
        self.by_track.contains_key(track)
    }
}

/// Which rule made a mix. The UI words each one itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MixKind {
    Recent,
    OnRepeat,
    Rediscover,
    NeverPlayed,
    Genre,
    Decade,
    Artist,
    /// *Similar vibe*: a seed track and its nearest analysed tracks (`sound.rs`).
    Similar,
    /// A flow mix: one band of the analysed library, flow-ordered (`sound.rs`).
    Flow,
}

impl MixKind {
    /// The identifier the DTO carries.
    pub fn as_str(self) -> &'static str {
        match self {
            MixKind::Recent => "recent",
            MixKind::OnRepeat => "on_repeat",
            MixKind::Rediscover => "rediscover",
            MixKind::NeverPlayed => "never_played",
            MixKind::Genre => "genre",
            MixKind::Decade => "decade",
            MixKind::Artist => "artist",
            MixKind::Similar => "similar",
            MixKind::Flow => "flow",
        }
    }
}

/// One band of a flow mix, by the level and tempo of its tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Band {
    Calm,
    Steady,
    Lively,
}

impl Band {
    pub const ALL: [Band; 3] = [Band::Calm, Band::Steady, Band::Lively];

    /// The identifier the DTO carries, also the part of the mix id after `flow:`.
    pub fn as_str(self) -> &'static str {
        match self {
            Band::Calm => "calm",
            Band::Steady => "steady",
            Band::Lively => "lively",
        }
    }
}

/// The data a mix's title is made of; the UI words the sentence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parts {
    /// A genre mix: the genre as most of its files spell it.
    pub genre: Option<String>,
    /// A decade mix: the first year, `1990`.
    pub decade: Option<u32>,
    /// An artist mix: the artist's id and name.
    pub artist: Option<(String, String)>,
    /// A *Similar vibe* mix: its seed's track id.
    pub track: Option<String>,
    /// A flow mix: its band.
    pub band: Option<Band>,
}

/// One mix, ready to list or to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    /// `recent`, `on_repeat`, `rediscover`, `never_played`, `genre:<normalised genre>`,
    /// `decade:<year>`, `artist:<artist id>`.
    pub id: String,
    pub kind: MixKind,
    pub parts: Parts,
    /// The track ids in play order, at most [`MIX_LENGTH`].
    pub tracks: Vec<String>,
    /// Up to [`COVER_COUNT`] distinct cover ids, in track order.
    pub covers: Vec<String>,
    /// The artists most of its tracks are by, at most [`NAMED_ARTISTS`].
    pub artists: Vec<String>,
}

// --- the seed ---------------------------------------------------------------

/// The hour the mixes' day starts at when the config does not say (`[local]
/// mixes_day_start_hour`): late enough that a night's listening is still "today".
pub const DEFAULT_DAY_START_HOUR: u32 = 4;

/// The mixes' day a "now" falls on, as a count of days: the local calendar date of the
/// wall clock `start_hour` hours earlier. `utc_offset_s` is the local offset from UTC in
/// force **at `now`** (seconds east of UTC, so +3600 for Central European winter time),
/// so the day starts at `start_hour` on the wall clock on either side of a daylight-saving
/// change: the day that holds the change is an hour shorter or longer, never skipped or
/// repeated. `day_of(now, 0, 0)` is the UTC day. An hour past 23 is read as 23.
pub fn day_of(now: i64, utc_offset_s: i64, start_hour: u32) -> i64 {
    let start = i64::from(start_hour.min(23)) * 3_600;
    now.saturating_add(utc_offset_s)
        .saturating_sub(start)
        .div_euclid(DAY_SECS)
}

/// The seed of one mix on one day: the SHA-256 of both, its first eight bytes. It is
/// never sent anywhere; it only orders tracks.
pub fn seed(day: i64, mix_id: &str) -> u64 {
    let mut hasher = Sha256::new();
    hasher.update(b"oxitide-mix\0");
    hasher.update(day.to_be_bytes());
    hasher.update(mix_id.as_bytes());
    let digest = hasher.finalize();
    let mut first = [0_u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(first)
}

/// A track's place in the day's shuffle: FNV-1a of its id, mixed with the seed. The same
/// on every platform and run.
pub(crate) fn rank(seed: u64, track: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in track.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    // splitmix64's finaliser, so a short id still spreads over the whole range.
    let mut mixed = hash ^ seed;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^ (mixed >> 31)
}

/// `tracks` in the order the seed gives (ties, which are rare, by id).
pub(crate) fn shuffled(mut tracks: Vec<&MixTrack>, seed: u64) -> Vec<&MixTrack> {
    tracks.sort_by(|a, b| {
        rank(seed, &a.track)
            .cmp(&rank(seed, &b.track))
            .then_with(|| a.track.cmp(&b.track))
    });
    tracks
}

// --- the rules --------------------------------------------------------------

/// *Recently added*: the newest tracks, an album's tracks together.
///
/// Albums are ordered by their newest track's added time, newest first (ties by album
/// id); an album's tracks by disc and track number (then id). A track with no album is
/// a group of its own. Whole groups are taken until [`MIX_LENGTH`] tracks are reached,
/// and the first group is cut at the limit if it alone is longer.
pub fn recently_added(tracks: &[MixTrack]) -> Vec<&MixTrack> {
    let mut groups: BTreeMap<String, Vec<&MixTrack>> = BTreeMap::new();
    for track in tracks {
        let key = match &track.album {
            Some(album) => format!("a:{album}"),
            None => format!("t:{}", track.track),
        };
        groups.entry(key).or_default().push(track);
    }
    let mut groups: Vec<(String, i64, Vec<&MixTrack>)> = groups
        .into_iter()
        .map(|(key, mut members)| {
            members.sort_by(|a, b| {
                (
                    a.disc_number.unwrap_or(1),
                    a.track_number.unwrap_or(u32::MAX),
                    &a.track,
                )
                    .cmp(&(
                        b.disc_number.unwrap_or(1),
                        b.track_number.unwrap_or(u32::MAX),
                        &b.track,
                    ))
            });
            let newest = members
                .iter()
                .map(|track| track.added_at)
                .max()
                .unwrap_or(0);
            (key, newest, members)
        })
        .collect();
    groups.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut out: Vec<&MixTrack> = Vec::new();
    for (_, _, members) in groups {
        if out.len() >= MIX_LENGTH {
            break;
        }
        if !out.is_empty() && out.len() + members.len() > MIX_LENGTH {
            break;
        }
        out.extend(members);
    }
    out.truncate(MIX_LENGTH);
    out
}

/// *On repeat*: the tracks with the most completed plays in the last [`ON_REPEAT_DAYS`]
/// days, at least [`ON_REPEAT_MIN_PLAYS`] of them. Most plays first, then the most recent
/// play, then id. The ranking selects; the day's shuffle orders ([`compute`]).
pub fn on_repeat<'a>(tracks: &'a [MixTrack], stats: &PlayStats) -> Vec<&'a MixTrack> {
    let mut ranked: Vec<(&MixTrack, Tally)> = tracks
        .iter()
        .map(|track| (track, stats.of(&track.track)))
        .filter(|(_, tally)| tally.recent_completed >= ON_REPEAT_MIN_PLAYS)
        .collect();
    ranked.sort_by(|a, b| {
        b.1.recent_completed
            .cmp(&a.1.recent_completed)
            .then_with(|| b.1.last.cmp(&a.1.last))
            .then_with(|| a.0.track.cmp(&b.0.track))
    });
    ranked.into_iter().map(|(track, _)| track).collect()
}

/// *Rediscover*: played at least [`REDISCOVER_MIN_PLAYS`] times, and not for
/// [`REDISCOVER_QUIET_DAYS`] days: the last play is strictly older than that at `now`.
/// The most played first, then the longest quiet, then id.
pub fn rediscover<'a>(tracks: &'a [MixTrack], stats: &PlayStats, now: i64) -> Vec<&'a MixTrack> {
    let quiet_before = now - REDISCOVER_QUIET_DAYS * DAY_SECS;
    let mut ranked: Vec<(&MixTrack, Tally)> = tracks
        .iter()
        .map(|track| (track, stats.of(&track.track)))
        .filter(|(_, tally)| tally.plays >= REDISCOVER_MIN_PLAYS && tally.last < quiet_before)
        .collect();
    ranked.sort_by(|a, b| {
        b.1.plays
            .cmp(&a.1.plays)
            .then_with(|| a.1.last.cmp(&b.1.last))
            .then_with(|| a.0.track.cmp(&b.0.track))
    });
    ranked.into_iter().map(|(track, _)| track).collect()
}

/// *Never played*: in the library with no history record at all. In id order; the day's
/// shuffle picks which [`MIX_LENGTH`] of them show.
pub fn never_played<'a>(tracks: &'a [MixTrack], stats: &PlayStats) -> Vec<&'a MixTrack> {
    let mut found: Vec<&MixTrack> = tracks
        .iter()
        .filter(|track| !stats.has_record(&track.track))
        .collect();
    found.sort_by(|a, b| a.track.cmp(&b.track));
    found
}

/// Whether anything was added after the first scan, so that "recent" says something.
fn added_later(tracks: &[MixTrack]) -> bool {
    let times = || tracks.iter().map(|track| track.added_at);
    matches!((times().min(), times().max()), (Some(first), Some(last)) if last - first > FIRST_SCAN_SECS)
}

/// The artists of `tracks` by their first credit, the ones on most of them first (ties in
/// the order met), each once under the name most of the tracks spell.
fn artists_of(tracks: &[&MixTrack]) -> Vec<(String, usize)> {
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut found: Vec<Vec<(&str, usize)>> = Vec::new();
    for artist in tracks.iter().filter_map(|track| track.artists.first()) {
        let place = *at.entry(loose_name(&artist.name)).or_insert_with(|| {
            found.push(Vec::new());
            found.len() - 1
        });
        match found[place]
            .iter_mut()
            .find(|(name, _)| *name == artist.name)
        {
            Some((_, count)) => *count += 1,
            None => found[place].push((&artist.name, 1)),
        }
    }
    let mut artists: Vec<(String, usize)> = found
        .into_iter()
        .map(|mut names| {
            let total = names.iter().map(|(_, count)| count).sum();
            names.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            (names[0].0.to_owned(), total)
        })
        .collect();
    artists.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    artists
}
/// Whether a genre is more than one band's: enough artists, none with most of it.
fn varied(tracks: &[&MixTrack]) -> bool {
    let artists = artists_of(tracks);
    artists.len() >= MIN_GENRE_ARTISTS && artists[0].1 * 100 <= tracks.len() * MAX_GENRE_SHARE
}

/// One genre of the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenreGroup<'a> {
    /// The grouping key: the genre without its spelling (`loose_name`).
    pub key: String,
    /// The spelling most files use (ties: the smallest).
    pub name: String,
    pub tracks: Vec<&'a MixTrack>,
}

/// The genres with at least [`MIN_GROUP_TRACKS`] tracks by enough artists ([`varied`]), the
/// largest first (ties by key), at most [`MAX_GENRE_SHELVES`]. A track with several is in
/// each of their groups, once. A value that lists several genres in one ("Pop, Rock, Metal")
/// is read as *Tidy genres* starts with it (`listed_genres`), and spellings are one genre.
pub fn genres(tracks: &[MixTrack]) -> Vec<GenreGroup<'_>> {
    struct Group<'a> {
        spellings: HashMap<String, u32>,
        tracks: Vec<&'a MixTrack>,
    }
    let mut groups: BTreeMap<String, Group<'_>> = BTreeMap::new();
    for track in tracks {
        let mut seen: Vec<String> = Vec::new();
        for genre in track.genres.iter().flat_map(|value| listed_genres(value)) {
            let key = loose_name(&genre);
            if key.is_empty() || seen.contains(&key) {
                continue;
            }
            let group = groups.entry(key.clone()).or_insert_with(|| Group {
                spellings: HashMap::new(),
                tracks: Vec::new(),
            });
            *group.spellings.entry(genre).or_default() += 1;
            group.tracks.push(track);
            seen.push(key);
        }
    }
    let mut found: Vec<GenreGroup<'_>> = groups
        .into_iter()
        .filter(|(_, group)| group.tracks.len() >= MIN_GROUP_TRACKS && varied(&group.tracks))
        .map(|(key, group)| {
            let mut spellings: Vec<(String, u32)> = group.spellings.into_iter().collect();
            spellings.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            GenreGroup {
                key,
                name: spellings
                    .into_iter()
                    .next()
                    .map(|(name, _)| name)
                    .unwrap_or_default(),
                tracks: group.tracks,
            }
        })
        .collect();
    found.sort_by(|a, b| {
        b.tracks
            .len()
            .cmp(&a.tracks.len())
            .then_with(|| a.key.cmp(&b.key))
    });
    found.truncate(MAX_GENRE_SHELVES);
    found
}

/// The decades with at least [`MIN_GROUP_TRACKS`] tracks, the newest first. A track with
/// no year, or a year outside 1900 to 2100, is in none, and neither is one of a compilation:
/// its year is the year the compilation came out.
pub fn decades(tracks: &[MixTrack]) -> Vec<(u32, Vec<&MixTrack>)> {
    let mut groups: BTreeMap<u32, Vec<&MixTrack>> = BTreeMap::new();
    for track in tracks.iter().filter(|track| !track.compilation) {
        if let Some(year) = track.year.filter(|year| YEARS.contains(year)) {
            groups.entry(year / 10 * 10).or_default().push(track);
        }
    }
    let mut found: Vec<(u32, Vec<&MixTrack>)> = groups
        .into_iter()
        .filter(|(_, members)| members.len() >= MIN_GROUP_TRACKS)
        .collect();
    found.reverse();
    found
}

/// The tracks that credit `artist` (an id, the part of the ref after `local:`).
pub fn tracks_of_artist<'a>(tracks: &'a [MixTrack], artist: &str) -> Vec<&'a MixTrack> {
    tracks
        .iter()
        .filter(|track| track.artists.iter().any(|credit| credit.id == artist))
        .collect()
}

// --- assembling the shelves ---------------------------------------------------

/// A shelf from its ordered tracks.
pub(crate) fn shelf(id: String, kind: MixKind, parts: Parts, ordered: &[&MixTrack]) -> Shelf {
    let mut covers: Vec<String> = Vec::new();
    for track in ordered {
        if covers.len() >= COVER_COUNT {
            break;
        }
        if let Some(art) = &track.art {
            if !covers.contains(art) {
                covers.push(art.clone());
            }
        }
    }
    Shelf {
        id,
        kind,
        parts,
        tracks: ordered.iter().map(|track| track.track.clone()).collect(),
        covers,
        artists: artists_of(ordered)
            .into_iter()
            .take(NAMED_ARTISTS)
            .map(|(name, _)| name)
            .collect(),
    }
}

/// The day's mix of a candidate list: the seeded shuffle, cut at [`MIX_LENGTH`].
fn daily<'a>(candidates: Vec<&'a MixTrack>, day: i64, id: &str) -> Vec<&'a MixTrack> {
    let mut ordered = shuffled(candidates, seed(day, id));
    ordered.truncate(MIX_LENGTH);
    ordered
}

/// Every shelf the library earns on this day, in the order Home lists them: *Recently
/// added*, *On repeat*, *Rediscover*, *Never played*, the decades (newest first), the
/// genres (largest first). `day` is the mixes' day of `now` ([`day_of`]).
pub fn compute(tracks: &[MixTrack], plays: &[Play], now: i64, day: i64) -> Vec<Shelf> {
    let stats = PlayStats::new(plays, now);
    let mut shelves = Vec::new();

    let recent = recently_added(tracks);
    if tracks.len() >= MIN_SHELF_TRACKS && added_later(tracks) {
        shelves.push(shelf(
            "recent".to_owned(),
            MixKind::Recent,
            Parts::default(),
            &recent,
        ));
    }
    for (id, kind, mut candidates) in [
        ("on_repeat", MixKind::OnRepeat, on_repeat(tracks, &stats)),
        (
            "rediscover",
            MixKind::Rediscover,
            rediscover(tracks, &stats, now),
        ),
        (
            "never_played",
            MixKind::NeverPlayed,
            never_played(tracks, &stats),
        ),
    ] {
        if candidates.len() < MIN_SHELF_TRACKS {
            continue;
        }
        // The ranking picks the members of the first two; the day's shuffle orders them.
        candidates.truncate(if kind == MixKind::NeverPlayed {
            usize::MAX
        } else {
            MIX_LENGTH
        });
        let ordered = daily(candidates, day, id);
        shelves.push(shelf(id.to_owned(), kind, Parts::default(), &ordered));
    }
    for (decade, members) in decades(tracks) {
        let id = format!("decade:{decade}");
        let ordered = daily(members, day, &id);
        shelves.push(shelf(
            id,
            MixKind::Decade,
            Parts {
                decade: Some(decade),
                ..Parts::default()
            },
            &ordered,
        ));
    }
    for group in genres(tracks) {
        let id = format!("genre:{}", group.key);
        let ordered = daily(group.tracks, day, &id);
        shelves.push(shelf(
            id,
            MixKind::Genre,
            Parts {
                genre: Some(group.name),
                ..Parts::default()
            },
            &ordered,
        ));
    }
    shelves
}

/// The artist mixes the Mixes page lists: the artists played most (their tracks' plays, by
/// first credit), then those with the most tracks, one per spelling of a name, at most
/// [`MAX_ARTIST_SHELVES`]. Each has the cover on most of the artist's own albums first. A
/// library too small for any other mix has none of these either.
pub fn artist_shelves(tracks: &[MixTrack], plays: &[Play], now: i64, day: i64) -> Vec<Shelf> {
    struct Artist<'a> {
        id: &'a str,
        name: String,
        plays: u32,
        tracks: Vec<&'a MixTrack>,
    }
    if tracks.len() < MIN_SHELF_TRACKS {
        return Vec::new();
    }
    let stats = PlayStats::new(plays, now);
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut artists: Vec<Artist<'_>> = Vec::new();
    for track in tracks {
        let Some(first) = track.artists.first() else {
            continue;
        };
        let place = *at.entry(first.id.as_str()).or_insert_with(|| {
            artists.push(Artist {
                id: &first.id,
                name: loose_name(&first.name),
                plays: 0,
                tracks: Vec::new(),
            });
            artists.len() - 1
        });
        artists[place].plays += stats.of(&track.track).plays;
        artists[place].tracks.push(track);
    }
    artists.sort_by(|a, b| {
        b.plays
            .cmp(&a.plays)
            .then_with(|| b.tracks.len().cmp(&a.tracks.len()))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(b.id))
    });
    let mut seen: Vec<String> = Vec::new();
    let mut shelves = Vec::new();
    for artist in artists {
        if shelves.len() >= MAX_ARTIST_SHELVES {
            break;
        }
        // "Various Artists" and the like are nobody's mix.
        if artist.name.starts_with("various") || seen.contains(&artist.name) {
            continue;
        }
        let Some(mut mix) = artist_mix(tracks, plays, artist.id, now, day) else {
            continue;
        };
        let by_them = |track: &&&MixTrack| {
            track
                .album_artist
                .as_deref()
                .is_some_and(|name| loose_name(name) == artist.name)
        };
        let own: Vec<&&MixTrack> = artist.tracks.iter().filter(by_them).collect();
        let covers: Vec<&String> = if own.is_empty() {
            artist
                .tracks
                .iter()
                .filter_map(|t| t.art.as_ref())
                .collect()
        } else {
            own.iter().filter_map(|t| t.art.as_ref()).collect()
        };
        if let Some(cover) = commonest(&covers) {
            mix.covers.retain(|other| other != cover);
            mix.covers.insert(0, cover.clone());
            mix.covers.truncate(COVER_COUNT);
        }
        seen.push(artist.name);
        shelves.push(mix);
    }
    shelves
}

/// The value met most often (the first met wins a tie).
fn commonest<'a>(values: &[&'a String]) -> Option<&'a String> {
    let mut counts: Vec<(&'a String, usize)> = Vec::new();
    for value in values {
        match counts.iter_mut().find(|(seen, _)| seen == value) {
            Some((_, count)) => *count += 1,
            None => counts.push((value, 1)),
        }
    }
    let most = counts.iter().map(|(_, count)| *count).max()?;
    counts
        .into_iter()
        .find(|(_, count)| *count == most)
        .map(|(value, _)| value)
}

/// A local artist's *Artist mix*: the artist's tracks the user has played least first, ties by
/// the day's shuffle, at most [`MIX_LENGTH`]. `None` when the artist has fewer than
/// [`MIN_ARTIST_TRACKS`] tracks.
pub fn artist_mix(
    tracks: &[MixTrack],
    plays: &[Play],
    artist: &str,
    now: i64,
    day: i64,
) -> Option<Shelf> {
    let members = tracks_of_artist(tracks, artist);
    if members.len() < MIN_ARTIST_TRACKS {
        return None;
    }
    let stats = PlayStats::new(plays, now);
    let id = format!("artist:{artist}");
    let seed = seed(day, &id);
    let mut ordered = members;
    ordered.sort_by(|a, b| {
        stats
            .of(&a.track)
            .plays
            .cmp(&stats.of(&b.track).plays)
            .then_with(|| rank(seed, &a.track).cmp(&rank(seed, &b.track)))
            .then_with(|| a.track.cmp(&b.track))
    });
    ordered.truncate(MIX_LENGTH);

    // The name the files spell most often.
    let mut spellings: HashMap<&str, u32> = HashMap::new();
    for track in tracks_of_artist(tracks, artist) {
        for credit in track.artists.iter().filter(|credit| credit.id == artist) {
            *spellings.entry(credit.name.as_str()).or_default() += 1;
        }
    }
    let mut spellings: Vec<(&str, u32)> = spellings.into_iter().collect();
    spellings.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let name = spellings
        .first()
        .map(|(name, _)| (*name).to_owned())
        .unwrap_or_default();
    Some(shelf(
        id,
        MixKind::Artist,
        Parts {
            artist: Some((artist.to_owned(), name)),
            ..Parts::default()
        },
        &ordered,
    ))
}

#[cfg(test)]
mod tests;
