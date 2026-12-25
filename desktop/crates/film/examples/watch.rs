//! `watch <mpv> <film> <folder> [options of mpv]`: what the glass would see, measured and as pictures.

use polarity_film::{Film, VARIABLE};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;

fn main() -> anyhow::Result<()> {
    let mut given = std::env::args().skip(1);
    let (mpv, movie, folder) = (given.next().unwrap(), given.next().unwrap(), given.next().unwrap());
    let library = std::env::current_exe()?.parent().unwrap().parent().unwrap().join(polarity_film::LIBRARY);
    let (mut device, mut context) = (None, None);
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?
    };
    let (device, context) = (device.unwrap(), context.unwrap());
    let film = Film::new()?;
    let (told, heard) = std::sync::mpsc::channel();
    film.listen(move || {
        let _ = told.send(Instant::now());
    });
    let mut child = std::process::Command::new(mpv)
        .env(VARIABLE, film.name())
        .args([
            "--config=no",
            "--ao=null",
            "--vo=gpu-next",
            "--gpu-api=d3d11",
            "--osd-level=3",
            "--osd-msg3=${estimated-frame-number}",
        ])
        .arg(format!("--script={}", library.display()))
        .args(given)
        .arg(movie)
        .spawn()?;
    std::thread::sleep(Duration::from_millis(2500));
    let begun = Instant::now();
    anyhow::ensure!(film.frame(&device).is_none());
    let mut times = Vec::new();
    let mut saved = 0;
    while begun.elapsed() < Duration::from_secs(4) {
        let Ok(at) = heard.recv_timeout(Duration::from_millis(500)) else {
            println!("nothing new");
            break;
        };
        times.push(at);
        film.is_seen();
        let Some(frame) = film.frame(&device) else { continue };
        if times.len() % 30 == 5 && saved < 3 {
            saved += 1;
            let mut copy = None;
            let read = film.read(&mut |texture| unsafe {
                let mut is = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut is);
                let own = D3D11_TEXTURE2D_DESC {
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    MiscFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..is
                };
                device.CreateTexture2D(&own, None, Some(&mut copy)).unwrap();
                context.CopyResource(copy.as_ref().unwrap(), texture);
            });
            let Some(copy) = copy.filter(|_| read) else {
                println!("busy");
                continue;
            };
            unsafe {
                let mut is = D3D11_TEXTURE2D_DESC::default();
                copy.GetDesc(&mut is);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
                let mut all = Vec::new();
                for row in 0..is.Height as usize {
                    let from = mapped.pData.cast::<u8>().add(row * mapped.RowPitch as usize);
                    all.extend_from_slice(std::slice::from_raw_parts(from, mapped.RowPitch.min(is.Width * 8) as usize));
                }
                context.Unmap(&copy, 0);
                println!(
                    "{}x{} {:?} {:?} row {}",
                    is.Width,
                    is.Height,
                    is.Format,
                    frame.light,
                    all.len() / is.Height as usize
                );
                std::fs::write(format!("{folder}/film-{saved}-{}x{}.raw", is.Width, is.Height), all)?;
            }
        }
    }
    let gaps: Vec<f64> = times.windows(2).map(|two| (two[1] - two[0]).as_secs_f64() * 1e3).collect();
    println!(
        "{} frames, first after {:.1} ms, gaps {:.1?}",
        times.len(),
        times.first().map_or(0.0, |at| (*at - begun).as_secs_f64() * 1e3),
        &gaps[..gaps.len().min(24)]
    );
    for _ in 0..4 {
        film.is_seen();
    }
    while heard.try_recv().is_ok() {}
    std::thread::sleep(Duration::from_millis(600));
    println!("frames nobody wanted: {}", heard.try_iter().count());
    child.kill()?;
    child.wait()?;
    Ok(())
}
