//! Explicitly configured Polarity catalog. Keep the same transport, size limits,
//! caching and redirect rules as other installed catalogs.

use std::hash::{DefaultHasher, Hash, Hasher};

use polar_addon::{AddonClient, IndexPage, Meta};

use crate::{IndexError, Result};

pub(super) struct Hosted {
    client: AddonClient,
    manifest: Option<String>,
}

impl Hosted {
    pub fn new(url: &str, http: reqwest::Client) -> Self {
        let manifest = reqwest::Url::parse(url.trim())
            .ok()
            .filter(|u| {
                matches!(u.scheme(), "http" | "https")
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
                    && u.fragment().is_none()
                    && !polar_addon::net_guard::is_always_blocked_url(u)
            })
            .map(|url| polar_addon::normalize_manifest_url(url.as_str()));
        Self { client: AddonClient::with_client(http), manifest }
    }

    fn base(&self) -> Result<&str> {
        self.manifest.as_deref().ok_or_else(|| IndexError::Upstream("invalid POLAR_CATALOG_URL".into()))
    }

    pub fn cache_key(&self) -> String {
        let mut h = DefaultHasher::new();
        self.manifest.hash(&mut h);
        format!("polarity-{:016x}", h.finish())
    }

    pub async fn page(&self, ty: &str, id: &str, skip: u32, genre: Option<&str>) -> Result<IndexPage> {
        let offset = skip.to_string();
        let mut extra = vec![("skip", offset.as_str())];
        if let Some(g) = genre {
            extra.push(("genre", g));
        }
        self.catalog(ty, id, &extra).await
    }

    pub async fn catalog(&self, ty: &str, id: &str, extra: &[(&str, &str)]) -> Result<IndexPage> {
        let mut page = self.client.index_page(self.base()?, ty, id, extra).await?;
        page.metas.retain(|p| p.ty == ty && crate::is_valid_imdb_id(&p.id));
        Ok(page)
    }

    pub async fn meta(&self, ty: &str, id: &str) -> Result<Meta> {
        match self.client.index_meta(self.base()?, ty, id).await {
            Err(polar_addon::AddonError::Http(e)) if e.status() == Some(reqwest::StatusCode::NOT_FOUND) => {
                Err(IndexError::NotFound)
            }
            other => Ok(other?),
        }
    }
}
