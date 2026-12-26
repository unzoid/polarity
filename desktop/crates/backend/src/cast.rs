//! Films on a TV. The core talks to those with Chromecast, and `airplay.rs` to those with AirPlay. A TV fetches the
//! film itself, so what it can't reach is handed on by this computer for as long as it plays there: files, torrents,
//! and links that want to hear more than an address.

mod sound;

use crate::airplay::{self, Film, Receiver};
use crate::backend::Backend;
use crate::http;
use crate::player::{Ready, asked_headers};
use crate::sources::Stream;
use futures::FutureExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use polar_cast::discovery::{self, ServiceDaemon, ServiceEvent};
use polar_cast::{CastMediaTarget, Load, Session};
pub use polar_cast::{Command, PlayState, Status};
use polar_player::headers::playback_headers;
use polar_torrent::relay::local_ip_for;
use polar_torrent::{MediaRelay, RelaySource, UpstreamClient, UpstreamRequest, UpstreamResponse};
pub use sound::Sound;
use sound::{Led, Place};
use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::mpsc;

/// How long this computer hands on one film. Longer than any of them.
const LENT: Duration = Duration::from_secs(12 * 60 * 60);
/// A server that says nothing for so long is gone.
const SILENT: Duration = Duration::from_secs(30);
const PIECE: usize = 256 * 1024;
/// How long to look for something in a film, or for where its address leads, before the TV gets it as it is.
const LOOKS: Duration = Duration::from_secs(20);

/// What the TV says about a film before there is a picture.
#[derive(Clone, Debug)]
pub struct Card {
    pub title: String,
    pub line: String,
    pub picture: Option<String>,
}

/// A TV that takes films.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    way: Way,
}

/// How it is spoken to. Many TVs take both.
#[derive(Clone, Debug, PartialEq)]
enum Way {
    Chromecast(discovery::Device),
    AirPlay(Receiver),
}

impl Device {
    fn from(event: &ServiceEvent) -> Option<Self> {
        if let Some(to) = airplay::receiver(event) {
            return Some(Self { id: format!("airplay {}", to.id), name: to.name.clone(), way: Way::AirPlay(to) });
        }
        let ServiceEvent::ServiceResolved(service) = event else { return None };
        let to = Some(service).filter(|service| service.fullname.ends_with(discovery::SERVICE))?;
        let to = discovery::device(to)?;
        Some(Self { id: to.id.clone(), name: to.name.clone(), way: Way::Chromecast(to) })
    }

    fn addr(&self) -> SocketAddr {
        match &self.way {
            Way::Chromecast(to) => to.addr,
            Way::AirPlay(to) => to.addr,
        }
    }

    pub fn way(&self) -> &'static str {
        match self.way {
            Way::Chromecast(_) => "Chromecast",
            Way::AirPlay(_) => "AirPlay",
        }
    }

    /// Whether it can be told from here how loud it is.
    pub fn has_volume(&self) -> bool {
        matches!(self.way, Way::Chromecast(_))
    }

    fn wants_last_address(&self) -> bool {
        matches!(&self.way, Way::AirPlay(to) if to.wants_last_address)
    }

    /// Whether it is this computer, or only a stand-in for a TV on it.
    pub fn is_here(&self) -> bool {
        local_ip_for(self.addr()) == Some(self.addr().ip())
    }
}

/// What a TV tells.
#[derive(Clone, Debug)]
pub enum Event {
    Status(Status),
    /// It shows a code that has to be told, and not the one that was told before.
    Code {
        is_wrong: bool,
    },
    Ended {
        is_finished: bool,
    },
    Failed(Trouble),
}

/// Why there is no film on the TV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// It was not reached, or does not answer any more.
    Away,
    /// It was reached, but this film is nothing for it.
    Film,
}

impl Trouble {
    /// The core tells it in English words.
    fn of(reason: &str) -> Self {
        if reason.contains("couldn't play") { Self::Film } else { Self::Away }
    }
}

pub(crate) enum Order {
    Tell(Command),
    Code(String),
}

/// A film on a TV. It ends there when this is dropped.
pub struct Casting(mpsc::UnboundedSender<Order>);

impl Casting {
    pub fn tell(&self, command: Command) {
        self.0.send(Order::Tell(command)).ok();
    }

    /// The code the TV shows.
    pub fn answer(&self, code: String) {
        self.0.send(Order::Code(code)).ok();
    }
}

struct Looking(ServiceDaemon);

impl Drop for Looking {
    fn drop(&mut self) {
        self.0.shutdown().ok();
    }
}

impl Backend {
    /// The TVs in this house, again whenever there is another one. It looks for as long as somebody listens.
    pub fn televisions(&self) -> UnboundedReceiver<Vec<Device>> {
        let (tell, told) = unbounded();
        self.spawn(async move {
            let browse = || {
                let (daemon, events) = discovery::browse()?;
                let looking = Looking(daemon);
                let others = looking.0.browse(airplay::SERVICE).map_err(|error| error.to_string())?;
                Ok::<_, String>((looking, events, others))
            };
            let (_looking, events, others) = match tokio::task::spawn_blocking(browse).await {
                Ok(Ok(found)) => found,
                Ok(Err(error)) => return tracing::info!("can't look for TVs: {error}"),
                Err(error) => return tracing::info!("can't look for TVs: {error}"),
            };
            let mut known = HashMap::new();
            let mut often = tokio::time::interval(Duration::from_secs(1));
            loop {
                let event = tokio::select! {
                    event = events.recv_async() => event,
                    event = others.recv_async() => event,
                    _ = often.tick() => if tell.is_closed() { return } else { continue },
                };
                let is_other = match event {
                    Ok(ServiceEvent::ServiceRemoved(_, name)) => known.remove(&name).is_some(),
                    Ok(event) => match (Device::from(&event), event) {
                        (Some(device), ServiceEvent::ServiceResolved(service)) => {
                            known.insert(service.fullname.clone(), device.clone()) != Some(device)
                        }
                        _ => false,
                    },
                    Err(_) => return,
                };
                if is_other && tell.unbounded_send(listed(&known)).is_err() {
                    return;
                }
            }
        });
        told
    }

    /// Plays a film on a TV, from a second on.
    pub fn cast(
        &self,
        to: Device,
        ready: &Ready,
        stream: &Stream,
        card: Card,
        sound: Sound,
        from: f64,
    ) -> (Casting, UnboundedReceiver<Event>) {
        let (orders, mut asked) = mpsc::unbounded_channel();
        let (tell, told) = unbounded();
        let target = CastMediaTarget::classify(ready.film.url.clone(), playback_headers(&asked_headers(stream)));
        let is_file = ready.is_file();
        let secrets = self.secrets.clone();
        self.spawn(async move {
            let of_core = |reason: String| (Trouble::of(&reason), reason);
            let played = match reachable(&target, is_file, sound, &to).await {
                // What hands the film on has to be there for as long as it plays.
                Ok((_relay, url)) => match &to.way {
                    Way::Chromecast(to) => {
                        let load =
                            Load { url, title: card.title, subtitle: card.line, image: card.picture, start: from };
                        play(to, load, asked, &tell).await.map_err(of_core)
                    }
                    Way::AirPlay(to) => {
                        let film = Film { is_parts: is_list(own_url(&target)), url, from };
                        airplay::play(to, film, &secrets, &mut asked, &tell).await
                    }
                },
                Err(reason) => Err(of_core(reason)),
            };
            if let Err((trouble, reason)) = played {
                tracing::info!("no film on the TV: {reason}");
                tell.unbounded_send(Event::Failed(trouble)).ok();
            }
        });
        (Casting(orders), told)
    }
}

/// Each TV once, as one may answer under several names.
fn listed(known: &HashMap<String, Device>) -> Vec<Device> {
    let mut all: Vec<_> = known.values().cloned().collect();
    all.sort_by_cached_key(|device| (device.name.to_lowercase(), device.id.clone()));
    all.dedup_by(|one, other| one.id == other.id);
    all
}

fn own_url(target: &CastMediaTarget) -> &str {
    match target {
        CastMediaTarget::Direct { url } | CastMediaTarget::LanRelay { source_url: url, .. } => url,
    }
}

/// Where the TV gets the film, and what hands it on there if it can't fetch it where it is, or not as it is.
async fn reachable(
    target: &CastMediaTarget,
    is_file: bool,
    sound: Sound,
    to: &Device,
) -> Result<(Option<MediaRelay>, String), String> {
    let url = own_url(target);
    let headers = match target {
        CastMediaTarget::Direct { .. } => &[][..],
        CastMediaTarget::LanRelay { headers, .. } => headers,
    };
    if let Sound::Only { number, silence } = sound
        && !is_list(url)
    {
        let found = async {
            let place = if is_file { Place::File(url.into()) } else { Place::web(url, headers)? };
            tokio::time::timeout(LOOKS, Led::new(place, number)).await?
        };
        match found.await {
            Ok(Some(film)) => {
                let content_type = film.content_type.to_owned();
                return given(RelaySource::Seekable { files: Arc::new(film), file_id: 0, content_type }, to).await;
            }
            Ok(None) => tracing::info!("this film can't begin with another sound"),
            Err(error) => tracing::info!("can't look for the sounds of this film: {error}"),
        }
        if silence {
            return Err("the TV couldn't play the sound".into());
        }
    }
    match target {
        CastMediaTarget::Direct { .. } if to.wants_last_address() => Ok((None, last_address(url).await)),
        CastMediaTarget::Direct { .. } => Ok((None, url.to_owned())),
        CastMediaTarget::LanRelay { .. } => {
            let source = if is_file {
                RelaySource::File { path: url.into(), content_type: None }
            } else {
                // The parts of such a film stand in a list of addresses the TV would have to ask itself.
                if is_list(url) && !headers.is_empty() {
                    return Err("the TV couldn't play a list that wants headers".into());
                }
                RelaySource::Remote { url: url.to_owned(), headers: headers.to_vec(), content_type: None }
            };
            given(source, to).await
        }
    }
}

async fn given(source: RelaySource, to: &Device) -> Result<(Option<MediaRelay>, String), String> {
    let (relay, url) = hand_on(source, to.addr()).await.map_err(|error| format!("can't hand it on: {error}"))?;
    Ok((Some(relay), url))
}

/// Where an address leads in the end, or the same one if nobody says.
async fn last_address(url: &str) -> String {
    let asked = async {
        let http = http::builder().timeout(LOOKS).build()?;
        http.get(url).header("range", "bytes=0-0").send().await?.error_for_status()
    };
    match asked.await {
        Ok(answer) => answer.url().to_string(),
        Err(error) => {
            tracing::info!("can't tell where the film is in the end: {}", error.without_url());
            url.to_owned()
        }
    }
}

async fn play(
    to: &discovery::Device,
    load: Load,
    mut asked: mpsc::UnboundedReceiver<Order>,
    tell: &UnboundedSender<Event>,
) -> Result<(), String> {
    let (events, mut heard) = mpsc::unbounded_channel();
    let session = {
        let mut starting = std::pin::pin!(Session::start(to.addr, load, events).fuse());
        loop {
            tokio::select! {
                session = &mut starting => break session?,
                // Nothing can be told to a TV that is not there yet, but somebody may not want it any more.
                order = asked.recv() => if order.is_none() { return Ok(()) },
            }
        }
    };
    loop {
        tokio::select! {
            order = asked.recv() => match order {
                Some(Order::Tell(command)) => { session.send(command); }
                Some(Order::Code(_)) => {}
                None => break,
            },
            event = heard.recv() => {
                let event = match event {
                    Some(polar_cast::Event::Status(status)) => Event::Status(status),
                    Some(polar_cast::Event::Ended(why)) => Event::Ended { is_finished: why == "finished" },
                    Some(polar_cast::Event::Failed(reason)) => {
                        session.stop().await;
                        return Err(reason);
                    }
                    None => break,
                };
                let is_last = !matches!(event, Event::Status(_));
                if tell.unbounded_send(event).is_err() || is_last {
                    break;
                }
            }
        }
    }
    session.stop().await;
    Ok(())
}

fn is_list(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    path.ends_with(".m3u8") || path.ends_with(".mpd")
}

/// Has this computer give a film to the TV, at an address nobody else can guess.
async fn hand_on(source: RelaySource, to: SocketAddr) -> io::Result<(MediaRelay, String)> {
    let host = local_ip_for(to).ok_or(io::ErrorKind::HostUnreachable)?;
    let http = http::public_builder().no_gzip().timeout(LENT).read_timeout(SILENT).build().map_err(io::Error::other)?;
    let relay = MediaRelay::start_with_upstream(Arc::new(Upstream(http))).await?;
    let grant = relay.lan_grant(relay.register(source), LENT).await?;
    let url = grant.url(host);
    Ok((relay, url))
}

/// Fetches what is only given over a connection the core has no client for.
struct Upstream(reqwest::Client);

impl UpstreamClient for Upstream {
    fn send(&self, wanted: UpstreamRequest) -> Pin<Box<dyn Future<Output = io::Result<UpstreamResponse>> + Send>> {
        let mut asked = if wanted.head { self.0.head(&wanted.url) } else { self.0.get(&wanted.url) };
        for (name, value) in &wanted.headers {
            asked = asked.header(name, value);
        }
        if let Some(range) = &wanted.range {
            asked = asked.header("range", range);
        }
        Box::pin(async move {
            // An address may hold a key, which belongs in no log.
            let lost = |error: reqwest::Error| io::Error::other(error.without_url());
            let mut answer = asked.send().await.map_err(lost)?;
            let said = |name: &str| Some(answer.headers().get(name)?.to_str().ok()?.to_owned());
            let (mut give, body) = tokio::io::duplex(PIECE);
            let response = UpstreamResponse {
                status: answer.status().as_u16(),
                reason: answer.status().canonical_reason().unwrap_or_default().to_owned(),
                content_type: said("content-type"),
                content_length: said("content-length").and_then(|length| length.parse().ok()),
                content_range: said("content-range"),
                accept_ranges: said("accept-ranges"),
                body: Box::new(body),
            };
            tokio::spawn(async move {
                while let Ok(Some(piece)) = answer.chunk().await {
                    if give.write_all(&piece).await.is_err() {
                        return;
                    }
                }
            });
            Ok(response)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, name: &str) -> Device {
        let (id, name, addr) = (id.to_owned(), name.to_owned(), ([192, 0, 2, 1], 8009).into());
        let to = discovery::Device { id: id.clone(), name: name.clone(), model: "Chromecast".into(), addr };
        Device { id, name, way: Way::Chromecast(to) }
    }

    #[test]
    fn a_tv_is_listed_once() {
        let known = [("a", "1", "Living Room"), ("b", "2", "bedroom"), ("c", "1", "Living Room")]
            .map(|(service, id, name)| (service.to_owned(), device(id, name)));
        let names: Vec<_> = listed(&known.into()).into_iter().map(|device| device.name).collect();
        assert_eq!(names, ["bedroom", "Living Room"]);
    }

    #[test]
    fn lists_are_known_by_their_address() {
        assert!(is_list("https://films.example/a/master.M3U8?key=1"));
        assert!(!is_list("https://films.example/a.mp4?list=b.m3u8"));
    }

    #[test]
    fn it_is_known_whether_the_film_or_the_tv_is_the_trouble() {
        assert_eq!(Trouble::of("The TV couldn't play this file."), Trouble::Film);
        assert_eq!(Trouble::of("The TV said no: LAUNCH_ERROR"), Trouble::Away);
        assert_eq!(Trouble::of("the TV didn't answer"), Trouble::Away);
        assert_eq!(Trouble::of("lost the TV"), Trouble::Away);
    }
}
