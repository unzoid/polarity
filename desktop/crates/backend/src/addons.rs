//! What there is to say about an add-on, and their order.

use crate::backend::Backend;
use base64::Engine as _;
use base64::alphabet;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use polar_addon::types::{Manifest, ManifestResource};
use polar_app::AppCore;
use polar_app::store::{BUNDLED_ADDONS, InstalledAddon};
use reqwest::Url;
use serde_json::Value;
use std::sync::PoisonError;

/// What an add-on can bring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brings {
    Sources,
    Subtitles,
    Catalogs,
    Details,
}

/// What it brings, each once and always in the same order.
pub fn brings(manifest: &Manifest) -> Vec<Brings> {
    let has = |wanted: &str| {
        manifest.resources.iter().any(|resource| match resource {
            ManifestResource::Name(name) | ManifestResource::Full { name, .. } => name == wanted,
        })
    };
    let all = [
        ("stream", Brings::Sources),
        ("subtitles", Brings::Subtitles),
        ("catalog", Brings::Catalogs),
        ("meta", Brings::Details),
    ];
    all.into_iter().filter(|(name, _)| has(name)).map(|(_, brings)| brings).collect()
}

/// Where it is, without what else is in its link.
pub fn host(link: &str) -> Option<String> {
    let link = Url::parse(link).ok()?;
    let host = link.host_str()?;
    Some(link.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")))
}

/// Where its icon may be, the best place first.
pub fn icons(link: &str, manifest: &Manifest) -> Vec<String> {
    let Ok(own) = Url::parse(link) else { return Vec::new() };
    if !matches!(own.scheme(), "http" | "https") {
        return Vec::new();
    }
    let logo = manifest.logo.as_deref().map(str::trim).filter(|logo| !logo.is_empty());
    let logo = logo.and_then(|logo| own.join(logo).ok()).filter(|logo| matches!(logo.scheme(), "http" | "https"));
    let page = own.join("/favicon.ico").ok();
    logo.into_iter().chain(page).map(String::from).collect()
}

/// The page where it is set up, if it has one.
pub fn setup(link: &str, manifest: &Manifest) -> Option<String> {
    let base = link.strip_suffix("/manifest.json")?;
    let is_page = base.starts_with("https://") || base.starts_with("http://");
    (is_page && manifest.behavior_hints.as_ref().is_some_and(|hints| hints.configurable))
        .then(|| format!("{base}/configure"))
}

/// Puts the installed ones in the order of `links`. One that is not among them comes after them.
pub fn order(core: &AppCore, links: &[String]) -> anyhow::Result<()> {
    core.persist_now(|data| {
        data.addons
            .sort_by_key(|addon| links.iter().position(|link| *link == addon.manifest_url).unwrap_or(usize::MAX));
    })?;
    core.addons.clear_cache();
    Ok(())
}

impl Backend {
    /// Adds the ones that come with the app.
    pub(crate) fn add_own_addons(&self) {
        if self.folders.is_real {
            let core = self.core.clone();
            self.spawn(async move { add_once(&core, BUNDLED_ADDONS).await });
        }
    }
}

/// Each is added once, so that whoever takes it away does not get it again.
async fn add_once(core: &AppCore, links: &[&str]) {
    let known = core.store.lock().unwrap_or_else(PoisonError::into_inner).data.bundled_addons.clone();
    for link in links.iter().filter(|link| !known.iter().any(|known| known == *link)) {
        let manifest_url = polar_addon::normalize_manifest_url(link);
        let manifest = match core.addons.manifest(&manifest_url).await {
            Ok(manifest) => manifest,
            Err(error) => {
                tracing::info!("an add-on of this app is asked again at the next start: {error}");
                continue;
            }
        };
        let kept = core.persist_now(|data| {
            if !data.addons.iter().any(|addon| addon.manifest.id == manifest.id) {
                data.addons.push(InstalledAddon { manifest_url, manifest, disabled: false });
            }
            data.bundled_addons.push((*link).to_owned());
        });
        if let Err(error) = kept {
            tracing::warn!("an add-on of this app was not kept: {error}");
        }
    }
}

/// Whether a link looks as if it had a key or a password of its owner in it.
pub fn holds_key(link: &str) -> bool {
    let Ok(link) = Url::parse(link.trim()) else { return false };
    !link.username().is_empty()
        || link.password().is_some()
        || link.query_pairs().any(|(name, value)| is_pair(&name, &value) || has_key(&value))
        || link.fragment().is_some_and(|part| has_key(&decoded(part)))
        || link.path_segments().is_some_and(|mut parts| parts.any(|part| has_key(&decoded(part))))
}

pub(crate) fn decoded(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut plain = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code =
            part.get(at + 1..at + 3).filter(|_| bytes[at] == b'%').and_then(|code| u8::from_str_radix(code, 16).ok());
        plain.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&plain).into_owned()
}

fn is_name_of_key(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let whole = ["auth", "authorization", "pass", "passwd", "pwd", "sig", "signature", "session", "sid"];
    whole.contains(&name.as_str()) || ["key", "token", "secret", "password"].iter().any(|end| name.ends_with(end))
}

/// Long, and with letters and digits that take turns.
fn is_random(text: &str) -> bool {
    let turns = text.as_bytes().windows(2).filter(|two| {
        (two[0].is_ascii_alphabetic() && two[1].is_ascii_digit())
            || (two[0].is_ascii_digit() && two[1].is_ascii_alphabetic())
    });
    text.len() >= 20
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._~+/=%-".contains(&byte))
        && turns.count() >= 4
}

fn is_pair(name: &str, value: &str) -> bool {
    (!value.is_empty() && is_name_of_key(name)) || is_random(value)
}

fn value_has_key(value: &Value, name: &str) -> bool {
    match value {
        Value::String(text) => is_pair(name, text),
        Value::Array(all) => all.iter().any(|value| value_has_key(value, name)),
        Value::Object(all) => all.iter().any(|(name, value)| value_has_key(value, name)),
        _ => false,
    }
}

fn options_have_key(text: &str) -> bool {
    if let Ok(value) = serde_json::from_str::<Value>(text.trim())
        && (value.is_object() || value.is_array())
    {
        return value_has_key(&value, "");
    }
    text.split(['&', '|', ';', ',']).any(|pair| match pair.split_once('=') {
        Some((name, value)) => is_pair(name.trim(), value.trim()),
        None => is_random(pair),
    })
}

/// Options are often written in Base64.
fn has_key(text: &str) -> bool {
    const ANY: GeneralPurposeConfig =
        GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent);
    let inner = (text.len() >= 8)
        .then(|| GeneralPurpose::new(&alphabet::URL_SAFE, ANY).decode(text.replace('+', "-").replace('/', "_")).ok())
        .flatten()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|inner| inner.trim_start().starts_with(['{', '[']) || inner.contains('='));
    match inner {
        Some(inner) => options_have_key(&inner),
        None => is_random(text) || (text.contains(['=', '{']) && options_have_key(text)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    fn manifest(more: Value) -> Manifest {
        let mut all = serde_json::json!({ "id": "local.a", "version": "1.0.0", "name": "A" });
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(all).unwrap()
    }

    #[test]
    fn those_of_the_app_come_once() {
        use crate::folders::Folders;
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let root = std::env::temp_dir().join(format!("polarity-addons-{}", std::process::id()));
        let backend = Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        let door = backend.runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let link = format!("http://{}/manifest.json", door.local_addr().unwrap());
        let come = || {
            backend.runtime.block_on(add_once(&backend.core, &[&link]));
            backend.core.addons().into_iter().map(|addon| addon.manifest.id).collect::<Vec<_>>()
        };
        // Nobody answers yet.
        let closed = backend.runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let dead = format!("http://{}/manifest.json", closed.local_addr().unwrap());
        drop(closed);
        backend.runtime.block_on(add_once(&backend.core, &[&dead]));
        assert!(backend.core.addons().is_empty());
        backend.runtime.spawn(async move {
            while let Ok((mut line, _)) = door.accept().await {
                let asked = line.read(&mut [0; 2048]).await;
                let body = r#"{"id":"org.example.words","version":"1.0.0","name":"Words"}"#;
                let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close";
                let answer = format!("{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                if asked.is_ok() {
                    line.write_all(answer.as_bytes()).await.ok();
                }
            }
        });
        assert_eq!(come(), ["org.example.words"]);
        assert_eq!(come(), ["org.example.words"]);
        assert!(backend.core.clone().addon_remove(&link).unwrap());
        assert!(come().is_empty(), "it was taken away");
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn a_link_with_a_key_is_known() {
        let options = URL_SAFE_NO_PAD.encode(r#"{"quality":"1080p","apiKey":"abc"}"#);
        let plain = URL_SAFE_NO_PAD.encode(r#"{"quality":"1080p"}"#);
        for (link, holds) in [
            ("https://a.example/manifest.json".to_owned(), false),
            ("https://a.example/eng/manifest.json".to_owned(), false),
            ("https://a.example/sort=size%7Cquality=1080p/manifest.json".to_owned(), false),
            ("https://a.example/sort=size%7Cservicekey=abc/manifest.json".to_owned(), true),
            ("https://a.example/a1b2c3d4e5f6a7b8c9d0e1f2/manifest.json".to_owned(), true),
            ("https://a.example/manifest.json?token=x".to_owned(), true),
            ("https://me:word@a.example/manifest.json".to_owned(), true),
            (format!("https://a.example/{options}/manifest.json"), true),
            (format!("https://a.example/{plain}/manifest.json"), false),
        ] {
            assert_eq!(holds_key(&link), holds, "{link}");
        }
    }

    #[test]
    fn an_icon_is_where_the_manifest_says_or_with_the_page() {
        let link = "https://a.example:8080/options/manifest.json";
        let page = "https://a.example:8080/favicon.ico".to_owned();
        assert_eq!(icons(link, &manifest(serde_json::json!({}))), std::slice::from_ref(&page));
        assert_eq!(
            icons(link, &manifest(serde_json::json!({ "logo": "/logo.png" }))),
            ["https://a.example:8080/logo.png".to_owned(), page.clone()]
        );
        assert_eq!(icons(link, &manifest(serde_json::json!({ "logo": "file:///C:/a.png" }))), [page]);
        assert_eq!(host(link).as_deref(), Some("a.example:8080"));
    }

    #[test]
    fn what_it_brings_is_said_once() {
        let known = manifest(
            serde_json::json!({ "resources": ["subtitles", { "name": "stream", "types": ["movie"] }, "stream", "other"] }),
        );
        assert_eq!(brings(&known), [Brings::Sources, Brings::Subtitles]);
        assert_eq!(setup("https://a.example/x/manifest.json", &known), None);
        let known = manifest(serde_json::json!({ "behaviorHints": { "configurable": true } }));
        assert_eq!(
            setup("https://a.example/x/manifest.json", &known).as_deref(),
            Some("https://a.example/x/configure")
        );
        assert_eq!(setup("stremio://a.example/manifest.json", &known), None);
    }
}
