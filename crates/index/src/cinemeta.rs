//! Fallback source: the public Cinemeta addon. Used when no TMDB key is set.
//!
//! Cinemeta's lists are thin (one popularity ordering, 50 per page), so beyond
//! the plain "trending" feed it's used as a source of candidate pools that
//! [`crate::curate`] re-ranks into the other shelves.

use futures::future::join_all;
use polar_addon::{AddonClient, Meta, MetaPreview};
use tokio::sync::Semaphore;

use crate::Result;

const BASE: &str = "https://v3-cinemeta.strem.io";
/// Cinemeta's page size.
const UPSTREAM_PAGE: u32 = 50;
/// Pages of the popularity list in a pool: the top 300.
const POOL_PAGES: u32 = 6;
/// Max concurrent requests to Cinemeta so `classics` (3 pools = 24 pages) doesn't burst unbounded.
const CINEMETA_IN_FLIGHT: usize = 8;

pub struct Cinemeta {
    client: AddonClient,
    limit: Semaphore,
}

impl Cinemeta {
    pub fn with_client(http: reqwest::Client) -> Self {
        Self { client: AddonClient::with_client(http), limit: Semaphore::new(CINEMETA_IN_FLIGHT) }
    }

    /// The raw popularity list ("trending"), paged.
    pub async fn top(&self, ty: &str, skip: u32, genre: Option<&str>) -> Result<Vec<MetaPreview>> {
        self.list(ty, "top", skip, genre).await
    }

    /// Candidates for curated shelves, most popular first: the top 300, then
    /// Cinemeta's featured ("imdbRating") list for titles that have dropped
    /// out of the charts.
    pub async fn pool(&self, ty: &str, genre: Option<&str>) -> Result<Vec<MetaPreview>> {
        let top = (0..POOL_PAGES).map(|p| self.list(ty, "top", p * UPSTREAM_PAGE, genre));
        let featured = (0..2).map(|p| self.list(ty, "imdbRating", p * UPSTREAM_PAGE, genre));
        gather(join_all(top.chain(featured)).await)
    }

    async fn list(&self, ty: &str, upstream: &str, skip: u32, genre: Option<&str>) -> Result<Vec<MetaPreview>> {
        let _permit = self.limit.acquire().await.map_err(|_| crate::IndexError::Upstream("closed".into()))?;
        let skip_str;
        let mut extra: [(&str, &str); 2] = [("", ""), ("", "")];
        let mut n = 0;
        if let Some(g) = genre {
            extra[n] = ("genre", g);
            n += 1;
        }
        if skip != 0 {
            skip_str = skip.to_string();
            extra[n] = ("skip", &skip_str);
            n += 1;
        }
        let metas = self.client.catalog(BASE, ty, upstream, &extra[..n]).await?;
        Ok(metas.into_iter().map(upgrade_images).collect())
    }

    pub async fn search(&self, ty: &str, query: &str) -> Result<Vec<MetaPreview>> {
        let _permit = self.limit.acquire().await.map_err(|_| crate::IndexError::Upstream("closed".into()))?;
        let metas = self.client.catalog(BASE, ty, "top", &[("search", query)]).await?;
        Ok(metas.into_iter().map(upgrade_images).collect())
    }

    pub async fn meta(&self, ty: &str, id: &str) -> Result<Meta> {
        let _permit = self.limit.acquire().await.map_err(|_| crate::IndexError::Upstream("closed".into()))?;
        let mut meta = self.client.meta(BASE, ty, id).await?;
        meta.preview = upgrade_images(meta.preview);
        Ok(meta)
    }
}

/// Concatenate pages in order, skipping ones that failed (a missing deep page
/// is fine); fail only if nothing came back at all.
fn gather(pages: Vec<Result<Vec<MetaPreview>>>) -> Result<Vec<MetaPreview>> {
    let mut first_err = None;
    let total: usize = pages.iter().filter_map(|p| p.as_ref().ok()).map(Vec::len).sum();
    let mut all = Vec::with_capacity(total);
    for page in pages {
        match page {
            Ok(items) => all.extend(items),
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    match first_err {
        Some(e) if all.is_empty() => Err(e),
        _ => Ok(crate::curate::dedupe(all)),
    }
}

/// Cinemeta hands out small posters; metahub serves larger ones at the same path.
fn upgrade_images(mut m: MetaPreview) -> MetaPreview {
    if let Some(p) = &mut m.poster {
        if p.contains("/poster/small/") {
            *p = p.replace("/poster/small/", "/poster/medium/");
        }
        if p.contains("._V1_SX250") {
            *p = p.replace("._V1_SX250", "._V1_SX500");
        }
    }
    if let Some(b) = &mut m.background {
        if b.contains("/background/medium/") {
            *b = b.replace("/background/medium/", "/background/large/");
        }
    }
    m
}
