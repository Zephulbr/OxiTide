//! The library's genres, as the album filter, the track filter and search see them.
//!
//! The index keeps a file's genres as one text (`"; "`-joined), as its tags say them. A genre
//! here is a reading of those texts: a value that lists several (`Pop, Rock, Metal`,
//! `Hard Rock/Heavy Metal`) counts as each of them, and one genre spelled two ways
//! (`Punk Rock`, `Punk-Rock`) is one, under its commonest spelling. The files are not
//! changed and nothing is stored: a library has few distinct texts, so they are read again
//! each time.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use oxitide_core::GenreHit;
use rusqlite::Connection;

use crate::health::{every_genre, loose_name};

/// The mark around each text in [`Genres::texts_of`]: no tag holds it.
const EDGE: char = '\u{1f}';

struct Genre {
    /// Its name without its spelling (`health::loose_name`).
    key: String,
    name: String,
}

/// One distinct genre text of the index and what carries it.
struct Text {
    text: String,
    /// The genres it stands for, as places in [`Genres::genres`], each once.
    genres: Vec<usize>,
    files: u32,
    /// The tracks whose primary copy has it: the ones a track list shows.
    tracks: u32,
    albums: Vec<String>,
    /// The artists of its files, each with whether the artist list has them by default.
    artists: Vec<(String, bool)>,
}

/// One row of the read: the files of one album (or of none) with one genre text.
struct Row {
    text: String,
    album: Option<String>,
    files: u32,
    tracks: u32,
}

/// One artist of the files with one genre text.
pub(super) struct ArtistRow {
    pub(super) text: String,
    pub(super) artist: String,
    /// Whether the artist list has them without the track artists.
    pub(super) listed: bool,
}

pub(super) struct Genres {
    /// By name without case.
    genres: Vec<Genre>,
    texts: Vec<Text>,
    /// Whether the texts know their artists ([`Genres::with_artists`]).
    artists_read: bool,
}

impl Genres {
    /// Every genre a keyed location carries.
    pub(super) fn read(connection: &Connection) -> rusqlite::Result<Self> {
        let mut statement = connection.prepare(
            "SELECT l.genre, l.album_id, COUNT(*), COALESCE(SUM(t.primary_location = l.id), 0)
             FROM locations l JOIN tracks t ON t.id = l.track_id
             WHERE l.genre IS NOT NULL
             GROUP BY l.genre, l.album_id ORDER BY l.genre",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok(Row {
                    text: row.get(0)?,
                    album: row.get(1)?,
                    files: row.get(2)?,
                    tracks: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Self::from_rows(rows))
    }

    fn from_rows(rows: Vec<Row>) -> Self {
        let mut texts: Vec<Text> = Vec::new();
        for row in rows {
            if texts.last().map(|last| &last.text) != Some(&row.text) {
                texts.push(Text {
                    text: row.text,
                    genres: Vec::new(),
                    files: 0,
                    tracks: 0,
                    albums: Vec::new(),
                    artists: Vec::new(),
                });
            }
            if let Some(text) = texts.last_mut() {
                text.files += row.files;
                text.tracks += row.tracks;
                text.albums.extend(row.album);
            }
        }

        let mut at: HashMap<String, usize> = HashMap::new();
        let mut spellings: Vec<(String, HashMap<String, u32>)> = Vec::new();
        for text in &mut texts {
            let names = text
                .text
                .split(';')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .flat_map(every_genre);
            for name in names {
                let key = loose_name(&name);
                let place = *at.entry(key.clone()).or_insert_with(|| {
                    spellings.push((key, HashMap::new()));
                    spellings.len() - 1
                });
                *spellings[place].1.entry(name).or_default() += text.files;
                if !text.genres.contains(&place) {
                    text.genres.push(place);
                }
            }
        }
        let genres: Vec<Genre> = spellings
            .into_iter()
            .map(|(key, spellings)| Genre {
                key,
                name: spellings
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                    .map(|(name, _)| name)
                    .unwrap_or_default(),
            })
            .collect();
        Self {
            genres,
            texts,
            artists_read: false,
        }
    }

    /// Adds who the files are by, which takes a read of its own: only the filters' counts need it.
    pub(super) fn with_artists(mut self, rows: Vec<ArtistRow>) -> Self {
        let mut at: HashMap<String, Vec<(String, bool)>> = HashMap::new();
        for row in rows {
            at.entry(row.text)
                .or_default()
                .push((row.artist, row.listed));
        }
        for text in &mut self.texts {
            text.artists = at.remove(&text.text).unwrap_or_default();
        }
        self.artists_read = true;
        self
    }

    /// The places of `names`, however they are spelled; `None` when one is no genre here.
    /// Blank names ask for nothing.
    fn places(&self, names: &[String]) -> Option<Vec<usize>> {
        names
            .iter()
            .filter(|name| !name.trim().is_empty())
            .map(|name| {
                let key = loose_name(name);
                self.genres.iter().position(|genre| genre.key == key)
            })
            .collect()
    }

    fn texts_with<'a>(&'a self, places: &'a [usize]) -> impl Iterator<Item = &'a Text> {
        self.texts
            .iter()
            .filter(move |text| places.iter().all(|place| text.genres.contains(place)))
    }

    /// The genres of what has every genre of `within` (all of them for none), without those
    /// themselves: by name without case, each with how many tracks, albums and artists then
    /// have it too.
    pub(super) fn hits(&self, within: &[String]) -> Vec<GenreHit> {
        let mut hits: Vec<GenreHit> = self.counted(within).into_iter().map(|(_, h)| h).collect();
        hits.sort_by_cached_key(|hit| (hit.name.to_lowercase(), hit.name.clone()));
        hits
    }

    fn counted(&self, within: &[String]) -> Vec<(&str, GenreHit)> {
        let Some(places) = self.places(within) else {
            return Vec::new();
        };
        let mut tracks = vec![0_u32; self.genres.len()];
        let mut albums: Vec<HashSet<&str>> = vec![HashSet::new(); self.genres.len()];
        let mut artists: Vec<HashSet<&str>> = vec![HashSet::new(); self.genres.len()];
        let mut listed: Vec<HashSet<&str>> = vec![HashSet::new(); self.genres.len()];
        for text in self.texts_with(&places) {
            for &place in &text.genres {
                tracks[place] += text.tracks;
                albums[place].extend(text.albums.iter().map(String::as_str));
                for (artist, by_default) in &text.artists {
                    artists[place].insert(artist);
                    if *by_default {
                        listed[place].insert(artist);
                    }
                }
            }
        }
        let number = |set: &HashSet<&str>| u32::try_from(set.len()).unwrap_or(u32::MAX);
        self.genres
            .iter()
            .enumerate()
            .filter(|(place, _)| !places.contains(place) && tracks[*place] > 0)
            .map(|(place, genre)| {
                let hit = GenreHit {
                    name: genre.name.clone(),
                    tracks: tracks[place],
                    albums: number(&albums[place]),
                    artists: self.artists_read.then(|| number(&listed[place])),
                    all_artists: self.artists_read.then(|| number(&artists[place])),
                };
                (genre.key.as_str(), hit)
            })
            .collect()
    }

    /// The stored texts that have every genre of `names`, as one parameter for [`has_genre`];
    /// `None` when there is none.
    pub(super) fn texts_of(&self, names: &[String]) -> Option<String> {
        let places = self.places(names)?;
        let mut joined = String::from(EDGE);
        for text in self.texts_with(&places) {
            joined.push_str(&text.text);
            joined.push(EDGE);
        }
        (joined.len() > EDGE.len_utf8()).then_some(joined)
    }

    /// Every genre's name with the tracks that have it.
    pub(super) fn names(&self) -> Vec<(String, u32)> {
        self.counted(&[])
            .into_iter()
            .map(|(_, hit)| (hit.name, hit.tracks))
            .collect()
    }

    /// The genres with every word of `text` in their name, the last one as far as it is typed:
    /// the genre of that very name first, then those on the most tracks.
    pub(super) fn matching(&self, text: &str, limit: usize) -> Vec<GenreHit> {
        let key = loose_name(text);
        let words: Vec<&str> = key.split_whitespace().collect();
        let Some((last, whole)) = words.split_last() else {
            return Vec::new();
        };
        if !key.chars().any(char::is_alphanumeric) {
            return Vec::new();
        }
        let mut hits = self.counted(&[]);
        hits.retain(|(own, _)| {
            let has = |found: &dyn Fn(&str) -> bool| own.split_whitespace().any(found);
            whole.iter().all(|word| has(&|other| other == *word))
                && has(&|other| other.starts_with(last))
        });
        hits.sort_by_cached_key(|(own, hit)| (*own != key, Reverse(hit.tracks), hit.name.clone()));
        hits.into_iter().take(limit).map(|(_, hit)| hit).collect()
    }
}

/// Whether the genre text in `column` is one of [`Genres::texts_of`]'s, bound to `:genres`;
/// true when that is null.
pub(super) fn has_genre(column: &str) -> String {
    format!("(:genres IS NULL OR instr(:genres, char(31) || {column} || char(31)) > 0)")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each text on that many tracks of one album of its own.
    fn genres(texts: &[(&str, u32)]) -> Genres {
        let mut rows: Vec<Row> = texts
            .iter()
            .map(|(text, count)| Row {
                text: (*text).to_owned(),
                album: Some(format!("album of {text}")),
                files: *count,
                tracks: *count,
            })
            .collect();
        rows.sort_by(|a, b| a.text.cmp(&b.text));
        Genres::from_rows(rows)
    }

    fn named(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn pairs(hits: Vec<GenreHit>) -> Vec<(String, u32)> {
        hits.into_iter().map(|hit| (hit.name, hit.tracks)).collect()
    }

    fn found(genres: &Genres, text: &str) -> Vec<(String, u32)> {
        pairs(genres.matching(text, 50))
    }

    fn pair(name: &str, tracks: u32) -> (String, u32) {
        (name.to_owned(), tracks)
    }

    fn library() -> Genres {
        genres(&[
            ("Hard Rock", 154),
            ("Hard Rock/Heavy Metal", 26),
            ("Pop, Rock", 104),
            ("Pop, Rock, Metal", 105),
            ("Punk Rock", 49),
            ("Punk-Rock", 24),
            ("Rock", 59),
            ("Rock & Roll; Pop Rock", 9),
        ])
    }

    #[test]
    fn a_list_counts_as_each_of_its_genres_and_a_spelling_as_one() {
        assert_eq!(
            pairs(library().hits(&[])),
            [
                pair("Hard Rock", 180),
                pair("Heavy Metal", 26),
                pair("Metal", 105),
                pair("Pop", 209),
                pair("Pop Rock", 9),
                pair("Punk Rock", 73),
                pair("Rock", 268),
                pair("Rock & Roll", 9),
            ]
        );
    }

    #[test]
    fn albums_are_counted_once_however_many_of_their_texts_have_the_genre() {
        let row = |text: &str, album: Option<&str>, tracks| Row {
            text: text.to_owned(),
            album: album.map(str::to_owned),
            files: 2,
            tracks,
        };
        let genres = Genres::from_rows(vec![
            row("Pop, Rock", Some("one"), 2),
            row("Rock", None, 2),
            row("Rock", Some("one"), 2),
            row("Rock", Some("two"), 1),
            // Only second copies of tracks that are listed elsewhere.
            row("Zydeco", Some("three"), 0),
        ]);
        let hits = genres.hits(&[]);
        let rock = hits.iter().find(|hit| hit.name == "Rock").unwrap();
        assert_eq!((rock.tracks, rock.albums), (7, 2));
        assert!(hits.iter().all(|hit| hit.name != "Zydeco"));
    }

    #[test]
    fn artists_are_counted_once_and_apart_from_those_only_on_tracks() {
        let by = |text: &str, artist: &str, listed| ArtistRow {
            text: text.to_owned(),
            artist: artist.to_owned(),
            listed,
        };
        let genres = genres(&[("Pop, Rock", 2), ("Rock", 3)]).with_artists(vec![
            by("Pop, Rock", "band", true),
            by("Rock", "band", true),
            by("Rock", "guest", false),
            // On a text that is gone by now.
            by("Jazz", "trio", true),
        ]);
        let count = |within: &[&str], name: &str| {
            genres
                .hits(&named(within))
                .into_iter()
                .find(|hit| hit.name == name)
                .map(|hit| (hit.artists.unwrap(), hit.all_artists.unwrap()))
        };
        assert_eq!(count(&[], "Rock"), Some((1, 2)));
        assert_eq!(count(&[], "Pop"), Some((1, 1)));
        assert_eq!(count(&["pop"], "Rock"), Some((1, 1)));
        assert_eq!(count(&[], "Jazz"), None);
        // A search reads the genres without them.
        assert_eq!(library().matching("jazz rock", 5), []);
        assert_eq!(library().matching("metal", 5)[0].artists, None);
    }

    #[test]
    fn within_a_genre_only_what_goes_with_it_is_left() {
        let genres = library();
        assert_eq!(
            pairs(genres.hits(&named(&["rock"]))),
            [pair("Metal", 105), pair("Pop", 209)]
        );
        assert_eq!(
            pairs(genres.hits(&named(&["Rock", "Metal"]))),
            [pair("Pop", 105)]
        );
        assert!(genres.hits(&named(&["Punk-Rock"])).is_empty());
        assert!(genres.hits(&named(&["Polka"])).is_empty());
        assert_eq!(genres.hits(&named(&["  "])).len(), 8);
    }

    #[test]
    fn a_word_finds_every_genre_that_has_it_the_exact_one_first() {
        let genres = library();
        assert_eq!(
            found(&genres, "rock"),
            [
                pair("Rock", 268),
                pair("Hard Rock", 180),
                pair("Punk Rock", 73),
                pair("Pop Rock", 9),
                pair("Rock & Roll", 9),
            ]
        );
        assert_eq!(
            found(&genres, "Pop"),
            [pair("Pop", 209), pair("Pop Rock", 9)]
        );
        // Half a word, another spelling, words in another order.
        assert_eq!(found(&genres, "met")[0].0, "Metal");
        assert_eq!(found(&genres, "punk-rock"), [pair("Punk Rock", 73)]);
        assert_eq!(found(&genres, "rock and roll")[0].0, "Rock & Roll");
        assert_eq!(found(&genres, "rock pu"), [pair("Punk Rock", 73)]);
        // Only the last word may be half typed, and it starts a word.
        assert!(found(&genres, "ha rock").is_empty());
        assert!(found(&genres, "ock").is_empty());
        assert!(found(&genres, "").is_empty());
        assert!(found(&genres, "--- !!!").is_empty());
    }

    #[test]
    fn the_texts_of_some_genres_are_those_that_have_them_all() {
        let genres = library();
        assert_eq!(
            genres.texts_of(&named(&["punk rock"])).as_deref(),
            Some("\u{1f}Punk Rock\u{1f}Punk-Rock\u{1f}")
        );
        assert_eq!(
            genres.texts_of(&named(&["Pop", "metal"])).as_deref(),
            Some("\u{1f}Pop, Rock, Metal\u{1f}")
        );
        assert_eq!(genres.texts_of(&named(&["Punk Rock", "Metal"])), None);
        assert_eq!(genres.texts_of(&named(&["Jazz"])), None);
    }

    #[test]
    fn a_genre_named_twice_in_one_text_counts_its_tracks_once() {
        let genres = genres(&[("Rock; rock", 3), ("Rock, Rock/Pop", 2)]);
        assert_eq!(found(&genres, "rock"), [pair("Rock", 5)]);
    }
}
