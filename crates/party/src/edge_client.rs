//! Wire codec and client state machine for Polarity's Zero-Heartbeat Edge Watch Party
//! (`edge/party-worker/src/protocol.ts` & `edge/party-worker/src/room.ts`).
//!
//! Combines:
//! - Exact 25-byte RFC 5905 NTP ping/pong packet framing (`MSG_KIND_NTP = 0x02`)
//! - 48-byte binary [`TimelineAnchor`] LWW `(epoch, seq)` timeline sync
//! - [`NtpClock`] lowest-RTT Marzullo offset estimation + [`PllController`] micro-rate playback sync
//! - Compact JSON control envelopes (`roster`, `chat`, `reaction`, `buffering`, `rules`)

use serde::{Deserialize, Serialize};

use crate::anchor::{NtpClock, PllAction, PllController, TimelineAnchor, ANCHOR_WIRE_LEN};

/// Byte length of the binary RFC 5905 NTP ping/pong frame (`[u8 kind=0x02, f64 t1, f64 t2, f64 t3]`).
pub const NTP_WIRE_LEN: usize = 25;
/// Wire discriminator byte for NTP frames, matching `edge/party-worker/src/protocol.ts`.
pub const MSG_KIND_NTP: u8 = 0x02;

const MAX_CHAT_LEN: usize = 400;
const MAX_REACTION_LEN: usize = 16;

/// Decoded 25-byte RFC 5905 NTP packet carrying `t1` (client send), `t2` (server recv), `t3` (server send).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NtpPacket {
    pub t1: f64,
    pub t2: f64,
    pub t3: f64,
}

/// Encodes a 25-byte little-endian NTP packet matching `edge/party-worker/src/protocol.ts::encodeNtpPacket`.
pub fn encode_ntp_packet(t1: f64, t2: f64, t3: f64) -> [u8; NTP_WIRE_LEN] {
    let mut out = [0u8; NTP_WIRE_LEN];
    out[0] = MSG_KIND_NTP;
    out[1..9].copy_from_slice(&t1.to_le_bytes());
    out[9..17].copy_from_slice(&t2.to_le_bytes());
    out[17..25].copy_from_slice(&t3.to_le_bytes());
    out
}

/// Decodes a 25-byte little-endian NTP packet matching `edge/party-worker/src/protocol.ts::decodeNtpPacket`.
/// Returns `None` on wrong length, wrong discriminator byte, or non-finite timestamps.
pub fn decode_ntp_packet(bytes: &[u8]) -> Option<NtpPacket> {
    if bytes.len() != NTP_WIRE_LEN || bytes[0] != MSG_KIND_NTP {
        return None;
    }
    let t1 = f64::from_le_bytes(bytes[1..9].try_into().ok()?);
    let t2 = f64::from_le_bytes(bytes[9..17].try_into().ok()?);
    let t3 = f64::from_le_bytes(bytes[17..25].try_into().ok()?);
    if !t1.is_finite() || !t2.is_finite() || !t3.is_finite() {
        return None;
    }
    Some(NtpPacket { t1, t2, t3 })
}

/// Validates a 6-character uppercase alphanumeric Edge Watch-Party room code (`ROOM_CODE_RE`).
pub fn is_valid_edge_room_code(code: &str) -> bool {
    code.len() == 6 && code.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Who is allowed to publish authoritative timeline anchor updates in the edge room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeControlMode {
    #[default]
    Host,
    Everyone,
}

/// Participant entry broadcast inside a `roster` control envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgePeer {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_guest: bool,
    #[serde(default)]
    pub is_host: bool,
    #[serde(default)]
    pub buffering: bool,
}

/// JSON control envelopes received from (or validated against) `edge/party-worker`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum EdgeControlMessage {
    Roster { control: EdgeControlMode, members: Vec<EdgePeer> },
    Chat { from: String, name: String, text: String, at: f64 },
    Reaction { from: String, emoji: String, at: f64 },
    Buffering { buffering: bool },
    Rules { control: EdgeControlMode },
}

/// Outbound JSON control envelopes sent by a client to `edge/party-worker`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum EdgeOutboundControl {
    Rules { control: EdgeControlMode },
    Buffering { buffering: bool },
    Chat { text: String },
    Reaction { emoji: String },
}

fn sanitize_chat(text: &str) -> Option<String> {
    let cleaned: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_CHAT_LEN).collect())
}

fn sanitize_reaction(emoji: &str) -> Option<String> {
    let trimmed = emoji.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(MAX_REACTION_LEN).collect())
}

/// Serializes an outbound JSON control message for transmission over the edge WebSocket.
/// Returns `None` if a chat or reaction payload is blank after trimming.
pub fn encode_control_message(msg: &EdgeOutboundControl) -> Option<String> {
    match msg {
        EdgeOutboundControl::Chat { text } => {
            let text = sanitize_chat(text)?;
            serde_json::to_string(&EdgeOutboundControl::Chat { text }).ok()
        }
        EdgeOutboundControl::Reaction { emoji } => {
            let emoji = sanitize_reaction(emoji)?;
            serde_json::to_string(&EdgeOutboundControl::Reaction { emoji }).ok()
        }
        other => serde_json::to_string(other).ok(),
    }
}

/// Parses a JSON text frame from `edge/party-worker`, rejecting malformed or non-finite timestamps.
pub fn decode_control_message(raw: &str) -> Option<EdgeControlMessage> {
    let msg: EdgeControlMessage = serde_json::from_str(raw).ok()?;
    match &msg {
        EdgeControlMessage::Chat { at, text, .. } if !at.is_finite() || text.trim().is_empty() => return None,
        EdgeControlMessage::Reaction { at, emoji, .. } if !at.is_finite() || emoji.trim().is_empty() => return None,
        _ => {}
    }
    Some(msg)
}

/// Events emitted by [`EdgePartyClient`] when processing inbound WebSocket frames.
#[derive(Debug, Clone, PartialEq)]
pub enum EdgeInboundEvent {
    /// An NTP reply was recorded and clock offset / min RTT were updated.
    NtpSynced { offset_ms: f64, min_rtt_ms: f64 },
    /// A newer `(epoch, seq)` [`TimelineAnchor`] was accepted as authoritative.
    AnchorUpdated(TimelineAnchor),
    /// Room roster or control rules changed.
    RosterUpdated { control: EdgeControlMode, members: Vec<EdgePeer> },
    /// A chat message arrived from a peer.
    Chat { from: String, name: String, text: String, at: f64 },
    /// A reaction emoji arrived from a peer.
    Reaction { from: String, emoji: String, at: f64 },
    /// A buffering status control frame was observed.
    Buffering { buffering: bool },
    /// A control-mode rules update was observed.
    Rules { control: EdgeControlMode },
}

/// Action the local media player should apply on each follower tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EdgePlayerDirective {
    /// Room is paused or held for buffering; pause near `target_pos_s`.
    PauseAt { target_pos_s: f64, buffering_hold: bool },
    /// Room is actively playing; apply the PI/PLL rate or seek action.
    Play(PllAction),
}

/// Pure-Rust client transport & sync adapter for Polarity's Zero-Heartbeat Edge Watch Party.
///
/// Holds:
/// - [`NtpClock`] for server clock alignment
/// - [`TimelineAnchor`] guarded by LWW `(epoch, seq)` ordering
/// - [`PllController`] for smooth micro-rate convergence (`0.97x..=1.03x`)
/// - Current room roster & host/control rules
#[derive(Debug, Clone)]
pub struct EdgePartyClient {
    self_id: String,
    clock: NtpClock,
    pll: PllController,
    anchor: Option<TimelineAnchor>,
    last_minted: Option<(u64, u64)>,
    control: EdgeControlMode,
    members: Vec<EdgePeer>,
}

impl EdgePartyClient {
    pub fn new(self_id: impl Into<String>) -> Self {
        Self {
            self_id: self_id.into(),
            clock: NtpClock::default(),
            pll: PllController::default(),
            anchor: None,
            last_minted: None,
            control: EdgeControlMode::Host,
            members: Vec::new(),
        }
    }

    pub fn self_id(&self) -> &str {
        &self.self_id
    }

    pub fn clock(&self) -> &NtpClock {
        &self.clock
    }

    pub fn pll(&self) -> &PllController {
        &self.pll
    }

    pub fn anchor(&self) -> Option<TimelineAnchor> {
        self.anchor
    }

    pub fn control(&self) -> EdgeControlMode {
        self.control
    }

    pub fn members(&self) -> &[EdgePeer] {
        &self.members
    }

    pub fn is_host(&self) -> bool {
        self.members.iter().any(|m| m.id == self.self_id && m.is_host)
    }

    pub fn can_control(&self) -> bool {
        self.control == EdgeControlMode::Everyone || self.is_host()
    }

    pub fn any_peer_buffering(&self) -> bool {
        self.members.iter().any(|m| m.buffering)
    }

    /// Builds a 25-byte NTP ping frame (`t1 = local_wall_ms`, `t2 = 0`, `t3 = 0`) to send to the DO.
    pub fn build_ntp_ping(&self, local_wall_ms: f64) -> [u8; NTP_WIRE_LEN] {
        encode_ntp_packet(local_wall_ms, 0.0, 0.0)
    }

    /// Processes an inbound binary WebSocket frame (25-byte NTP reply or 48-byte `TimelineAnchor`).
    /// Stale anchors (whose `(epoch, seq)` do not strictly supersede the current anchor) are ignored.
    pub fn on_binary_frame(&mut self, bytes: &[u8], local_wall_ms: f64) -> Option<EdgeInboundEvent> {
        if bytes.len() == NTP_WIRE_LEN {
            let pkt = decode_ntp_packet(bytes)?;
            self.clock.record(pkt.t1, pkt.t2, pkt.t3, local_wall_ms);
            return Some(EdgeInboundEvent::NtpSynced {
                offset_ms: self.clock.offset_ms(),
                min_rtt_ms: self.clock.min_rtt_ms(),
            });
        }
        if bytes.len() == ANCHOR_WIRE_LEN {
            let cand = TimelineAnchor::decode(bytes)?;
            if let Some(cur) = self.anchor {
                if !cur.is_superseded_by(&cand) {
                    return None;
                }
                if cur.epoch != cand.epoch
                    || cur.media_hash != cand.media_hash
                    || cur.playing != cand.playing
                    || cur.buffering_hold != cand.buffering_hold
                {
                    self.pll.reset();
                }
            }
            self.anchor = Some(cand);
            return Some(EdgeInboundEvent::AnchorUpdated(cand));
        }
        None
    }

    /// Processes an inbound JSON text WebSocket frame (`roster`, `chat`, `reaction`, `buffering`, `rules`).
    pub fn on_text_frame(&mut self, raw: &str) -> Option<EdgeInboundEvent> {
        match decode_control_message(raw)? {
            EdgeControlMessage::Roster { control, members } => {
                self.control = control;
                self.members = members.clone();
                Some(EdgeInboundEvent::RosterUpdated { control, members })
            }
            EdgeControlMessage::Chat { from, name, text, at } => Some(EdgeInboundEvent::Chat { from, name, text, at }),
            EdgeControlMessage::Reaction { from, emoji, at } => Some(EdgeInboundEvent::Reaction { from, emoji, at }),
            EdgeControlMessage::Buffering { buffering } => Some(EdgeInboundEvent::Buffering { buffering }),
            EdgeControlMessage::Rules { control } => {
                self.control = control;
                Some(EdgeInboundEvent::Rules { control })
            }
        }
    }

    /// Projects the authoritative media position in seconds at `local_wall_ms` using the
    /// calibrated [`NtpClock`] and current [`TimelineAnchor`] — with zero network messages.
    pub fn target_pos_at(&self, local_wall_ms: f64) -> Option<f64> {
        let anchor = self.anchor?;
        Some(anchor.target_pos_at(self.clock.synced_now_ms(local_wall_ms)))
    }

    /// Runs one follower control step comparing `actual_pos_s` against the projected target at `local_wall_ms`.
    pub fn step_player(&mut self, actual_pos_s: f64, local_wall_ms: f64, dt_s: f64) -> Option<EdgePlayerDirective> {
        let anchor = self.anchor?;
        let target_pos_s = anchor.target_pos_at(self.clock.synced_now_ms(local_wall_ms));
        if !anchor.playing || anchor.buffering_hold {
            self.pll.reset();
            return Some(EdgePlayerDirective::PauseAt { target_pos_s, buffering_hold: anchor.buffering_hold });
        }
        let action = self.pll.step(target_pos_s, actual_pos_s, f64::from(anchor.rate), dt_s);
        Some(EdgePlayerDirective::Play(action))
    }

    /// Constructs and encodes a 48-byte LWW [`TimelineAnchor`] update that strictly supersedes
    /// both the client's currently known anchor and any locally minted `(epoch, seq)` still in flight.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_anchor_update(
        &mut self,
        playing: bool,
        buffering_hold: bool,
        rate: f32,
        anchor_pos_s: f64,
        local_wall_ms: f64,
        media_hash: u64,
        bump_epoch: bool,
    ) -> [u8; ANCHOR_WIRE_LEN] {
        let highest = match (self.anchor.map(|a| (a.epoch, a.seq)), self.last_minted) {
            (Some(a), Some(m)) => Some(a.max(m)),
            (Some(a), None) => Some(a),
            (None, Some(m)) => Some(m),
            (None, None) => None,
        };
        let (epoch, seq) = match highest {
            Some((cur_epoch, _)) if bump_epoch => (cur_epoch.saturating_add(1), 0),
            Some((cur_epoch, cur_seq)) => (cur_epoch, cur_seq.saturating_add(1)),
            None => (1, 1),
        };
        self.last_minted = Some((epoch, seq));
        let next = TimelineAnchor {
            playing,
            buffering_hold,
            rate: rate.clamp(0.25, 4.0),
            anchor_pos_s: anchor_pos_s.max(0.0),
            anchor_wall_ms: self.clock.synced_now_ms(local_wall_ms),
            epoch,
            media_hash,
            seq,
        };
        next.encode()
    }

    pub fn encode_chat(&self, text: &str) -> Option<String> {
        encode_control_message(&EdgeOutboundControl::Chat { text: text.to_owned() })
    }

    pub fn encode_reaction(&self, emoji: &str) -> Option<String> {
        encode_control_message(&EdgeOutboundControl::Reaction { emoji: emoji.to_owned() })
    }

    pub fn encode_buffering(&self, buffering: bool) -> String {
        encode_control_message(&EdgeOutboundControl::Buffering { buffering }).unwrap_or_default()
    }

    pub fn encode_rules(&self, control: EdgeControlMode) -> String {
        encode_control_message(&EdgeOutboundControl::Rules { control }).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anchor::media_id_hash;

    #[test]
    fn ntp_25_byte_wire_roundtrip_and_validation() {
        let t1 = 1_765_000_100_000.25;
        let t2 = 1_765_000_100_540.50;
        let t3 = 1_765_000_100_541.75;
        let wire = encode_ntp_packet(t1, t2, t3);
        assert_eq!(wire.len(), NTP_WIRE_LEN);
        assert_eq!(wire[0], MSG_KIND_NTP);
        assert_eq!(&wire[1..9], &t1.to_le_bytes());
        assert_eq!(&wire[9..17], &t2.to_le_bytes());
        assert_eq!(&wire[17..25], &t3.to_le_bytes());

        let decoded = decode_ntp_packet(&wire).expect("valid 25-byte NTP packet");
        assert_eq!(decoded, NtpPacket { t1, t2, t3 });

        // Reject wrong length, wrong discriminator, and non-finite timestamps.
        assert_eq!(decode_ntp_packet(&wire[..24]), None);
        let mut wrong_kind = wire;
        wrong_kind[0] = 0x01;
        assert_eq!(decode_ntp_packet(&wrong_kind), None);
        assert_eq!(decode_ntp_packet(&encode_ntp_packet(f64::NAN, t2, t3)), None);
        assert_eq!(decode_ntp_packet(&encode_ntp_packet(t1, f64::INFINITY, t3)), None);
    }

    #[test]
    fn anchor_lww_epoch_guard_and_pll_step_convergence() {
        let mut client = EdgePartyClient::new("peer-1");
        let true_offset_ms = 420.0; // server clock is 420ms ahead of client

        // Simulate 4 symmetric NTP exchanges (60ms RTT) to calibrate clock.
        for i in 0..4 {
            let t1 = 10_000.0 + f64::from(i) * 500.0;
            let ping = client.build_ntp_ping(t1);
            let req = decode_ntp_packet(&ping).unwrap();
            assert_eq!(req.t1, t1);
            let t2 = t1 + true_offset_ms + 30.0;
            let t3 = t2 + 1.0;
            let t4 = t3 - true_offset_ms + 30.0;
            let reply = encode_ntp_packet(req.t1, t2, t3);
            let ev = client.on_binary_frame(&reply, t4).expect("NTP reply accepted");
            assert!(matches!(ev, EdgeInboundEvent::NtpSynced { .. }));
        }
        assert!((client.clock().offset_ms() - true_offset_ms).abs() < 1.0);

        let base = TimelineAnchor {
            playing: true,
            buffering_hold: false,
            rate: 1.0,
            anchor_pos_s: 200.0,
            anchor_wall_ms: 20_000.0 + true_offset_ms,
            epoch: 3,
            media_hash: media_id_hash("tt0944947:1:1"),
            seq: 10,
        };
        assert_eq!(client.on_binary_frame(&base.encode(), 20_000.0), Some(EdgeInboundEvent::AnchorUpdated(base)));

        // Stale epoch or older/equal seq must be dropped by LWW guard.
        let stale_epoch = TimelineAnchor { epoch: 2, seq: 99, ..base };
        assert_eq!(client.on_binary_frame(&stale_epoch.encode(), 20_100.0), None);
        let dup_seq = TimelineAnchor { seq: 10, ..base };
        assert_eq!(client.on_binary_frame(&dup_seq.encode(), 20_100.0), None);
        assert_eq!(client.anchor(), Some(base));

        // Newer seq in same epoch supersedes cleanly.
        let newer_seq =
            TimelineAnchor { seq: 11, anchor_pos_s: 201.0, anchor_wall_ms: 21_000.0 + true_offset_ms, ..base };
        assert_eq!(
            client.on_binary_frame(&newer_seq.encode(), 21_000.0),
            Some(EdgeInboundEvent::AnchorUpdated(newer_seq))
        );

        // 0.5s behind target -> micro-rate speedup (no hard seek).
        let mut actual_pos = 200.5;
        let mut local_ms = 21_000.0;
        let mut seeks = 0;
        for _ in 0..100 {
            match client.step_player(actual_pos, local_ms, 0.25).unwrap() {
                EdgePlayerDirective::Play(PllAction::SetRate(r)) => {
                    assert!((0.97..=1.03).contains(&r), "unexpected rate {r}");
                    actual_pos += 0.25 * r;
                }
                EdgePlayerDirective::Play(PllAction::Hold(r)) => actual_pos += 0.25 * r,
                EdgePlayerDirective::Play(PllAction::Seek { .. }) => seeks += 1,
                EdgePlayerDirective::PauseAt { .. } => panic!("expected playing directive"),
            }
            local_ms += 250.0;
        }
        assert_eq!(seeks, 0);
        let projected = client.target_pos_at(local_ms).unwrap();
        assert!((projected - actual_pos).abs() < 0.03, "projected={projected} actual={actual_pos}");

        // Large 5s discontinuity triggers Seek.
        assert!(matches!(
            client.step_player(projected - 5.0, local_ms, 0.25),
            Some(EdgePlayerDirective::Play(PllAction::Seek { .. }))
        ));

        // Buffering hold pauses playback cleanly at anchor_pos_s.
        let held_wire = client.encode_anchor_update(true, true, 1.0, 226.0, local_ms, base.media_hash, true);
        let held = TimelineAnchor::decode(&held_wire).unwrap();
        assert_eq!(held.epoch, 4);
        assert_eq!(held.seq, 0);
        assert!(client.on_binary_frame(&held_wire, local_ms).is_some());
        assert_eq!(
            client.step_player(226.0, local_ms + 10_000.0, 0.25),
            Some(EdgePlayerDirective::PauseAt { target_pos_s: 226.0, buffering_hold: true })
        );
    }

    #[test]
    fn json_control_envelopes_parse_and_encode() {
        let mut client = EdgePartyClient::new("u-host");
        let roster_json = r#"{"type":"roster","control":"host","members":[{"id":"u-host","name":"Ash","isGuest":false,"isHost":true,"buffering":false},{"id":"u-2","name":"Bea","isGuest":true,"isHost":false,"buffering":true}]}"#;
        let ev = client.on_text_frame(roster_json).expect("roster parsed");
        assert!(
            matches!(ev, EdgeInboundEvent::RosterUpdated { control: EdgeControlMode::Host, ref members } if members.len() == 2)
        );
        assert!(client.is_host());
        assert!(client.can_control());
        assert!(client.any_peer_buffering());

        let chat_json = r#"{"type":"chat","from":"u-2","name":"Bea","text":"Ready!","at":1765000123000}"#;
        assert_eq!(
            client.on_text_frame(chat_json),
            Some(EdgeInboundEvent::Chat {
                from: "u-2".into(),
                name: "Bea".into(),
                text: "Ready!".into(),
                at: 1_765_000_123_000.0
            })
        );

        let react_json = r#"{"type":"reaction","from":"u-2","emoji":"🔥","at":1765000124000}"#;
        assert_eq!(
            client.on_text_frame(react_json),
            Some(EdgeInboundEvent::Reaction { from: "u-2".into(), emoji: "🔥".into(), at: 1_765_000_124_000.0 })
        );

        let rules_json = r#"{"type":"rules","control":"everyone"}"#;
        assert_eq!(
            client.on_text_frame(rules_json),
            Some(EdgeInboundEvent::Rules { control: EdgeControlMode::Everyone })
        );
        assert_eq!(client.control(), EdgeControlMode::Everyone);

        let buf_json = r#"{"type":"buffering","buffering":true}"#;
        assert_eq!(client.on_text_frame(buf_json), Some(EdgeInboundEvent::Buffering { buffering: true }));

        // Outbound encoding round-trips and drops blank chat/reaction.
        assert_eq!(client.encode_chat("   \n\t  "), None);
        assert_eq!(client.encode_reaction("   "), None);
        assert_eq!(client.encode_chat("hello\nworld").as_deref(), Some(r#"{"type":"chat","text":"hello world"}"#));
        assert_eq!(client.encode_reaction("🎉").as_deref(), Some(r#"{"type":"reaction","emoji":"🎉"}"#));
        assert_eq!(client.encode_buffering(true), r#"{"type":"buffering","buffering":true}"#);
        assert_eq!(client.encode_rules(EdgeControlMode::Everyone), r#"{"type":"rules","control":"everyone"}"#);

        // Malformed or unknown JSON returns None safely.
        assert_eq!(client.on_text_frame("not json"), None);
        assert_eq!(client.on_text_frame(r#"{"type":"unknown"}"#), None);
        assert!(is_valid_edge_room_code("AB12CD"));
        assert!(!is_valid_edge_room_code("ab12cd"));
        assert!(!is_valid_edge_room_code("ABC12"));
    }

    #[test]
    fn consecutive_encode_anchor_updates_strictly_advance_within_one_rtt() {
        let mut client = EdgePartyClient::new("peer-1");
        let hash = media_id_hash("tt0944947:1:1");
        let a1 = TimelineAnchor::decode(&client.encode_anchor_update(true, false, 1.0, 10.0, 1000.0, hash, false))
            .unwrap();
        let a2 = TimelineAnchor::decode(&client.encode_anchor_update(false, false, 1.0, 10.5, 1020.0, hash, false))
            .unwrap();
        let a3 = TimelineAnchor::decode(&client.encode_anchor_update(true, false, 1.0, 50.0, 1040.0, hash, true))
            .unwrap();
        let a4 = TimelineAnchor::decode(&client.encode_anchor_update(true, false, 1.0, 50.2, 1060.0, hash, false))
            .unwrap();
        assert_eq!((a1.epoch, a1.seq), (1, 1));
        assert_eq!((a2.epoch, a2.seq), (1, 2));
        assert_eq!((a3.epoch, a3.seq), (2, 0));
        assert_eq!((a4.epoch, a4.seq), (2, 1));
        assert!(a1.is_superseded_by(&a2));
        assert!(a2.is_superseded_by(&a3));
        assert!(a3.is_superseded_by(&a4));
    }
}
