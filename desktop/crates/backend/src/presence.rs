//! What plays, on the profile the user has at Discord.
//!
//! The Discord app on this computer listens at a pipe. One thread talks to it, so that nobody waits for a
//! Discord that is slow or not there. Titles are only said if the user chose that, and never logged.

use crate::diary::Place;
use crate::line;
use crate::say;
use crate::words::t;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Discord takes five changes in twenty seconds.
const PACE: Duration = Duration::from_secs(4);
/// How many of those pass until a Discord that was not there is looked for again.
const PATIENCE: u32 = 5;
/// It takes no more letters than this in a line, and no fewer than two.
const MOST_LETTERS: usize = 128;
const MOST_BYTES: u32 = 64 << 10;
/// A moment that is this near to the one before is the same.
const DRIFT: i64 = 3000;
/// Whose pictures Discord may be told of. An address of something at home or with a key in it is not one.
const OPEN_PICTURES: [&str; 4] = [
    "https://image.tmdb.org/",
    "https://images.metahub.space/",
    "https://s4.anilist.co/",
    "https://cdn.myanimelist.net/",
];

/// What others see at Discord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Presence {
    Off,
    /// That something is watched, but not what.
    #[default]
    App,
    Title,
}

/// What is on, and how far it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub title: String,
    /// What the title is kept by.
    pub id: String,
    pub episode: Option<Place>,
    pub episode_title: Option<String>,
    pub art: Option<String>,
    /// Both in seconds.
    pub position: f64,
    pub length: f64,
    pub is_paused: bool,
    /// A file of the user. Its name says more than somebody may want to tell.
    pub is_file: bool,
}

impl Playing {
    /// As Discord has it. `now` is in milliseconds since 1970.
    fn activity(&self, presence: Presence, now: i64) -> Option<Value> {
        let mut lines = Vec::new();
        let presence = if self.is_file && presence == Presence::Title { Presence::App } else { presence };
        let mut activity = match presence {
            Presence::Off => return None,
            Presence::App => json!({ "type": 3, "details": t("Watching on Polarity") }),
            Presence::Title => {
                if let Some([season, number]) = self.episode {
                    lines.push(if season == 0 {
                        say!("Special {number}"; number = number)
                    } else {
                        format!("S{season} E{number}")
                    });
                }
                lines.extend(self.episode_title.clone().filter(|title| !title.is_empty()));
                json!({ "type": 3, "details": line(&self.title) })
            }
        };
        if self.is_paused {
            lines.push(t("Paused").to_owned());
        } else if self.length > 0.0 {
            let start = now - (self.position * 1000.0) as i64;
            activity["timestamps"] = json!({ "start": start, "end": start + (self.length * 1000.0) as i64 });
        }
        if !lines.is_empty() {
            activity["state"] = json!(line(&lines.join(" · ")));
        }
        let is_open =
            |art: &&String| !art.contains(['?', '#']) && OPEN_PICTURES.iter().any(|open| art.starts_with(open));
        if let Some(art) = self.art.as_ref().filter(is_open).filter(|_| presence == Presence::Title) {
            activity["assets"] = json!({ "large_image": art, "large_text": line(&self.title) });
        }
        Some(activity)
    }
}

fn line(words: &str) -> String {
    let words: String = words.trim().chars().take(MOST_LETTERS).collect();
    format!("{words:<2}")
}

/// Whether `new` says nothing that `old` did not.
fn is_same(old: &Option<Value>, new: &Option<Value>) -> bool {
    let (Some(old), Some(new)) = (old, new) else { return old.is_none() && new.is_none() };
    let (Some(old), Some(new)) = (old.as_object(), new.as_object()) else { return old == new };
    let old_start = old.get("timestamps").and_then(|times| times["start"].as_i64());
    let new_start = new.get("timestamps").and_then(|times| times["start"].as_i64());
    let same_time = match (old_start, new_start) {
        (Some(before), Some(now)) => (before - now).abs() < DRIFT,
        (before, now) => before == now,
    };
    if !same_time {
        return false;
    }
    let old_len = old.len() - usize::from(old.contains_key("timestamps"));
    let new_len = new.len() - usize::from(new.contains_key("timestamps"));
    old_len == new_len
        && old.iter().filter(|(key, _)| key.as_str() != "timestamps").all(|(key, value)| new.get(key) == Some(value))
}

/// The way to Discord. It begins with the first thing there is to say.
pub(crate) struct Profile {
    app: String,
    news: Option<Sender<Option<Value>>>,
}

impl Profile {
    pub fn new(app: String) -> Self {
        Self { app, news: None }
    }

    pub fn show(&mut self, playing: Option<&Playing>, presence: Presence) {
        if self.app.is_empty() || (self.news.is_none() && (playing.is_none() || presence == Presence::Off)) {
            return;
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64);
        let activity = playing.and_then(|playing| playing.activity(presence, now));
        if self.news.is_none() && activity.is_none() {
            return;
        }
        let news = self.news.get_or_insert_with(|| {
            let (news, heard) = channel();
            let app = self.app.clone();
            let work = move || tell(&heard, &app, &line::discord(), PACE);
            if let Err(error) = std::thread::Builder::new().name("discord".into()).spawn(work) {
                tracing::warn!("nobody talks to Discord: {error}");
            }
            news
        });
        news.send(activity).ok();
    }
}

/// Tells Discord the latest of what is `heard`, for as long as there can be more. If nobody listens, it is said
/// again until somebody does.
fn tell(heard: &Receiver<Option<Value>>, app: &str, pipe: &str, pace: Duration) {
    let mut line: Option<line::Plain> = None;
    let mut said = None;
    let mut last: Option<Instant> = None;
    let mut unsaid = None;
    let mut misses: u32 = 0;
    'outer: loop {
        let news = match &unsaid {
            None => heard.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(_) => {
                let wait = (pace * PATIENCE).saturating_mul(1_u32 << misses.min(3)).min(Duration::from_secs(120));
                heard.recv_timeout(wait)
            }
        };
        let mut activity = match (news, unsaid.take()) {
            (Ok(news), _) | (Err(RecvTimeoutError::Timeout), Some(news)) => news,
            _ => return,
        };
        if let Some(last) = last {
            std::thread::sleep(pace.saturating_sub(last.elapsed()));
        }
        while let Ok(newer) = heard.try_recv() {
            activity = newer;
        }
        if is_same(&said, &activity) {
            continue;
        }
        last = Some(Instant::now());
        // A Discord that was started again listens at a new pipe.
        for _ in 0..2 {
            if line.is_none() {
                line = open(pipe, app);
            }
            let Some(open) = &mut line else { break };
            match set(open, &activity) {
                Ok(()) => {
                    said = activity;
                    misses = 0;
                    continue 'outer;
                }
                Err(_) => (line, said) = (None, None),
            }
        }
        // Whoever is not there shows nothing either.
        if activity.is_some() {
            unsaid = Some(activity);
            misses = misses.saturating_add(1);
        } else {
            misses = 0;
        }
    }
}

fn open(pipe: &str, app: &str) -> Option<line::Plain> {
    (0..10).find_map(|number| {
        let mut line = line::dial(&format!("{pipe}{number}")).ok()?;
        write(&mut line, 0, &json!({ "v": 1, "client_id": app })).ok()?;
        let (kind, _) = read(&mut line).ok()?;
        // Anything else is a goodbye.
        (kind == 1).then_some(line)
    })
}

fn set(line: &mut (impl Read + Write), activity: &Option<Value>) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let nonce = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed).to_string();
    write(
        line,
        1,
        &json!({ "cmd": "SET_ACTIVITY", "args": { "pid": std::process::id(), "activity": activity }, "nonce": nonce }),
    )?;
    loop {
        match read(line)? {
            (1, answer) if answer["nonce"].as_str() == Some(&nonce) => return Ok(()),
            // It wants to know whether anybody is still there.
            (3, words) => write(line, 4, &words)?,
            (2, _) => return Err(std::io::ErrorKind::ConnectionAborted.into()),
            _ => {}
        }
    }
}

fn write(line: &mut impl Write, kind: u32, words: &Value) -> std::io::Result<()> {
    let words = words.to_string();
    let mut bytes = Vec::with_capacity(words.len() + 8);
    bytes.extend(kind.to_le_bytes());
    bytes.extend((words.len() as u32).to_le_bytes());
    bytes.extend(words.as_bytes());
    line.write_all(&bytes)?;
    line.flush()
}

fn read(line: &mut impl Read) -> std::io::Result<(u32, Value)> {
    let mut head = [0; 8];
    line.read_exact(&mut head)?;
    let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let long = number(4);
    if long > MOST_BYTES {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut words = vec![0; long as usize];
    line.read_exact(&mut words)?;
    Ok((number(0), serde_json::from_slice(&words).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing() -> Playing {
        Playing {
            title: "The Sky House".into(),
            id: "tt1".into(),
            episode: Some([1, 5]),
            episode_title: Some("The Long Night".into()),
            art: Some("https://images.metahub.space/background/medium/tt1/img".into()),
            position: 60.0,
            length: 600.0,
            is_paused: false,
            is_file: false,
        }
    }

    #[test]
    fn titles_are_only_said_if_somebody_wants_that() {
        let now = 1_000_000;
        assert_eq!(playing().activity(Presence::Off, now), None);
        let times = json!({ "start": 940_000, "end": 1_540_000 });
        assert_eq!(
            playing().activity(Presence::App, now),
            Some(json!({ "type": 3, "details": "Watching on Polarity", "timestamps": times }))
        );
        let whole = playing().activity(Presence::Title, now).unwrap();
        assert_eq!((&whole["details"], &whole["state"]), (&json!("The Sky House"), &json!("S1 E5 · The Long Night")));
        assert_eq!(whole["assets"]["large_image"], "https://images.metahub.space/background/medium/tt1/img");
        let paused =
            Playing { is_paused: true, art: Some("http://192.168.0.4/a.png".into()), title: "A".into(), ..playing() };
        let paused = paused.activity(Presence::Title, now).unwrap();
        assert_eq!((&paused["details"], &paused["state"]), (&json!("A "), &json!("S1 E5 · The Long Night · Paused")));
        assert!(paused.get("timestamps").is_none() && paused.get("assets").is_none());
        let later = Playing { position: 70.0, ..playing() };
        assert!(is_same(&playing().activity(Presence::App, now), &later.activity(Presence::App, now + 10_000)));
        assert!(
            !is_same(&playing().activity(Presence::App, now), &later.activity(Presence::App, now)),
            "somebody skipped"
        );
    }

    #[cfg(windows)]
    #[test]
    fn discord_hears_the_latest_and_a_new_one_hears_it_too() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
        async fn hear(pipe: &mut NamedPipeServer) -> (u32, Value) {
            let (kind, long) = (pipe.read_u32_le().await.unwrap(), pipe.read_u32_le().await.unwrap());
            let mut words = vec![0; long as usize];
            pipe.read_exact(&mut words).await.unwrap();
            (kind, serde_json::from_slice(&words).unwrap())
        }
        async fn say(pipe: &mut NamedPipeServer, kind: u32, words: Value) {
            let mut bytes = Vec::new();
            write(&mut bytes, kind, &words).unwrap();
            pipe.write_all(&bytes).await.unwrap();
        }
        async fn greet(pipe: &mut NamedPipeServer) {
            pipe.connect().await.unwrap();
            assert_eq!(hear(pipe).await, (0, json!({ "v": 1, "client_id": "7" })));
            say(pipe, 1, json!({ "evt": "READY" })).await;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        runtime.block_on(async {
            let name = format!(r"\\.\pipe\polarity-test-{}-", std::process::id());
            let make = || ServerOptions::new().create(format!("{name}0")).unwrap();
            let mut discord = make();
            let (news, heard) = channel();
            let pipe = name.clone();
            let work = std::thread::spawn(move || tell(&heard, "7", &pipe, Duration::from_millis(20)));
            news.send(Some(json!({ "details": "one" }))).unwrap();
            greet(&mut discord).await;
            let (_, first) = hear(&mut discord).await;
            assert_eq!(first["args"]["activity"]["details"], "one");
            for number in ["two", "three"] {
                news.send(Some(json!({ "details": number }))).unwrap();
            }
            say(&mut discord, 3, json!({ "still": "there" })).await;
            assert_eq!(hear(&mut discord).await, (4, json!({ "still": "there" })));
            say(&mut discord, 1, json!({ "nonce": first["nonce"] })).await;
            let (_, second) = hear(&mut discord).await;
            assert_eq!(second["args"]["activity"]["details"], "three", "nobody hears what is over");
            // Discord goes and comes back.
            drop(discord);
            let mut discord = make();
            greet(&mut discord).await;
            let (_, third) = hear(&mut discord).await;
            assert_eq!(third["args"]["activity"]["details"], "three");
            say(&mut discord, 1, json!({ "nonce": third["nonce"] })).await;
            news.send(None).unwrap();
            let (_, last) = hear(&mut discord).await;
            assert_eq!(last["args"]["activity"], Value::Null);
            say(&mut discord, 1, json!({ "nonce": last["nonce"] })).await;
            drop(news);
            work.join().unwrap();
        });
    }
}
