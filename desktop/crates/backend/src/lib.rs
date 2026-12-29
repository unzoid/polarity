//! Everything Polarity does without a window: catalogs, sources, torrents and mpv.

pub mod accounts;
pub mod addons;
pub mod ages;
mod airplay;
pub mod backend;
pub mod badges;
mod bars;
pub mod calendar;
pub mod cast;
pub mod catalog;
pub mod channel;
pub mod choice;
pub mod cues;
mod dev_database;
mod diary;
pub mod downloads;
pub mod files;
pub mod fillers;
pub mod folders;
mod frames;
pub mod friends;
pub mod household;
pub mod http;
pub mod import;
pub mod keep;
pub mod languages;
pub mod library;
mod line;
pub mod link;
mod lists;
pub mod log;
pub mod marks;
pub mod memory;
pub mod notices;
pub mod numbers;
pub mod older;
mod page;
pub mod party;
pub mod pictures;
pub mod player;
pub mod presence;
pub mod provenance;
mod queue;
#[cfg(windows)]
mod registry;
pub mod schemes;
pub mod scores;
pub mod secrets;
pub mod security;
pub mod seen;
pub mod smart;
pub mod sources;
pub mod spots;
pub mod stills;
pub mod sync;
mod takeover;
pub mod timing;
pub mod title;
pub mod tmdb;
pub mod torrents;
pub mod trials;
pub mod updates;
pub mod whole;
pub mod words;
pub mod written;
pub mod year;
pub mod youtube;

/// Returns unused Rust (`mimalloc`) and system malloc pages back to macOS (`MADV_FREE_REUSABLE`).
/// No-op on other platforms.
pub fn release_unused_memory() {
    #[cfg(target_os = "macos")]
    {
        mimalloc::collect(true);
        unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: Passing NULL asks all registered system malloc zones to purge free memory; goal=0 purges as much as possible.
        unsafe {
            malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
        }
    }
}
