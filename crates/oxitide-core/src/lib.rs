//! Source-neutral types shared by the engine and every source (V2 spec
//! V2-D19 / V2-D24 / V2-D25): typed refs, quality and format descriptors,
//! ReplayGain, `SourceError`, the stream plan, and the source vocabulary
//! (identity, state, capabilities, summaries and the capability traits). No
//! I/O, no async runtime.

#![forbid(unsafe_code)]

pub mod error;
pub mod library;
pub mod quality;
pub mod refs;
pub mod replay_gain;
pub mod source;
pub mod stream;
pub mod summary;

pub use error::SourceError;
pub use library::{
    AlbumDetail, AlbumQuery, AlbumSort, ArtistDetail, ArtistQuery, ArtistSort, FavoriteRefs,
    Favorites, FolderEntry, GenreHit, Library, Page, Paged, Search, SearchHits, SortDirection,
    TrackQuery, TrackSort,
};
pub use quality::{AudioFormat, Quality};
pub use refs::{
    AlbumRef, ArtRef, ArtistLink, ArtistRef, PlaylistRef, Ref, RefError, RefKind, TrackRef,
};
pub use replay_gain::ReplayGain;
pub use source::{
    Capabilities, Playback, Resolved, Source, SourceActivity, SourceInfo, SourceKey,
    SourceKeyError, SourceKind, SourceState, SourceStatus,
};
pub use stream::{is_he_aac, Segment, StreamPlan, StreamSource};
pub use summary::{AlbumSummary, ArtistSummary, Metadata, TrackSummary};
