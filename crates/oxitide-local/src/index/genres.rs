//! The library's genres, as the album filter, the track filter and search see them.
//!
//! The index keeps a file's genres as one text (`"; "`-joined), as its tags say them. A genre
//! here is a reading of those texts: a value that lists several (`Pop, Rock, Metal`,
//! `Hard Rock/Heavy Metal`) counts as each of them, and one genre spelled two ways
//! (`Punk Rock`, `Punk-Rock`) is one, under its commonest spelling. The files are not
//! changed and nothing is stored: a library has few distinct texts, so they are read again
//! each time.

use std::collections::HashMap;

use oxitide_core::GenreHit;
use rusqlite::Connection;

use crate::health::{every_genre, loose_name};

/// The mark around each text in [`Genres::texts_of`]: no tag holds it.
const EDGE: char = '\u{1f}';

/// One genre and the stored texts that have it.
struct Genre {
    /// Its name without its spelling (`health::loose_name`).
    key: String,
    name: String,
    /// The tracks whose primary copy has it: the ones a track list shows.
    tracks: u32,
    texts: Vec<String>,
}

pub(super) struct Genres(Vec<Genre>);

impl Genres {
    /// Every genre a keyed location carries, by name without case.
    pub(super) fn read(connection: &Connection) -> rusqlite::Result<Self> {
        let mut statement = connection.prepare(
            "SELECT l.genre, COUNT(*), COALESCE(SUM(t.primary_location = l.id), 0)
             FROM locations l JOIN tracks t ON t.id = l.track_id
             WHERE l.genre IS NOT NULL
             GROUP BY l.genre ORDER BY l.genre",
        )?;
        let texts = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, u32>(1)?,
                    row.get::<_, u32>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Self::from_texts(texts))
    }

    /// From each distinct text, the files that have it and the tracks it is shown for.
    fn from_texts(texts: Vec<(String, u32, u32)>) -> Self {
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut genres: Vec<Genre> = Vec::new();
        let mut spellings: Vec<HashMap<String, u32>> = Vec::new();
        for (text, files, tracks) in texts {
            let names = text
                .split(';')
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .flat_map(every_genre);
            for name in names {
                let key = loose_name(&name);
                let index = *at.entry(key.clone()).or_insert_with(|| {
                    genres.push(Genre {
                        key,
                        name: String::new(),
                        tracks: 0,
                        texts: Vec::new(),
                    });
                    spellings.push(HashMap::new());
                    genres.len() - 1
                });
                *spellings[index].entry(name).or_default() += files;
                // A text can name one genre twice; its tracks count once.
                if genres[index].texts.last() != Some(&text) {
                    genres[index].texts.push(text.clone());
                    genres[index].tracks += tracks;
                }
            }
        }
        for (genre, spellings) in genres.iter_mut().zip(spellings) {
            genre.name = spellings
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                .map(|(name, _)| name)
                .unwrap_or_default();
        }
        genres.sort_by_cached_key(|genre| (genre.name.to_lowercase(), genre.name.clone()));
        Self(genres)
    }

    pub(super) fn into_names(self) -> Vec<String> {
        self.0.into_iter().map(|genre| genre.name).collect()
    }

    /// The stored texts that have the genre `name`, however it is spelled, as one parameter
    /// for [`has_genre`]; `None` when no text has it.
    pub(super) fn texts_of(&self, name: &str) -> Option<String> {
        let key = loose_name(name);
        let genre = self.0.iter().find(|genre| genre.key == key)?;
        let mut joined = String::from(EDGE);
        for text in &genre.texts {
            joined.push_str(text);
            joined.push(EDGE);
        }
        Some(joined)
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
        let mut hits: Vec<&Genre> = self
            .0
            .iter()
            .filter(|genre| genre.tracks > 0)
            .filter(|genre| {
                let own = || genre.key.split_whitespace();
                whole.iter().all(|word| own().any(|other| other == *word))
                    && own().any(|other| other.starts_with(last))
            })
            .collect();
        hits.sort_by_key(|genre| (genre.key != key, std::cmp::Reverse(genre.tracks)));
        hits.into_iter()
            .take(limit)
            .map(|genre| GenreHit {
                name: genre.name.clone(),
                tracks: genre.tracks,
            })
            .collect()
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

    fn genres(texts: &[(&str, u32)]) -> Genres {
        Genres::from_texts(
            texts
                .iter()
                .map(|(text, count)| ((*text).to_owned(), *count, *count))
                .collect(),
        )
    }

    fn hits(genres: &Genres, text: &str) -> Vec<(String, u32)> {
        genres
            .matching(text, 50)
            .into_iter()
            .map(|hit| (hit.name, hit.tracks))
            .collect()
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
            library().into_names(),
            [
                "Hard Rock",
                "Heavy Metal",
                "Metal",
                "Pop",
                "Pop Rock",
                "Punk Rock",
                "Rock",
                "Rock & Roll"
            ]
        );
    }

    #[test]
    fn a_word_finds_every_genre_that_has_it_the_exact_one_first() {
        let genres = library();
        assert_eq!(
            hits(&genres, "rock"),
            [
                ("Rock".to_owned(), 268),
                ("Hard Rock".to_owned(), 180),
                ("Punk Rock".to_owned(), 73),
                ("Pop Rock".to_owned(), 9),
                ("Rock & Roll".to_owned(), 9),
            ]
        );
        assert_eq!(
            hits(&genres, "Pop"),
            [("Pop".to_owned(), 209), ("Pop Rock".to_owned(), 9)]
        );
        // Half a word, another spelling, words in another order.
        assert_eq!(hits(&genres, "met")[0].0, "Metal");
        assert_eq!(hits(&genres, "punk-rock"), [("Punk Rock".to_owned(), 73)]);
        assert_eq!(hits(&genres, "rock and roll")[0].0, "Rock & Roll");
        assert_eq!(hits(&genres, "rock pu"), [("Punk Rock".to_owned(), 73)]);
        // Only the last word may be half typed, and it starts a word.
        assert!(hits(&genres, "ha rock").is_empty());
        assert!(hits(&genres, "ock").is_empty());
        assert!(hits(&genres, "").is_empty());
        assert!(hits(&genres, "--- !!!").is_empty());
    }

    #[test]
    fn a_genre_names_every_text_that_has_it() {
        let genres = library();
        assert_eq!(
            genres.texts_of("punk rock").as_deref(),
            Some("\u{1f}Punk Rock\u{1f}Punk-Rock\u{1f}")
        );
        assert_eq!(
            genres.texts_of("Metal").as_deref(),
            Some("\u{1f}Pop, Rock, Metal\u{1f}")
        );
        assert_eq!(genres.texts_of("Jazz"), None);
        assert_eq!(genres.texts_of(""), None);
    }

    #[test]
    fn a_genre_named_twice_in_one_text_counts_its_tracks_once() {
        let genres = genres(&[("Rock; rock", 3), ("Rock, Rock/Pop", 2)]);
        assert_eq!(hits(&genres, "rock"), [("Rock".to_owned(), 5)]);
    }
}
