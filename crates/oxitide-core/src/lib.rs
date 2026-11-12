//! Source-neutral types shared by the engine and every source (V2 spec
//! V2-D19 / V2-D24): typed refs, quality and format descriptors, ReplayGain,
//! `SourceError` and the stream plan. No I/O.

#![forbid(unsafe_code)]

pub mod error;
pub mod quality;
pub mod refs;
pub mod replay_gain;
pub mod stream;

pub use error::SourceError;
pub use quality::{AudioFormat, Quality};
pub use refs::{
    AlbumRef, ArtRef, ArtistLink, ArtistRef, PlaylistRef, Ref, RefError, RefKind, TrackRef,
};
pub use replay_gain::ReplayGain;
pub use stream::{is_he_aac, Segment, StreamPlan, StreamSource};
