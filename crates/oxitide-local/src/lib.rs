//! The Local source (V2 spec §4.1): library folders on internal and removable
//! drives, content-derived track ids, a rebuildable SQLite index, tags and
//! artwork.

mod base32;
#[cfg(test)]
mod test_dirs;

pub mod analysis;
pub mod audio_key;
pub mod catalog;
pub mod db;
pub mod embedded_lyrics;
pub mod health;
pub mod index;
pub mod mixes;
pub mod scan;
pub mod tag_write;
pub mod tags;
pub mod volume;
