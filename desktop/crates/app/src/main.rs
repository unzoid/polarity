//! Films, shows and anime in a native window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod about;
mod accounts;
mod addons;
mod avatar;
mod badges;
mod bar;
mod bin;
mod board;
mod brand;
mod bring;
mod browse;
mod caps;
mod card;
mod categories;
mod code;
mod costs;
mod covers;
mod credits;
mod curtain;
mod days;
mod design;
mod detail;
mod dev_database;
mod dial;
mod downloads;
mod empty;
mod episodes;
mod faces;
mod flags;
mod form;
mod found;
mod friends;
mod glow;
mod go;
mod guard;
mod hero;
mod home;
mod keyed;
mod keys;
mod library_page;
mod login;
mod logos;
mod moment;
mod news;
mod opinion;
mod order;
mod pad;
mod page;
mod party;
mod pen;
mod person;
#[cfg(feature = "picture")]
mod picture;
mod placer;
mod player;
mod playlists;
mod power;
mod preheat;
mod qr;
mod quiet;
mod ratings;
mod reading;
mod rows;
mod saved;
mod screen;
mod scroll;
mod search;
mod settings;
mod sharp;
mod shelf;
mod shell;
mod shortcuts;
mod source_filters;
mod source_info;
mod sources;
mod spinner;
mod steer;
mod store;
mod strip;
mod symbols;
mod title_bar;
#[cfg(windows)]
mod tray;
mod trust;
mod tv;
mod update;
mod video;
mod viewer;
mod week;
mod who;

use anyhow::Context as _;
use gpui::{App, AppContext as _, Bounds, DisplayId, TitlebarOptions, WindowBounds, WindowOptions, point, px, size};
use page::Tab;
use polarity_backend::backend::Backend;
use polarity_backend::channel::{OWN, VERSION};
use polarity_backend::folders::Folders;
use polarity_backend::link::{self, Link};
use polarity_backend::log::Log;
use polarity_backend::memory::Place;
use polarity_backend::notices;
use shell::Shell;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use uiui::glass::Appearance;

/// When each frame was drawn, while somebody measures.
#[derive(Default)]
struct Frames(RefCell<Vec<SystemTime>>);

impl gpui::Global for Frames {}

/// What the dialog of Windows is asked for.
fn files_to_open() -> gpui::PathPromptOptions {
    gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: None }
}

/// How large the window is before somebody changes it.
const SIZE: [f32; 2] = [1280.0, 820.0];
const LEAST: [f32; 2] = [960.0, 600.0];

#[derive(Clone, Debug)]
struct Options {
    /// Where everything is kept, instead of the folders of the user.
    data: Option<PathBuf>,
    size: Option<[f32; 2]>,
    /// Which screen it opens on, counted from 1.
    screen: Option<usize>,
    /// The page it begins with, if not the one of the settings.
    tab: Option<Tab>,
    appearance: Option<Appearance>,
    /// Closes the window after this long and prints when it drew each frame. It never takes the focus.
    seconds: Option<u64>,
    /// Where a picture goes, for builds with the feature `picture`.
    picture: Option<String>,
    scale: f32,
    steps: Vec<String>,
    /// What to open at once.
    link: Link,
    /// Takes back what the system was told of this app, and does nothing else.
    forget: bool,
    /// How many arguments nobody here knows.
    unknown: usize,
}

fn pair(text: &str) -> anyhow::Result<[f32; 2]> {
    let (x, y) = text.split_once(',').with_context(|| format!("{text} has to be two numbers"))?;
    Ok([x.parse()?, y.parse()?])
}

fn options() -> anyhow::Result<Options> {
    let mut options = Options {
        data: None,
        size: None,
        screen: None,
        tab: None,
        appearance: None,
        seconds: None,
        picture: None,
        scale: 1.0,
        steps: Vec::new(),
        link: Link::Window,
        forget: false,
        unknown: 0,
    };
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().with_context(|| format!("{argument} needs a value"));
        match argument.as_str() {
            "--data" => options.data = Some(value()?.into()),
            "--size" => options.size = Some(pair(&value()?)?),
            "--screen" => options.screen = Some(value()?.parse()?),
            "--tab" => {
                let name = value()?;
                let named = Tab::ALL.into_iter().find(|tab| tab.title().eq_ignore_ascii_case(&name));
                options.tab = Some(named.with_context(|| format!("there is no {name}"))?);
            }
            "--light" => options.appearance = Some(Appearance::Light),
            "--dark" => options.appearance = Some(Appearance::Dark),
            "--seconds" => options.seconds = Some(value()?.parse()?),
            "--picture" => options.picture = Some(value()?),
            "--scale" => options.scale = value()?.parse()?,
            "--do" => options.steps = value()?.split_whitespace().map(str::to_owned).collect(),
            "--forget" => options.forget = true,
            // Whatever started this app may mean more than it knows. That is no reason to stay shut.
            _ => match Link::read(&argument) {
                Some(link) => options.link = link,
                None => options.unknown += 1,
            },
        }
    }
    anyhow::ensure!(options.picture.is_none() || options.data.is_some(), "pictures are only made with `--data`");
    Ok(options)
}

/// Shows what the app has to say, and opens what is clicked.
#[cfg(not(windows))]
fn show_notices(asked: tokio::sync::mpsc::UnboundedSender<Link>, cx: &mut App) {
    cx.on_system_notification_response(move |answer, _| {
        if let Some(link) = Link::read(&answer.tag) {
            asked.send(link).ok();
        }
    });
    let Some(mut notices) = notices::heard() else { return };
    cx.spawn(async move |cx| {
        while let Some(notice) = notices.recv().await {
            let shown = gpui::SystemNotification {
                tag: notice.link.to_string().into(),
                title: notice.title.into(),
                body: notice.words.into(),
                actions: Vec::new(),
            };
            cx.update(|cx| cx.show_system_notification(shown));
        }
    })
    .detach();
}

fn folders(options: &Options) -> anyhow::Result<Folders> {
    options.data.clone().map_or_else(Folders::of_user, |data| Ok(Folders::under(data)))
}

fn open_backend(folders: Folders) -> anyhow::Result<Arc<Backend>> {
    let secrets = polarity_backend::secrets::store(&folders);
    let backend = Backend::open(folders, secrets)?;
    backend.remember(|memory| keys::settle(&mut memory.keys));
    backend.with_memory(|memory| polarity_backend::words::choose(&memory.language));
    Ok(backend)
}

fn set_text_direction() {
    gpui::set_right_to_left(polarity_backend::words::is_right_to_left());
    uiui::set_fallbacks(polarity_backend::words::fonts());
}

/// Where the window opens: where it was, as long as that screen is still there, or in the middle of one.
fn place(options: &Options, before: Option<Place>, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let screens = cx.displays();
    let before = before.filter(|_| options.size.is_none() && options.screen.is_none());
    if let Some(before) = before
        && let Some(screen) =
            screens.iter().find(|screen| screen.uuid().is_ok_and(|id| id.to_string() == before.screen))
    {
        let bounds = Bounds::new(point(px(before.x), px(before.y)), size(px(before.width), px(before.height)));
        // Enough of the bar has to be there to take hold of it.
        let bar =
            Bounds::new(bounds.origin, size(bounds.size.width, px(design::BAR))).intersect(&screen.visible_bounds());
        if bar.size.width > px(160.0) && bar.size.height > px(design::BAR / 2.0) {
            let bounds =
                if before.is_maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) };
            return (bounds, Some(screen.id()));
        }
    }
    let chosen = options.screen.and_then(|screen| screens.get(screen.checked_sub(1)?)).cloned();
    let screen = chosen.or_else(|| cx.primary_display());
    let [width, height] = options.size.unwrap_or(SIZE);
    let extent = size(px(width), px(height));
    let Some(screen) = screen else { return (WindowBounds::Windowed(Bounds::centered(None, extent, cx)), None) };
    let room = screen.visible_bounds();
    let extent = extent.min(&(room.size - size(px(24.0), px(24.0)))).max(&size(px(LEAST[0]), px(LEAST[1])));
    (WindowBounds::Windowed(Bounds::centered_at(room.center(), extent)), Some(screen.id()))
}

/// Writes down what goes wrong, also when that ends the app.
fn listen(folders: &Folders) {
    let filter = tracing_subscriber::EnvFilter::try_from_env("POLARITY_LOG");
    let filter = filter.unwrap_or_else(|_| "warn,polarity=info,polarity_backend=info".into());
    let subscriber = tracing_subscriber::fmt().with_env_filter(filter);
    match Log::open(&folders.logs) {
        Ok(log) => subscriber.with_ansi(false).with_writer(move || log.line()).init(),
        Err(error) => {
            subscriber.with_writer(std::io::stderr).init();
            tracing::warn!("there is no log: {error:#}");
        }
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        tracing::error!("{panic}\n{}", std::backtrace::Backtrace::force_capture());
        before(panic);
    }));
    tracing::info!("{} {VERSION}", OWN.name);
}

/// Has the player trust what macOS trusts. Its OpenSSL comes from Homebrew and looks for certificates in Homebrew's
/// folder, which most Macs don't have. An option of mpv would not do, as FFmpeg forgets it for the parts of a stream.
/// Has to run before there is another thread.
#[cfg(target_os = "macos")]
fn trust_as_the_system() {
    const SYSTEM: &str = "/etc/ssl/cert.pem";
    let is_chosen = ["SSL_CERT_FILE", "SSL_CERT_DIR"].into_iter().any(|name| std::env::var_os(name).is_some());
    if !is_chosen && std::path::Path::new(SYSTEM).is_file() {
        // SAFETY: Nothing else runs yet that could read the environment.
        unsafe { std::env::set_var("SSL_CERT_FILE", SYSTEM) };
    }
}

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    trust_as_the_system();
    #[cfg(target_os = "macos")]
    uiui::set_idle_reclaim_hook(polarity_backend::release_unused_memory);
    let options = options()?;
    if options.forget {
        return polarity_backend::schemes::forget().and(notices::forget());
    }
    let folders = folders(&options)?;
    if options.picture.is_none() && options.seconds.is_none() && link::hand_over(&folders, &options.link) {
        return Ok(());
    }
    listen(&folders);
    if options.unknown > 0 {
        tracing::warn!("{} arguments mean nothing here", options.unknown);
    }
    if options.picture.is_some() {
        #[cfg(feature = "picture")]
        return picture::draw(&options);
        #[cfg(not(feature = "picture"))]
        anyhow::bail!("build with `--features picture` for pictures");
    }
    // Read the library while the platform starts its event loop. Set up text on the UI thread.
    #[cfg(target_os = "macos")]
    uiui::prepare_first_window();
    let normal_start = options.link == Link::Window && options.tab.is_none();
    let opening = std::thread::Builder::new().name("open library".into()).spawn(move || {
        let backend = open_backend(folders)?;
        let pictures = normal_start.then(|| polarity_backend::pictures::Opening::prepare(&backend));
        anyhow::Ok((backend, pictures))
    })?;
    let seconds = options.seconds;
    let last = Rc::new(RefCell::new(None));
    let opened_backend = last.clone();
    let app = gpui_platform::application();
    // macOS hands over files and links this way.
    let (asked, links) = tokio::sync::mpsc::unbounded_channel();
    let ask = asked.clone();
    app.on_open_urls(move |urls| {
        urls.iter().filter_map(|url| Link::read(url)).for_each(|link| ask.send(link).unwrap_or_default())
    });
    app.run(move |cx: &mut App| {
        let result = opening.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        let (backend, pictures) = match result {
            Ok(opened) => opened,
            Err(error) => {
                tracing::error!("could not open the library: {error:#}");
                opened_backend.replace(Some(Err(error)));
                return cx.quit();
            }
        };
        opened_backend.replace(Some(Ok(backend.clone())));
        set_text_direction();
        // Windows puts a window with the shortcuts that have the same name.
        cx.set_app_identity(OWN.id, OWN.name);
        // What an AppImage runs from is gone once it ends.
        if let Some(image) = std::env::var_os("APPIMAGE").filter(|_| cfg!(target_os = "linux")) {
            cx.set_restart_path(image.into());
        }
        #[cfg(not(windows))]
        show_notices(asked, cx);
        #[cfg(windows)]
        drop(asked);
        uiui::init(cx).and_then(|()| design::add_fonts(cx)).expect("register the bundled fonts");
        design::dress(&backend.core.settings(), &backend.memory(), options.appearance, cx);
        let (bounds, screen) = place(&options, backend.memory().window, cx);
        let mut window = WindowOptions {
            window_bounds: Some(bounds),
            display_id: screen,
            window_min_size: Some(size(px(LEAST[0]), px(LEAST[1]))),
            // The lights of macOS lie in the middle of the bar.
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                traffic_light_position: Some(point(px(22.0), px(design::BAR / 2.0 - 7.0))),
                ..Default::default()
            }),
            window_decorations: cfg!(target_os = "linux").then_some(gpui::WindowDecorations::Client),
            app_id: Some(OWN.id.into()),
            ..Default::default()
        };
        if seconds.is_some() {
            window.focus = false;
            window.inactive_frame_interval = None;
            cx.set_global(Frames::default());
        }
        let opened = cx.open_window(window, move |window, cx| {
            window.set_window_title(OWN.name);
            cx.new(|cx| {
                let mut shell = Shell::new(backend, pictures, options.tab, window, cx);
                shell.open_link(options.link, window, cx);
                if seconds.is_none() {
                    shell.hear_links(links, window, cx);
                    let handle = window.window_handle();
                    cx.spawn(async move |shell, cx| {
                        cx.background_executor().timer(Duration::from_millis(400)).await;
                        cx.update(|cx| {
                            if shell.upgrade().is_some() {
                                pad::listen(shell, handle, cx);
                            }
                        });
                    })
                    .detach();
                }
                shell
            })
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                tracing::error!("no window: {error:#}");
                return cx.update(|cx| cx.quit());
            }
            let Some(seconds) = seconds else { return };
            cx.background_executor().timer(Duration::from_secs(seconds)).await;
            cx.update(|cx| {
                let frames = cx.global::<Frames>().0.take();
                let micros = |frame: &SystemTime| frame.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_micros());
                println!("{:?}", frames.iter().map(micros).collect::<Vec<_>>());
                cx.quit();
            });
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        if seconds.is_none() {
            cx.activate(true);
        }
    });
    if let Some(backend) = last.take() {
        backend?.finish();
    }
    Ok(())
}
