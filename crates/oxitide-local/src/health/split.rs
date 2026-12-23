//! Whether files that share a folder and an album title are one album.
//!
//! In a library with a folder per album the folder answers it. In a *flat* folder, one
//! that holds several albums, it does not: two bands' "Greatest Hits" side by side share
//! the folder and the title. There the files themselves have to say so, by the artist
//! they name and by their track numbers, and a fix never writes one artist's name to
//! another artist's file.

use std::collections::{HashMap, HashSet};

use super::load::File;
use super::names::loose;

/// The folders whose files all carry one album title: there the folder is the album.
pub(super) struct Folders {
    one_album: HashSet<String>,
}

impl Folders {
    /// Files with no album title are not looked at: they are reported on their own.
    pub fn new(files: &[File]) -> Self {
        // `None` once a second title was met.
        let mut titles: HashMap<String, Option<String>> = HashMap::new();
        for file in files {
            let Some(title) = file.album_title_text().map(loose) else {
                continue;
            };
            titles
                .entry(file.folder_key())
                .and_modify(|seen| {
                    if seen.as_ref().is_some_and(|seen| *seen != title) {
                        *seen = None;
                    }
                })
                .or_insert(Some(title));
        }
        Self {
            one_album: titles
                .into_iter()
                .filter_map(|(folder, title)| title.map(|_| folder))
                .collect(),
        }
    }

    /// Whether `folder` (a [`File::folder_key`]) holds one album and nothing else.
    pub fn is_one_album(&self, folder: &str) -> bool {
        self.one_album.contains(folder)
    }
}

/// `files` parted by the artist they name: two files are in one part when they share an
/// album artist or a first track artist, or one's album artist is the other's track
/// artist, directly or through other files. The parts, and the files in each, keep their
/// order.
pub(super) fn by_artist<'a>(files: &[&'a File]) -> Vec<Vec<&'a File>> {
    let mut parent: Vec<usize> = (0..files.len()).collect();
    let mut named: HashMap<String, usize> = HashMap::new();
    for (at, file) in files.iter().enumerate() {
        for name in names(file) {
            match named.get(&name) {
                Some(&other) => {
                    let (a, b) = (root(&parent, at), root(&parent, other));
                    parent[a.max(b)] = a.min(b);
                }
                None => {
                    named.insert(name, at);
                }
            }
        }
    }
    let mut at: HashMap<usize, usize> = HashMap::new();
    let mut parts: Vec<Vec<&File>> = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let part = *at.entry(root(&parent, index)).or_insert_with(|| {
            parts.push(Vec::new());
            parts.len() - 1
        });
        parts[part].push(file);
    }
    parts
}

fn root(parent: &[usize], mut at: usize) -> usize {
    while parent[at] != at {
        at = parent[at];
    }
    at
}

/// The names that tie a file to others. A file of a "Various Artists" album says nothing
/// by its track artist: that artist's own albums are not this one.
fn names(file: &File) -> Vec<String> {
    let album_artist = file.album_artist_loose();
    let various = album_artist == "various artists";
    let mut names = Vec::new();
    if !album_artist.is_empty() {
        names.push(album_artist);
    }
    if !various {
        names.extend(file.first_artist());
    }
    names
}

/// Whether two of `parts` both have a file with the same disc and track number: then they
/// are two albums (or one that needs a person to look at it), not one split in two.
pub(super) fn numbers_clash<'f, 'a: 'f>(parts: impl IntoIterator<Item = &'f [&'a File]>) -> bool {
    let mut taken: HashMap<(u32, u32), usize> = HashMap::new();
    for (part, files) in parts.into_iter().enumerate() {
        for file in files {
            let Some(number) = file.track_number else {
                continue;
            };
            if *taken.entry((file.disc(), number)).or_insert(part) != part {
                return true;
            }
        }
    }
    false
}
