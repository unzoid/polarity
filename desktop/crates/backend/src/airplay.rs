//! Films on a TV with AirPlay. A TV shows a code the first time and knows this app after that. It is told the address
//! of a film, fetches it itself, and tells where it is.
//!
//! There are two ways to say so. An Apple TV takes `/play`. A TV of others has a list of what plays next and takes
//! orders for that, as Safari gives them. Nothing Apple writes about says how, so this follows what others found out:
//! <https://pyatv.dev/documentation/protocols/>.

mod pair;
mod wire;

use crate::cast::{Event, Order, Trouble};
use futures::channel::mpsc::UnboundedSender;
use pair::{Bond, Refusal, derive};
use plist::{Dictionary, Value};
use polar_app::ArcSecretStore;
use polar_cast::discovery::ServiceEvent;
use polar_cast::{Command, PlayState, Status};
use polar_library::keychain::SecretStore as _;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep};
use wire::{Answer, Line};

pub const SERVICE: &str = "_airplay._tcp.local.";

/// What a receiver says it can do, as bits: films by `/play`, and films by a list.
const PLAYS: u64 = 1;
const LISTS: u64 = 1 << 49;
/// Until a film that was taken has a picture.
const BEGINS: Duration = Duration::from_secs(30);
/// How often it is asked where it is, and told that somebody is still there.
const ASKS: Duration = Duration::from_secs(1);
/// Closer to its end than this it is over, and not stopped.
const END: f64 = 5.0;
/// Whom the TV should take this for. It wants to know, and says no to what it has never heard of.
const AGENT: &str = "AirPlay/550.10";
const MODEL: &str = "iPhone14,3";
const NOBODY: &str = "AA:BB:CC:DD:EE:FF";
const PLIST: &str = "application/x-apple-binary-plist";

/// A TV that takes films by AirPlay.
#[derive(Clone, Debug, PartialEq)]
pub struct Receiver {
    pub id: String,
    pub name: String,
    pub addr: SocketAddr,
    /// It has a list, and does not know `/play`.
    is_list: bool,
    /// Samsung's player can't skip in a film whose address leads to another one.
    pub wants_last_address: bool,
}

/// What a service in this house is, if films can go there.
pub fn receiver(event: &ServiceEvent) -> Option<Receiver> {
    let ServiceEvent::ServiceResolved(service) = event else { return None };
    let can = features(service.get_property_val_str("features")?)?;
    let mut all: Vec<IpAddr> = service.addresses.iter().map(|address| address.to_ip_addr()).collect();
    all.sort_by_key(|address| !address.is_ipv4());
    let name = service.fullname.strip_suffix(SERVICE)?.trim_end_matches('.').to_owned();
    (can & (PLAYS | LISTS) != 0).then_some(Receiver {
        id: service.get_property_val_str("deviceid")?.to_owned(),
        name,
        addr: SocketAddr::new(*all.first()?, service.port),
        is_list: can & PLAYS == 0,
        wants_last_address: service
            .get_property_val_str("manufacturer")
            .is_some_and(|maker| maker.to_lowercase().contains("samsung")),
    })
}

/// The bits come as `0x<lower>,0x<upper>`, or in one.
fn features(text: &str) -> Option<u64> {
    let mut parts = text.split(',').map(|part| u64::from_str_radix(part.trim().trim_start_matches("0x"), 16).ok());
    let lower = parts.next()??;
    Some(match parts.next() {
        Some(upper) => lower | upper? << 32,
        None => lower,
    })
}

/// What it is to play.
pub struct Film {
    pub url: String,
    /// The address is of a list of parts.
    pub is_parts: bool,
    pub from: f64,
}

type Orders = mpsc::UnboundedReceiver<Order>;
type Told = UnboundedSender<Event>;

/// Nobody wants the film there any more, or there is trouble.
enum Over {
    Left,
    Trouble(Trouble, String),
}

impl From<Refusal> for Over {
    fn from(refusal: Refusal) -> Self {
        let why = match refusal {
            Refusal::Code => "that is not its code".into(),
            Refusal::Stranger(why) | Refusal::Lost(why) => why,
        };
        Self::Trouble(Trouble::Away, why)
    }
}

impl From<io::Error> for Over {
    fn from(error: io::Error) -> Self {
        Self::Trouble(Trouble::Away, error.to_string())
    }
}

/// Plays a film on a TV until it is over or nobody gives orders any more.
pub async fn play(
    to: &Receiver,
    film: Film,
    secrets: &ArcSecretStore,
    orders: &mut Orders,
    tell: &Told,
) -> Result<(), (Trouble, String)> {
    match follow(to, film, secrets, orders, tell).await {
        Ok(()) | Err(Over::Left) => Ok(()),
        Err(Over::Trouble(trouble, why)) => Err((trouble, why)),
    }
}

/// Waits for something while nobody can tell the TV anything yet. Ends if it is not wanted any more.
async fn or_left<T>(orders: &mut Orders, wait: impl Future<Output = T>) -> Result<T, Over> {
    let mut wait = std::pin::pin!(wait);
    loop {
        tokio::select! {
            done = &mut wait => return Ok(done),
            order = orders.recv() => if order.is_none() { return Err(Over::Left) },
        }
    }
}

async fn follow(
    to: &Receiver,
    film: Film,
    secrets: &ArcSecretStore,
    orders: &mut Orders,
    tell: &Told,
) -> Result<(), Over> {
    let (mut line, shared) = get_in(to, secrets, orders, tell).await?;
    let (out, back) = ("Control-Write-Encryption-Key", "Control-Read-Encryption-Key");
    line.seal(&derive(&shared, "Control-Salt", out), &derive(&shared, "Control-Salt", back));
    let mut session = or_left(orders, Session::begin(line, &shared, to)).await??;
    or_left(orders, session.start(&film)).await??;
    session.watch(orders, tell).await
}

/// Connects as somebody the TV knows, for which somebody may have to type its code.
async fn get_in(
    to: &Receiver,
    secrets: &ArcSecretStore,
    orders: &mut Orders,
    tell: &Told,
) -> Result<(Line, Vec<u8>), Over> {
    let place = format!("polar.airplay.{}", to.id);
    let kept = secrets.get(&place).ok().flatten().and_then(|bytes| serde_json::from_slice::<Bond>(&bytes).ok());
    if let Some(bond) = kept {
        let mut line = or_left(orders, Line::reach(to.addr)).await??;
        match or_left(orders, pair::verify(&mut line, &bond)).await? {
            Ok(shared) => return Ok((line, shared)),
            // It was told to forget this app, so they get to know each other anew.
            Err(Refusal::Stranger(why)) => tracing::info!("the TV does not know this app any more: {why}"),
            Err(refusal) => return Err(refusal.into()),
        }
        secrets.delete(&place).ok();
    }
    let mut is_wrong = false;
    let bond = loop {
        let mut line = or_left(orders, Line::reach(to.addr)).await??;
        let asked = or_left(orders, pair::ask(&mut line)).await??;
        tell.unbounded_send(Event::Code { is_wrong }).ok();
        let code = loop {
            match orders.recv().await {
                Some(Order::Code(code)) => break code,
                Some(Order::Tell(_)) => {}
                None => return Err(Over::Left),
            }
        };
        match or_left(orders, pair::answer(&mut line, &asked, &code)).await? {
            Ok(bond) => break bond,
            Err(Refusal::Code) => is_wrong = true,
            Err(refusal) => return Err(refusal.into()),
        }
    };
    let bytes = serde_json::to_vec(&bond).map_err(io::Error::from)?;
    if let Err(error) = secrets.set(&place, &bytes) {
        tracing::warn!("the TV will ask for its code again: {error}");
    }
    let mut line = or_left(orders, Line::reach(to.addr)).await??;
    let shared = or_left(orders, pair::verify(&mut line, &bond)).await??;
    Ok((line, shared))
}

struct Session {
    line: Line,
    /// What this one is called, there and here.
    uri: String,
    name: String,
    count: u32,
    /// Where the orders for its list go. An Apple TV has none.
    stream: Option<String>,
    item: String,
    /// What the TV tells on its own.
    heard: mpsc::UnboundedReceiver<Dictionary>,
    is_on: bool,
    status: Status,
    /// Answers its questions for as long as the session is there.
    _answering: JoinSet<()>,
}

impl Session {
    async fn begin(line: Line, shared: &[u8], to: &Receiver) -> Result<Self, Over> {
        let own = line.own()?.ip();
        let mut answering = JoinSet::new();
        let clock = UdpSocket::bind((own, 0)).await?;
        let port = clock.local_addr()?.port();
        answering.spawn(tell_time(clock));
        let (tell, heard) = mpsc::unbounded_channel();
        let id = uuid::Uuid::new_v4().as_fields().0;
        let host = if own.is_ipv6() { format!("[{own}]") } else { own.to_string() };
        let mut session = Self {
            line,
            uri: format!("rtsp://{host}/{id}"),
            name: some_id().replace('-', "")[..16].to_owned(),
            count: 0,
            stream: None,
            item: some_id(),
            heard,
            is_on: false,
            status: Status { state: PlayState::Loading, position: 0.0, duration: None, volume: None, muted: None },
            _answering: answering,
        };
        let about = dictionary([
            ("deviceID", NOBODY.into()),
            ("sessionUUID", some_id().into()),
            ("timingPort", i64::from(port).into()),
            ("timingProtocol", "NTP".into()),
            ("isMultiSelectAirPlay", true.into()),
            ("groupContainsGroupLeader", false.into()),
            ("macAddress", NOBODY.into()),
            ("model", MODEL.into()),
            ("name", "Polarity".into()),
            ("osBuildVersion", "20F66".into()),
            ("osName", "iPhone OS".into()),
            ("osVersion", "16.5".into()),
            ("senderSupportsRelay", false.into()),
            ("sourceVersion", "690.7.1".into()),
            ("statsCollectionEnabled", false.into()),
        ]);
        let answer = session.need("SETUP", None, Some(about)).await?;
        let port = answer.get("eventPort").and_then(Value::as_unsigned_integer).unwrap_or(0) as u16;
        let mut events = reach_soon(SocketAddr::new(to.addr.ip(), port)).await?;
        let (out, back) = ("Events-Read-Encryption-Key", "Events-Write-Encryption-Key");
        events.seal(&derive(shared, "Events-Salt", out), &derive(shared, "Events-Salt", back));
        session._answering.spawn(listen(events, tell));
        session.need("RECORD", None, None).await?;
        if to.is_list {
            let stream = dictionary([
                ("type", 130.into()),
                ("controlType", 1.into()),
                ("channelID", format!("{}-RCS-2", to.id).into()),
                ("clientUUID", some_id().into()),
                ("clientTypeUUID", "A6B27562-B43A-4F2D-B75F-82391E250194".into()),
            ]);
            let streams = Value::Array(vec![stream.into()]);
            let answer = session.need("SETUP", None, Some(dictionary([("streams", streams)]))).await?;
            let stream = answer.get("streams").and_then(Value::as_array).and_then(|all| all.first()?.as_dictionary());
            let id = stream.and_then(|stream| stream.get("streamID")?.as_unsigned_integer());
            session.stream = Some(id.ok_or_else(|| strange("the TV has no list"))?.to_string());
        }
        Ok(session)
    }

    async fn ask(&mut self, method: &str, path: Option<&str>, body: Option<Dictionary>) -> Result<Answer, Over> {
        let body = body.map(pack).transpose()?.unwrap_or_default();
        let count = self.count.to_string();
        self.count += 1;
        let mut headers = vec![
            ("CSeq", &count[..]),
            ("User-Agent", AGENT),
            ("DACP-ID", &self.name),
            ("Client-Instance", &self.name),
            ("Active-Remote", "1"),
        ];
        if !body.is_empty() {
            headers.push(("Content-Type", PLIST));
        }
        if let Some(stream) = self.stream.as_deref().filter(|_| path == Some("/command")) {
            headers.push(("X-Apple-StreamID", stream));
        }
        let first = format!("{method} {} RTSP/1.0", path.unwrap_or(&self.uri));
        Ok(self.line.ask(&first, &headers, &body).await?)
    }

    /// Asks for something there is nothing without.
    async fn need(&mut self, method: &str, path: Option<&str>, body: Option<Dictionary>) -> Result<Dictionary, Over> {
        let answer = self.ask(method, path, body).await?;
        if answer.status >= 300 {
            return Err(strange(format!("the TV says {} to {method}", answer.status)).into());
        }
        Ok(unpack(&answer.body).unwrap_or_default())
    }

    /// An order for the list.
    async fn order(&mut self, order: Dictionary) -> Result<Answer, Over> {
        let params = dictionary([("data", Value::Data(pack(order)?))]);
        let answer = self.ask("POST", Some("/command"), Some(dictionary([("params", params.into())]))).await?;
        if let Some(told) = told(&answer.body) {
            self.hear(&told)?;
        }
        Ok(answer)
    }

    async fn start(&mut self, film: &Film) -> Result<(), Over> {
        self.status.position = film.from;
        if self.stream.is_some() {
            let all = [
                dictionary([("type", "insertPlayQueueItem".into()), ("item", self.entry(film).into())]),
                // It stays at the end, as others have it.
                dictionary([
                    ("type", "setProperty".into()),
                    ("property", "actionAtItemEnd".into()),
                    ("value", 1.into()),
                ]),
                dictionary([("type", "setRate".into()), ("rate", 1.0.into())]),
            ];
            for order in all {
                if self.order(order).await?.status >= 400 {
                    return Err(Over::Trouble(Trouble::Film, "the TV takes no such film".into()));
                }
            }
            return Ok(());
        }
        let about = dictionary([
            ("Content-Location", film.url.as_str().into()),
            ("Start-Position-Seconds", film.from.into()),
            ("uuid", self.item.as_str().into()),
            ("streamType", 1.into()),
            ("mediaType", if film.is_parts { "streaming" } else { "file" }.into()),
            ("mightSupportStorePastisKeyRequests", true.into()),
            ("playbackRestrictions", 0.into()),
            ("referenceRestrictions", 3.into()),
            ("volume", 1.0.into()),
            ("SenderMACAddress", NOBODY.into()),
            ("model", MODEL.into()),
            ("clientBundleID", "polarity".into()),
            ("clientProcName", "polarity".into()),
            ("osBuildVersion", "20F66".into()),
            ("rate", 1.0.into()),
        ]);
        let body = pack(about)?;
        let id = some_id();
        let headers = [
            ("User-Agent", AGENT),
            ("Content-Type", PLIST),
            ("X-Apple-ProtocolVersion", "1"),
            ("X-Apple-Session-ID", &id),
            ("X-Apple-Stream-ID", "1"),
        ];
        // It is not always ready at once.
        for _ in 0..3 {
            match self.line.http("POST", "/play", &headers, &body).await?.status {
                500 => sleep(ASKS).await,
                400.. => break,
                _ => {
                    for (name, value) in [("isInterestedInDateRange", true.into()), ("actionAtItemEnd", 0.into())] {
                        let path = format!("/setProperty?{name}");
                        self.ask("PUT", Some(&path), Some(dictionary([("value", value)]))).await?;
                    }
                    self.ask("POST", Some("/rate?value=1.000000"), None).await?;
                    return Ok(());
                }
            }
        }
        Err(Over::Trouble(Trouble::Film, "the TV does not take the film".into()))
    }

    /// The film as the list wants it.
    fn entry(&self, film: &Film) -> Dictionary {
        let mut entry = dictionary([
            ("uuid", self.item.as_str().into()),
            ("Content-Location", film.url.as_str().into()),
            ("mediaType", if film.is_parts { "streaming" } else { "file" }.into()),
            ("playbackRestrictions", 0.into()),
            ("referenceRestrictions", 3.into()),
            ("supportsIntegratedTimeline", false.into()),
            ("allowedCommonMediaClientDataKeys", 0.into()),
            ("snapTimeToPausePlayback", false.into()),
            ("clientBundleID", "polarity".into()),
        ]);
        if film.is_parts {
            let never = Dictionary::from(Time { value: 0, scale: 0 });
            entry.insert("timeToPausePlayback".into(), never.clone().into());
            entry.insert("timeToPauseBuffering".into(), never.into());
        }
        if !film.is_parts || film.from > 0.0 {
            entry.insert("Start-Position".into(), Dictionary::from(Time::of(film.from, 1_000_000_000)).into());
        }
        entry
    }

    /// Passes on orders and what the TV tells, until one of them ends it.
    async fn watch(&mut self, orders: &mut Orders, tell: &Told) -> Result<(), Over> {
        let begins = Instant::now() + BEGINS;
        let mut often = tokio::time::interval(ASKS);
        let mut last = None;
        loop {
            tokio::select! {
                order = orders.recv() => match order {
                    Some(Order::Tell(command)) => self.pass_on(command).await?,
                    Some(Order::Code(_)) => {}
                    None => return Ok(()),
                },
                told = self.heard.recv() => match told {
                    Some(told) => self.hear(&told)?,
                    None => return self.gone(tell),
                },
                _ = often.tick() => if let Err(error) = self.look().await {
                    match error {
                        // Somebody left the film with the remote, and the TV closed the connection.
                        Over::Trouble(Trouble::Away, _) if self.is_on => return self.gone(tell),
                        error => return Err(error),
                    }
                },
            }
            if self.status.state == PlayState::Idle {
                return self.gone(tell);
            }
            if !self.is_on && Instant::now() > begins {
                return Err(Over::Trouble(Trouble::Film, "it never began".into()));
            }
            if self.is_on && last.as_ref() != Some(&self.status) {
                last = Some(self.status.clone());
                if tell.unbounded_send(Event::Status(self.status.clone())).is_err() {
                    return Ok(());
                }
            }
        }
    }

    fn gone(&self, tell: &Told) -> Result<(), Over> {
        if !self.is_on {
            return Err(Over::Trouble(Trouble::Away, "the TV hung up".into()));
        }
        let is_finished = self.status.duration.is_some_and(|length| self.status.position >= length - END);
        tell.unbounded_send(Event::Ended { is_finished }).ok();
        Ok(())
    }

    async fn pass_on(&mut self, command: Command) -> Result<(), Over> {
        let has_list = self.stream.is_some();
        // It is there already for whoever asked. What the TV tells next may be older.
        match command {
            Command::Seek(to) => self.status.position = to,
            Command::Play if self.is_on => self.status.state = PlayState::Playing,
            Command::Pause if self.is_on => self.status.state = PlayState::Paused,
            _ => {}
        }
        let rate = match command {
            Command::Play => 1.0,
            Command::Pause => 0.0,
            Command::Seek(to) if has_list => {
                let order = dictionary([
                    ("type", "seek".into()),
                    ("kind", "request".into()),
                    ("messageID", self.count.into()),
                    ("item", dictionary([("uuid", self.item.as_str().into())]).into()),
                    ("time", Dictionary::from(Time::of(to, 1000)).into()),
                ]);
                return self.order(order).await.map(drop);
            }
            Command::Seek(to) => {
                return self.ask("POST", Some(&format!("/scrub?position={to:.6}")), None).await.map(drop);
            }
            // How loud a film is belongs to the TV.
            Command::Volume(_) | Command::Mute(_) | Command::Stop => return Ok(()),
        };
        if has_list {
            self.order(dictionary([("type", "setRate".into()), ("rate", rate.into())])).await.map(drop)
        } else {
            self.ask("POST", Some(&format!("/rate?value={rate:.6}")), None).await.map(drop)
        }
    }

    /// Asks where the film is.
    async fn look(&mut self) -> Result<(), Over> {
        self.ask("POST", Some("/feedback"), None).await?;
        if self.stream.is_some() {
            let order = [("type", "playbackInfo".into()), ("kind", "request".into()), ("messageID", self.count.into())];
            return self.order(dictionary(order)).await.map(drop);
        }
        let answer = self.line.http("GET", "/playback-info", &[("User-Agent", AGENT)], &[]).await?;
        let info = unpack(&answer.body).unwrap_or_default();
        if info.contains_key("error") {
            return Err(Over::Trouble(Trouble::Film, format!("the TV can't play it: {:?}", info.get("error"))));
        }
        if info.contains_key("duration") {
            self.take(&info);
        } else if self.is_on {
            self.status.state = PlayState::Idle;
        }
        Ok(())
    }

    /// What the TV tells about its list.
    fn hear(&mut self, told: &Dictionary) -> Result<(), Over> {
        let text = |name: &str| told.get(name).and_then(Value::as_string).unwrap_or_default();
        let about = |name: &str| told.get(name).and_then(Value::as_dictionary);
        match (text("type"), text("name")) {
            ("notification", "itemPlayedToEnd") => {
                self.status.position = self.status.duration.unwrap_or(self.status.position);
                self.status.state = PlayState::Idle;
            }
            ("notification", "itemFailedToPlayToEnd") => {
                return Err(Over::Trouble(Trouble::Film, format!("the TV couldn't play it: {:?}", about("params"))));
            }
            // It has nothing yet at first, which is no end.
            ("playbackState", "stopped") if self.is_on => self.status.state = PlayState::Idle,
            ("playbackState", name) => {
                if let Some(params) = about("params") {
                    self.take_times(params);
                }
                self.status.state = match name {
                    "playing" => PlayState::Playing,
                    "paused" if self.is_on => PlayState::Paused,
                    "loading" if self.is_on => PlayState::Buffering,
                    _ => return Ok(()),
                };
                self.is_on = true;
            }
            ("playbackInfo", _) => {
                if let Some(info) = about("info") {
                    self.take(info);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn take(&mut self, info: &Dictionary) {
        self.take_times(info);
        if self.status.state == PlayState::Idle || info.get("readyToPlay").is_some_and(|ready| number(ready) == 0.0) {
            return;
        }
        let Some(rate) = info.get("rate").map(number) else { return };
        if rate > 0.0 {
            self.status.state = PlayState::Playing;
            self.is_on = true;
        } else if self.is_on && self.status.state == PlayState::Playing {
            self.status.state = PlayState::Paused;
        }
    }

    fn take_times(&mut self, info: &Dictionary) {
        if let Some(position) = info.get("position").and_then(seconds) {
            self.status.position = position;
        }
        self.status.duration = info.get("duration").and_then(seconds).filter(|all| *all > 0.0).or(self.status.duration);
    }
}

/// A moment as Apple counts them.
struct Time {
    value: i64,
    scale: i64,
}

impl Time {
    fn of(seconds: f64, scale: i64) -> Self {
        Self { value: (seconds.max(0.0) * scale as f64) as i64, scale }
    }
}

impl From<Time> for Dictionary {
    fn from(Time { value, scale }: Time) -> Self {
        let flags = i64::from(scale > 0);
        dictionary([("flags", flags.into()), ("value", value.into()), ("epoch", 0.into()), ("timescale", scale.into())])
    }
}

/// Both a plain number and a [`Time`].
fn seconds(value: &Value) -> Option<f64> {
    let Some(time) = value.as_dictionary() else { return Some(number(value)) };
    let part = |name: &str| time.get(name).map(number);
    let is_known = part("flags")? as i64 & 1 == 1;
    part("timescale").filter(|scale| is_known && *scale > 0.0).and_then(|scale| Some(part("value")? / scale))
}

fn number(value: &Value) -> f64 {
    match value {
        Value::Boolean(is_so) => f64::from(u8::from(*is_so)),
        Value::Real(number) => *number,
        value => value.as_signed_integer().unwrap_or(0) as f64,
    }
}

fn dictionary<const N: usize>(entries: [(&str, Value); N]) -> Dictionary {
    entries.into_iter().map(|(name, value)| (name.to_owned(), value)).collect()
}

fn pack(told: Dictionary) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    Value::Dictionary(told).to_writer_binary(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes)
}

fn unpack(bytes: &[u8]) -> Option<Dictionary> {
    if bytes.is_empty() {
        return None;
    }
    Value::from_reader(io::Cursor::new(bytes)).ok()?.into_dictionary()
}

/// What is inside an order.
fn told(body: &[u8]) -> Option<Dictionary> {
    unpack(unpack(body)?.get("params")?.as_dictionary()?.get("data")?.as_data()?)
}

fn some_id() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}

fn strange(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

/// Some open their door only a moment after they said where it is.
async fn reach_soon(to: SocketAddr) -> io::Result<Line> {
    let mut tries = 0;
    loop {
        match Line::reach(to).await {
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused && tries < 4 => tries += 1,
            line => return line,
        }
        sleep(ASKS).await;
    }
}

/// Says yes to all the TV tells, which it waits for, and passes on what is about the film.
async fn listen(mut line: Line, tell: mpsc::UnboundedSender<Dictionary>) {
    while let Ok(message) = line.hear().await {
        let mut headers = vec![("Audio-Latency", "0")];
        for name in ["CSeq", "Server"] {
            headers.extend(message.header(name).map(|value| (name, value)));
        }
        if line.say(&format!("{} 200 OK", message.first[2]), &headers, &[]).await.is_err() {
            return;
        }
        if let Some(told) = told(&message.body)
            && tell.send(told).is_err()
        {
            return;
        }
    }
}

/// The TV asks what time it is here.
async fn tell_time(clock: UdpSocket) {
    let mut asked = [0; 128];
    while let Ok((length, from)) = clock.recv_from(&mut asked).await {
        if length >= 32 {
            clock.send_to(&time_told(&asked, since_1900()), from).await.ok();
        }
    }
}

/// Seconds since 1900 in the upper half, and parts of one in the lower.
fn since_1900() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    ((now.as_secs() + 2_208_988_800) << 32) | ((u64::from(now.subsec_nanos()) << 32) / 1_000_000_000)
}

fn time_told(asked: &[u8], now: u64) -> [u8; 32] {
    let mut answer = [0; 32];
    answer[..4].copy_from_slice(&[asked[0], 0xd3, 0, 7]);
    // When it asked, when that came, and when this goes.
    answer[8..16].copy_from_slice(&asked[24..32]);
    answer[16..24].copy_from_slice(&now.to_be_bytes());
    answer[24..].copy_from_slice(&now.to_be_bytes());
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> (Dictionary, Dictionary) {
        let time = Dictionary::from(Time::of(12.5, 1000));
        let info = dictionary([
            ("position", time.into()),
            ("duration", Dictionary::from(Time::of(600.0, 1000)).into()),
            ("rate", 1.0.into()),
        ]);
        let told = dictionary([("type", "playbackInfo".into()), ("info", info.clone().into())]);
        (info, told)
    }

    #[test]
    fn what_a_receiver_can_do_is_read_in_both_forms() {
        // A TV leaves out zeros at the front of the lower half.
        assert_eq!(features("0x7F8AD0,0xB8BCF46"), Some(0x0B8B_CF46_007F_8AD0));
        assert!(features("0x7F8AD0,0xB8BCF46").unwrap() & (PLAYS | LISTS) == LISTS);
        assert!(features("0x4A7FCFD5,0x38174FDE").unwrap() & PLAYS != 0);
        assert_eq!(features("0x1"), Some(1));
        assert_eq!(features("none"), None);
    }

    #[test]
    fn times_are_read_in_both_forms() {
        assert_eq!(seconds(&Dictionary::from(Time::of(12.5, 1000)).into()), Some(12.5));
        assert_eq!(seconds(&Dictionary::from(Time { value: 0, scale: 0 }).into()), None);
        assert_eq!(seconds(&3.5.into()), Some(3.5));
        assert_eq!(seconds(&3.into()), Some(3.0));
    }

    #[test]
    fn an_order_is_a_list_in_a_list() {
        let (info, order) = session();
        let params = dictionary([("data", Value::Data(pack(order).unwrap()))]);
        let body = pack(dictionary([("params", params.into())])).unwrap();
        let told = told(&body).unwrap();
        assert_eq!(told.get("info").and_then(Value::as_dictionary), Some(&info));
        assert!(super::told(b"garbage").is_none() && super::told(b"").is_none());
    }

    #[test]
    fn the_time_goes_back_with_the_question() {
        let asked: Vec<u8> = (0..32).collect();
        let answer = time_told(&asked, 0x0102_0304_0506_0708);
        assert_eq!(answer[..4], [0, 0xd3, 0, 7]);
        assert_eq!(answer[8..16], asked[24..32]);
        assert_eq!(answer[16..24], [1, 2, 3, 4, 5, 6, 7, 8]);
    }
}
