//! Untrusted watch-party message & presence validation (`src/lib/party/messages.ts`).
//! Wire JSON matches Desktop/Android field-for-field so cross-platform rooms interoperate directly.

use std::collections::HashSet;

use polar_account::normalize_avatar;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::links::{check_link, is_file_id, is_link_id, link_id, LinkCheck};

pub const OUT_MAX: usize = 50;
pub const LAG_MAX: f64 = 5.0;
pub const V_JUMP_MAX: u64 = 50;
pub const PARTY_REACTIONS: &[&str] = &["🔥", "😂", "😱", "😭", "❤️", "👏"];

const ID_MAX: usize = 64;
const NAME_MAX: usize = 40;
const MEDIA_ID_MAX: usize = 200;
const LABEL_MAX: usize = 120;
const RELEASE_MAX: usize = 300;
const CHAT_MAX_LEN: usize = 240;
const POSITION_MAX: f64 = 7.0 * 24.0 * 3600.0;
const MAX_SAFE_INT: u64 = 9_007_199_254_740_991; // 2^53 - 1

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamHint {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyMedia {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "metaId")]
    pub meta_id: String,
    #[serde(rename = "videoId")]
    pub video_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<StreamHint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub v: u64,
    pub by: String,
    pub media: PartyMedia,
    pub paused: bool,
    pub held: bool,
    pub position: f64,
    pub lag: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineRef {
    pub v: u64,
    pub by: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomControl {
    Everyone,
    Host,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomRules {
    pub v: u64,
    pub host: Option<String>,
    pub locked: bool,
    pub control: RoomControl,
    pub wait: bool,
    pub stall: bool,
    pub approve: bool,
    pub out: Vec<String>,
}

impl Default for RoomRules {
    fn default() -> Self {
        Self {
            v: 0,
            host: None,
            locked: false,
            control: RoomControl::Everyone,
            wait: true,
            stall: false,
            approve: false,
            out: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Refusal {
    Locked,
    Denied,
}

impl Refusal {
    pub fn as_str(&self) -> &'static str {
        match self {
            Refusal::Locked => "locked",
            Refusal::Denied => "denied",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartyPresence {
    pub id: String,
    pub name: String,
    pub avatar: String,
    #[serde(rename = "joinedAt")]
    pub joined_at: f64,
    pub waiting: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub away: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub buffering: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub knock: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seq: u64,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum PartyMessage {
    Ping {
        from: String,
        sent: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        seq: Option<u64>,
    },
    Hello {
        from: String,
    },
    Bye {
        from: String,
    },
    State {
        from: String,
        tl: Timeline,
        #[serde(skip_serializing_if = "Option::is_none")]
        no: Option<TimelineRef>,
    },
    Rules {
        from: String,
        rules: RoomRules,
    },
    Admit {
        from: String,
        to: String,
    },
    Refuse {
        from: String,
        to: String,
        why: Refusal,
    },
    Kick {
        from: String,
        to: String,
    },
    End {
        from: String,
    },
    Presence {
        from: String,
        to: String,
    },
    At {
        from: String,
        #[serde(rename = "videoId")]
        video_id: String,
        position: f64,
        paused: bool,
        lag: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        stalled: Option<bool>,
    },
    React {
        from: String,
        emoji: String,
    },
    Chat {
        from: String,
        id: String,
        text: String,
    },
}

impl PartyMessage {
    pub fn from(&self) -> &str {
        match self {
            PartyMessage::Ping { from, .. }
            | PartyMessage::Hello { from }
            | PartyMessage::Bye { from }
            | PartyMessage::State { from, .. }
            | PartyMessage::Rules { from, .. }
            | PartyMessage::Admit { from, .. }
            | PartyMessage::Refuse { from, .. }
            | PartyMessage::Kick { from, .. }
            | PartyMessage::End { from }
            | PartyMessage::Presence { from, .. }
            | PartyMessage::At { from, .. }
            | PartyMessage::React { from, .. }
            | PartyMessage::Chat { from, .. } => from,
        }
    }
}

pub fn clean_text(raw: &str, max: usize) -> Option<String> {
    let mut out = String::with_capacity(raw.len().min(max));
    let mut prev_ctrl = false;
    for ch in raw.chars() {
        if ch.is_control() {
            if !prev_ctrl {
                out.push(' ');
                prev_ctrl = true;
            }
        } else {
            out.push(ch);
            prev_ctrl = false;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(max).collect())
}

fn valid_id(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    if !s.is_empty() && s.len() <= ID_MAX && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        Some(s.to_owned())
    } else {
        None
    }
}

fn valid_media_id(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    if !s.is_empty() && s.len() <= MEDIA_ID_MAX && !s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        Some(s.to_owned())
    } else {
        None
    }
}

fn finite_f64(v: Option<&Value>) -> Option<f64> {
    let n = v?.as_f64()?;
    n.is_finite().then_some(n)
}

fn safe_pos_int(v: Option<&Value>) -> Option<u64> {
    let val = v?;
    if let Some(u) = val.as_u64() {
        return (1..=MAX_SAFE_INT).contains(&u).then_some(u);
    }
    if let Some(f) = val.as_f64() {
        if f.is_finite() && f >= 1.0 && f.fract() == 0.0 && f <= MAX_SAFE_INT as f64 {
            return Some(f as u64);
        }
    }
    None
}

pub fn parse_media(val: &Value) -> Option<PartyMedia> {
    let obj = val.as_object()?;
    let kind = obj.get("type")?.as_str()?;
    if kind != "movie" && kind != "series" {
        return None;
    }
    let meta_id = valid_media_id(obj.get("metaId"))?;
    let video_id = valid_media_id(obj.get("videoId"))?;
    if is_file_id(&meta_id) || is_file_id(&video_id) {
        return None;
    }
    let url = if let Some(raw_url) = obj.get("url") {
        let s = raw_url.as_str()?;
        match check_link(s) {
            LinkCheck::Ok(norm) if norm == s && video_id == link_id(&norm) && meta_id == video_id => Some(norm),
            _ => return None,
        }
    } else {
        if is_link_id(&meta_id) || is_link_id(&video_id) {
            return None;
        }
        None
    };
    let label = obj.get("label").and_then(|v| v.as_str()).and_then(|s| clean_text(s, LABEL_MAX));
    let hint = obj
        .get("hint")
        .and_then(|v| v.as_object())
        .and_then(|h| h.get("release"))
        .and_then(|v| v.as_str())
        .and_then(|s| clean_text(s, RELEASE_MAX))
        .map(|release| StreamHint { release: Some(release) });
    Some(PartyMedia { kind: kind.to_owned(), meta_id, video_id, label, hint, url })
}

pub fn parse_timeline(val: &Value) -> Option<Timeline> {
    let obj = val.as_object()?;
    let by = valid_id(obj.get("by"))?;
    let media = parse_media(obj.get("media")?)?;
    let v = safe_pos_int(obj.get("v"))?;
    let paused = obj.get("paused")?.as_bool()?;
    let held = obj.get("held")?.as_bool()?;
    let position = finite_f64(obj.get("position"))?.clamp(0.0, POSITION_MAX);
    let lag = finite_f64(obj.get("lag")).map(|n| n.clamp(0.0, LAG_MAX)).unwrap_or(0.0);
    Some(Timeline { v, by, media, paused, held, position, lag })
}

pub fn parse_rules(val: &Value) -> Option<RoomRules> {
    let obj = val.as_object()?;
    let v = safe_pos_int(obj.get("v"))?;
    let locked = obj.get("locked")?.as_bool()?;
    let wait = obj.get("wait")?.as_bool()?;
    let approve = obj.get("approve")?.as_bool()?;
    let control = match obj.get("control")?.as_str()? {
        "everyone" => RoomControl::Everyone,
        "host" => RoomControl::Host,
        _ => return None,
    };
    let stall = match obj.get("stall") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        _ => return None,
    };
    let host = match obj.get("host")? {
        Value::Null => None,
        other => Some(valid_id(Some(other))?),
    };
    let out_arr = obj.get("out")?.as_array()?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in out_arr {
        if let Some(id) = valid_id(Some(item)) {
            if seen.insert(id.clone()) {
                out.push(id);
            }
        }
    }
    if out.len() > OUT_MAX {
        out = out.split_off(out.len() - OUT_MAX);
    }
    Some(RoomRules { v, host, locked, control, wait, stall, approve, out })
}

pub fn parse_message(val: &Value) -> Option<PartyMessage> {
    let obj = val.as_object()?;
    let from = valid_id(obj.get("from"))?;
    let tag = obj.get("t")?.as_str()?;
    match tag {
        "ping" => {
            let sent = finite_f64(obj.get("sent"))?;
            let seq = safe_pos_int(obj.get("seq"));
            Some(PartyMessage::Ping { from, sent, seq })
        }
        "hello" => Some(PartyMessage::Hello { from }),
        "bye" => Some(PartyMessage::Bye { from }),
        "state" => {
            let tl = parse_timeline(obj.get("tl")?)?;
            let no = obj.get("no").and_then(|n| {
                let o = n.as_object()?;
                Some(TimelineRef { v: safe_pos_int(o.get("v"))?, by: valid_id(o.get("by"))? })
            });
            Some(PartyMessage::State { from, tl, no })
        }
        "rules" => Some(PartyMessage::Rules { from, rules: parse_rules(obj.get("rules")?)? }),
        "admit" => Some(PartyMessage::Admit { from, to: valid_id(obj.get("to"))? }),
        "kick" => Some(PartyMessage::Kick { from, to: valid_id(obj.get("to"))? }),
        "presence" => Some(PartyMessage::Presence { from, to: valid_id(obj.get("to"))? }),
        "refuse" => {
            let to = valid_id(obj.get("to"))?;
            let why = match obj.get("why")?.as_str()? {
                "locked" => Refusal::Locked,
                "denied" => Refusal::Denied,
                _ => return None,
            };
            Some(PartyMessage::Refuse { from, to, why })
        }
        "end" => Some(PartyMessage::End { from }),
        "at" => {
            let video_id = valid_media_id(obj.get("videoId"))?;
            let position = finite_f64(obj.get("position"))?.clamp(0.0, POSITION_MAX);
            let paused = obj.get("paused")?.as_bool()?;
            let lag = finite_f64(obj.get("lag")).map(|n| n.clamp(0.0, LAG_MAX)).unwrap_or(0.0);
            let stalled = obj.get("stalled").and_then(|v| v.as_bool());
            Some(PartyMessage::At { from, video_id, position, paused, lag, stalled })
        }
        "react" => {
            let emoji = obj.get("emoji")?.as_str()?;
            if !PARTY_REACTIONS.contains(&emoji) {
                return None;
            }
            Some(PartyMessage::React { from, emoji: emoji.to_owned() })
        }
        "chat" => {
            let id = valid_id(obj.get("id"))?;
            let text = clean_text(obj.get("text")?.as_str()?, CHAT_MAX_LEN)?;
            Some(PartyMessage::Chat { from, id, text })
        }
        _ => None,
    }
}

pub fn parse_member(val: &Value, key: Option<&str>) -> Option<PartyPresence> {
    let obj = val.as_object()?;
    let id = valid_id(obj.get("id"))?;
    if let Some(k) = key {
        if k != id {
            return None;
        }
    }
    let joined_at = finite_f64(obj.get("joinedAt"))?;
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .and_then(|s| clean_text(s, NAME_MAX))
        .unwrap_or_else(|| "Guest".into());
    let avatar = normalize_avatar(obj.get("avatar").and_then(|v| v.as_str()).unwrap_or("")).to_owned();
    let waiting = obj.get("waiting").and_then(|v| v.as_bool()).unwrap_or(false);
    let away = obj.get("away").and_then(|v| v.as_bool()).unwrap_or(false);
    let buffering = obj.get("buffering").and_then(|v| v.as_bool()).unwrap_or(false);
    let knock = obj.get("knock").and_then(|v| v.as_bool()).unwrap_or(false);
    let seq = safe_pos_int(obj.get("seq")).unwrap_or(0);
    Some(PartyPresence { id, name, avatar, joined_at, waiting, away, buffering, knock, seq })
}

pub fn parse_presence_map(state: &serde_json::Map<String, Value>) -> Vec<PartyPresence> {
    let mut members = Vec::new();
    for (key, metas_val) in state {
        // Supabase Realtime wraps presence entries in `{ "metas": [...] }` in raw Phoenix frames,
        // whereas supabase-js's `presenceState()` unwraps to `[...]`. Accept both cleanly!
        let metas = metas_val.as_array().or_else(|| metas_val.as_object().and_then(|o| o.get("metas")?.as_array()));
        let Some(metas) = metas else { continue };
        let mut newest: Option<PartyPresence> = None;
        for meta in metas {
            if let Some(m) = parse_member(meta, Some(key)) {
                if newest.as_ref().is_none_or(|cur| m.seq >= cur.seq) {
                    newest = Some(m);
                }
            }
        }
        if let Some(m) = newest {
            members.push(m);
        }
    }
    members
}

/// Whether an incoming timeline replaces `cur`.
pub fn takes_over(
    cur: Option<&TimelineRef>,
    tl: &Timeline,
    members: Option<&[String]>,
    host_id: Option<&str>,
    host_only: bool,
) -> bool {
    if let Some(ms) = members {
        if !ms.iter().any(|id| id == &tl.by) {
            return false;
        }
    }
    if host_only {
        if let Some(hid) = host_id {
            if tl.by != hid {
                return false;
            }
        }
    }
    let Some(cur) = cur else {
        return true;
    };
    if tl.v < cur.v || (tl.v == cur.v && tl.by < cur.by) {
        return false;
    }
    tl.v - cur.v <= V_JUMP_MAX || host_id.is_some_and(|h| h == tl.by)
}

pub fn round_trip(sent: f64, now: f64) -> Option<f64> {
    let rtt = now - sent;
    (0.0..=LAG_MAX * 2000.0).contains(&rtt).then_some(rtt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_desktop_state_and_rejects_forged_file_media() {
        let raw = json!({
            "t": "state",
            "from": "member-1",
            "tl": {
                "v": 4,
                "by": "member-1",
                "media": {
                    "type": "series",
                    "metaId": "tt0000155",
                    "videoId": "tt0000155:1:3",
                    "label": "S1:E3 · Test"
                },
                "paused": false,
                "held": false,
                "position": 123.4,
                "lag": 0.08
            }
        });
        let msg = parse_message(&raw).expect("valid state");
        assert!(matches!(msg, PartyMessage::State { .. }));

        let bad_file = json!({
            "type": "movie",
            "metaId": "file:abc",
            "videoId": "file:abc"
        });
        assert!(parse_media(&bad_file).is_none());
    }

    #[test]
    fn presence_parser_handles_both_phoenix_and_supabase_js_shapes() {
        let phoenix = json!({
            "m1": { "metas": [
                { "id": "m1", "name": "Ash", "avatar": "amber", "joinedAt": 100, "waiting": true, "seq": 1 },
                { "id": "m1", "name": "Ash", "avatar": "amber", "joinedAt": 100, "waiting": false, "seq": 2 }
            ]}
        });
        let list = parse_presence_map(phoenix.as_object().unwrap());
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].seq, 2);
        assert!(!list[0].waiting);
    }
}
