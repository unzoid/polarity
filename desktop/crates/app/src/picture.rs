//! Draws the window without one, for looking at pages from the command line.

use crate::pad::{self, Press};
use crate::shell::Shell;
use crate::{Options, design, open_backend};
use gpui::{AppContext as _, MouseButton, TestBackgroundExecutorExt as _, point, px, size};
use std::time::{Duration, Instant};

/// Acts are `<what>:<value>` and run one after another. After all of them comes the picture.
///
/// - `wait:<milliseconds>` lets the world go on
/// - `move:<x>,<y>`, `click:<x>,<y>`, `down:<x>,<y>`, `up:<x>,<y>`
/// - `right:<x>,<y>` clicks with the other button
/// - `wheel:<x>,<y>,<notches down>`
/// - `key:<name>`, such as `escape` or `ctrl-f`
/// - `make:<maker>` shows the buttons of a controller of `playstation`, `nintendo` or `xbox`
/// - `pad:<button>` presses a button of a controller, such as `a` or `left`
/// - `type:<words>`, with `_` for spaces
/// - `hold:<file>` drags a file over the window, and `drop:` lets go of it
/// - `shot:<file>`
/// - `film:<folder>,<count>,<key>` presses the key and saves what comes then, 60 pictures a second. In place of a
///   key, `<x>@<y>` clicks there and `-` does nothing. The key of a comma is `comma`
/// - `cost:<name>,<milliseconds>` draws that long at 480 frames a second and prints what a frame took,
///   in builds with the feature `cost`
/// - `full:<name>,<milliseconds>` does the same and draws everything anew for each frame
pub fn draw(options: &Options) -> anyhow::Result<()> {
    let backend = open_backend(crate::folders(options)?)?;
    crate::set_text_direction();
    let mut cx = gpui::TestAppContext::builder()
        .with_text_system(gpui_platform::current_text_system())
        .with_renderer_factory(gpui_platform::current_headless_renderer)
        .build();
    cx.executor().allow_parking();
    cx.update(uiui::init)?;
    cx.update(|cx| design::add_fonts(cx))?;
    cx.update(|cx| design::dress(&backend.core.settings(), &backend.memory(), options.appearance, cx));
    let [width, height] = options.size.unwrap_or(crate::SIZE);
    let extent = size(px(width), px(height));
    let (own, tab, link) = (backend.clone(), options.tab, options.link.clone());
    let window = cx.open_headless_window(extent, |window, cx| {
        cx.new(|cx| {
            let mut shell = Shell::new(own, None, tab, window, cx);
            shell.open_link(link, window, cx);
            shell
        })
    })?;
    let shell = window.root(&mut cx)?.downgrade();
    let mut view = gpui::VisualTestContext::from_window(window.into(), &cx);
    view.simulate_scale_factor_change(options.scale);
    view.update(|window, _| window.activate_window());

    let go_on = |view: &mut gpui::VisualTestContext, time: Duration| {
        let start = Instant::now();
        while start.elapsed() < time {
            view.executor().advance_clock(Duration::from_millis(16));
            view.run_until_parked_with_frame();
            std::thread::sleep(Duration::from_millis(8));
        }
    };
    let plain = gpui::Modifiers::default();
    // The button that is pressed while the mouse moves.
    let mut held = None;
    // Counts clicks as a system does.
    let mut clicks = (gpui::Point::default(), Instant::now(), 0);
    let mut press = |view: &mut gpui::VisualTestContext, position: gpui::Point<gpui::Pixels>| {
        let now = view.executor().now();
        let goes_on = clicks.0 == position && now.saturating_duration_since(clicks.1) < Duration::from_millis(500);
        clicks = (position, now, if goes_on { clicks.2 + 1 } else { 1 });
        view.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position,
            click_count: clicks.2,
            ..Default::default()
        });
    };
    for step in &options.steps {
        let (act, value) = step.split_once(':').unwrap_or((step, ""));
        let numbers: Vec<f32> = value.split(',').filter_map(|number| number.parse().ok()).collect();
        let at = point(px(numbers.first().copied().unwrap_or(0.0)), px(numbers.get(1).copied().unwrap_or(0.0)));
        match act {
            "wait" => go_on(&mut view, Duration::from_millis(value.parse()?)),
            "move" => view.simulate_mouse_move(at, held, plain),
            "down" => {
                view.simulate_mouse_move(at, None, plain);
                press(&mut view, at);
                held = Some(MouseButton::Left);
            }
            "up" => {
                view.simulate_mouse_up(at, MouseButton::Left, plain);
                held = None;
            }
            "click" => {
                view.simulate_mouse_move(at, None, plain);
                go_on(&mut view, Duration::from_millis(40));
                press(&mut view, at);
                go_on(&mut view, Duration::from_millis(60));
                view.simulate_mouse_up(at, MouseButton::Left, plain);
            }
            "right" => {
                view.simulate_mouse_move(at, None, plain);
                view.simulate_mouse_down(at, MouseButton::Right, plain);
                view.simulate_mouse_up(at, MouseButton::Right, plain);
            }
            "wheel" => {
                let lines = -3.0 * numbers.get(2).copied().unwrap_or(1.0);
                view.simulate_event(gpui::ScrollEvent {
                    position: at,
                    delta: gpui::ScrollDelta::Lines(point(0.0, lines)),
                    ..Default::default()
                });
            }
            "key" => {
                view.simulate_keystrokes(value);
                let os = view.read(|cx| cx.platform_info().os);
                view.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse_with_os(value, os)? });
            }
            "pad" => {
                let (button, own) = (value.parse()?, shell.clone());
                for press in [Press::Down(button), Press::Up(button)] {
                    view.update(|window, cx| pad::press(press, &own, window, cx));
                }
            }
            "make" => cx.update(|cx| {
                cx.set_global(match value {
                    "playstation" => pad::Make::PlayStation,
                    "nintendo" => pad::Make::Nintendo,
                    _ => pad::Make::Xbox,
                });
                cx.refresh_windows();
            }),
            "type" => view.simulate_input(&value.replace('_', " ")),
            "hold" => view.simulate_event(gpui::FileDropEvent::Entered {
                position: point(px(300.0), px(300.0)),
                paths: gpui::ExternalPaths([value.into()].into_iter().collect()),
            }),
            "drop" => view.simulate_event(gpui::FileDropEvent::Submit { position: point(px(300.0), px(300.0)) }),
            "shot" => {
                go_on(&mut view, Duration::from_millis(20));
                save(&cx.capture_screenshot(window.into())?, value)?;
            }
            "film" => {
                let [folder, count, key] = value.split(',').collect::<Vec<_>>()[..] else {
                    anyhow::bail!("what is to be filmed?")
                };
                if let Some((x, y)) = key.split_once('@') {
                    let at = point(px(x.parse()?), px(y.parse()?));
                    view.simulate_mouse_move(at, None, plain);
                    press(&mut view, at);
                    view.simulate_mouse_up(at, MouseButton::Left, plain);
                } else if key != "-" {
                    view.simulate_keystrokes(&key.replace("comma", ","));
                }
                for index in 0..count.parse::<u32>()? {
                    view.executor().advance_clock(Duration::from_secs_f64(1.0 / 60.0));
                    view.run_until_parked_with_frame();
                    save(&cx.capture_screenshot(window.into())?, &format!("{folder}/{index:03}.bmp"))?;
                }
            }
            #[cfg(feature = "cost")]
            "cost" | "full" => {
                let (name, time) = value.split_once(',').unwrap_or((value, "300"));
                cost(&mut cx, window.into(), name, time.parse::<usize>()? * 480 / 1000, act == "full")?;
            }
            _ => anyhow::bail!("unknown act {step}"),
        }
        go_on(&mut view, Duration::from_millis(16));
    }
    if let Some(path) = options.picture.as_deref().filter(|path| !path.is_empty()) {
        save(&cx.capture_screenshot(window.into())?, path)?;
    }
    view.update(|window, _| window.remove_window());
    cx.run_until_parked();
    backend.finish();
    Ok(())
}

#[cfg(feature = "cost")]
fn cost(
    cx: &mut gpui::TestAppContext,
    handle: gpui::AnyWindowHandle,
    name: &str,
    frames: usize,
    all: bool,
) -> anyhow::Result<()> {
    let window = cx.platform().window(handle).ok_or_else(|| anyhow::anyhow!("the window is gone"))?;
    window.take_gpu_stats()?;
    let mut cpu = Vec::new();
    for _ in 0..frames {
        cx.executor().advance_clock(Duration::from_secs_f64(1.0 / 480.0));
        if all {
            cx.update_window(handle, |_, window, _| window.refresh())?;
        }
        let start = Instant::now();
        cx.run_until_parked_with_frame();
        cpu.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let stats = window.take_gpu_stats()?;
    let mut gpu: Vec<f64> = stats.frame_times.iter().map(|time| time.as_secs_f64() * 1e3).collect();
    let line = |what: &str, times: &mut Vec<f64>| {
        times.sort_by(f64::total_cmp);
        let at =
            |part: f64| times.get((times.len().saturating_sub(1) as f64 * part) as usize).copied().unwrap_or(f64::NAN);
        println!(
            "{name} {what}: 10 % {:.2}, median {:.2} ms, 90 % {:.2}, longest {:.2}, {} frames",
            at(0.1),
            at(0.5),
            at(0.9),
            at(1.0),
            times.len()
        );
    };
    line("gpu", &mut gpu);
    line("cpu", &mut cpu);
    Ok(())
}

/// Paints a picture where mpv would have the film, for pictures don't have one. The file `POLARITY_FILM` names begins
/// with its width and height, and has red, green, blue and alpha of each pixel after that.
pub fn paint_film(bounds: gpui::Bounds<gpui::Pixels>, seen: f64, window: &mut gpui::Window) {
    use uiui::layer::{Contents, ImageData, Layer};
    thread_local! {
        static FILM: Option<std::rc::Rc<ImageData>> = read_film();
    }
    let Some(data) = FILM.with(Clone::clone) else { return };
    let film = Layer::new();
    let [width, height] = [bounds.size.width, bounds.size.height].map(|side| f64::from(f32::from(side)));
    film.set_frame(uiui::geometry::rect(0.0, 0.0, width, height));
    film.set_contents(Contents::Image { data, tint: None });
    film.set_opacity(seen);
    uiui::paint(&film, bounds.origin, bounds, window);
}

fn read_film() -> Option<std::rc::Rc<uiui::layer::ImageData>> {
    let mut pixels = std::fs::read(std::env::var_os("POLARITY_FILM")?).ok()?;
    let size: Vec<_> =
        pixels.get(..8)?.chunks(4).filter_map(|side| Some(u32::from_le_bytes(side.try_into().ok()?))).collect();
    let [width, height] = size[..] else { return None };
    pixels.drain(..8);
    (pixels.len() == 4 * width as usize * height as usize)
        .then(|| std::rc::Rc::new(uiui::layer::ImageData::new(width, height, pixels)))
}

/// A Windows bitmap file, top row first.
fn save(image: &gpui::BgraImage, path: &str) -> anyhow::Result<()> {
    const HEADERS: u32 = 54;
    let (size, pixels) = (image.size(), image.pixels());
    let bytes = 4 * pixels.len() as u32;
    let mut file = Vec::with_capacity((HEADERS + bytes) as usize);
    file.extend(b"BM");
    for word in [HEADERS + bytes, 0, HEADERS, 40, size.width.0 as u32, (-size.height.0) as u32, 1 | 32 << 16] {
        file.extend(word.to_le_bytes());
    }
    file.extend([0; 24]);
    file.extend(pixels.iter().flatten());
    std::fs::write(path, file)?;
    Ok(())
}
