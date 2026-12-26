//! What playing a film costs, for those who want to see it in numbers.

use crate::player::IpcData;
use serde_json::Value;

/// What of it mpv is asked for beside everything else.
pub const WATCHED: &[&str] =
    &["hwdec-current", "video-format", "decoder-frame-drop-count", "cache-speed", "demuxer-cache-idle"];

/// So many times is it looked at how fast a film comes. mpv tells about once a second.
const MOST_SPEEDS: usize = 30;
/// Fewer say nothing.
const LEAST_SPEEDS: usize = 3;

/// What mpv says about the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers {
    /// How wide and high it is.
    pub size: Option<[u32; 2]>,
    pub is_hdr: bool,
    /// How it is stored, such as `hevc`.
    pub format: Option<String>,
    /// What the graphics chip decodes it with. `None` if the processor does.
    pub decoder: Option<String>,
    /// How many pictures were left out: by the decoder, and because their time was over.
    dropped: [u64; 2],
    /// How many bytes came in a second, each time mpv fetched as much as it could.
    speeds: Vec<u64>,
    /// Enough of the film is there. From then on it comes no faster than it plays.
    is_full: bool,
}

impl Numbers {
    pub fn dropped(&self) -> u64 {
        self.dropped.iter().sum()
    }

    /// How many megabits come in a second when nothing holds them up, if that was seen often enough.
    pub fn mbps(&self) -> Option<f64> {
        let mut speeds = self.speeds.clone();
        speeds.sort_unstable();
        (speeds.len() >= LEAST_SPEEDS).then(|| speeds[speeds.len() * 3 / 4] as f64 * 8.0 / 1e6)
    }

    /// Another film begins.
    pub(crate) fn begin(&mut self) {
        (self.speeds, self.is_full) = (Vec::new(), false);
    }

    /// Hears of a property.
    pub(crate) fn hear(&mut self, name: &str, data: &IpcData) {
        let text = || data.as_text().filter(|text| !text.is_empty()).map(str::to_owned);
        let count = || data.as_u64().unwrap_or(0);
        match name {
            "video-params" => {
                let of = |name| data.as_value().get(name);
                let side = |name| of(name).and_then(Value::as_u64).and_then(|side| u32::try_from(side).ok());
                self.size = side("w").zip(side("h")).map(|(wide, high)| [wide, high]);
                self.is_hdr = matches!(of("gamma").and_then(Value::as_str), Some("pq" | "hlg"));
            }
            "video-format" => self.format = text(),
            "hwdec-current" => self.decoder = text().filter(|decoder| decoder != "no"),
            "decoder-frame-drop-count" => self.dropped[0] = count(),
            "frame-drop-count" => self.dropped[1] = count(),
            "demuxer-cache-idle" => self.is_full |= !self.speeds.is_empty() && data.as_bool() == Some(true),
            "cache-speed" if !self.is_full && self.speeds.len() < MOST_SPEEDS && count() > 0 => {
                self.speeds.push(count())
            }
            _ => {}
        }
    }
}

/// How many bytes of memory a program has for itself, this one if there is no `id`. `None` if the system
/// doesn't tell.
#[cfg(windows)]
pub fn memory_of(id: Option<u32>) -> Option<u64> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
    use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut told = PROCESS_MEMORY_COUNTERS_EX2::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    // SAFETY: The handle is closed after its only use, and Windows writes no more than the size given with it.
    unsafe {
        let program =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id.unwrap_or_else(|| GetCurrentProcessId()));
        let program = program.ok()?;
        let answer = GetProcessMemoryInfo(program, (&raw mut told).cast(), size);
        CloseHandle(program).ok();
        answer.ok()?;
    }
    // The same as in the Task Manager.
    Some(told.PrivateWorkingSetSize as u64)
}

#[cfg(target_os = "macos")]
pub fn memory_of(id: Option<u32>) -> Option<u64> {
    let id = i32::try_from(id.unwrap_or_else(std::process::id)).ok()?;
    let mut told = std::mem::MaybeUninit::<libc::rusage_info_v0>::zeroed();
    // SAFETY: The system fills in exactly what this version of the answer has, and numbers may be zero.
    let told = unsafe {
        let answer = libc::proc_pid_rusage(id, libc::RUSAGE_INFO_V0, told.as_mut_ptr().cast());
        (answer == 0).then(|| told.assume_init())?
    };
    // The same as in the Activity Monitor.
    Some(told.ri_phys_footprint)
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn memory_of(id: Option<u32>) -> Option<u64> {
    let id = id.unwrap_or_else(std::process::id);
    let told = std::fs::read_to_string(format!("/proc/{id}/statm")).ok()?;
    let mut pages = told.split(' ').skip(1).map_while(|count| count.parse::<u64>().ok());
    let (there, shared) = (pages.next()?, pages.next()?);
    // SAFETY: It only asks for a number.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Some(there.saturating_sub(shared) * u64::try_from(page).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mpv_tells_about_the_picture() {
        let mut numbers = Numbers::default();
        let text = |text: &str| IpcData::Text(text.to_owned());
        numbers.hear("video-params", &IpcData::Json(json!({ "w": 3840, "h": 1600, "gamma": "pq" })));
        numbers.hear("video-format", &text("hevc"));
        numbers.hear("hwdec-current", &text("d3d11va"));
        numbers.hear("decoder-frame-drop-count", &IpcData::Int(2));
        numbers.hear("frame-drop-count", &IpcData::Int(3));
        assert_eq!((numbers.size, numbers.is_hdr, numbers.dropped()), (Some([3840, 1600]), true, 5));
        assert_eq!((numbers.format.as_deref(), numbers.decoder.as_deref()), (Some("hevc"), Some("d3d11va")));
        numbers.hear("hwdec-current", &text("no"));
        numbers.hear("video-params", &IpcData::Null);
        assert_eq!((numbers.size, numbers.is_hdr, numbers.decoder), (None, false, None));
    }

    #[test]
    fn a_film_tells_how_fast_it_comes() {
        let mut numbers = Numbers::default();
        let mut hear = |speeds: &[i64]| {
            speeds.iter().for_each(|speed| numbers.hear("cache-speed", &IpcData::Int(*speed)));
            numbers.mbps()
        };
        assert_eq!(hear(&[0, 5_000_000, 12_500_000]), None, "that is too little to say");
        assert_eq!(hear(&[12_500_000, 10_000_000]), Some(100.0));
        numbers.hear("demuxer-cache-idle", &IpcData::Bool(true));
        numbers.hear("cache-speed", &IpcData::Int(1_000));
        numbers.hear("demuxer-cache-idle", &IpcData::Bool(false));
        numbers.hear("cache-speed", &IpcData::Int(1_000));
        assert_eq!(numbers.mbps(), Some(100.0), "it is only filled up once enough is there");
        numbers.begin();
        assert_eq!(numbers.mbps(), None);
    }

    #[test]
    fn a_program_has_memory() {
        let own = memory_of(None).unwrap();
        assert!((100_000..100_000_000_000).contains(&own), "{own}");
        assert!(memory_of(Some(std::process::id())).is_some());
        assert_eq!(memory_of(Some(u32::MAX - 4)), None);
    }
}
