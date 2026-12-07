//! JSON messages for Google Cast's connection, heartbeat, receiver, and media channels.

use serde_json::{json, Value};

pub const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
pub const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
pub const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
pub const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";

pub const DEFAULT_RECEIVER: &str = "CC1AD845";
pub const RECEIVER_ID: &str = "receiver-0";
pub const SENDER_ID: &str = "sender-polarity";

#[derive(Debug, Clone, PartialEq)]
pub struct Load {
    pub url: String,
    pub title: String,
    pub subtitle: String,
    pub image: Option<String>,
    pub start: f64,
}

pub fn connect() -> Value {
    json!({ "type": "CONNECT" })
}
pub fn close() -> Value {
    json!({ "type": "CLOSE" })
}
pub fn ping() -> Value {
    json!({ "type": "PING" })
}
pub fn pong() -> Value {
    json!({ "type": "PONG" })
}
pub fn launch(request: u64) -> Value {
    json!({ "type": "LAUNCH", "appId": DEFAULT_RECEIVER, "requestId": request })
}
pub fn receiver_status(request: u64) -> Value {
    json!({ "type": "GET_STATUS", "requestId": request })
}
pub fn media_status(request: u64) -> Value {
    receiver_status(request)
}
pub fn set_volume(request: u64, level: f64) -> Value {
    json!({ "type": "SET_VOLUME", "volume": { "level": level.clamp(0.0, 1.0) }, "requestId": request })
}
pub fn set_muted(request: u64, muted: bool) -> Value {
    json!({ "type": "SET_VOLUME", "volume": { "muted": muted }, "requestId": request })
}
pub fn stop_app(request: u64, session: &str) -> Value {
    json!({ "type": "STOP", "sessionId": session, "requestId": request })
}
pub fn media(request: u64, kind: &str, session: i64) -> Value {
    json!({ "type": kind, "mediaSessionId": session, "requestId": request })
}
pub fn seek(request: u64, session: i64, at: f64) -> Value {
    json!({ "type": "SEEK", "mediaSessionId": session, "currentTime": at.max(0.0), "requestId": request })
}

pub fn content_type(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    match path.rsplit_once('.').map(|(_, e)| e).unwrap_or("") {
        "m3u8" => "application/x-mpegURL",
        "mpd" => "application/dash+xml",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "ts" => "video/mp2t",
        _ => "video/mp4",
    }
}

pub fn load(request: u64, l: &Load) -> Value {
    let images: Vec<Value> = l.image.iter().map(|url| json!({ "url": url })).collect();
    json!({
        "type": "LOAD",
        "requestId": request,
        "autoplay": true,
        "currentTime": l.start.max(0.0),
        "media": {
            "contentId": l.url,
            "contentUrl": l.url,
            "streamType": "BUFFERED",
            "contentType": content_type(&l.url),
            "metadata": { "metadataType": 0, "title": l.title, "subtitle": l.subtitle, "images": images },
        },
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub session: String,
    pub transport: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaState {
    pub session: i64,
    pub request_id: Option<u64>,
    pub player: String,
    pub position: f64,
    pub duration: Option<f64>,
    pub idle_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Ping,
    Receiver { app: Option<App>, volume: Option<f64>, muted: Option<bool> },
    Media(Option<MediaState>),
    LoadFailed { request_id: Option<u64>, cancelled: bool },
    Refused(String),
    Closed,
    Other,
}

pub fn parse(namespace: &str, payload: &str) -> Incoming {
    let Ok(v) = serde_json::from_str::<Value>(payload) else { return Incoming::Other };
    let kind = v["type"].as_str().unwrap_or("");
    match (namespace, kind) {
        (NS_HEARTBEAT, "PING") => Incoming::Ping,
        (NS_CONNECTION, "CLOSE") => Incoming::Closed,
        (NS_RECEIVER, "RECEIVER_STATUS") => {
            let status = &v["status"];
            let app = status["applications"].as_array().and_then(|apps| {
                apps.iter().find(|a| a["appId"] == DEFAULT_RECEIVER).and_then(|a| {
                    Some(App {
                        session: a["sessionId"].as_str()?.to_owned(),
                        transport: a["transportId"].as_str()?.to_owned(),
                    })
                })
            });
            Incoming::Receiver {
                app,
                volume: status["volume"]["level"].as_f64(),
                muted: status["volume"]["muted"].as_bool(),
            }
        }
        (NS_RECEIVER, "LAUNCH_ERROR" | "INVALID_REQUEST") | (NS_MEDIA, "INVALID_REQUEST" | "INVALID_PLAYER_STATE") => {
            Incoming::Refused(v["reason"].as_str().unwrap_or(kind).to_owned())
        }
        (NS_MEDIA, "MEDIA_STATUS") => {
            let request_id = v["requestId"].as_u64().filter(|&id| id > 0);
            Incoming::Media(v["status"].as_array().and_then(|a| a.first()).and_then(|s| {
                Some(MediaState {
                    session: s["mediaSessionId"].as_i64()?,
                    request_id,
                    player: s["playerState"].as_str().unwrap_or("IDLE").to_owned(),
                    position: s["currentTime"].as_f64().unwrap_or(0.0),
                    duration: s["media"]["duration"].as_f64().filter(|d| *d > 0.0),
                    idle_reason: s["idleReason"].as_str().map(str::to_owned),
                })
            }))
        }
        (NS_MEDIA, "LOAD_FAILED") => {
            Incoming::LoadFailed { request_id: v["requestId"].as_u64().filter(|&id| id > 0), cancelled: false }
        }
        (NS_MEDIA, "LOAD_CANCELLED") => {
            Incoming::LoadFailed { request_id: v["requestId"].as_u64().filter(|&id| id > 0), cancelled: true }
        }
        _ => Incoming::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_names_the_link_its_kind_and_where_to_start() {
        let l = Load {
            url: "https://media.example.com/film.mkv?token=TOKEN".into(),
            title: "A Film".into(),
            subtitle: String::new(),
            image: Some("https://image.example.com/p.jpg".into()),
            start: 754.5,
        };
        let v = load(7, &l);
        assert_eq!((&v["media"]["contentType"], &v["currentTime"]), (&json!("video/x-matroska"), &json!(754.5)));
        assert_eq!(v["media"]["metadata"]["images"][0]["url"], "https://image.example.com/p.jpg");
        assert_eq!(content_type("https://media.example.com/a/index.m3u8"), "application/x-mpegURL");
        assert_eq!(content_type("https://media.example.com/stream"), "video/mp4");
    }

    #[test]
    fn the_running_app_and_what_plays_are_read() {
        for (ns, raw, want) in [
            (
                NS_RECEIVER,
                r#"{"type":"RECEIVER_STATUS","status":{"applications":[{"appId":"CC1AD845","sessionId":"S","transportId":"T"}],"volume":{"level":0.4,"muted":false}}}"#,
                Incoming::Receiver {
                    app: Some(App { session: "S".into(), transport: "T".into() }),
                    volume: Some(0.4),
                    muted: Some(false),
                },
            ),
            (
                NS_RECEIVER,
                r#"{"type":"RECEIVER_STATUS","status":{"applications":[{"appId":"E8C28D3C"}]}}"#,
                Incoming::Receiver { app: None, volume: None, muted: None },
            ),
            (
                NS_MEDIA,
                r#"{"type":"MEDIA_STATUS","status":[{"mediaSessionId":1,"playerState":"PLAYING","currentTime":12.5,"media":{"duration":3600}}]}"#,
                Incoming::Media(Some(MediaState {
                    session: 1,
                    request_id: None,
                    player: "PLAYING".into(),
                    position: 12.5,
                    duration: Some(3600.0),
                    idle_reason: None,
                })),
            ),
            (NS_MEDIA, r#"{"type":"MEDIA_STATUS","status":[]}"#, Incoming::Media(None)),
            (NS_MEDIA, r#"{"type":"LOAD_FAILED"}"#, Incoming::LoadFailed { request_id: None, cancelled: false }),
            (
                NS_MEDIA,
                r#"{"type":"LOAD_FAILED","requestId":9}"#,
                Incoming::LoadFailed { request_id: Some(9), cancelled: false },
            ),
            (
                NS_MEDIA,
                r#"{"type":"LOAD_CANCELLED","requestId":4}"#,
                Incoming::LoadFailed { request_id: Some(4), cancelled: true },
            ),
            (
                NS_MEDIA,
                r#"{"type":"LOAD_CANCELLED","requestId":0}"#,
                Incoming::LoadFailed { request_id: None, cancelled: true },
            ),
            (NS_HEARTBEAT, r#"{"type":"PING"}"#, Incoming::Ping),
            (NS_MEDIA, "not json", Incoming::Other),
        ] {
            assert_eq!(parse(ns, raw), want);
        }
    }
}
