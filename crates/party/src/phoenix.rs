//! Supabase Realtime Phoenix v1 WebSocket wire codec & presence diff tracker.
//! Wire-compatible with `@supabase/supabase-js` private channels (`realtime:party:<code>`).

use std::collections::HashMap;

use serde_json::{json, Map, Value};
use url::Url;

use crate::messages::{parse_presence_map, PartyPresence};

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

pub fn encode_join(topic: &str, access_token: &str, presence_key: &str, ref_id: u64) -> String {
    let r = ref_id.to_string();
    json!({
        "topic": topic,
        "event": "phx_join",
        "payload": {
            "config": {
                "broadcast": { "ack": false, "self": true },
                "presence": { "key": presence_key, "enabled": true },
                "postgres_changes": [],
                "private": true
            },
            "access_token": access_token
        },
        "ref": r,
        "join_ref": r
    })
    .to_string()
}

pub fn encode_access_token(topic: &str, access_token: &str, ref_id: u64) -> String {
    json!({
        "topic": topic,
        "event": "access_token",
        "payload": { "access_token": access_token },
        "ref": ref_id.to_string()
    })
    .to_string()
}

pub fn encode_broadcast(topic: &str, message: &Value, ref_id: u64, join_ref: u64) -> String {
    json!({
        "topic": topic,
        "event": "broadcast",
        "payload": {
            "type": "broadcast",
            "event": "m",
            "payload": message
        },
        "ref": ref_id.to_string(),
        "join_ref": join_ref.to_string()
    })
    .to_string()
}

pub fn encode_track(topic: &str, presence: &PartyPresence, ref_id: u64, join_ref: u64) -> String {
    json!({
        "topic": topic,
        "event": "presence",
        "payload": {
            "type": "presence",
            "event": "track",
            "payload": presence
        },
        "ref": ref_id.to_string(),
        "join_ref": join_ref.to_string()
    })
    .to_string()
}

pub fn encode_heartbeat(ref_id: u64) -> String {
    json!({
        "topic": "phoenix",
        "event": "heartbeat",
        "payload": {},
        "ref": ref_id.to_string()
    })
    .to_string()
}

pub fn encode_leave(topic: &str, ref_id: u64, join_ref: u64) -> String {
    json!({
        "topic": topic,
        "event": "phx_leave",
        "payload": {},
        "ref": ref_id.to_string(),
        "join_ref": join_ref.to_string()
    })
    .to_string()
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
    let v: Value = serde_json::from_str(raw).ok()?;
    let obj = v.as_object()?;
    let topic = obj.get("topic")?.as_str()?;
    let event = obj.get("event")?.as_str()?;
    let payload = obj.get("payload").unwrap_or(&Value::Null);

    if topic == "phoenix" && event == "phx_reply" {
        return Some(InboundFrame::HeartbeatAck);
    }
    if topic != expected_topic {
        return Some(InboundFrame::Ignored);
    }
    match event {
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
            let ev = payload.get("event").and_then(|s| s.as_str()).unwrap_or("");
            if ev == "m" {
                let inner = payload.get("payload")?.clone();
                return Some(InboundFrame::Broadcast(inner));
            }
            Some(InboundFrame::Ignored)
        }
        "presence_state" => {
            let map = payload.as_object()?.clone();
            Some(InboundFrame::PresenceState(map))
        }
        "presence_diff" => {
            let joins = payload.get("joins").and_then(|j| j.as_object()).cloned().unwrap_or_default();
            let leaves = payload.get("leaves").and_then(|l| l.as_object()).cloned().unwrap_or_default();
            Some(InboundFrame::PresenceDiff { joins, leaves })
        }
        _ => Some(InboundFrame::Ignored),
    }
}

/// Maintains Phoenix presence state across `presence_state` and incremental `presence_diff` frames.
#[derive(Debug, Default, Clone)]
pub struct PresenceTracker {
    state: HashMap<String, Vec<Value>>,
}

impl PresenceTracker {
    pub fn clear(&mut self) {
        self.state.clear();
    }

    pub fn apply_state(&mut self, map: &Map<String, Value>) -> Vec<PartyPresence> {
        self.state.clear();
        for (k, v) in map {
            let metas = extract_metas(v);
            if !metas.is_empty() {
                self.state.insert(k.clone(), metas);
            }
        }
        self.members()
    }

    pub fn apply_diff(&mut self, joins: &Map<String, Value>, leaves: &Map<String, Value>) -> Vec<PartyPresence> {
        for (k, v) in leaves {
            let leave_refs: Vec<String> = extract_metas(v)
                .into_iter()
                .filter_map(|m| m.get("phx_ref").or_else(|| m.get("presence_ref"))?.as_str().map(str::to_owned))
                .collect();
            if let Some(existing) = self.state.get_mut(k) {
                if leave_refs.is_empty() {
                    existing.clear();
                } else {
                    existing.retain(|m| {
                        let r = m.get("phx_ref").or_else(|| m.get("presence_ref")).and_then(|s| s.as_str());
                        r.is_none_or(|rf| !leave_refs.iter().any(|lr| lr == rf))
                    });
                }
                if existing.is_empty() {
                    self.state.remove(k);
                }
            }
        }
        for (k, v) in joins {
            let joined = extract_metas(v);
            if !joined.is_empty() {
                let entry = self.state.entry(k.clone()).or_default();
                for m in joined {
                    let new_ref =
                        m.get("phx_ref").or_else(|| m.get("presence_ref")).and_then(|s| s.as_str()).map(str::to_owned);
                    if let Some(ref nr) = new_ref {
                        entry.retain(|e| {
                            e.get("phx_ref").or_else(|| e.get("presence_ref")).and_then(|s| s.as_str())
                                != Some(nr.as_str())
                        });
                    }
                    entry.push(m);
                }
            }
        }
        self.members()
    }

    pub fn members(&self) -> Vec<PartyPresence> {
        let mut map = Map::new();
        for (k, v) in &self.state {
            map.insert(k.clone(), Value::Array(v.clone()));
        }
        parse_presence_map(&map)
    }
}

fn extract_metas(v: &Value) -> Vec<Value> {
    if let Some(arr) = v.as_array() {
        return arr.clone();
    }
    if let Some(arr) = v.as_object().and_then(|o| o.get("metas")?.as_array()) {
        return arr.clone();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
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
