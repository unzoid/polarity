//! Supabase Realtime Phoenix v1 WebSocket wire codec & presence diff tracker.
//! Wire-compatible with `@supabase/supabase-js` private channels (`realtime:party:<code>`).

use std::collections::HashMap;

use serde::Serialize;
use serde_json::{Map, Value};
use url::Url;

use crate::messages::{parse_member, PartyPresence};

/// Builds the Supabase Realtime WebSocket URL (`wss://<host>/realtime/v1/websocket?apikey=...&vsn=1.0.0`).
pub fn realtime_ws_url(supabase_url: &str, anon_key: &str) -> Result<String, String> {
    let mut url = Url::parse(supabase_url.trim()).map_err(|e| format!("Invalid Supabase URL: {e}"))?;
    let ws_scheme = match url.scheme() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        other => return Err(format!("Unsupported URL scheme: {other}")),
    };
    url.set_scheme(ws_scheme).map_err(|_| "Could not set WebSocket scheme".to_owned())?;
    url.set_path("/realtime/v1/websocket");
    url.query_pairs_mut().clear().append_pair("apikey", anon_key.trim()).append_pair("vsn", "1.0.0");
    Ok(url.to_string())
}

/// Canonical Supabase Realtime Phoenix topic for a party code (`realtime:party:<code>`).
pub fn party_topic(code: &str) -> String {
    format!("realtime:party:{code}")
}

#[derive(Serialize)]
struct EmptyObj {}

#[derive(Serialize)]
struct BroadcastConfig {
    ack: bool,
    #[serde(rename = "self")]
    self_echo: bool,
}

#[derive(Serialize)]
struct PresenceConfig<'a> {
    key: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
struct JoinConfig<'a> {
    broadcast: BroadcastConfig,
    presence: PresenceConfig<'a>,
    postgres_changes: [(); 0],
    private: bool,
}

#[derive(Serialize)]
struct JoinPayload<'a> {
    config: JoinConfig<'a>,
    access_token: &'a str,
}

#[derive(Serialize)]
struct JoinFrame<'a> {
    topic: &'a str,
    event: &'static str,
    payload: JoinPayload<'a>,
    #[serde(rename = "ref")]
    ref_id: String,
    join_ref: String,
}

#[derive(Serialize)]
struct AccessTokenPayload<'a> {
    access_token: &'a str,
}

#[derive(Serialize)]
struct RefFrame<'a, P: Serialize> {
    topic: &'a str,
    event: &'static str,
    payload: P,
    #[serde(rename = "ref")]
    ref_id: String,
}

#[derive(Serialize)]
struct JoinRefFrame<'a, P: Serialize> {
    topic: &'a str,
    event: &'static str,
    payload: P,
    #[serde(rename = "ref")]
    ref_id: String,
    join_ref: String,
}

#[derive(Serialize)]
struct BroadcastPayload<'a, M: Serialize + ?Sized> {
    #[serde(rename = "type")]
    ty: &'static str,
    event: &'static str,
    payload: &'a M,
}

#[derive(Serialize)]
struct TrackPayload<'a> {
    #[serde(rename = "type")]
    ty: &'static str,
    event: &'static str,
    payload: &'a PartyPresence,
}

pub fn encode_join(topic: &str, access_token: &str, presence_key: &str, ref_id: u64) -> String {
    let r = ref_id.to_string();
    let frame = JoinFrame {
        topic,
        event: "phx_join",
        payload: JoinPayload {
            config: JoinConfig {
                broadcast: BroadcastConfig { ack: false, self_echo: true },
                presence: PresenceConfig { key: presence_key, enabled: true },
                postgres_changes: [],
                private: true,
            },
            access_token,
        },
        ref_id: r.clone(),
        join_ref: r,
    };
    serde_json::to_string(&frame).unwrap_or_default()
}

pub fn encode_access_token(topic: &str, access_token: &str, ref_id: u64) -> String {
    let frame = RefFrame {
        topic,
        event: "access_token",
        payload: AccessTokenPayload { access_token },
        ref_id: ref_id.to_string(),
    };
    serde_json::to_string(&frame).unwrap_or_default()
}

pub fn encode_broadcast(topic: &str, message: &Value, ref_id: u64, join_ref: u64) -> String {
    let frame = JoinRefFrame {
        topic,
        event: "broadcast",
        payload: BroadcastPayload { ty: "broadcast", event: "m", payload: message },
        ref_id: ref_id.to_string(),
        join_ref: join_ref.to_string(),
    };
    serde_json::to_string(&frame).unwrap_or_default()
}

pub fn encode_track(topic: &str, presence: &PartyPresence, ref_id: u64, join_ref: u64) -> String {
    let frame = JoinRefFrame {
        topic,
        event: "presence",
        payload: TrackPayload { ty: "presence", event: "track", payload: presence },
        ref_id: ref_id.to_string(),
        join_ref: join_ref.to_string(),
    };
    serde_json::to_string(&frame).unwrap_or_default()
}

pub fn encode_heartbeat(ref_id: u64) -> String {
    let frame = RefFrame { topic: "phoenix", event: "heartbeat", payload: EmptyObj {}, ref_id: ref_id.to_string() };
    serde_json::to_string(&frame).unwrap_or_default()
}

pub fn encode_leave(topic: &str, ref_id: u64, join_ref: u64) -> String {
    let frame = JoinRefFrame {
        topic,
        event: "phx_leave",
        payload: EmptyObj {},
        ref_id: ref_id.to_string(),
        join_ref: join_ref.to_string(),
    };
    serde_json::to_string(&frame).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq)]
pub enum InboundFrame {
    Joined,
    JoinError { setup: bool, message: String },
    Closed { message: String },
    Broadcast(Value),
    PresenceState(Map<String, Value>),
    PresenceDiff { joins: Map<String, Value>, leaves: Map<String, Value> },
    SystemError(String),
    HeartbeatAck,
    Ignored,
}

fn is_setup_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("unauthoriz")
        || lower.contains("unauthoris")
        || lower.contains("permission")
        || lower.contains("policy")
        || lower.contains("not allowed")
}

/// Decodes a single Phoenix v1 JSON text frame for `expected_topic`.
pub fn decode_frame(raw: &str, expected_topic: &str) -> Option<InboundFrame> {
    let Value::Object(mut obj) = serde_json::from_str(raw).ok()? else {
        return None;
    };
    let topic = obj.get("topic")?.as_str()?;
    let event = obj.get("event")?.as_str()?;

    if topic == "phoenix" && event == "phx_reply" {
        return Some(InboundFrame::HeartbeatAck);
    }
    if topic != expected_topic {
        return Some(InboundFrame::Ignored);
    }
    let event = event.to_owned();
    let payload = obj.remove("payload").unwrap_or(Value::Null);
    match event.as_str() {
        "phx_reply" => {
            let status = payload.get("status").and_then(|s| s.as_str()).unwrap_or("");
            let is_join_reply = obj.get("ref").is_some() && obj.get("ref") == obj.get("join_ref");
            if is_join_reply {
                if status == "ok" {
                    return Some(InboundFrame::Joined);
                }
                let reason = payload
                    .get("response")
                    .and_then(|r| r.get("reason").or_else(|| r.get("message")))
                    .and_then(|s| s.as_str())
                    .unwrap_or("Channel join rejected");
                return Some(InboundFrame::JoinError {
                    setup: is_setup_error(reason),
                    message: reason.chars().take(120).collect(),
                });
            }
            Some(InboundFrame::Ignored)
        }
        "phx_close" => {
            let msg = payload
                .get("message")
                .or_else(|| payload.get("reason"))
                .and_then(|s| s.as_str())
                .unwrap_or("")
                .chars()
                .take(120)
                .collect();
            Some(InboundFrame::Closed { message: msg })
        }
        "phx_error" => {
            let msg = payload
                .get("message")
                .or_else(|| payload.get("reason"))
                .and_then(|s| s.as_str())
                .unwrap_or("Realtime channel error");
            Some(InboundFrame::JoinError { setup: is_setup_error(msg), message: msg.chars().take(120).collect() })
        }
        "system" => {
            if payload.get("status").and_then(|s| s.as_str()) == Some("error") {
                let msg = payload.get("message").and_then(|s| s.as_str()).unwrap_or("").chars().take(120).collect();
                return Some(InboundFrame::SystemError(msg));
            }
            Some(InboundFrame::Ignored)
        }
        "broadcast" => {
            let Value::Object(mut p) = payload else {
                return Some(InboundFrame::Ignored);
            };
            if p.get("event").and_then(|s| s.as_str()) == Some("m") {
                let inner = p.remove("payload")?;
                return Some(InboundFrame::Broadcast(inner));
            }
            Some(InboundFrame::Ignored)
        }
        "presence_state" => {
            let Value::Object(map) = payload else {
                return None;
            };
            Some(InboundFrame::PresenceState(map))
        }
        "presence_diff" => {
            let Value::Object(mut p) = payload else {
                return Some(InboundFrame::PresenceDiff { joins: Map::new(), leaves: Map::new() });
            };
            let joins = match p.remove("joins") {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            };
            let leaves = match p.remove("leaves") {
                Some(Value::Object(m)) => m,
                _ => Map::new(),
            };
            Some(InboundFrame::PresenceDiff { joins, leaves })
        }
        _ => Some(InboundFrame::Ignored),
    }
}

#[derive(Debug, Clone)]
struct TrackedMeta {
    phx_ref: Option<String>,
    presence: Option<PartyPresence>,
}

/// Maintains Phoenix presence state across `presence_state` and incremental `presence_diff` frames,
/// storing already-parsed [`PartyPresence`] entries so diffs never re-clone or re-parse unchanged peers.
#[derive(Debug, Default, Clone)]
pub struct PresenceTracker {
    state: HashMap<String, Vec<TrackedMeta>>,
}

impl PresenceTracker {
    pub fn clear(&mut self) {
        self.state.clear();
    }

    pub fn apply_state(&mut self, map: &Map<String, Value>) -> Vec<PartyPresence> {
        self.state.clear();
        for (k, v) in map {
            let metas = extract_metas_ref(v);
            if !metas.is_empty() {
                let parsed: Vec<TrackedMeta> = metas.iter().map(|m| parse_tracked_meta(m, k)).collect();
                self.state.insert(k.clone(), parsed);
            }
        }
        self.members()
    }

    pub fn apply_diff(&mut self, joins: &Map<String, Value>, leaves: &Map<String, Value>) -> Vec<PartyPresence> {
        for (k, v) in leaves {
            let leave_refs: Vec<&str> = extract_metas_ref(v)
                .iter()
                .filter_map(|m| meta_ref(m))
                .collect();
            if let Some(existing) = self.state.get_mut(k) {
                if leave_refs.is_empty() {
                    existing.clear();
                } else {
                    existing.retain(|m| {
                        m.phx_ref.as_deref().is_none_or(|rf| !leave_refs.contains(&rf))
                    });
                }
                if existing.is_empty() {
                    self.state.remove(k);
                }
            }
        }
        for (k, v) in joins {
            let joined = extract_metas_ref(v);
            if !joined.is_empty() {
                let entry = self.state.entry(k.clone()).or_default();
                for m in joined {
                    let tracked = parse_tracked_meta(m, k);
                    if let Some(ref nr) = tracked.phx_ref {
                        entry.retain(|e| e.phx_ref.as_deref() != Some(nr.as_str()));
                    }
                    entry.push(tracked);
                }
            }
        }
        self.members()
    }

    pub fn members(&self) -> Vec<PartyPresence> {
        let mut out = Vec::with_capacity(self.state.len());
        for metas in self.state.values() {
            let mut newest: Option<&PartyPresence> = None;
            for m in metas {
                if let Some(p) = &m.presence {
                    if newest.is_none_or(|cur| p.seq >= cur.seq) {
                        newest = Some(p);
                    }
                }
            }
            if let Some(p) = newest {
                out.push(p.clone());
            }
        }
        out
    }
}

fn meta_ref(v: &Value) -> Option<&str> {
    v.get("phx_ref").or_else(|| v.get("presence_ref")).and_then(Value::as_str)
}

fn parse_tracked_meta(v: &Value, key: &str) -> TrackedMeta {
    TrackedMeta { phx_ref: meta_ref(v).map(str::to_owned), presence: parse_member(v, Some(key)) }
}

fn extract_metas_ref(v: &Value) -> &[Value] {
    if let Some(arr) = v.as_array() {
        return arr.as_slice();
    }
    if let Some(arr) = v.as_object().and_then(|o| o.get("metas")?.as_array()) {
        return arr.as_slice();
    }
    &[]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn encodes_and_decodes_phoenix_realtime_frames() {
        let ws = realtime_ws_url("https://demo.example.com", "anon_tok").unwrap();
        assert_eq!(ws, "wss://demo.example.com/realtime/v1/websocket?apikey=anon_tok&vsn=1.0.0");

        let topic = party_topic("ABCDEF");
        let join = encode_join(&topic, "jwt_tok", "member-1", 1);
        let parsed: Value = serde_json::from_str(&join).unwrap();
        assert_eq!(parsed["topic"], "realtime:party:ABCDEF");
        assert_eq!(parsed["event"], "phx_join");
        assert_eq!(parsed["payload"]["config"]["private"], true);
        assert_eq!(parsed["payload"]["config"]["broadcast"]["self"], true);
        assert_eq!(parsed["payload"]["config"]["presence"]["key"], "member-1");

        let reply = json!({
            "topic": topic,
            "event": "phx_reply",
            "payload": { "status": "ok", "response": {} },
            "ref": "1",
            "join_ref": "1"
        })
        .to_string();
        assert_eq!(decode_frame(&reply, &topic), Some(InboundFrame::Joined));

        let mut tracker = PresenceTracker::default();
        let joins = json!({
            "m1": { "metas": [{ "id": "m1", "name": "Ash", "avatar": "amber", "joinedAt": 10, "waiting": false, "seq": 1, "phx_ref": "r1" }] }
        });
        let ms = tracker.apply_diff(joins.as_object().unwrap(), &Map::new());
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].id, "m1");

        let leaves = json!({ "m1": { "metas": [{ "phx_ref": "r1" }] } });
        let ms2 = tracker.apply_diff(&Map::new(), leaves.as_object().unwrap());
        assert!(ms2.is_empty());
    }
}
