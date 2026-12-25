//! What another program can ask this app to open: a film, a title, or one of the things that websites link to. While
//! the app is open already, a second one hands over what it was started with and closes. Anybody can write such a
//! link, so nothing but a page opens before the user said yes.

use crate::backend::Backend;
use crate::channel::OWN;
use crate::files;
use crate::folders::Folders;
use crate::keep;
use crate::line::{self, Ears};
use crate::schemes::STREMIO;
use crate::title::Kind;
use polar_account::{is_tv_code, normalize_tv_code};
use polar_addon::net_guard::is_non_public_host_literal;
use reqwest::Url;
use std::fmt;
use std::io::Write as _;
use std::path::PathBuf;
use tokio::io::AsyncReadExt as _;
use tokio::sync::mpsc;

const LONGEST_ID: usize = 200;
/// Longer than any path.
const LONGEST: u64 = 1 << 17;
/// An address may be this long, and a link with one in it.
const LONGEST_ADDRESS: usize = 2048;
const LONGEST_LINK: usize = 8192;
/// No film is longer than this many seconds.
const DAY: u32 = 24 * 60 * 60;

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// Only the window itself.
    Window,
    File(PathBuf),
    Title(Kind, String),
    /// An add-on, by the address of its manifest.
    Addon(String),
    /// A film at an address that somebody wants to see with others, and where they are in it.
    Together(String, u32),
    /// The code of another device that wants to sign in.
    Device(String),
}

impl Link {
    pub const SCHEME: &str = OWN.scheme;

    /// Reads what somebody else wrote. `None` is all that is not exactly one of these.
    pub fn read(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return Some(Self::Window);
        }
        // Linux and macOS name files this way.
        let text =
            match Url::parse(text).ok().filter(|url| url.scheme() == "file").and_then(|url| url.to_file_path().ok()) {
                Some(path) => return files::is_film(&path).then_some(Self::File(path)),
                None => text,
            };
        let is_clean = text.len() <= LONGEST_LINK && text.bytes().all(|letter| letter.is_ascii_graphic());
        match text.split_once(':') {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case(Self::SCHEME) => {
                Self::own(rest.strip_prefix("//").unwrap_or(rest)).filter(|_| is_clean)
            }
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case(STREMIO) => {
                Self::of_stremio(rest.strip_prefix("//")?).filter(|_| is_clean)
            }
            _ => {
                let path = PathBuf::from(text);
                files::is_film(&path).then(|| std::path::absolute(path).ok()).flatten().map(Self::File)
            }
        }
    }

    /// Those of the website, the browser extension and the notices of this app.
    fn own(rest: &str) -> Option<Self> {
        let (what, rest) = rest.split_at_checked(rest.find(['/', '?'])?)?;
        let rest = rest[1..].trim_end_matches('/');
        match what {
            "title" => rest.split_once('/').and_then(|(kind, id)| Self::title(kind, id)),
            // These have numbers of their own for anime.
            "anime" => {
                let (list, number) = rest.split_once('/')?;
                let is_known = ["anilist", "mal"].contains(&list) && number.bytes().all(|digit| digit.is_ascii_digit());
                is_known.then(|| Self::title(Kind::Series.name(), &format!("{list}:{number}"))).flatten()
            }
            "together" => Self::together(rest),
            "tv-sign-in" => is_tv_code(rest).then(|| Self::Device(normalize_tv_code(rest))),
            // As this app wrote them at first.
            kind => Self::title(kind, rest),
        }
    }

    fn title(kind: &str, id: &str) -> Option<Self> {
        let kind = [Kind::Movie, Kind::Series].into_iter().find(|known| known.name() == kind)?;
        let id = id.replace("%3A", ":").replace("%3a", ":");
        let is_id = (1..=LONGEST_ID).contains(&id.len())
            && id.chars().all(|letter| letter.is_ascii_alphanumeric() || ":._-".contains(letter));
        is_id.then_some(Self::Title(kind, id))
    }

    /// Such as `u=https%3A%2F%2Fexample.org%2Ffilm.mp4&t=90&n=A+film`.
    fn together(query: &str) -> Option<Self> {
        let mut query_only = Url::parse("x:").expect("it is an address");
        query_only.set_query(Some(query));
        let (mut address, mut at) = (None, None);
        for (name, value) in query_only.query_pairs() {
            let place = match name.as_ref() {
                "u" => &mut address,
                "t" => &mut at,
                // Its name. Whoever plays it knows a better one.
                "n" => continue,
                _ => return None,
            };
            if place.replace(value.into_owned()).is_some() {
                return None;
            }
        }
        let address = address.filter(|address| address.len() <= LONGEST_ADDRESS)?;
        let url = Url::parse(&address).ok()?;
        let is_open =
            ["http", "https"].contains(&url.scheme()) && url.username().is_empty() && url.password().is_none();
        let at = at.map_or(Some(0), |at| at.parse::<u32>().ok())?;
        is_open.then(|| Self::Together(url.into(), at.min(DAY)))
    }

    /// Those that websites have for the add-ons and titles of Stremio.
    fn of_stremio(rest: &str) -> Option<Self> {
        if let Some(title) = rest.trim_start_matches('/').strip_prefix("detail/") {
            // One of its episodes may follow, which is a click away on the page.
            let mut parts = title.split(['/', '?', '#']);
            return Self::title(parts.next()?, parts.next()?);
        }
        let url = Url::parse(&format!("https://{rest}")).ok()?;
        let is_open = !rest.starts_with('/')
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && !is_non_public_host_literal(&url);
        (is_open && url.path().ends_with("/manifest.json")).then(|| Self::Addon(url.into()))
    }
}

impl fmt::Display for Link {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Window => Ok(()),
            Self::File(path) => write!(to, "{}", path.display()),
            Self::Title(kind, id) => write!(to, "{}://title/{}/{id}", Self::SCHEME, kind.name()),
            Self::Addon(address) => {
                write!(to, "{STREMIO}://{}", address.strip_prefix("https://").unwrap_or_default())
            }
            Self::Together(address, at) => {
                let mut query = Url::parse("x:").expect("it is an address");
                query.query_pairs_mut().append_pair("u", address).append_pair("t", &at.to_string());
                write!(to, "{}://together?{}", Self::SCHEME, query.query().unwrap_or_default())
            }
            Self::Device(code) => write!(to, "{}://tv-sign-in/{code}", Self::SCHEME),
        }
    }
}

/// One for each place things are kept in, since only two that share one are in each other's way.
fn pipe(folders: &Folders) -> String {
    line::name(&format!("{}-{}", Link::SCHEME, keep::file_name(&folders.data.to_string_lossy().to_lowercase())))
}

/// Gives `link` to the app that is open already. Returns whether there is one.
pub fn hand_over(folders: &Folders, link: &Link) -> bool {
    let Ok(mut other) = line::call(&pipe(folders)) else { return false };
    // Only who was just started by the user may come to the front, and may let another one.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        AllowSetForegroundWindow(ASFW_ANY).ok();
    }
    other.write_all(link.to_string().as_bytes()).is_ok()
}

/// Hears what others hand over from now on, for as long as somebody listens.
pub async fn listen(folders: Folders, to: mpsc::UnboundedSender<Link>) -> std::io::Result<()> {
    let mut own = Ears::new(pipe(&folders))?;
    loop {
        let one = tokio::select! {
            () = to.closed() => return Ok(()),
            one = own.next() => one?,
        };
        let mut text = String::new();
        // It ends with an error, because the other one closes it.
        one.take(LONGEST).read_to_string(&mut text).await.ok();
        if let Some(link) = Link::read(&text) {
            to.send(link).ok();
        }
    }
}

impl Backend {
    /// What others hand over from now on. Nobody can any more once it is dropped.
    pub fn links(&self) -> mpsc::UnboundedReceiver<Link> {
        let (to, from) = mpsc::unbounded_channel();
        let listening = listen(self.folders.clone(), to);
        self.spawn(async move {
            if let Err(error) = listening.await {
                tracing::warn!("nobody can hand over a film: {error}");
            }
        });
        from
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_films_and_titles_are_links() {
        let title = Link::Title(Kind::Series, "kitsu:12".into());
        assert_eq!(title.to_string(), "polarity-native://title/series/kitsu:12");
        assert_eq!(Link::read("polarity-native:movie/tt1/"), Some(Link::Title(Kind::Movie, "tt1".into())));
        assert_eq!(Link::read(" "), Some(Link::Window));
        #[cfg(windows)]
        assert_eq!(Link::read(r"C:\films\a.mkv"), Some(Link::File(r"C:\films\a.mkv".into())));
        let (url, path) = if cfg!(windows) {
            ("file:///C:/films/a%20b.mkv", r"C:\films\a b.mkv")
        } else {
            ("file:///films/a%20b.mkv", "/films/a b.mkv")
        };
        assert_eq!(Link::read(url), Some(Link::File(path.into())));
        for wrong in [
            "polarity-native:",
            "polarity-native:movie",
            "polarity-native:game/tt1",
            "polarity-native:movie/a b",
            r"C:\a.exe",
            "https://a/b",
            "polarity://title/movie/tt1",
        ] {
            assert_eq!(Link::read(wrong), None, "{wrong}");
        }
        assert_eq!(Link::read(&format!("polarity-native:movie/{}", "a".repeat(LONGEST_ID + 1))), None);
    }

    #[test]
    fn links_of_the_website_and_the_extension_are_known() {
        let title = |kind, id: &str| Some(Link::Title(kind, id.to_owned()));
        let together = |at| Some(Link::Together("https://example.org/a.mp4?b=1&c=2".into(), at));
        for (link, known) in [
            ("title/movie/tt0000001", title(Kind::Movie, "tt0000001")),
            ("title/series/kitsu%3A12", title(Kind::Series, "kitsu:12")),
            ("title/movie/tmdb%3A603/", title(Kind::Movie, "tmdb:603")),
            ("anime/anilist/21", title(Kind::Series, "anilist:21")),
            ("anime/mal/21", title(Kind::Series, "mal:21")),
            ("tv-sign-in/ABCD2345", Some(Link::Device("ABCD2345".into()))),
            ("together?u=https%3A%2F%2Fexample.org%2Fa.mp4%3Fb%3D1%26c%3D2&t=90&n=A+film", together(90)),
            ("together?u=https%3A%2F%2Fexample.org%2Fa.mp4%3Fb%3D1%26c%3D2", together(0)),
            ("together?u=https%3A%2F%2Fexample.org%2Fa.mp4%3Fb%3D1%26c%3D2&t=999999", together(DAY)),
            ("title/game/tt1", None),
            ("title/movie/tt1/more", None),
            ("anime/other/21", None),
            ("anime/mal/a", None),
            ("tv-sign-in/ABCD", None),
            ("party/abc", None),
            ("discord-join", None),
            ("together?t=90", None),
            ("together?u=file%3A%2F%2F%2Fa.mp4", None),
            ("together?u=https%3A%2F%2Fme%3Aword%40example.org%2Fa.mp4", None),
            ("together?u=https%3A%2F%2Fexample.org%2F&u=https%3A%2F%2Fexample.org%2F", None),
            ("together?u=https%3A%2F%2Fexample.org%2F&x=1", None),
        ] {
            let read = Link::read(&format!("polarity-native://{link}"));
            assert_eq!(read, known, "{link}");
            if let Some(read) = read {
                assert_eq!(Link::read(&read.to_string()), known, "a second app hands over the same");
            }
        }
    }

    #[test]
    fn only_open_addresses_of_add_ons_are_links() {
        let addon = |address: &str| Some(Link::Addon(address.to_owned()));
        for (link, known) in [
            ("stremio://example.org/manifest.json", addon("https://example.org/manifest.json")),
            ("STREMIO://example.org:8080/a=1|b/manifest.json", addon("https://example.org:8080/a=1|b/manifest.json")),
            ("stremio:///detail/series/tt1/tt1:1:2", Some(Link::Title(Kind::Series, "tt1".into()))),
            ("stremio://detail/movie/tt1", Some(Link::Title(Kind::Movie, "tt1".into()))),
            ("stremio://example.org/other.json", None),
            ("stremio://me:word@example.org/manifest.json", None),
            ("stremio://127.0.0.1:7000/manifest.json", None),
            ("stremio://192.168.1.2/manifest.json", None),
            ("stremio://router.local/manifest.json", None),
            ("stremio:///manifest.json", None),
            ("stremio://", None),
        ] {
            let read = Link::read(link);
            assert_eq!(read, known, "{link}");
            if let Some(read) = read {
                assert_eq!(Link::read(&read.to_string()), known);
            }
        }
        assert_eq!(Link::read(&format!("stremio://example.org/{}/manifest.json", "a".repeat(LONGEST_LINK))), None);
    }

    #[test]
    fn a_second_app_hands_over_what_it_was_started_with() {
        let folders = Folders::under(std::env::temp_dir().join(format!("polarity-link-{}", std::process::id())));
        assert!(!hand_over(&folders, &Link::Window), "nobody is there yet");
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let (to, mut from) = mpsc::unbounded_channel();
        let listening = runtime.spawn(listen(folders.clone(), to));
        let film = std::path::absolute("Amélie.mkv").unwrap();
        let links = [Link::File(film), Link::Window, Link::Title(Kind::Movie, "tt1".into())];
        for link in &links {
            while !hand_over(&folders, link) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(runtime.block_on(from.recv()).as_ref(), Some(link));
        }
        drop(from);
        runtime.block_on(listening).unwrap().unwrap();
        // Windows takes a moment to put the pipe away.
        let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while hand_over(&folders, &Link::Window) {
            assert!(std::time::Instant::now() < end, "nobody is there any more");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}
