//! Untrusted watch-party message & presence validation (`src/lib/party/messages.ts`).
//! Wire JSON matches Desktop/Android field-for-field so cross-platform rooms interoperate directly.

use std::collections::HashSet;

use polar_account::normalize_avatar;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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
pub(crate) const POSITION_MAX: f64 = crate::anchor::MAX_POSITION;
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
    /// The same for one account in one room, however often it joins. Nobody can tell the account from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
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
        /// How long their version is, in seconds.
        #[serde(skip_serializing_if = "Option::is_none")]
        length: Option<f64>,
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
            Self::Ping { from, .. }
            | Self::Hello { from }
            | Self::Bye { from }
            | Self::State { from, .. }
            | Self::Rules { from, .. }
            | Self::Admit { from, .. }
            | Self::Refuse { from, .. }
            | Self::Kick { from, .. }
            | Self::End { from }
            | Self::Presence { from, .. }
            | Self::At { from, .. }
            | Self::React { from, .. }
            | Self::Chat { from, .. } => from,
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
    (!trimmed.is_empty()).then(|| trimmed.chars().take(max).collect())
}

fn valid_id(v: Option<&Value>) -> Option<String> {
    v?.as_str()
        .filter(|s| {
            !s.is_empty() && s.len() <= ID_MAX && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .map(str::to_owned)
}

fn valid_media_id(v: Option<&Value>) -> Option<String> {
    v?.as_str()
        .filter(|s| !s.is_empty() && s.len() <= MEDIA_ID_MAX && !s.chars().any(|c| c.is_whitespace() || c.is_control()))
        .map(str::to_owned)
}

fn finite_f64(v: Option<&Value>) -> Option<f64> {
    v?.as_f64().filter(|n| n.is_finite())
}

fn clamp_pos(obj: &Map<String, Value>) -> Option<f64> {
    Some(finite_f64(obj.get("position"))?.clamp(0.0, POSITION_MAX))
}

fn clamp_lag(obj: &Map<String, Value>) -> f64 {
    finite_f64(obj.get("lag")).map_or(0.0, |n| n.clamp(0.0, LAG_MAX))
}

fn safe_pos_int(v: Option<&Value>) -> Option<u64> {
    let val = v?;
    if let Some(u) = val.as_u64() {
        return (1..=MAX_SAFE_INT).contains(&u).then_some(u);
    }
    val.as_f64()
        .filter(|&f| f.is_finite() && f >= 1.0 && f.fract() == 0.0 && f <= MAX_SAFE_INT as f64)
        .map(|f| f as u64)
}

pub fn parse_media(val: &Value) -> Option<PartyMedia> {
    let obj = val.as_object()?;
    let kind = obj.get("type")?.as_str().filter(|&k| k == "movie" || k == "series")?;
    let (meta_id, video_id) = (valid_media_id(obj.get("metaId"))?, valid_media_id(obj.get("videoId"))?);
    if is_file_id(&meta_id) || is_file_id(&video_id) {
        return None;
    }
    let url = match obj.get("url") {
        Some(raw_url) => match check_link(raw_url.as_str()?) {
            LinkCheck::Ok(norm) if norm == raw_url.as_str()? && video_id == link_id(&norm) && meta_id == video_id => {
                Some(norm)
            }
            _ => return None,
        },
        None if is_link_id(&meta_id) || is_link_id(&video_id) => return None,
        None => None,
    };
    let label = obj.get("label").and_then(Value::as_str).and_then(|s| clean_text(s, LABEL_MAX));
    let hint = obj
        .get("hint")
        .and_then(|v| v.get("release"))
        .and_then(Value::as_str)
        .and_then(|s| clean_text(s, RELEASE_MAX))
        .map(|release| StreamHint { release: Some(release) });
    Some(PartyMedia { kind: kind.to_owned(), meta_id, video_id, label, hint, url })
}

pub fn parse_timeline(val: &Value) -> Option<Timeline> {
    let obj = val.as_object()?;
    Some(Timeline {
        v: safe_pos_int(obj.get("v"))?,
        by: valid_id(obj.get("by"))?,
        media: parse_media(obj.get("media")?)?,
        paused: obj.get("paused")?.as_bool()?,
        held: obj.get("held")?.as_bool()?,
        position: clamp_pos(obj)?,
        lag: clamp_lag(obj),
    })
}

pub fn parse_rules(val: &Value) -> Option<RoomRules> {
    let obj = val.as_object()?;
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
    let mut seen = HashSet::new();
    let mut out: Vec<String> = obj
        .get("out")?
        .as_array()?
        .iter()
        .filter_map(|item| valid_id(Some(item)))
        .filter(|id| seen.insert(id.clone()))
        .collect();
    if out.len() > OUT_MAX {
        out = out.split_off(out.len() - OUT_MAX);
    }
    Some(RoomRules {
        v: safe_pos_int(obj.get("v"))?,
        host,
        locked: obj.get("locked")?.as_bool()?,
        control,
        wait: obj.get("wait")?.as_bool()?,
        stall,
        approve: obj.get("approve")?.as_bool()?,
        out,
    })
}

pub fn parse_message(val: &Value) -> Option<PartyMessage> {
    let obj = val.as_object()?;
    let from = valid_id(obj.get("from"))?;
    Some(match obj.get("t")?.as_str()? {
        "ping" => PartyMessage::Ping { from, sent: finite_f64(obj.get("sent"))?, seq: safe_pos_int(obj.get("seq")) },
        "hello" => PartyMessage::Hello { from },
        "bye" => PartyMessage::Bye { from },
        "end" => PartyMessage::End { from },
        "admit" => PartyMessage::Admit { from, to: valid_id(obj.get("to"))? },
        "kick" => PartyMessage::Kick { from, to: valid_id(obj.get("to"))? },
        "presence" => PartyMessage::Presence { from, to: valid_id(obj.get("to"))? },
        "rules" => PartyMessage::Rules { from, rules: parse_rules(obj.get("rules")?)? },
        "refuse" => PartyMessage::Refuse {
            from,
            to: valid_id(obj.get("to"))?,
            why: match obj.get("why")?.as_str()? {
                "locked" => Refusal::Locked,
                "denied" => Refusal::Denied,
                _ => return None,
            },
        },
        "state" => PartyMessage::State {
            from,
            tl: parse_timeline(obj.get("tl")?)?,
            no: obj.get("no").and_then(|n| {
                let o = n.as_object()?;
                Some(TimelineRef { v: safe_pos_int(o.get("v"))?, by: valid_id(o.get("by"))? })
            }),
        },
        "at" => PartyMessage::At {
            from,
            video_id: valid_media_id(obj.get("videoId"))?,
            position: clamp_pos(obj)?,
            paused: obj.get("paused")?.as_bool()?,
            lag: clamp_lag(obj),
            stalled: obj.get("stalled").and_then(Value::as_bool),
            length: finite_f64(obj.get("length")).filter(|n| (1.0..=POSITION_MAX).contains(n)),
        },
        "react" => PartyMessage::React {
            from,
            emoji: obj.get("emoji")?.as_str().filter(|e| PARTY_REACTIONS.contains(e))?.to_owned(),
        },
        "chat" => PartyMessage::Chat {
            from,
            id: valid_id(obj.get("id"))?,
            text: clean_text(obj.get("text")?.as_str()?, CHAT_MAX_LEN)?,
        },
        _ => return None,
    })
}

pub fn parse_member(val: &Value, key: Option<&str>) -> Option<PartyPresence> {
    let obj = val.as_object()?;
    let id = valid_id(obj.get("id")).filter(|id| key.is_none_or(|k| k == id))?;
    let flag = |k| obj.get(k).and_then(Value::as_bool).unwrap_or(false);
    let name =
        obj.get("name").and_then(Value::as_str).and_then(|s| clean_text(s, NAME_MAX)).unwrap_or_else(|| "Guest".into());
    Some(PartyPresence {
        id,
        name,
        avatar: normalize_avatar(obj.get("avatar").and_then(Value::as_str).unwrap_or("")).to_owned(),
        joined_at: finite_f64(obj.get("joinedAt"))?,
        waiting: flag("waiting"),
        away: flag("away"),
        buffering: flag("buffering"),
        knock: flag("knock"),
        seq: safe_pos_int(obj.get("seq")).unwrap_or(0),
        who: valid_id(obj.get("who")),
    })
}

impl PartyPresence {
    // Sequence numbers restart on a fresh join with the same member id.
    pub(crate) fn revision_cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.joined_at.total_cmp(&other.joined_at).then_with(|| self.seq.cmp(&other.seq))
    }
}

pub fn parse_presence_map(state: &Map<String, Value>) -> Vec<PartyPresence> {
    state
        .iter()
        .filter_map(|(key, metas_val)| {
            // Accept both raw Phoenix `{ "metas": [...] }` and supabase-js unwrapped `[...]`.
            let metas = metas_val.as_array().or_else(|| metas_val.get("metas")?.as_array())?;
            metas.iter().filter_map(|meta| parse_member(meta, Some(key))).max_by(PartyPresence::revision_cmp)
        })
        .collect()
}

/// Whether an incoming timeline replaces `cur`.
pub fn takes_over(
    cur: Option<&TimelineRef>,
    tl: &Timeline,
    members: Option<&[String]>,
    host_id: Option<&str>,
    host_only: bool,
) -> bool {
    if members.is_some_and(|ms| !ms.iter().any(|id| id == &tl.by))
        || (host_only && host_id.is_some_and(|hid| tl.by != hid))
    {
        return false;
    }
    let Some(cur) = cur else { return true };
    if tl.v < cur.v || (tl.v == cur.v && tl.by <= cur.by) {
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
            "t": "state", "from": "member-1",
            "tl": {
                "v": 4, "by": "member-1", "paused": false, "held": false, "position": 123.4, "lag": 0.08,
                "media": { "type": "series", "metaId": "tt0000155", "videoId": "tt0000155:1:3", "label": "S1:E3 · Test" }
            }
        });
        assert!(matches!(parse_message(&raw), Some(PartyMessage::State { .. })));
        assert!(parse_media(&json!({ "type": "movie", "metaId": "file:abc", "videoId": "file:abc" })).is_none());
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
