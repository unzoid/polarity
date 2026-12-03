//! Built-in deterministic picture URL patterns for pulled titles (`docs/supabase-storage.md §3.6`,
//! `src/lib/account/titleDisplay.ts`).

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BuiltPictures {
    pub poster: Option<String>,
    pub background: Option<String>,
}

/// Pictures whose URL follows deterministically from the title's ID alone (never TMDB paths).
pub fn built_pictures(id: &str) -> BuiltPictures {
    if let Some(digits) = id.strip_prefix("tt") {
        if !digits.is_empty() && digits.len() <= 10 && digits.bytes().all(|b| b.is_ascii_digit()) {
            return BuiltPictures {
                poster: Some(format!("https://images.metahub.space/poster/medium/{id}/img")),
                background: Some(format!("https://images.metahub.space/background/large/{id}/img")),
            };
        }
    }
    if let Some(digits) = id.strip_prefix("kitsu:") {
        if !digits.is_empty() && digits.len() <= 10 && digits.bytes().all(|b| b.is_ascii_digit()) {
            return BuiltPictures {
                poster: Some(format!("https://media.kitsu.app/anime/poster_images/{digits}/medium.jpg")),
                background: None,
            };
        }
    }
    BuiltPictures::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_imdb_and_kitsu_picture_urls() {
        let imdb = built_pictures("tt0000105");
        assert_eq!(imdb.poster.as_deref(), Some("https://images.metahub.space/poster/medium/tt0000105/img"));
        assert_eq!(imdb.background.as_deref(), Some("https://images.metahub.space/background/large/tt0000105/img"));

        let kitsu = built_pictures("kitsu:42");
        assert_eq!(kitsu.poster.as_deref(), Some("https://media.kitsu.app/anime/poster_images/42/medium.jpg"));
        assert_eq!(kitsu.background, None);

        assert_eq!(built_pictures("custom:abc"), BuiltPictures::default());
    }
}
