//! Phase 6 UniFFI records, enums, and helpers for Watch Parties, Friends, Trackers, and
//! Notification route validation.

use polar_account::{FriendEntry, FriendRelationState, FriendRequestResult, FriendSettings};
use polar_app::friends::{
    format_friend_code as app_format_friend_code, normalize_friend_code as app_normalize_friend_code,
};
use polar_app::notifications::{
    download_notification as app_download_notification, validate_notification_route as app_validate_route,
    ImmediateNotification, NotificationRoute, PlannedNotification,
};
use polar_app::party::{PartyOutbound, PartySocketPlan};
use polar_app::trackers::{
    ScrobbleAction, ScrobblePayload, TrackerDeviceCode, TrackerDevicePoll, TrackerImportSummary, TrackerOAuthStart,
    TrackerService, TrackerStatus,
};
use polar_party::{
    check_link as party_check_link, member_status, normalize_code as party_normalize_code, EngineSnapshot,
    FollowerCommand, LinkCheck, Member, PartyExit, PartyMedia, PartyState, PartyStatus, RoomControl, PARTY_REACTIONS,
};

// --- Watch Party Types ---

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyMediaInfo {
    pub kind: String,
    pub meta_id: String,
    pub video_id: String,
    pub label: Option<String>,
    pub release_hint: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PartyPlaybackInfo {
    pub version: u64,
    pub by: String,
    pub media: PartyMediaInfo,
    pub paused: bool,
    pub held: bool,
    pub position: f64,
    pub expected_position: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyMemberInfo {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub status: String,
    pub is_host: bool,
    pub is_me: bool,
    pub behind_seconds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyNoteInfo {
    pub id: u64,
    pub author_name: Option<String>,
    pub text: String,
    pub system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyReactionInfo {
    pub id: u64,
    pub from: String,
    pub author_name: Option<String>,
    pub emoji: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyChatInfo {
    pub id: String,
    pub from: String,
    pub author_name: String,
    pub author_avatar: String,
    pub text: String,
    pub at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyRulesInfo {
    pub version: u64,
    pub host: Option<String>,
    pub locked: bool,
    pub host_only_control: bool,
    pub wait_for_loading: bool,
    pub wait_for_stalls: bool,
    pub approve_joins: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PartyConnectionState {
    Connecting,
    Live,
    Error,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PartySnapshot {
    pub code: String,
    pub status: PartyConnectionState,
    pub error: Option<String>,
    pub me: String,
    pub host_id: Option<String>,
    pub is_host: bool,
    pub knocking: bool,
    pub quiet: bool,
    pub resync: u64,
    pub members: Vec<PartyMemberInfo>,
    pub knockers: Vec<PartyMemberInfo>,
    pub playback: Option<PartyPlaybackInfo>,
    pub rules: PartyRulesInfo,
    pub notes: Vec<PartyNoteInfo>,
    pub reactions: Vec<PartyReactionInfo>,
    pub chat: Vec<PartyChatInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyExitInfo {
    pub id: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartySocketInfo {
    pub ws_url: String,
    pub topic: String,
    pub join_frame: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyOutboundFrames {
    pub frames: Vec<String>,
    pub reconnect: bool,
    pub close: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyStartResult {
    pub code: String,
    pub outbound: PartyOutboundFrames,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PartyEngineState {
    pub current_time: f64,
    pub duration: f64,
    pub paused: bool,
    pub ended: bool,
    pub playback_rate: f64,
    pub started: bool,
    pub buffering: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum PartyFollowerAction {
    Play,
    Pause,
    Seek { position: f64 },
    SetRate { rate: f64 },
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PartyFollowerStep {
    pub actions: Vec<PartyFollowerAction>,
    pub outbound: PartyOutboundFrames,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PartyLinkCheckResult {
    pub ok: bool,
    pub url_or_reason: String,
}

// --- Friends Types ---

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FriendSettingsInfo {
    pub code: String,
    pub formatted_code: String,
    pub online: bool,
    pub watching: bool,
    pub joinable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FriendStatusKind {
    Pending,
    Accepted,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FriendItem {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub state: FriendStatusKind,
    pub incoming: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FriendRequestOutcome {
    Sent,
    Accepted,
    Already,
    Blocked,
}

// --- Tracker Types ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TrackerKind {
    Trakt,
    Simkl,
    Anilist,
    Mal,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrackerClientConfig {
    pub trakt_client_id: String,
    pub simkl_client_id: String,
    pub anilist_client_id: String,
    pub mal_client_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrackerStatusInfo {
    pub service: TrackerKind,
    pub display_name: String,
    pub configured: bool,
    pub linked: bool,
    pub account_name: Option<String>,
    pub refused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrackerDeviceCodeInfo {
    pub service: TrackerKind,
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub complete_url: Option<String>,
    pub expires_at_ms: u64,
    pub interval_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TrackerDevicePollState {
    Waiting { slower: bool },
    Allowed { account_name: String },
    Denied,
    Expired,
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrackerOAuthInfo {
    pub service: TrackerKind,
    pub authorize_url: String,
    pub callback_scheme: String,
    pub state: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ScrobbleEventKind {
    Start,
    Pause,
    Stop,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ScrobbleInput {
    pub kind: String,
    pub meta_id: String,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub progress_pct: f64,
    pub action: ScrobbleEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TrackerImportResult {
    pub service: TrackerKind,
    pub imported: u32,
}

// --- Notification Types ---

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationRouteInfo {
    Detail { kind: String, id: String },
    Library,
    Downloads,
    Party { code: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlannedNotificationInfo {
    pub id: String,
    pub title: String,
    pub body: String,
    pub payload: String,
    pub fire_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImmediateNotificationInfo {
    pub id: String,
    pub title: String,
    pub body: String,
    pub payload: String,
}

// --- Free UniFFI Utility Exports ---

#[uniffi::export]
pub fn party_reactions() -> Vec<String> {
    PARTY_REACTIONS.iter().map(|s| (*s).to_owned()).collect()
}

#[uniffi::export]
pub fn normalize_party_code(input: String) -> String {
    party_normalize_code(&input)
}

#[uniffi::export]
pub fn check_party_link(input: String) -> PartyLinkCheckResult {
    match party_check_link(&input) {
        LinkCheck::Ok(url) => PartyLinkCheckResult { ok: true, url_or_reason: url },
        LinkCheck::Err(reason) => PartyLinkCheckResult { ok: false, url_or_reason: reason },
    }
}

#[uniffi::export]
pub fn normalize_friend_code(input: String) -> String {
    app_normalize_friend_code(&input)
}

#[uniffi::export]
pub fn format_friend_code(input: String) -> String {
    app_format_friend_code(&input)
}

#[uniffi::export]
pub fn validate_notification_route(payload: String) -> Option<NotificationRouteInfo> {
    app_validate_route(&payload).map(|r| match r {
        NotificationRoute::Detail { kind, id } => NotificationRouteInfo::Detail { kind, id },
        NotificationRoute::Library => NotificationRouteInfo::Library,
        NotificationRoute::Downloads => NotificationRouteInfo::Downloads,
        NotificationRoute::Party { code } => NotificationRouteInfo::Party { code },
    })
}

// --- Internal Mappers ---

map_fns! {
    to_party_media(m: PartyMediaInfo) -> PartyMedia {
        kind, meta_id, video_id, label, url; hint: m.release_hint.map(|r| polar_party::StreamHint { release: Some(r) })
    }
    from_party_media(m: PartyMedia) -> PartyMediaInfo {
        kind, meta_id, video_id, label, url; release_hint: m.hint.and_then(|h| h.release)
    }
    map_outbound(o: PartyOutbound) -> PartyOutboundFrames { frames, reconnect, close }
    map_socket_plan(p: PartySocketPlan) -> PartySocketInfo { ws_url, topic, join_frame }
    to_engine_snapshot(s: PartyEngineState) -> EngineSnapshot {
        current_time, duration, paused, ended, playback_rate, started, buffering
    }
    map_party_exit(e: PartyExit) -> PartyExitInfo { id, text }
    map_friend_entry(e: FriendEntry) -> FriendItem {
        id, name, avatar, incoming;
        state: map_enum!(e.state, FriendRelationState => FriendStatusKind { Pending, Accepted, Blocked })
    }
    map_device_code(c: TrackerDeviceCode) -> TrackerDeviceCodeInfo {
        device_code, user_code, verification_url, complete_url, expires_at_ms, interval_ms;
        service: from_tracker_service(c.service)
    }
    map_oauth_start(o: TrackerOAuthStart) -> TrackerOAuthInfo {
        authorize_url, callback_scheme, state; service: from_tracker_service(o.service)
    }
    to_scrobble_payload(s: ScrobbleInput) -> ScrobblePayload {
        kind, meta_id, title, season, episode, progress_pct;
        action: map_enum!(s.action, ScrobbleEventKind => ScrobbleAction { Start, Pause, Stop })
    }
    map_planned_note(n: PlannedNotification) -> PlannedNotificationInfo { id, title, body, payload, fire_at_ms }
    map_immediate_note(n: ImmediateNotification) -> ImmediateNotificationInfo { id, title, body, payload }
}

pub(crate) fn map_follower_cmds(cmds: Vec<FollowerCommand>) -> Vec<PartyFollowerAction> {
    cmds.into_iter()
        .filter_map(|c| match c {
            FollowerCommand::Play => Some(PartyFollowerAction::Play),
            FollowerCommand::Pause => Some(PartyFollowerAction::Pause),
            FollowerCommand::Seek(position) => Some(PartyFollowerAction::Seek { position }),
            FollowerCommand::SetRate(rate) => Some(PartyFollowerAction::SetRate { rate }),
            FollowerCommand::Act { .. } => None,
        })
        .collect()
}

pub(crate) fn map_party_state(
    st: PartyState,
    expected_pos: Option<f64>,
    behind_fn: impl Fn(&str) -> Option<f64>,
) -> PartySnapshot {
    let is_host = !st.knocking && st.host_id.as_deref() == Some(st.me.as_str());
    let map_member = |m: &Member| PartyMemberInfo {
        id: m.presence.id.clone(),
        name: m.presence.name.clone(),
        avatar: m.presence.avatar.clone(),
        status: member_status(m, st.playback.as_ref()).as_str().to_owned(),
        is_host: st.host_id.as_deref() == Some(m.presence.id.as_str()),
        is_me: m.presence.id == st.me,
        behind_seconds: behind_fn(&m.presence.id).map(|g| g.round().max(1.0) as u32),
    };
    let (members, knockers) =
        (st.members.iter().map(map_member).collect(), st.knockers.iter().map(map_member).collect());
    let playback = st.playback.map(|p| {
        let tl = p.timeline;
        PartyPlaybackInfo {
            version: tl.v,
            by: tl.by,
            media: from_party_media(tl.media),
            paused: tl.paused,
            held: tl.held,
            position: tl.position,
            expected_position: expected_pos.unwrap_or(tl.position),
        }
    });
    let r = &st.rules;
    let rules = PartyRulesInfo {
        version: r.v,
        host: r.host.clone(),
        locked: r.locked,
        host_only_control: r.control == RoomControl::Host,
        wait_for_loading: r.wait,
        wait_for_stalls: r.stall,
        approve_joins: r.approve,
    };
    let notes = crate::map_vec(st.notes, |n| PartyNoteInfo {
        id: n.id,
        author_name: n.who.map(|w| w.presence.name),
        text: n.text,
        system: n.system,
    });
    let reactions = crate::map_vec(st.reactions, |r| PartyReactionInfo {
        id: r.id,
        from: r.from,
        author_name: r.who.map(|w| w.presence.name),
        emoji: r.emoji,
    });
    let chat = crate::map_vec(st.chat, |c| PartyChatInfo {
        id: c.id,
        from: c.from,
        author_name: c.who.as_ref().map(|w| w.presence.name.clone()).unwrap_or_else(|| "Guest".into()),
        author_avatar: c.who.map(|w| w.presence.avatar).unwrap_or_else(|| "amber".into()),
        text: c.text,
        at_ms: c.at_wall_ms.max(0.0) as u64,
    });
    map_struct!(st => PartySnapshot {
        code, error, me, host_id, knocking, quiet, resync;
        status: map_enum!(st.status, PartyStatus => PartyConnectionState { Connecting, Live, Error }),
        is_host: is_host, members: members, knockers: knockers, playback: playback, rules: rules,
        notes: notes, reactions: reactions, chat: chat,
    })
}

pub(crate) fn map_friend_settings(s: FriendSettings) -> FriendSettingsInfo {
    let formatted_code = app_format_friend_code(&s.code);
    map_struct!(s => FriendSettingsInfo { code, online, watching; formatted_code: formatted_code, joinable: s.join })
}

pub(crate) fn map_friend_request_result(r: FriendRequestResult) -> FriendRequestOutcome {
    map_enum!(r, FriendRequestResult => FriendRequestOutcome { Sent, Accepted, Already, Blocked })
}

pub(crate) fn to_tracker_service(k: TrackerKind) -> TrackerService {
    map_enum!(k, TrackerKind => TrackerService { Trakt, Simkl, Anilist, Mal })
}

pub(crate) fn from_tracker_service(s: TrackerService) -> TrackerKind {
    map_enum!(s, TrackerService => TrackerKind { Trakt, Simkl, Anilist, Mal })
}

pub(crate) fn map_tracker_status(s: TrackerStatus) -> TrackerStatusInfo {
    let display_name = s.service.display_name().to_owned();
    map_struct!(s => TrackerStatusInfo {
        configured, linked, account_name, refused;
        service: from_tracker_service(s.service), display_name: display_name,
    })
}

pub(crate) fn map_device_poll(p: TrackerDevicePoll) -> TrackerDevicePollState {
    match p {
        TrackerDevicePoll::Waiting { slower } => TrackerDevicePollState::Waiting { slower },
        TrackerDevicePoll::Allowed { account_name } => TrackerDevicePollState::Allowed { account_name },
        TrackerDevicePoll::Denied => TrackerDevicePollState::Denied,
        TrackerDevicePoll::Expired => TrackerDevicePollState::Expired,
        TrackerDevicePoll::Invalid => TrackerDevicePollState::Invalid,
    }
}

pub(crate) fn map_import_summary(service: TrackerKind, s: TrackerImportSummary) -> TrackerImportResult {
    TrackerImportResult { service, imported: s.imported }
}

pub(crate) fn download_note_for(dl: &polar_app::downloads::DownloadItem) -> Option<ImmediateNotificationInfo> {
    app_download_notification(dl).map(map_immediate_note)
}
