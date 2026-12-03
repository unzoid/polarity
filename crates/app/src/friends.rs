//! Profile Friends support (`src/lib/friends/friends.ts` & `messages.ts`): friend code
//! normalization/formatting and Supabase RPC mutations/queries.

use polar_account::{FriendEntry, FriendRequestResult, FriendSettings};

use crate::core::{AppCore, AppError};

/// Eight characters without look-alikes `0/O` and `1/I`.
pub const FRIEND_CODE_LENGTH: usize = 8;

/// Normalizes a typed/pasted friend code or invite link into an uppercase 8-character code.
pub fn normalize_friend_code(input: &str) -> String {
    let last = input.trim().rsplit(['/', '=']).next().unwrap_or("");
    last.chars()
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| matches!(c, '2'..='9' | 'A'..='H' | 'J'..='N' | 'P'..='Z'))
        .take(FRIEND_CODE_LENGTH)
        .collect()
}

/// Formats an 8-character friend code as `ABCD-2345`.
pub fn format_friend_code(code: &str) -> String {
    let norm = normalize_friend_code(code);
    if norm.len() == FRIEND_CODE_LENGTH {
        format!("{}-{}", &norm[..4], &norm[4..])
    } else {
        norm
    }
}

impl AppCore {
    async fn require_friends_context(
        &self,
    ) -> Result<(std::sync::Arc<polar_account::SupabaseClient>, String, String), AppError> {
        let client = self.account.client()?;
        let token = self.account.valid_access_token().await?;
        let profile_id = self
            .account
            .active_profile_id()
            .ok_or_else(|| AppError::Invalid("Select a profile to use Friends.".into()))?;
        Ok((client, token, profile_id))
    }

    pub async fn friends_settings(&self) -> Result<Option<FriendSettings>, AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        if let Some(s) = client.friend_settings(&token, &pid).await.map_err(|e| AppError::Network(e.to_string()))? {
            return Ok(Some(s));
        }
        client.friend_default_on(&token, &pid).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_set_enabled(&self, enabled: bool) -> Result<Option<FriendSettings>, AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        if enabled {
            let s = client.friend_on(&token, &pid).await.map_err(|e| AppError::Network(e.to_string()))?;
            Ok(Some(s))
        } else {
            client.friend_off(&token, &pid).await.map_err(|e| AppError::Network(e.to_string()))?;
            Ok(None)
        }
    }

    pub async fn friends_set_privacy(&self, online: bool, watching: bool, joinable: bool) -> Result<(), AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        client
            .friend_set_privacy(&token, &pid, online, watching, joinable)
            .await
            .map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_reset_code(&self) -> Result<String, AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_reset_code(&token, &pid).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_list(&self) -> Result<Vec<FriendEntry>, AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_list(&token, &pid).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_request(&self, input_code: &str) -> Result<FriendRequestResult, AppError> {
        let code = normalize_friend_code(input_code);
        if code.len() != FRIEND_CODE_LENGTH {
            return Err(AppError::Invalid("Friend codes are 8 letters and numbers.".into()));
        }
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_request(&token, &pid, &code).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_respond(&self, other_id: &str, accept: bool) -> Result<(), AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_respond(&token, &pid, other_id, accept).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_remove(&self, other_id: &str) -> Result<(), AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_remove(&token, &pid, other_id).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_block(&self, other_id: &str) -> Result<(), AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_block(&token, &pid, other_id).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_unblock(&self, other_id: &str) -> Result<(), AppError> {
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_unblock(&token, &pid, other_id).await.map_err(|e| AppError::Network(e.to_string()))
    }

    pub async fn friends_invite(&self, other_id: &str, party_code: &str) -> Result<(), AppError> {
        let code = polar_party::normalize_code(party_code);
        if code.len() != polar_party::CODE_LENGTH {
            return Err(AppError::Invalid("Start or join a watch party first.".into()));
        }
        let (client, token, pid) = self.require_friends_context().await?;
        client.friend_invite(&token, &pid, other_id, &code).await.map_err(|e| AppError::Network(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_formats_friend_codes() {
        assert_eq!(normalize_friend_code("abcd-2345"), "ABCD2345");
        assert_eq!(normalize_friend_code("https://polarity.example.com/friend?code=ab0o1i2345cd"), "AB2345CD");
        assert_eq!(format_friend_code("abcd2345"), "ABCD-2345");
    }
}
