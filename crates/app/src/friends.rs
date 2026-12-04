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

fn net_err(e: polar_account::AccountError) -> AppError {
    AppError::Network(e.to_string())
}

impl AppCore {
    async fn require_friends_context(
        &self,
    ) -> Result<(std::sync::Arc<polar_account::SupabaseClient>, String, String), AppError> {
        let (client, token) = self.account.authed().await?;
        let profile_id = self
            .account
            .active_profile_id()
            .ok_or_else(|| AppError::Invalid("Select a profile to use Friends.".into()))?;
        Ok((client, token, profile_id))
    }

    pub async fn friends_settings(&self) -> Result<Option<FriendSettings>, AppError> {
        let (c, t, p) = self.require_friends_context().await?;
        match c.friend_settings(&t, &p).await.map_err(net_err)? {
            Some(s) => Ok(Some(s)),
            None => c.friend_default_on(&t, &p).await.map_err(net_err),
        }
    }

    pub async fn friends_set_enabled(&self, enabled: bool) -> Result<Option<FriendSettings>, AppError> {
        let (c, t, p) = self.require_friends_context().await?;
        if enabled {
            Ok(Some(c.friend_on(&t, &p).await.map_err(net_err)?))
        } else {
            c.friend_off(&t, &p).await.map_err(net_err)?;
            Ok(None)
        }
    }

    pub async fn friends_request(&self, input_code: &str) -> Result<FriendRequestResult, AppError> {
        let code = normalize_friend_code(input_code);
        if code.len() != FRIEND_CODE_LENGTH {
            return Err(AppError::Invalid("Friend codes are 8 letters and numbers.".into()));
        }
        let (c, t, p) = self.require_friends_context().await?;
        c.friend_request(&t, &p, &code).await.map_err(net_err)
    }

    pub async fn friends_invite(&self, other_id: &str, party_code: &str) -> Result<(), AppError> {
        let code = polar_party::normalize_code(party_code);
        if code.len() != polar_party::CODE_LENGTH {
            return Err(AppError::Invalid("Start or join a watch party first.".into()));
        }
        let (c, t, p) = self.require_friends_context().await?;
        c.friend_invite(&t, &p, other_id, &code).await.map_err(net_err)
    }
}

macro_rules! friend_rpc {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty => $rpc:ident;)*) => {
        impl AppCore {$(
            pub async fn $name(&self, $($arg: $ty),*) -> Result<$ret, AppError> {
                let (c, t, p) = self.require_friends_context().await?;
                c.$rpc(&t, &p $(, $arg)*).await.map_err(net_err)
            }
        )*}
    };
}

friend_rpc! {
    friends_set_privacy(online: bool, watching: bool, joinable: bool) -> () => friend_set_privacy;
    friends_reset_code() -> String => friend_reset_code;
    friends_list() -> Vec<FriendEntry> => friend_list;
    friends_respond(other_id: &str, accept: bool) -> () => friend_respond;
    friends_remove(other_id: &str) -> () => friend_remove;
    friends_block(other_id: &str) -> () => friend_block;
    friends_unblock(other_id: &str) -> () => friend_unblock;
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
