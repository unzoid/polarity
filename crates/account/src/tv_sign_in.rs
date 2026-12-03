//! TV / device-code sign-in helpers (`src/lib/account/tvSignIn.ts`, `docs/supabase-storage.md §9`).

pub const TV_CODE_ALPHABET: &str = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const TV_CODE_LENGTH: usize = 8;
pub const TV_POLL_MS: u64 = 3_000;

/// Strips non-alphanumeric characters and uppercases.
pub fn normalize_tv_code(typed: &str) -> String {
    typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

/// Whether `typed` is a syntactically valid 8-character TV sign-in code.
pub fn is_tv_code(typed: &str) -> bool {
    let code = normalize_tv_code(typed);
    code.len() == TV_CODE_LENGTH && code.chars().all(|c| TV_CODE_ALPHABET.contains(c))
}

/// Formats a code as two groups of four (`"ABCD-EFGH"`).
pub fn format_tv_code(typed: &str) -> String {
    let code: String = normalize_tv_code(typed).chars().take(TV_CODE_LENGTH).collect();
    if code.len() > 4 {
        format!("{}-{}", &code[..4], &code[4..])
    } else {
        code
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TvSignInRequest {
    pub code: String,
    pub poll: String,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TvClaim {
    Pending,
    Denied,
    Expired,
    Approved { token_hash: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_validates_codes_like_desktop() {
        assert_eq!(format_tv_code("hjkm"), "HJKM");
        assert_eq!(format_tv_code("hjkmn"), "HJKM-N");
        assert_eq!(format_tv_code(" hjkm-npqr "), "HJKM-NPQR");
        assert_eq!(format_tv_code("HJKMNPQRSTUV"), "HJKM-NPQR");
        assert!(is_tv_code("hjkm npqr"));
        assert!(!is_tv_code("HJKM-NPQ0"));
        assert!(!is_tv_code("HJKM-NPQ"));
        assert!(!is_tv_code("HJKM-NPQRS"));
    }
}
