//! MyAnimeList's API proxy for a profile's linked list (#84). Validation rules live in
//! [`polar_app::trackers`] (`mal_refusal`, `mal_token_refusal`).

use std::sync::OnceLock;
use std::time::Duration;

use polar_app::trackers::{mal_refusal, mal_token_refusal};
use serde::Serialize;

const API: &str = "https://api.myanimelist.net/v2/";
const TOKEN: &str = "https://myanimelist.net/v1/oauth2/token";
const MAX_BODY: usize = 8 << 20;
const MAX_VALUE: usize = 4096;

#[derive(Debug, Serialize)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

pub struct Mal {
    /// Built lazily on the first MAL call so startup pays 0 ms for TLS/pool setup when MAL isn't linked.
    http: OnceLock<reqwest::Client>,
}

impl Default for Mal {
    fn default() -> Self {
        Self { http: OnceLock::new() }
    }
}

impl Mal {
    fn http(&self) -> &reqwest::Client {
        self.http.get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(20))
                .http2_adaptive_window(true)
                .pool_idle_timeout(Duration::from_secs(90))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("polarity/", env!("CARGO_PKG_VERSION")))
                .build()
                .expect("http client")
        })
    }
}

impl Mal {
    pub async fn api(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        form: &[(String, String)],
        token: &str,
    ) -> Result<Answer, String> {
        if let Some(why) = mal_refusal(method, path, query, form) {
            return Err(why.to_owned());
        }
        if token.is_empty() || token.len() > MAX_VALUE || token.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err("no sign-in".to_owned());
        }
        let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| "bad method".to_owned())?;
        let mut req = self.http().request(method, format!("{API}{path}")).bearer_auth(token).query(query);
        if !form.is_empty() {
            req = req.form(form);
        }
        answer(req.send().await.map_err(|e| e.without_url().to_string())?).await
    }

    pub async fn token(&self, form: &[(String, String)]) -> Result<Answer, String> {
        if let Some(why) = mal_token_refusal(form) {
            return Err(why.to_owned());
        }
        answer(self.http().post(TOKEN).form(form).send().await.map_err(|e| e.without_url().to_string())?).await
    }
}

async fn answer(res: reqwest::Response) -> Result<Answer, String> {
    let status = res.status().as_u16();
    if res.content_length().is_some_and(|n| n > MAX_BODY as u64) {
        return Err("MyAnimeList's answer is too large".to_owned());
    }
    let bytes = res.bytes().await.map_err(|e| e.without_url().to_string())?;
    if bytes.len() > MAX_BODY {
        return Err("MyAnimeList's answer is too large".to_owned());
    }
    Ok(Answer { status, body: String::from_utf8_lossy(&bytes).into_owned() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
        p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn lets_through_only_the_list_paths() {
        for (m, p, ok) in [
            ("GET", "users/@me", true),
            ("GET", "users/@me/animelist", true),
            ("GET", "anime/123", true),
            ("PATCH", "anime/123/my_list_status", true),
            ("DELETE", "anime/123/my_list_status", true),
            ("GET", "users/someone/animelist", false),
            ("DELETE", "anime/123", false),
            ("PATCH", "anime/12a/my_list_status", false),
            ("GET", "anime/../users/@me", false),
            ("GET", "anime/", false),
            ("POST", "anime/1/my_list_status", false),
            ("GET", "forum/topics", false),
        ] {
            assert_eq!(mal_refusal(m, p, &[], &[]).is_none(), ok, "{m} {p}");
        }
    }

    #[test]
    fn checks_queries_and_forms() {
        assert_eq!(
            mal_refusal("GET", "users/@me/animelist", &pairs(&[("limit", "50"), ("sort", "list_updated_at")]), &[]),
            None
        );
        assert!(mal_refusal("GET", "users/@me/animelist", &pairs(&[("redirect", "x")]), &[]).is_some());
        assert_eq!(
            mal_refusal(
                "PATCH",
                "anime/1/my_list_status",
                &[],
                &pairs(&[("status", "watching"), ("num_watched_episodes", "3")])
            ),
            None
        );
        assert!(mal_refusal("PATCH", "anime/1/my_list_status", &[], &pairs(&[("comments", "x")])).is_some());
        assert!(mal_refusal("GET", "anime/1", &[], &pairs(&[("status", "watching")])).is_some());
        let long = "x".repeat(MAX_VALUE + 1);
        assert!(mal_refusal("GET", "anime/1", &pairs(&[("fields", &long)]), &[]).is_some());
    }

    #[test]
    fn token_requests_are_sign_ins_only() {
        assert_eq!(
            mal_token_refusal(&pairs(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", "TOKEN"),
                ("client_id", "xxx")
            ])),
            None
        );
        assert_eq!(
            mal_token_refusal(&pairs(&[
                ("grant_type", "authorization_code"),
                ("code", "xxx"),
                ("code_verifier", "xxx")
            ])),
            None
        );
        assert!(mal_token_refusal(&pairs(&[("grant_type", "password"), ("username", "x")])).is_some());
        assert!(mal_token_refusal(&pairs(&[("code", "xxx")])).is_some());
    }
}
