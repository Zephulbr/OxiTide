//! M3U8 import and export of OxiTide playlists (V2-D22): the commands' logic, with the
//! native dialogs behind a trait so the tests run without a window.
//!
//! **Export** reads the playlist, asks for the file, resolves each local entry to its primary
//! copy's path (one OS query per library folder, not per entry), and writes the file
//! atomically to the chosen path. Every other entry becomes a comment that says why it has
//! no file.
//!
//! **Import** asks for the file, reads and parses it, and resolves every path to a local
//! track: by location first (the path inside a library folder), then by audio key (the
//! file's content, so a file moved out of its folder is still found). Everything that can
//! refuse happens before the `m3u-import` backup set, which is taken on a plain thread
//! (V2-D23) before the playlist is created; a refused backup creates nothing. The misses
//! are returned to the UI and never logged: a playlist file names the user's files.

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::SystemTime;

use oxitide_audio::queue::QueueItem;
use oxitide_core::{Metadata, Page, PlaylistRef, TrackRef, TrackSummary};
use oxitide_local::audio_key::{audio_key, LOCAL_SOURCE_KEY};
use oxitide_local::index::LocalLocation;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use super::local::{blocking, LocalSource};
use crate::library::admin::{self, on_plain_thread};
use crate::library::backup::Reason;
use crate::library::m3u8::{self, ExportEntry, Place, Target, Unusable, Why};
use crate::library::playlists::{self, EntryDto, Notify, PlaylistDto};
use crate::library::{Layout, Library};

/// How many entries one read of the playlist takes.
const READ_PAGE: u32 = 1000;
/// The audio files the library indexes (V2-D9), by extension. The key step only reads a
/// file of one of these types.
const AUDIO_EXTENSIONS: [&str; 8] = ["flac", "mp3", "m4a", "wav", "aiff", "aif", "ogg", "oga"];

type Picked<'a> = Pin<Box<dyn Future<Output = Option<PathBuf>> + Send + 'a>>;

/// The native file dialogs of import and export. The app shows them through the dialog
/// plugin, called from Rust; the webview never names a path. Tests answer with a fixed
/// choice.
pub trait PlaylistFiles: Send + Sync {
    /// The playlist file the user chose to read, or `None` when the dialog was cancelled.
    fn pick_open(&self) -> Picked<'_>;
    /// The file the user chose to write (`file_name` is the suggestion), or `None` when
    /// the dialog was cancelled.
    fn pick_save(&self, file_name: &str) -> Picked<'_>;
}

/// The dialogs the app shows.
pub struct NativePlaylistFiles(pub AppHandle);

impl NativePlaylistFiles {
    fn dialog(&self) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
        let mut dialog = self
            .0
            .dialog()
            .file()
            .add_filter("M3U8 playlist", &["m3u8", "m3u"]);
        if let Some(window) = self.0.get_webview_window("main") {
            dialog = dialog.set_parent(&window);
        }
        dialog
    }
}

impl PlaylistFiles for NativePlaylistFiles {
    fn pick_open(&self) -> Picked<'_> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.dialog().pick_file(move |choice| {
            let _ = reply.send(choice.and_then(|path| path.into_path().ok()));
        });
        Box::pin(async move { answer.await.ok().flatten() })
    }

    fn pick_save(&self, file_name: &str) -> Picked<'_> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.dialog()
            .set_file_name(file_name)
            .save_file(move |choice| {
                let _ = reply.send(choice.and_then(|path| path.into_path().ok()));
            });
        Box::pin(async move { answer.await.ok().flatten() })
    }
}

/// What an export wrote: the file's name (never its folder), and how many entries became
/// paths and how many became comments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExportReportDto {
    pub file_name: String,
    pub files: u32,
    pub comments: u32,
}

/// One entry of a playlist file that did not become a track. The UI shows it; nothing logs
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportMissDto {
    /// The line in the file, counting from 1.
    pub line: u32,
    /// The `#EXTINF` label, when the file had one.
    pub label: Option<String>,
    /// The line as written.
    pub text: String,
    /// A stable code: `remote`, `url`, `path`, `not_found`, `unsupported`, `unreadable`,
    /// `not_in_library`.
    pub reason: &'static str,
}

/// What an import did. `playlist` is `None` when no entry could be resolved: nothing was
/// created and no backup was taken.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportReportDto {
    pub playlist: Option<PlaylistDto>,
    /// The entries now in the playlist.
    pub added: u32,
    /// The entries the file listed.
    pub total: u32,
    pub misses: Vec<ImportMissDto>,
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// A playlist as the export reads it: its name and every entry, in order.
async fn read_all(
    library: &Library,
    id: &PlaylistRef,
) -> Result<(PlaylistDto, Vec<EntryDto>), String> {
    let mut entries: Vec<EntryDto> = Vec::new();
    loop {
        let detail = playlists::get(
            library,
            id,
            Page {
                offset: u32::try_from(entries.len()).unwrap_or(u32::MAX),
                limit: READ_PAGE,
            },
        )
        .await?;
        let read = detail.entries.items.len();
        entries.extend(detail.entries.items);
        let done =
            read == 0 || u32::try_from(entries.len()).unwrap_or(u32::MAX) >= detail.entries.total;
        if done {
            return Ok((detail.playlist, entries));
        }
    }
}

/// Where each entry of an export goes: its primary copy's path while the file is there,
/// else a comment that says why not.
async fn places(source: Option<&Arc<LocalSource>>, entries: &[EntryDto]) -> Vec<Place> {
    let mut places: Vec<Option<Place>> = entries
        .iter()
        .map(|entry| {
            if entry.track.source() == LOCAL_SOURCE_KEY {
                None
            } else if entry.track.tidal_id().is_some() {
                Some(Place::Comment(Why::Streamed))
            } else {
                Some(Place::Comment(Why::OtherSource))
            }
        })
        .collect();

    // The primary copy of each distinct local track, read from the index.
    let library = source.and_then(|source| source.library().ok());
    let mut copies: HashMap<String, Option<LocalLocation>> = HashMap::new();
    if let Some(library) = &library {
        for (entry, place) in entries.iter().zip(&places) {
            if place.is_some() || copies.contains_key(entry.track.as_str()) {
                continue;
            }
            let found = match library.catalog.track_copies(&entry.track).await {
                Ok(Some(track)) => track
                    .locations
                    .iter()
                    .find(|location| location.primary)
                    .or_else(|| track.locations.first())
                    .cloned(),
                _ => None,
            };
            copies.insert(entry.track.as_str().to_owned(), found);
        }
    }

    // One pass over the files: each root is asked once, then each file is looked at.
    let order: Vec<(String, LocalLocation)> = copies
        .iter()
        .filter_map(|(track, copy)| copy.clone().map(|copy| (track.clone(), copy)))
        .collect();
    let mut resolved: HashMap<String, Place> = HashMap::new();
    if let Some(library) = library.filter(|_| !order.is_empty()) {
        let answered = blocking(move || {
            let locations: Vec<LocalLocation> =
                order.iter().map(|(_, location)| location.clone()).collect();
            let paths = library.catalog.files_of(&locations);
            order
                .into_iter()
                .zip(paths)
                .map(|((track, _), path)| {
                    let place = match path {
                        None => Place::Comment(Why::DriveAway),
                        Some(path) if !path.is_file() => Place::Comment(Why::Missing),
                        Some(path) => match path.to_str() {
                            Some(text) if !text.contains(['\n', '\r']) => {
                                Place::File(text.to_owned())
                            }
                            _ => Place::Comment(Why::NotText),
                        },
                    };
                    (track, place)
                })
                .collect::<Vec<_>>()
        })
        .await;
        resolved.extend(answered.unwrap_or_default());
    }

    entries
        .iter()
        .zip(places.iter_mut())
        .map(|(entry, place)| {
            place.take().unwrap_or_else(|| {
                resolved
                    .get(entry.track.as_str())
                    .cloned()
                    .unwrap_or(Place::Comment(Why::NotInLibrary))
            })
        })
        .collect()
}

/// Exports an OxiTide playlist to an M3U8 file the user chooses. `None` when the dialog is
/// cancelled; the file is written only after it has been chosen, and only to that path.
pub async fn export(
    source: Option<Arc<LocalSource>>,
    library: &Library,
    files: &dyn PlaylistFiles,
    id: &PlaylistRef,
) -> Result<Option<ExportReportDto>, String> {
    // A playlist that does not exist is refused before a dialog opens.
    let (playlist, entries) = read_all(library, id).await?;
    let Some(target) = files
        .pick_save(&m3u8::default_file_name(&playlist.name))
        .await
    else {
        return Ok(None);
    };
    let places = places(source.as_ref(), &entries).await;
    let rows: Vec<ExportEntry> = entries
        .iter()
        .zip(places)
        .map(|(entry, place)| ExportEntry {
            seconds: entry.snapshot.duration_secs,
            artist: entry.snapshot.artist.clone(),
            title: entry.snapshot.title.clone(),
            place,
        })
        .collect();
    let written = rows
        .iter()
        .filter(|row| matches!(row.place, Place::File(_)))
        .count();
    let text = m3u8::render(&playlist.name, &rows);
    let file_name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    blocking(move || m3u8::write_atomic(&target, text.as_bytes()))
        .await?
        .map_err(|_| {
            "the playlist file could not be written: check that its folder exists and can be written to"
                .to_owned()
        })?;
    Ok(Some(ExportReportDto {
        file_name,
        files: u32::try_from(written).unwrap_or(u32::MAX),
        comments: u32::try_from(rows.len() - written).unwrap_or(u32::MAX),
    }))
}

/// The track a file's content names: `Err` carries the miss reason.
fn key_track(path: &Path) -> Result<TrackRef, &'static str> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err("not_found"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err("not_found"),
        Err(_) => return Err("unreadable"),
    }
    if !is_audio(path) {
        return Err("unsupported");
    }
    // A file whose audio cannot be read to the end has no key: the scan gives it one made
    // of its tags, and a playlist file carries none, so it is a miss here.
    audio_key(path)
        .map(|key| key.track_ref())
        .map_err(|_| "unreadable")
}

/// The queue item a local track's summary makes (the shape of the UI's `rowToQueueItem`).
fn item_of(summary: TrackSummary) -> QueueItem {
    QueueItem {
        track_id: summary.track,
        title: summary.title,
        artist: summary.artist,
        album: summary.album.unwrap_or_default(),
        duration_secs: summary.duration_secs,
        cover: summary.art,
        artist_refs: summary.artists,
        album_id: summary.album_ref,
        autoplay: false,
        ordinal: None,
    }
}

fn miss(entry: &m3u8::Entry, reason: &'static str) -> ImportMissDto {
    ImportMissDto {
        line: entry.line,
        label: entry.label.clone(),
        text: entry.text.clone(),
        reason,
    }
}

/// The entries of a playlist file as local tracks, in order, and the ones that are not.
async fn resolve(
    source: &Arc<LocalSource>,
    entries: &[m3u8::Entry],
) -> Result<(Vec<QueueItem>, Vec<ImportMissDto>), String> {
    let library = source.library().map_err(|error| error.to_string())?;

    // 1. By location: the path inside a library folder.
    let paths: Vec<(usize, PathBuf)> = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| match &entry.target {
            Target::File(path) => Some((index, path.clone())),
            Target::Unusable(_) => None,
        })
        .collect();
    let lookup = source.lookup();
    let by_location = {
        let library = Arc::clone(&library);
        let only: Vec<PathBuf> = paths.iter().map(|(_, path)| path.clone()).collect();
        blocking(move || library.catalog.locations_of(lookup.as_ref(), &only)).await?
    };
    let located: Vec<(usize, oxitide_local::index::LocationKey)> = paths
        .iter()
        .zip(by_location)
        .filter_map(|((index, _), key)| key.map(|key| (*index, key)))
        .collect();
    let tracks = library
        .catalog
        .tracks_at(located.iter().map(|(_, key)| key.clone()).collect())
        .await
        .map_err(|error| error.to_string())?;
    let mut candidate: Vec<Option<TrackRef>> = vec![None; entries.len()];
    for ((index, _), track) in located.iter().zip(tracks) {
        candidate[*index] = track;
    }

    // 2. By audio key: the file itself, for what the location did not find.
    let unmatched: Vec<(usize, PathBuf)> = paths
        .into_iter()
        .filter(|(index, _)| candidate[*index].is_none())
        .collect();
    let mut reason: HashMap<usize, &'static str> = HashMap::new();
    if !unmatched.is_empty() {
        let keyed = blocking(move || {
            let mut by_path: HashMap<PathBuf, Result<TrackRef, &'static str>> = HashMap::new();
            unmatched
                .into_iter()
                .map(|(index, path)| {
                    let answer = by_path
                        .entry(path.clone())
                        .or_insert_with(|| key_track(&path))
                        .clone();
                    (index, answer)
                })
                .collect::<Vec<_>>()
        })
        .await?;
        for (index, answer) in keyed {
            match answer {
                Ok(track) => candidate[index] = Some(track),
                Err(why) => {
                    reason.insert(index, why);
                }
            }
        }
    }

    // 3. Only a track the index holds counts. The summaries are the snapshots.
    let mut distinct: Vec<TrackRef> = Vec::new();
    let mut seen: HashMap<String, ()> = HashMap::new();
    for track in candidate.iter().flatten() {
        if seen.insert(track.as_str().to_owned(), ()).is_none() {
            distinct.push(track.clone());
        }
    }
    let summaries = if distinct.is_empty() {
        Vec::new()
    } else {
        Metadata::track_summaries(source.as_ref(), &distinct)
            .await
            .map_err(|error| error.to_string())?
    };
    let known: HashMap<String, TrackSummary> = distinct
        .iter()
        .zip(summaries)
        .filter_map(|(track, summary)| Some((track.as_str().to_owned(), summary?)))
        .collect();

    let mut items = Vec::new();
    let mut misses = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if let Target::Unusable(why) = &entry.target {
            misses.push(miss(
                entry,
                match why {
                    Unusable::Remote => "remote",
                    Unusable::Url => "url",
                    Unusable::Path => "path",
                },
            ));
            continue;
        }
        let summary = candidate[index]
            .as_ref()
            .and_then(|track| known.get(track.as_str()));
        match summary {
            Some(summary) => items.push(item_of(summary.clone())),
            None => misses.push(miss(
                entry,
                reason.get(&index).copied().unwrap_or("not_in_library"),
            )),
        }
    }
    Ok((items, misses))
}

/// Imports an M3U8 file the user chooses as a new OxiTide playlist. `None` when the dialog
/// is cancelled. Everything that can refuse comes before the backup, and the backup comes
/// before anything is created.
pub async fn import(
    source: &Arc<LocalSource>,
    library: &Arc<Library>,
    layout: &Layout,
    notify: Notify<'_>,
    files: &dyn PlaylistFiles,
) -> Result<Option<ImportReportDto>, String> {
    let Some(file) = files.pick_open().await else {
        return Ok(None);
    };
    let read_from = file.clone();
    let (parsed, name) = blocking(move || -> Result<(m3u8::Parsed, String), String> {
        let unreadable = |_: std::io::Error| "the playlist file could not be read".to_owned();
        let size = fs::metadata(&read_from).map_err(unreadable)?.len();
        if size > m3u8::MAX_BYTES {
            return Err(m3u8::ParseError::TooLarge.message());
        }
        let bytes = fs::read(&read_from).map_err(unreadable)?;
        let folder = read_from.parent().unwrap_or_else(|| Path::new("."));
        let parsed =
            m3u8::parse(&m3u8::decode(&bytes), folder).map_err(m3u8::ParseError::message)?;
        let name = m3u8::playlist_name(&parsed, &read_from);
        Ok((parsed, name))
    })
    .await??;
    if parsed.entries.is_empty() {
        return Err("that playlist file lists no tracks".to_owned());
    }
    let total = u32::try_from(parsed.entries.len()).unwrap_or(u32::MAX);
    let (items, misses) = resolve(source, &parsed.entries).await?;
    if items.is_empty() {
        return Ok(Some(ImportReportDto {
            playlist: None,
            added: 0,
            total,
            misses,
        }));
    }
    let added = u32::try_from(items.len()).unwrap_or(u32::MAX);
    let taken = layout.clone();
    on_plain_thread(move || admin::take_set_at(&taken, Reason::M3uImport, SystemTime::now()))
        .await??;
    let playlist = playlists::create(library, notify, &name, "", items).await?;
    Ok(Some(ImportReportDto {
        playlist: Some(playlist),
        added,
        total,
        misses,
    }))
}

#[cfg(test)]
mod tests;
