//! Where a picture's subject is, asked of the system (ios/focus.m: Vision's face and saliency requests), for a
//! phone's title page to place its art by (src/components/DetailArt.tsx). The web app sends the picture it
//! already has, small; elsewhere there is nothing to ask and it uses its own estimate.

/// The subject's place across the picture, 0 (left) to 1 (right), from a base64 JPEG; `None` when the system
/// finds nothing, can't read it, or isn't iOS. Runs Vision inference on the blocking pool with a bounded
/// in-memory cache so revisiting a title page doesn't re-run CoreML.
#[tauri::command]
pub async fn art_focus(picture: String) -> Option<f64> {
    #[cfg(target_os = "ios")]
    {
        use std::hash::{Hash, Hasher};
        use std::sync::OnceLock;
        use std::time::Duration;

        use crate::ttl_cache::SingleflightCache;

        static CACHE: OnceLock<SingleflightCache<(usize, u64), Option<f64>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| SingleflightCache::new(128));

        let mut h = std::collections::hash_map::DefaultHasher::new();
        picture.hash(&mut h);
        let key = (picture.len(), h.finish());

        cache
            .get_or_fetch(key, || async move {
                let res = tokio::task::spawn_blocking(move || {
                    extern "C" {
                        fn polar_art_focus(base64: *const std::ffi::c_char) -> f64;
                    }
                    let picture = std::ffi::CString::new(picture).ok()?;
                    // SAFETY: a NUL-terminated string that lives for the call; focus.m copies what it needs.
                    let x = unsafe { polar_art_focus(picture.as_ptr()) };
                    (0.0..=1.0).contains(&x).then_some(x)
                })
                .await
                .ok()
                .flatten();
                (res, Duration::from_secs(60 * 60))
            })
            .await
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = picture;
        None
    }
}
