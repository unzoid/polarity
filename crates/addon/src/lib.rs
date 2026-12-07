//! The Stremio addon protocol, so every existing catalog/meta/stream addon
//! works with polar unchanged.
//!
//! * [`types`] — canonical shapes the app works with.
//! * [`client`] — fetches remote addons and normalises their (loose) JSON.
//! * [`numbering`] — TMDB episodes renumbered onto IMDb's, by air date.
//! * [`probe`] — checks a stream link before the player opens it, step by step.
//! * [`pictures`] — logos and backdrops fetched for measuring, where CORS would refuse them.
//! * [`episode`] — which episode a stream's file is, checked against the one asked for.
//! * [`rank`] — parses stream titles into structured quality info and scores them,
//!   so the player can pick the best source without the user reading 40 rows.

pub mod cache;
pub mod client;
#[cfg(test)]
mod contract;
pub mod episode;
pub mod fanout;
pub mod net_guard;
pub mod numbering;
pub mod offered;
pub mod pictures;
pub mod probe;
pub mod rank;
pub mod subs;
pub mod types;

pub use client::{normalize_manifest_url, public_http_client, shared_http_client, AddonClient, AddonError};
pub use episode::WantedEpisode;
pub use fanout::{
    fan_out_streams, fan_out_subtitles, AddonHealth, CircuitStateKind, FanOutConfig, HealthConfig, StreamFanOutResult,
    StreamFanOutSnapshot, StreamJob, SubtitleBatch, SubtitleJob,
};
pub use rank::{
    prepare_asked, rank_asked, rank_prepared, rank_streams, rank_streams_filtered, Asked, RankedStream,
    StreamAccumulator, StreamFilter, StreamQuality,
};
pub use types::*;

#[cfg(test)]
pub(crate) fn block<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}
