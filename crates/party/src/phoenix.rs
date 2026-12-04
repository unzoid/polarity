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

fn encode_frame(topic: &str, event: &str, payload: Value, ref_id: u64, join_ref: Option<u64>) -> String {
    let mut frame = json!({ "topic": topic, "event": event, "payload": payload, "ref": ref_id.to_string() });
    if let Some(jr) = join_ref {
        frame["join_ref"] = Value::String(jr.to_string());
    }
    frame.to_string()
}

pub fn encode_join(topic: &str, access_token: &str, presence_key: &str, ref_id: u64) -> String {
    encode_frame(
        topic,
        "phx_join",
        json!({
            "config": {
                "broadcast": { "ack": false, "self": true },
                "presence": { "key": presence_key, "enabled": true },
                "postgres_changes": [],
                "private": true
            },
            "access_token": access_token
        }),
        ref_id,
        Some(ref_id),
    )
}

pub fn encode_access_token(topic: &str, access_token: &str, ref_id: u64) -> String {
    encode_frame(topic, "access_token", json!({ "access_token": access_token }), ref_id, None)
}

pub fn encode_broadcast(topic: &str, message: &Value, ref_id: u64, join_ref: u64) -> String {
    encode_frame(
        topic,
        "broadcast",
        json!({ "type": "broadcast", "event": "m", "payload": message }),
        ref_id,
        Some(join_ref),
    )
}

pub fn encode_track(topic: &str, presence: &PartyPresence, ref_id: u64, join_ref: u64) -> String {
    encode_frame(
        topic,
        "presence",
        json!({ "type": "presence", "event": "track", "payload": presence }),
        ref_id,
        Some(join_ref),
    )
}

pub fn encode_heartbeat(ref_id: u64) -> String {
    encode_frame("phoenix", "heartbeat", json!({}), ref_id, None)
}

pub fn encode_leave(topic: &str, ref_id: u64, join_ref: u64) -> String {
    encode_frame(topic, "phx_leave", json!({}), ref_id, Some(join_ref))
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
    ["unauthoriz", "unauthoris", "permission", "policy", "not allowed"].iter().any(|k| lower.contains(k))
}

fn take_msg(v: &Value, primary: &str, secondary: &str, fallback: &str) -> String {
    v.get(primary).or_else(|| v.get(secondary)).and_then(Value::as_str).unwrap_or(fallback).chars().take(120).collect()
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
    Some(match event {
        "phx_reply" if obj.get("ref").is_some() && obj.get("ref") == obj.get("join_ref") => {
            if payload.get("status").and_then(Value::as_str) == Some("ok") {
                InboundFrame::Joined
            } else {
                let resp = payload.get("response").unwrap_or(&Value::Null);
                let message = take_msg(resp, "reason", "message", "Channel join rejected");
                InboundFrame::JoinError { setup: is_setup_error(&message), message }
            }
        }
        "phx_close" => InboundFrame::Closed { message: take_msg(payload, "message", "reason", "") },
        "phx_error" => {
            let message = take_msg(payload, "message", "reason", "Realtime channel error");
            InboundFrame::JoinError { setup: is_setup_error(&message), message }
        }
        "system" if payload.get("status").and_then(Value::as_str) == Some("error") => {
            InboundFrame::SystemError(take_msg(payload, "message", "message", ""))
        }
        "broadcast" if payload.get("event").and_then(Value::as_str) == Some("m") => {
            InboundFrame::Broadcast(payload.get("payload")?.clone())
        }
        "presence_state" => InboundFrame::PresenceState(payload.as_object()?.clone()),
        "presence_diff" => InboundFrame::PresenceDiff {
            joins: payload.get("joins").and_then(Value::as_object).cloned().unwrap_or_default(),
            leaves: payload.get("leaves").and_then(Value::as_object).cloned().unwrap_or_default(),
        },
        _ => InboundFrame::Ignored,
    })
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
        self.state = map
            .iter()
            .filter_map(|(k, v)| {
                let metas = extract_metas(v);
                (!metas.is_empty()).then(|| (k.clone(), metas))
            })
            .collect();
        self.members()
    }

    pub fn apply_diff(&mut self, joins: &Map<String, Value>, leaves: &Map<String, Value>) -> Vec<PartyPresence> {
        for (k, v) in leaves {
            let leave_refs: Vec<String> =
                extract_metas(v).into_iter().filter_map(|m| meta_ref(&m).map(str::to_owned)).collect();
            if let Some(existing) = self.state.get_mut(k) {
                if leave_refs.is_empty() {
                    existing.clear();
                } else {
                    existing.retain(|m| meta_ref(m).is_none_or(|rf| !leave_refs.iter().any(|lr| lr == rf)));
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
                    if let Some(nr) = meta_ref(&m).map(str::to_owned) {
                        entry.retain(|e| meta_ref(e) != Some(nr.as_str()));
                    }
                    entry.push(m);
                }
            }
        }
        self.members()
    }

    pub fn members(&self) -> Vec<PartyPresence> {
        let map: Map<String, Value> = self.state.iter().map(|(k, v)| (k.clone(), Value::Array(v.clone()))).collect();
        parse_presence_map(&map)
    }
}

fn meta_ref(m: &Value) -> Option<&str> {
    m.get("phx_ref").or_else(|| m.get("presence_ref")).and_then(Value::as_str)
}

fn extract_metas(v: &Value) -> Vec<Value> {
    v.as_array().or_else(|| v.as_object().and_then(|o| o.get("metas")?.as_array())).cloned().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_phoenix_realtime_frames() {
        let ws = realtime_ws_url("https://demo.example.com", "anon_tok").unwrap();
        assert_eq!(ws, "wss://demo.example.com/realtime/v1/websocket?apikey=anon_tok&vsn=1.0.0");

        let topic = party_topic("ABCDEF");
        let parsed: Value = serde_json::from_str(&encode_join(&topic, "jwt_tok", "member-1", 1)).unwrap();
        assert_eq!(parsed["topic"], "realtime:party:ABCDEF");
        assert_eq!(parsed["event"], "phx_join");
        assert_eq!(parsed["payload"]["config"]["private"], true);
        assert_eq!(parsed["payload"]["config"]["broadcast"]["self"], true);
        assert_eq!(parsed["payload"]["config"]["presence"]["key"], "member-1");

        let reply = json!({
            "topic": topic, "event": "phx_reply", "payload": { "status": "ok", "response": {} },
            "ref": "1", "join_ref": "1"
        })
        .to_string();
        assert_eq!(decode_frame(&reply, &topic), Some(InboundFrame::Joined));

        let mut tracker = PresenceTracker::default();
        let joins = json!({ "m1": { "metas": [{ "id": "m1", "name": "Ash", "avatar": "amber", "joinedAt": 10, "waiting": false, "seq": 1, "phx_ref": "r1" }] } });
        let ms = tracker.apply_diff(joins.as_object().unwrap(), &Map::new());
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].id, "m1");

        let leaves = json!({ "m1": { "metas": [{ "phx_ref": "r1" }] } });
        assert!(tracker.apply_diff(&Map::new(), leaves.as_object().unwrap()).is_empty());
    }
}
