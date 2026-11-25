//! The mixes' reads on a real index: a Local source over a temp `local.db`, tracks written
//! the way a scan writes them, and a host that reads them through `oxitide_local::mixes`.
//! No audio file, no network, no app data folder.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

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

    fn plays(&self) -> Vec<Play> {
        self.plays.clone()
    }

    fn now(&self) -> i64 {
        NOW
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
/// one artist, and has its mixes attached over `plays`.
fn state_with(name: &str, count: usize, plays: Vec<Play>) -> AppState {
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
        let artist = if n < 3 { "Ann" } else { "Bob" };
        let tags = FileTags {
            title: Some(format!("Title {n:03}")),
            artist: Some(artist.to_owned()),
            artists: vec![artist.to_owned()],
            album: Some("Album".to_owned()),
            album_artist: Some(artist.to_owned()),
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
    }
    local
        .attach_mixes_timed(
            Arc::new(Host {
                source: Arc::clone(&local),
                plays,
            }),
            Timing {
                quiet: Duration::from_millis(20),
                longest: Duration::from_millis(200),
            },
        )
        .unwrap();
    state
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
    let shelves = block_on(shelves(&state)).unwrap();
    let listed: Vec<(&str, &str)> = shelves
        .iter()
        .map(|shelf| (shelf.id.as_str(), shelf.kind))
        .collect();
    assert_eq!(
        listed,
        [
            ("recent", "recent"),
            ("never_played", "never_played"),
            ("decade:1990", "decade"),
            ("genre:rock", "genre"),
        ],
        "no plays: nothing on repeat or to rediscover"
    );
    let genre = shelves.iter().find(|shelf| shelf.kind == "genre").unwrap();
    assert_eq!(genre.parts.genre.as_deref(), Some("Rock"));
    assert_eq!(genre.track_count, 40);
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

    // Genres and decades need 25 tracks; ten earn only the other two.
    let small = state_with("mixes-small", 10, Vec::new());
    let ids: Vec<String> = block_on(super::shelves(&small))
        .unwrap()
        .into_iter()
        .map(|shelf| shelf.id)
        .collect();
    assert_eq!(ids, ["recent", "never_played"]);
    let tiny = state_with("mixes-tiny", 9, Vec::new());
    assert!(block_on(super::shelves(&tiny)).unwrap().is_empty());
}

#[test]
fn a_mix_pages_its_tracks_as_local_rows_and_keeps_its_order_for_the_day() {
    let state = state_with("mixes-page", 40, vec![local_play(5, NOW - 100)]);
    let page_of = |offset: u32, limit: u32| {
        block_on(page(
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
    let never = block_on(page(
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
    let page = block_on(page(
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

    let mix = block_on(page(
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
    let few = block_on(page(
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
        block_on(page(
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
    let error = block_on(page(
        &state,
        "recent".to_owned(),
        Page {
            offset: 0,
            limit: 10,
        },
    ))
    .unwrap_err();
    assert_eq!(error, unknown_mix());
}

#[test]
fn clearing_the_service_empties_the_shelves() {
    let state = state_with("mixes-clear", 40, Vec::new());
    assert!(!block_on(shelves(&state)).unwrap().is_empty());
    state.sources.local().unwrap().mixes().unwrap().clear();
    assert!(block_on(shelves(&state)).unwrap().is_empty());
}
