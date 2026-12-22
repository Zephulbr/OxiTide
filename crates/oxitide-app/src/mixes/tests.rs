//! The mixes' reads on a real index: a Local source over a temp `local.db`, tracks written
//! the way a scan writes them, and a host that reads them through `oxitide_local::mixes`.
//! No audio file, no network, no app data folder.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use oxitide_audio::analysis::ANALYSIS_VERSION;
use oxitide_core::{ArtistRef, Page};
use oxitide_local::audio_key::AudioKey;
use oxitide_local::index::{KeyedLocation, LocationKey, NewLocation};
use oxitide_local::mixes::MixTrack;
use oxitide_local::tags::FileTags;

use super::rules::{Play, MIX_LENGTH};
use super::*;
use crate::sources::local::testing::{folder, temp_dir};
use crate::sources::local::LocalSource;

const VOLUME: &str = "linux-uuid:00000000-0000-0000-0000-0000000000b2";
const NOW: i64 = 1_800_000_000;

struct Host {
    source: Arc<LocalSource>,
    plays: Vec<Play>,
    analysis_on: bool,
}

impl MixHost for Host {
    fn library(&self) -> Result<Option<Vec<MixTrack>>, String> {
        let Some(index) = self.source.host().and_then(|host| host.index()) else {
            return Ok(None);
        };
        oxitide_local::mixes::read(&index)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn analyses(&self) -> Result<Option<Analyses>, String> {
        let Some(index) = self.source.host().and_then(|host| host.index()) else {
            return Ok(None);
        };
        features::read(&index).map(Some)
    }

    fn analysed_count(&self) -> Option<u64> {
        let index = self.source.host().and_then(|host| host.index())?;
        oxitide_local::analysis::counts(&index, ANALYSIS_VERSION)
            .ok()
            .map(|counts| counts.analysed)
    }

    fn is_analysed(&self, track: &str) -> bool {
        let Some(index) = self.source.host().and_then(|host| host.index()) else {
            return false;
        };
        oxitide_local::analysis::stored(&index, ANALYSIS_VERSION, &[track.to_owned()])
            .is_ok_and(|rows| !rows.is_empty())
    }

    fn analysis_on(&self) -> bool {
        self.analysis_on
    }

    fn plays(&self) -> Vec<Play> {
        self.plays.clone()
    }

    fn other_plays(&self) -> Vec<super::rules::OtherPlay> {
        Vec::new()
    }

    fn now(&self) -> i64 {
        NOW
    }

    fn utc_offset(&self, _now: i64) -> i64 {
        0
    }

    fn day_start_hour(&self) -> u32 {
        0
    }

    fn changed(&self) {}
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

/// A state whose Local source is open over `count` tracks of one genre, three of them by
/// one artist and the rest by three others, and has its mixes attached over `plays`.
fn state_with(name: &str, count: usize, plays: Vec<Play>) -> AppState {
    state_analysed(name, count, plays, 0, true)
}

/// [`state_with`], with the first `analysed` tracks analysed (levels and tempos spread
/// evenly) and *Analyse library* as `analysis_on`. With any analysed, every track is on
/// an album of its own by an artist of its own (`Artist 007`), so the *Similar vibe* caps
/// do not decide.
fn state_analysed(
    name: &str,
    count: usize,
    plays: Vec<Play>,
    analysed: usize,
    analysis_on: bool,
) -> AppState {
    let dir = temp_dir(name);
    let state = AppState::default();
    let local = state.sources.local().expect("the Local source");
    local.set_roots(vec![folder(VOLUME, "Music")]);
    crate::sources::local::testing::open_without_scanning(&local, &dir.join("local.db"));
    let index = local
        .host()
        .and_then(|host| host.index())
        .expect("an open index");
    for n in 0..count {
        let path = format!("a/{n:03}.flac");
        let (artist, album) = if analysed > 0 {
            (format!("Artist {n:03}"), format!("Album {n:03}"))
        } else if n < 3 {
            ("Ann".to_owned(), "Album".to_owned())
        } else {
            let others = ["Bob", "Cat", "Dan"];
            (others[n % 3].to_owned(), "Album".to_owned())
        };
        let tags = FileTags {
            title: Some(format!("Title {n:03}")),
            artist: Some(artist.clone()),
            artists: vec![artist.clone()],
            album: Some(album),
            album_artist: Some(artist.clone()),
            genres: vec!["Rock".to_owned()],
            year: Some(1994),
            duration: Duration::from_secs(200),
            ..FileTags::default()
        };
        let location = LocationKey {
            root: folder(VOLUME, "Music"),
            relative_path: path,
        };
        index
            .add_location(NewLocation {
                location: location.clone(),
                size: 5,
                mtime: 1,
                tags: tags.clone(),
                art: None,
            })
            .unwrap();
        index
            .attach_audio_key(KeyedLocation {
                location,
                key: AudioKey::Packets(n as u128 + 1),
                tags,
            })
            .unwrap();
        if n < analysed {
            let x = n as f64 / analysed as f64;
            let energy = vec![(-35.0 + 30.0 * x) as f32; 60];
            let stored =
                features::tests::analysis(Some((80.0 + 80.0 * x, 0.9)), energy, 2_000.0, -12.0);
            let id = AudioKey::Packets(n as u128 + 1).track_ref().id().to_owned();
            assert!(index
                .store_analysis(&id, ANALYSIS_VERSION, stored.to_json())
                .unwrap());
        }
    }
    local
        .attach_mixes_timed(
            Arc::new(Host {
                source: Arc::clone(&local),
                plays,
                analysis_on,
            }),
            Timing {
                quiet: Duration::from_millis(20),
                longest: Duration::from_millis(200),
            },
        )
        .unwrap();
    state
}

/// A page in the mix's own order.
async fn mix_page(state: &AppState, id: String, page: Page) -> Result<MixPageDto, String> {
    super::page(state, id, page, MixOrder::Mix).await
}

fn page_of(state: &AppState, id: &str, offset: u32, limit: u32, order: MixOrder) -> MixPageDto {
    block_on(super::page(
        state,
        id.to_owned(),
        Page { offset, limit },
        order,
    ))
    .unwrap()
}

fn refs(page: &MixPageDto) -> Vec<TrackRef> {
    page.items
        .items
        .iter()
        .map(|row| row.track.clone())
        .collect()
}

fn local_play(n: u128, at: i64) -> Play {
    Play {
        track: AudioKey::Packets(n).track_ref(),
        at,
        completed: true,
    }
}

#[test]
fn the_shelves_come_from_the_index_and_a_shelf_below_its_minimum_is_left_out() {
    let state = state_with("mixes-shelves", 40, Vec::new());
    let all = block_on(shelves(&state)).unwrap();
    let shelves = &all[..3];
    let listed: Vec<(&str, &str)> = shelves
        .iter()
        .map(|shelf| (shelf.id.as_str(), shelf.kind))
        .collect();
    assert_eq!(
        listed,
        [
            ("never_played", "never_played"),
            ("decade:1990", "decade"),
            ("genre:rock", "genre"),
        ],
        "no plays: nothing on repeat or to rediscover, and one scan: nothing recent"
    );
    // The artist mixes follow, those with the most tracks first while nothing was played.
    let artists: Vec<&str> = all[3..]
        .iter()
        .map(|shelf| shelf.parts.artist.as_ref().unwrap().name.as_str())
        .collect();
    assert_eq!(artists, ["Bob", "Cat", "Dan", "Ann"]);
    assert!(all[3..]
        .iter()
        .all(|shelf| shelf.kind == "artist" && shelf.picture.is_none()));
    let genre = shelves.iter().find(|shelf| shelf.kind == "genre").unwrap();
    assert_eq!(genre.parts.genre.as_deref(), Some("Rock"));
    assert_eq!(genre.track_count, 40);
    assert_eq!(genre.artists.len(), 3);
    let decade = shelves.iter().find(|shelf| shelf.kind == "decade").unwrap();
    assert_eq!(decade.parts.decade, Some(1990));
    // The wire shape the UI words: title parts as data, no sentence.
    let wire = serde_json::to_value(decade).unwrap();
    assert_eq!(wire["parts"], serde_json::json!({"decade": 1990}));
    assert_eq!(
        wire["trackCount"],
        serde_json::Value::Null,
        "snake_case on the wire"
    );
    assert_eq!(wire["track_count"], 40);

    // Genres and decades need 25 tracks; ten earn only the unplayed ones and the artists'.
    let small = state_with("mixes-small", 10, Vec::new());
    let ids: Vec<String> = block_on(super::shelves(&small))
        .unwrap()
        .into_iter()
        .filter(|shelf| shelf.kind != "artist")
        .map(|shelf| shelf.id)
        .collect();
    assert_eq!(ids, ["never_played"]);
    let tiny = state_with("mixes-tiny", 9, Vec::new());
    assert!(block_on(super::shelves(&tiny)).unwrap().is_empty());
}

#[test]
fn a_mix_pages_its_tracks_as_local_rows_and_keeps_its_order_for_the_day() {
    let state = state_with("mixes-page", 40, vec![local_play(5, NOW - 100)]);
    let page_of = |offset: u32, limit: u32| {
        block_on(mix_page(
            &state,
            "genre:rock".to_owned(),
            Page { offset, limit },
        ))
        .unwrap()
    };
    let first = page_of(0, 25);
    assert_eq!(first.mix.id, "genre:rock");
    assert_eq!(first.items.total, 40);
    assert_eq!(first.items.items.len(), 25);
    let second = page_of(25, 25);
    assert_eq!(second.items.items.len(), 15);
    let mut seen = HashSet::new();
    for row in first.items.items.iter().chain(&second.items.items) {
        assert!(row.track.is_source("local"));
        assert!(row.available, "the row carries availability: {}", row.track);
        assert!(!row.title.is_empty());
        assert!(
            seen.insert(row.track.clone()),
            "no track twice across pages"
        );
    }
    assert_eq!(seen.len(), 40);
    assert!(
        page_of(40, 25).items.items.is_empty(),
        "past the end is empty"
    );
    assert_eq!(page_of(40, 25).items.total, 40);

    // The same order on a second read the same day.
    let again = page_of(0, 25);
    let refs = |page: &MixPageDto| -> Vec<TrackRef> {
        page.items
            .items
            .iter()
            .map(|row| row.track.clone())
            .collect()
    };
    assert_eq!(refs(&first), refs(&again));
    assert!(first.mix.covers.len() <= 4);

    // The played track is not "never played".
    let never = block_on(mix_page(
        &state,
        "never_played".to_owned(),
        Page {
            offset: 0,
            limit: 100,
        },
    ))
    .unwrap();
    assert_eq!(never.items.total, 39);
}

#[test]
fn a_mix_is_at_most_the_mix_length() {
    let state = state_with("mixes-long", MIX_LENGTH + 30, Vec::new());
    let page = block_on(mix_page(
        &state,
        "genre:rock".to_owned(),
        Page {
            offset: 0,
            limit: 200,
        },
    ))
    .unwrap();
    assert_eq!(page.items.total as usize, MIX_LENGTH);
    assert_eq!(page.items.items.len(), MIX_LENGTH);
    assert_eq!(page.mix.track_count as usize, MIX_LENGTH);
}

#[test]
fn the_artist_mix_is_asked_by_ref_and_an_unknown_id_is_refused() {
    let state = state_with("mixes-artist", 12, vec![local_play(1, NOW - 5)]);
    // Ann has three tracks (the first three), one of them played.
    let ann = block_on(shelves(&state)).ok();
    assert!(ann.is_some());
    let index = state
        .sources
        .local()
        .unwrap()
        .host()
        .and_then(|host| host.index())
        .unwrap();
    let artists = oxitide_local::mixes::read(&index)
        .unwrap()
        .into_iter()
        .find(|row| row.artists.iter().any(|credit| credit.name == "Ann"))
        .unwrap()
        .artists;
    let artist_ref = ArtistRef::new("local", &artists[0].id).unwrap();
    let id = artist_mix_id(&artist_ref).unwrap();
    assert_eq!(id, format!("artist:{}", artists[0].id));

    let mix = block_on(mix_page(
        &state,
        id.clone(),
        Page {
            offset: 0,
            limit: 50,
        },
    ))
    .unwrap();
    assert_eq!(mix.mix.kind, "artist");
    assert_eq!(mix.mix.track_count, 3);
    assert_eq!(mix.mix.parts.artist.as_ref().unwrap().name, "Ann");
    assert_eq!(mix.items.items.len(), 3);
    assert_eq!(
        mix.items.items[2].track,
        AudioKey::Packets(1).track_ref(),
        "the played track is last"
    );

    // An artist with too few tracks has an empty mix, not an error.
    let bob = oxitide_local::mixes::read(&index)
        .unwrap()
        .into_iter()
        .find(|row| row.artists.iter().any(|credit| credit.name == "Bob"))
        .unwrap()
        .artists[0]
        .id
        .clone();
    let few = block_on(mix_page(
        &state_with("mixes-few", 4, Vec::new()),
        format!("artist:{bob}"),
        Page {
            offset: 0,
            limit: 50,
        },
    ));
    // `state_with("mixes-few")` has one Bob only: an empty mix for a known id shape.
    assert_eq!(few.unwrap().items.total, 0);

    // Not a mix today, a mix id past the bound, and another source's artist.
    let missing = |id: &str| {
        block_on(mix_page(
            &state,
            id.to_owned(),
            Page {
                offset: 0,
                limit: 10,
            },
        ))
    };
    assert_eq!(missing("genre:polka").unwrap_err(), unknown_mix());
    assert_eq!(missing("").unwrap_err(), unknown_mix());
    assert!(missing(&"x".repeat(MIX_ID_MAX_BYTES + 1)).is_err());
    assert!(artist_mix_id(&ArtistRef::tidal(7)).is_err());
}

#[test]
fn with_local_off_or_not_open_there_are_no_shelves_and_no_mix() {
    // No library folder and no index: the source needs setup, then is still opening.
    let state = AppState::default();
    assert!(block_on(shelves(&state)).unwrap().is_empty());
    let error = block_on(mix_page(
        &state,
        "recent".to_owned(),
        Page {
            offset: 0,
            limit: 10,
        },
    ))
    .unwrap_err();
    assert_eq!(error, unknown_mix());
    let sound = block_on(sound_shelves(&state)).unwrap();
    assert!(sound.shelves.is_empty());
    assert_eq!((sound.analysed, sound.needed), (0, 100));
}

/// The id of the `n`th track `state_analysed` wrote.
fn track_id(n: u128) -> String {
    AudioKey::Packets(n + 1).track_ref().id().to_owned()
}

#[test]
fn the_sound_shelves_come_from_the_stored_analyses() {
    // Under the minimum: no shelf, and the count for the "N of M" line.
    let few = state_analysed("mixes-sound-few", 120, Vec::new(), 60, true);
    let answer = block_on(sound_shelves(&few)).unwrap();
    assert!(answer.shelves.is_empty());
    assert_eq!((answer.analysed, answer.needed), (60, 100));

    // A played seed and 120 analysed tracks: a Similar vibe shelf, then three flow mixes.
    let played = vec![local_play(11, NOW - 100), local_play(11, NOW - 200)];
    let state = state_analysed("mixes-sound", 130, played, 120, true);
    let answer = block_on(sound_shelves(&state)).unwrap();
    assert_eq!(answer.analysed, 120);
    let ids: Vec<&str> = answer
        .shelves
        .iter()
        .map(|shelf| shelf.id.as_str())
        .collect();
    let seed = track_id(10);
    assert_eq!(
        ids,
        [
            format!("similar:{seed}").as_str(),
            "flow:calm",
            "flow:steady",
            "flow:lively"
        ]
    );
    let similar = &answer.shelves[0];
    assert_eq!(similar.kind, "similar");
    let part = similar.parts.track.as_ref().expect("the seed");
    assert_eq!(part.track, AudioKey::Packets(11).track_ref());
    assert_eq!(part.title, "Title 010");
    assert_eq!(part.artist, "Artist 010");
    assert!(similar.track_count as usize > sound::SIMILAR_MIN_NEIGHBOURS);
    assert!(similar.track_count as usize <= sound::SIMILAR_LENGTH);
    let calm = &answer.shelves[1];
    assert_eq!(calm.kind, "flow");
    assert_eq!(calm.parts.band, Some("calm"));
    assert_eq!(calm.track_count, 40);

    // The wire shape the UI reads: parts as data, snake_case.
    let wire = serde_json::to_value(&answer).unwrap();
    assert_eq!(wire["needed"], 100);
    assert_eq!(
        wire["shelves"][1]["parts"],
        serde_json::json!({"band": "calm"})
    );
    assert_eq!(
        wire["shelves"][0]["parts"]["track"],
        serde_json::json!({
            "ref": AudioKey::Packets(11).track_ref().to_string(),
            "title": "Title 010",
            "artist": "Artist 010"
        })
    );

    // Each listed shelf opens as a page.
    let page = page_of(&state, "flow:calm", 0, 100, MixOrder::Mix);
    assert_eq!(page.items.total, 40);
    assert_eq!(page.reason, None);
    let wire = serde_json::to_value(&page).unwrap();
    assert_eq!(wire["reason"], serde_json::Value::Null, "null, not missing");
}

#[test]
fn similar_vibe_pages_from_its_seed_and_says_why_it_is_empty() {
    let state = state_analysed("mixes-similar", 80, Vec::new(), 60, true);
    let similar = |n: u128| {
        block_on(super::page(
            &state,
            sound::similar_id(&track_id(n)),
            Page {
                offset: 0,
                limit: 100,
            },
            MixOrder::Mix,
        ))
    };
    let page = similar(30).unwrap();
    assert_eq!(page.mix.kind, "similar");
    assert_eq!(page.items.items[0].track, AudioKey::Packets(31).track_ref());
    assert_eq!(page.reason, None);
    assert_eq!(page.mix.parts.track.as_ref().unwrap().title, "Title 030");
    // The command's id: a local ref; another source's track is refused.
    assert_eq!(
        similar_mix_id(&AudioKey::Packets(31).track_ref()).unwrap(),
        page.mix.id
    );
    assert!(similar_mix_id(&TrackRef::tidal(7)).is_err());

    // A seed with no analysis yet: an empty page with the reason, not an error.
    let waiting = similar(70).unwrap();
    assert_eq!(waiting.reason, Some("seed_not_analysed"));
    assert_eq!(waiting.mix.track_count, 0);
    assert!(waiting.items.items.is_empty());
    assert_eq!(waiting.mix.parts.track.as_ref().unwrap().title, "Title 070");

    let off = state_analysed("mixes-similar-off", 20, Vec::new(), 10, false);
    let page = block_on(super::page(
        &off,
        sound::similar_id(&track_id(15)),
        Page {
            offset: 0,
            limit: 10,
        },
        MixOrder::Mix,
    ))
    .unwrap();
    assert_eq!(page.reason, Some("analysis_off"));
    // Ten analysed tracks are nine neighbours: too few.
    let few = block_on(super::page(
        &off,
        sound::similar_id(&track_id(3)),
        Page {
            offset: 0,
            limit: 10,
        },
        MixOrder::Mix,
    ))
    .unwrap();
    assert_eq!(few.reason, Some("too_few"));

    // A seed no longer in the library is not a mix.
    assert_eq!(
        block_on(mix_page(
            &state,
            "similar:nothing".to_owned(),
            Page {
                offset: 0,
                limit: 10
            }
        ))
        .unwrap_err(),
        unknown_mix()
    );
}

/// What the empty page's re-read relies on: the analysis job stores the seed's analysis,
/// tells nobody, and the next read of the mix has its tracks.
#[test]
fn a_similar_mix_fills_on_the_next_read_once_its_seed_is_analysed() {
    let state = state_analysed("mixes-similar-fills", 80, Vec::new(), 60, true);
    let id = sound::similar_id(&track_id(70));
    let first = page_of(&state, &id, 0, 100, MixOrder::Mix);
    assert_eq!(first.reason, Some("seed_not_analysed"));

    let index = state
        .sources
        .local()
        .and_then(|local| local.host().and_then(|host| host.index()))
        .expect("the open index");
    // The levels and tempo of the track in the middle of the analysed ones, so it has
    // neighbours.
    let stored = features::tests::analysis(Some((120.0, 0.9)), vec![-20.0_f32; 60], 2_000.0, -12.0);
    assert!(index
        .store_analysis(&track_id(70), ANALYSIS_VERSION, stored.to_json())
        .unwrap());

    let filled = page_of(&state, &id, 0, 100, MixOrder::Mix);
    assert_eq!(filled.reason, None);
    assert_eq!(
        filled.items.items[0].track,
        AudioKey::Packets(71).track_ref()
    );
}

#[test]
fn a_flow_ordered_mix_pages_the_same_order_across_pages() {
    let state = state_analysed("mixes-flow", 40, Vec::new(), 30, true);
    let whole = page_of(&state, "genre:rock", 0, 200, MixOrder::Flow);
    assert_eq!(whole.items.total, 40);
    let first = page_of(&state, "genre:rock", 0, 25, MixOrder::Flow);
    let second = page_of(&state, "genre:rock", 25, 25, MixOrder::Flow);
    let mut paged = refs(&first);
    paged.extend(refs(&second));
    assert_eq!(paged, refs(&whole), "stable across pages");
    assert_eq!(
        refs(&page_of(&state, "genre:rock", 0, 200, MixOrder::Flow)),
        refs(&whole)
    );

    // The same tracks as the mix's own order, rearranged, the unanalysed ones last in
    // the mix's order.
    let own = page_of(&state, "genre:rock", 0, 200, MixOrder::Mix);
    assert_ne!(refs(&own), refs(&whole));
    let mut a = refs(&own);
    let mut b = refs(&whole);
    a.sort();
    b.sort();
    assert_eq!(a, b);
    let analysed: HashSet<TrackRef> = (0..30)
        .map(|n| AudioKey::Packets(n + 1).track_ref())
        .collect();
    let tail: Vec<TrackRef> = refs(&whole)[30..].to_vec();
    assert!(tail.iter().all(|track| !analysed.contains(track)));
    let own_tail: Vec<TrackRef> = refs(&own)
        .into_iter()
        .filter(|track| !analysed.contains(track))
        .collect();
    assert_eq!(tail, own_tail);
    let start = refs(&own)
        .into_iter()
        .find(|track| analysed.contains(track))
        .unwrap();
    assert_eq!(
        refs(&whole)[0],
        start,
        "the mix's first analysed track starts"
    );

    // The order parameter reads as the UI sends it, and defaults to the mix's order.
    let parsed: MixOrder = serde_json::from_value(serde_json::json!("flow")).unwrap();
    assert_eq!(parsed, MixOrder::Flow);
    assert_eq!(MixOrder::default(), MixOrder::Mix);
    assert!(serde_json::from_value::<MixOrder>(serde_json::json!("shuffle")).is_err());
}

#[test]
fn the_day_start_hour_is_saved_and_checked() {
    let state = state_with("mixes-day-start", 20, Vec::new());
    assert_eq!(state.config().local.mixes_day_start_hour, 4);
    let mut saved = None;
    set_day_start_with(&state, 6, |config| {
        saved = Some(config.local.mixes_day_start_hour);
        Ok(())
    })
    .unwrap();
    assert_eq!(saved, Some(6));
    assert_eq!(state.config().local.mixes_day_start_hour, 6);
    let refused = set_day_start_with(&state, 24, |_| panic!("not saved"));
    assert!(refused.is_err());
    assert_eq!(state.config().local.mixes_day_start_hour, 6);
    // A failed save changes nothing.
    assert!(set_day_start_with(&state, 9, |_| Err("disk full".to_owned())).is_err());
    assert_eq!(state.config().local.mixes_day_start_hour, 6);
}

#[test]
fn clearing_the_service_empties_the_shelves() {
    let state = state_with("mixes-clear", 40, Vec::new());
    assert!(!block_on(shelves(&state)).unwrap().is_empty());
    state.sources.local().unwrap().mixes().unwrap().clear();
    assert!(block_on(shelves(&state)).unwrap().is_empty());
}
