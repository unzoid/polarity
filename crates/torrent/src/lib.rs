//! Torrent playback for streams the user's own add-ons return (an info hash
//! and a file index): a built-in engine, so they play with nothing else
//! installed. The chosen file is fetched in playback order and served to the
//! player over a loopback link that supports seeking.

mod engine;
pub mod hls;
pub mod magnet;
pub mod relay;
pub mod serve;
mod storage;

pub use engine::{Engine, EpisodeHint, Limits, OnStep, Opened, Options, Request, Step};
pub use hls::{
    ByteRange, HlsDescriptor, InitMap, MasterPlaylist, MediaPlaylist, MediaSegment, PlaylistType, VariantStream,
    VideoRange,
};
pub use relay::{LanGrant, MediaRelay, RelaySource, UpstreamClient, UpstreamRequest, UpstreamResponse};
