//! The connection every catalog, picture and add-on is asked over.

use polar_addon::net_guard::{
    NoMetadataIpResolver, PublicIpResolver, public_redirect_policy, public_to_private_redirect_policy,
};
use std::sync::Arc;
use std::time::Duration;

/// How the app names itself to servers.
pub const AGENT: &str = concat!("media-client/", env!("CARGO_PKG_VERSION"));

const MOST_REDIRECTS: usize = 5;

/// For catalogs and add-ons, which may run on this computer or in this house.
pub fn builder() -> reqwest::ClientBuilder {
    common()
        .dns_resolver(Arc::new(NoMetadataIpResolver::default()))
        .redirect(public_to_private_redirect_policy(MOST_REDIRECTS))
}

/// For addresses somebody else chose, such as those of pictures. They only lead to the open web.
pub fn public_builder() -> reqwest::ClientBuilder {
    common().dns_resolver(Arc::new(PublicIpResolver::default())).redirect(public_redirect_policy(MOST_REDIRECTS, false))
}

fn common() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .http2_adaptive_window(true)
        .http2_keep_alive_interval(Duration::from_secs(25))
        .http2_keep_alive_timeout(Duration::from_secs(10))
        .http2_keep_alive_while_idle(false)
        .pool_idle_timeout(Duration::from_secs(if cfg!(target_os = "macos") { 30 } else { 90 }))
        .pool_max_idle_per_host(if cfg!(target_os = "macos") { 4 } else { 8 })
        .user_agent(AGENT)
}
