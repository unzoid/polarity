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
struct Frame<'a, P: Serialize> {
    topic: &'a str,
    event: &'static str,
    payload: P,
    #[serde(rename = "ref")]
    ref_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    join_ref: Option<String>,
}

fn encode_frame<P: Serialize>(
    topic: &str,
    event: &'static str,
    payload: P,
    ref_id: u64,
    join_ref: Option<u64>,
) -> String {
    let frame =
        Frame { topic, event, payload, ref_id: ref_id.to_string(), join_ref: join_ref.map(|jr| jr.to_string()) };
    serde_json::to_string(&frame).unwrap_or_default()
}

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
struct AccessTokenPayload<'a> {
    access_token: &'a str,
}

#[derive(Serialize)]
struct EnvelopePayload<'a, M: Serialize + ?Sized> {
    #[serde(rename = "type")]
    ty: &'static str,
    event: &'static str,
    payload: &'a M,
}

pub fn encode_join(topic: &str, access_token: &str, presence_key: &str, ref_id: u64) -> String {
    encode_frame(
        topic,
        "phx_join",
        JoinPayload {
            config: JoinConfig {
                broadcast: BroadcastConfig { ack: false, self_echo: true },
                presence: PresenceConfig { key: presence_key, enabled: true },
                postgres_changes: [],
                private: true,
            },
            access_token,
        },
        ref_id,
        Some(ref_id),
    )
}

pub fn encode_access_token(topic: &str, access_token: &str, ref_id: u64) -> String {
    encode_frame(topic, "access_token", AccessTokenPayload { access_token }, ref_id, None)
}

pub fn encode_broadcast(topic: &str, message: &Value, ref_id: u64, join_ref: u64) -> String {
    encode_frame(
        topic,
        "broadcast",
        EnvelopePayload { ty: "broadcast", event: "m", payload: message },
        ref_id,
        Some(join_ref),
    )
}

pub fn encode_track(topic: &str, presence: &PartyPresence, ref_id: u64, join_ref: u64) -> String {
    encode_frame(
        topic,
        "presence",
        EnvelopePayload { ty: "presence", event: "track", payload: presence },
        ref_id,
        Some(join_ref),
    )
}

pub fn encode_heartbeat(ref_id: u64) -> String {
    encode_frame("phoenix", "heartbeat", EmptyObj {}, ref_id, None)
}

pub fn encode_leave(topic: &str, ref_id: u64, join_ref: u64) -> String {
    encode_frame(topic, "phx_leave", EmptyObj {}, ref_id, Some(join_ref))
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

fn ref_matches_u64(v: &Value, expected: u64) -> bool {
    v.as_str().is_some_and(|s| s.parse::<u64>().ok() == Some(expected)) || v.as_u64() == Some(expected)
}

fn is_join_reply(obj: &Map<String, Value>, expected_join_ref: Option<u64>) -> bool {
    let (Some(r), Some(ejr)) = (obj.get("ref"), expected_join_ref) else {
        return false;
    };
    if !ref_matches_u64(r, ejr) {
        return false;
    }
    obj.get("join_ref").filter(|v| !v.is_null()).is_none_or(|jr| r == jr && ref_matches_u64(jr, ejr))
}

/// Decodes a single Phoenix v1 JSON text frame for `expected_topic`.
pub fn decode_frame(raw: &str, expected_topic: &str, expected_join_ref: Option<u64>) -> Option<InboundFrame> {
    decode_frame_with_heartbeat(raw, expected_topic, expected_join_ref, None)
}

/// Match the outstanding heartbeat on the socket as well as the room join.
pub fn decode_frame_with_heartbeat(
    raw: &str,
    expected_topic: &str,
    expected_join_ref: Option<u64>,
    expected_heartbeat: Option<u64>,
) -> Option<InboundFrame> {
    let Value::Object(mut obj) = serde_json::from_str(raw).ok()? else {
        return None;
    };
    let topic = obj.get("topic")?.as_str()?;
    let event = obj.get("event")?.as_str()?;

    if topic == "phoenix" && event == "phx_reply" {
        if expected_heartbeat.is_some_and(|r| obj.get("ref").is_none_or(|v| !ref_matches_u64(v, r)))
            || obj.get("payload")?.get("status")?.as_str()? != "ok"
        {
            return Some(InboundFrame::Ignored);
        }
        return Some(InboundFrame::HeartbeatAck);
    }
    if topic != expected_topic
        || obj
            .get("join_ref")
            .is_some_and(|jr| !jr.is_null() && expected_join_ref.is_none_or(|r| !ref_matches_u64(jr, r)))
    {
        return Some(InboundFrame::Ignored);
    }
    let event = event.to_owned();
    let payload = obj.remove("payload").unwrap_or(Value::Null);
    match event.as_str() {
        "phx_reply" if is_join_reply(&obj, expected_join_ref) => {
            if payload.get("status").and_then(Value::as_str) == Some("ok") {
                Some(InboundFrame::Joined)
            } else {
                let resp = payload.get("response").unwrap_or(&Value::Null);
                let message = take_msg(resp, "reason", "message", "Channel join rejected");
                Some(InboundFrame::JoinError { setup: is_setup_error(&message), message })
            }
        }
        "phx_close" => Some(InboundFrame::Closed { message: take_msg(&payload, "message", "reason", "") }),
        "phx_error" => {
            let message = take_msg(&payload, "message", "reason", "Realtime channel error");
            Some(InboundFrame::JoinError { setup: is_setup_error(&message), message })
        }
        "system" if payload.get("status").and_then(Value::as_str) == Some("error") => {
            Some(InboundFrame::SystemError(take_msg(&payload, "message", "message", "")))
        }
        "broadcast" => {
            let Value::Object(mut p) = payload else {
                return Some(InboundFrame::Ignored);
            };
            if p.get("event").and_then(Value::as_str) == Some("m") {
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
            if self.state.len() >= crate::room::MAX_PEERS {
                break;
            }
            let metas = extract_metas_ref(v);
            if !metas.is_empty() {
                let parsed: Vec<TrackedMeta> =
                    metas.iter().rev().take(16).rev().map(|m| parse_tracked_meta(m, k)).collect();
                self.state.insert(k.clone(), parsed);
            }
        }
        self.members()
    }

    pub fn apply_diff(&mut self, joins: &Map<String, Value>, leaves: &Map<String, Value>) -> Vec<PartyPresence> {
        for (k, v) in leaves {
            let leave_refs: Vec<&str> = extract_metas_ref(v).iter().filter_map(meta_ref).collect();
            if let Some(existing) = self.state.get_mut(k) {
                if leave_refs.is_empty() {
                    existing.clear();
                } else {
                    existing.retain(|m| m.phx_ref.as_deref().is_none_or(|rf| !leave_refs.contains(&rf)));
                }
                if existing.is_empty() {
                    self.state.remove(k);
                }
            }
        }
        for (k, v) in joins {
            if self.state.len() >= crate::room::MAX_PEERS && !self.state.contains_key(k) {
                continue;
            }
            let joined = extract_metas_ref(v);
            if !joined.is_empty() {
                let entry = self.state.entry(k.clone()).or_default();
                for m in joined {
                    let tracked = parse_tracked_meta(m, k);
                    if let Some(ref nr) = tracked.phx_ref {
                        entry.retain(|e| e.phx_ref.as_deref() != Some(nr.as_str()));
                    }
                    if entry.len() >= 16 {
                        entry.remove(0);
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
                    if newest.is_none_or(|cur| p.revision_cmp(cur).is_ge()) {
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
    v.as_array().or_else(|| v.as_object().and_then(|o| o.get("metas")?.as_array())).map_or(&[], Vec::as_slice)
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
        assert_eq!(decode_frame(&reply, &topic, Some(1)), Some(InboundFrame::Joined));

        // Phoenix v1 JSON replies omit `join_ref` and match against the tracked `expected_join_ref`.
        let v1_reply = json!({
            "topic": topic, "event": "phx_reply", "payload": { "status": "ok", "response": {} },
            "ref": "1"
        })
        .to_string();
        assert_eq!(decode_frame(&v1_reply, &topic, Some(1)), Some(InboundFrame::Joined));
        assert_eq!(decode_frame(&v1_reply, &topic, Some(2)), Some(InboundFrame::Ignored));
        assert_eq!(decode_frame(&v1_reply, &topic, None), Some(InboundFrame::Ignored));

        let v1_err = json!({
            "topic": topic, "event": "phx_reply",
            "payload": { "status": "error", "response": { "reason": "Unauthorized policy" } },
            "ref": "3"
        })
        .to_string();
        assert_eq!(
            decode_frame(&v1_err, &topic, Some(3)),
            Some(InboundFrame::JoinError { setup: true, message: "Unauthorized policy".into() })
        );

        let mut tracker = PresenceTracker::default();
        let joins = json!({ "m1": { "metas": [{ "id": "m1", "name": "Ash", "avatar": "amber", "joinedAt": 10, "waiting": false, "seq": 1, "phx_ref": "r1" }] } });
        let ms = tracker.apply_diff(joins.as_object().unwrap(), &Map::new());
        assert_eq!(ms.len(), 1);
        assert_eq!(ms[0].id, "m1");

        let leaves = json!({ "m1": { "metas": [{ "phx_ref": "r1" }] } });
        assert!(tracker.apply_diff(&Map::new(), leaves.as_object().unwrap()).is_empty());
    }

    #[test]
    fn ignores_stale_join_replies_even_when_join_ref_matches_ref() {
        let topic = party_topic("ABCDEF");
        let stale_err = json!({
            "topic": topic,
            "event": "phx_reply",
            "ref": "1",
            "join_ref": "1",
            "payload": { "status": "error", "response": { "reason": "Unauthorized" } }
        })
        .to_string();
        assert_eq!(decode_frame(&stale_err, &topic, Some(5)), Some(InboundFrame::Ignored));
        assert_eq!(decode_frame(&stale_err, &topic, None), Some(InboundFrame::Ignored));
        assert_eq!(
            decode_frame(&stale_err, &topic, Some(1)),
            Some(InboundFrame::JoinError { setup: true, message: "Unauthorized".into() })
        );

        let mismatched_jr = json!({
            "topic": topic,
            "event": "phx_reply",
            "ref": "5",
            "join_ref": "1",
            "payload": { "status": "ok", "response": {} }
        })
        .to_string();
        assert_eq!(decode_frame(&mismatched_jr, &topic, Some(5)), Some(InboundFrame::Ignored));

        let matching = json!({
            "topic": topic,
            "event": "phx_reply",
            "ref": "5",
            "join_ref": "5",
            "payload": { "status": "ok", "response": {} }
        })
        .to_string();
        assert_eq!(decode_frame(&matching, &topic, Some(5)), Some(InboundFrame::Joined));
    }

    #[test]
    fn closures_and_heartbeat_acks_belong_to_current_socket() {
        for event in ["phx_error", "phx_close"] {
            let frame = json!({"topic":"topic","event":event,"join_ref":"4","payload":{}}).to_string();
            assert_eq!(decode_frame(&frame, "topic", Some(6)), Some(InboundFrame::Ignored));
            assert_ne!(decode_frame(&frame, "topic", Some(4)), Some(InboundFrame::Ignored));
        }
        let ack = json!({"topic":"phoenix","event":"phx_reply","payload":{"status":"ok"},"ref":8}).to_string();
        assert_eq!(decode_frame_with_heartbeat(&ack, "topic", Some(6), Some(7)), Some(InboundFrame::Ignored));
        assert_eq!(decode_frame_with_heartbeat(&ack, "topic", Some(6), Some(8)), Some(InboundFrame::HeartbeatAck));
    }
}
