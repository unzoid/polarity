use std::{
    cell::{Cell, RefCell},
    sync::LazyLock,
    time::{Duration, Instant},
};

use crate::display::refresh_interval;
use anyhow::{Context, Result};
use gpui::FrameRequestSource;
use gpui_util::ResultExt;
use smallvec::SmallVec;
use windows::Win32::{
    Foundation::HWND,
    Graphics::{
        Dwm::{DWM_TIMING_INFO, DwmFlush, DwmGetCompositionTimingInfo},
        Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput},
        Gdi::HMONITOR,
    },
    System::Performance::QueryPerformanceFrequency,
};

static QPC_TICKS_PER_SECOND: LazyLock<u64> = LazyLock::new(|| {
    let mut frequency = 0;
    // SAFETY: The output pointer is valid for the duration of the call.
    if unsafe { QueryPerformanceFrequency(&mut frequency) }.is_err() {
        return 0;
    }
    frequency.try_into().unwrap_or_default()
});

const VSYNC_INTERVAL_THRESHOLD: Duration = Duration::from_millis(1);
const DEFAULT_VSYNC_INTERVAL: Duration = Duration::from_micros(16_666); // ~60Hz

/// What ended a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tick {
    /// The display started a refresh.
    Display,
    /// The compositor finished a frame.
    Compositor,
    Failed,
}

pub(crate) struct VSyncProvider {
    interval: Duration,
    last_tick: Cell<Option<Instant>>,
    f: Box<dyn Fn() -> Tick>,
}

impl VSyncProvider {
    /// `displays` lists the displays that show a window, each once.
    ///
    /// `DwmFlush` misses refreshes of fast displays: at 480 Hz it returned for
    /// every second one. The display's own signal comes with each of them, so
    /// `DwmFlush` is only the way out when there is no such signal.
    pub(crate) fn new(displays: impl Fn() -> SmallVec<[HMONITOR; 4]> + 'static) -> Self {
        let interval = get_dwm_interval()
            .context("Failed to get DWM interval")
            .log_err()
            .unwrap_or(DEFAULT_VSYNC_INTERVAL);
        let clock = RefCell::new(DisplayClock::default());
        let f = Box::new(move || {
            if clock.borrow_mut().wait(displays()) {
                Tick::Display
            } else if unsafe { DwmFlush().is_ok() } {
                Tick::Compositor
            } else {
                Tick::Failed
            }
        });
        Self {
            interval,
            last_tick: Cell::new(None),
            f,
        }
    }

    pub(crate) fn wait_for_vsync(&self) -> FrameRequestSource {
        let vsync_start = Instant::now();
        let tick = (self.f)();
        let now = Instant::now();
        // A frame request can take part of a short refresh, so a wait for the
        // display may be brief. Its ticks still can't be closer than refreshes.
        let since = match tick {
            Tick::Display => self.last_tick.get(),
            Tick::Compositor | Tick::Failed => Some(vsync_start),
        };
        self.last_tick.set(Some(now));
        let elapsed = since.map_or(Duration::MAX, |since| now - since);
        // DwmFlush and DCompositionWaitForCompositorClock returns very early
        // instead of waiting until vblank when the monitor goes to sleep or is
        // unplugged (nothing to present due to desktop occlusion). We use 1ms as
        // a threshold for the duration of the wait functions and fallback to
        // Sleep() if it returns before that. This could happen during normal
        // operation for the first call after the vsync thread becomes non-idle,
        // but it shouldn't happen often.
        if tick == Tick::Failed || elapsed < VSYNC_INTERVAL_THRESHOLD {
            log::trace!("VSyncProvider::wait_for_vsync() took less time than expected");
            std::thread::sleep(self.interval);
            FrameRequestSource::LocalSchedule
        } else {
            FrameRequestSource::NativeCallback
        }
    }
}

/// Waits for the refreshes of the fastest display that shows a window.
#[derive(Default)]
struct DisplayClock {
    displays: SmallVec<[HMONITOR; 4]>,
    factory: Option<IDXGIFactory1>,
    output: Option<IDXGIOutput>,
}

impl DisplayClock {
    /// Returns whether a refresh ended the wait.
    fn wait(&mut self, displays: SmallVec<[HMONITOR; 4]>) -> bool {
        if self.displays != displays {
            let target = match displays.as_slice() {
                [] => None,
                [single] => Some(*single),
                multiple => multiple
                    .iter()
                    .copied()
                    .min_by_key(|display| refresh_interval(*display).unwrap_or(Duration::MAX)),
            };
            self.output = target.and_then(|display| output_of(&mut self.factory, display));
            self.displays = displays;
        }
        let Some(output) = &self.output else {
            return false;
        };
        // SAFETY: The output is live, and the call only blocks this thread.
        let waited = unsafe { output.WaitForVBlank() }.is_ok();
        if !waited {
            // The display changed. Look for it again before the next wait.
            *self = Self::default();
        }
        waited
    }
}

fn output_of(cached_factory: &mut Option<IDXGIFactory1>, display: HMONITOR) -> Option<IDXGIOutput> {
    if cached_factory
        .as_ref()
        .is_some_and(|factory| !unsafe { factory.IsCurrent() }.as_bool())
    {
        *cached_factory = None;
    }
    let factory = match cached_factory {
        Some(factory) => factory,
        None => {
            // SAFETY: The factory and what it lists own their references.
            let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.log_err()?;
            cached_factory.insert(factory)
        }
    };
    (0..)
        .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
        .flat_map(|adapter| {
            (0..).map_while(move |index| unsafe { adapter.EnumOutputs(index) }.ok())
        })
        .find(|output| unsafe { output.GetDesc() }.is_ok_and(|desc| desc.Monitor == display))
}

fn get_dwm_interval() -> Result<Duration> {
    let mut timing_info = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut timing_info) }?;
    Ok(compositor_interval(&timing_info, *QPC_TICKS_PER_SECOND))
}

fn compositor_interval(timing: &DWM_TIMING_INFO, frequency: u64) -> Duration {
    // DWM has reported a qpcRefreshPeriod of 60 ticks. In that case use the
    // refresh rate in frames per second, inverted to seconds per frame.
    retrieve_duration(timing.qpcRefreshPeriod, frequency)
        .or_else(|| {
            retrieve_duration(
                timing.rateRefresh.uiDenominator.into(),
                timing.rateRefresh.uiNumerator.into(),
            )
        })
        .unwrap_or(DEFAULT_VSYNC_INTERVAL)
}

fn retrieve_duration(counts: u64, ticks_per_second: u64) -> Option<Duration> {
    if counts > ticks_per_second {
        return None;
    }

    // Scale before dividing. The frequency may be below one MHz or fractional
    // in MHz. Reject implausible intervals before narrowing or sleeping.
    let micros = (u128::from(counts) * 1_000_000).checked_div(ticks_per_second.into())?;
    (micros >= VSYNC_INTERVAL_THRESHOLD.as_micros()).then(|| Duration::from_micros(micros as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timing(period: u64, numerator: u32, denominator: u32) -> DWM_TIMING_INFO {
        let mut timing = DWM_TIMING_INFO {
            qpcRefreshPeriod: period,
            ..Default::default()
        };
        timing.rateRefresh.uiNumerator = numerator;
        timing.rateRefresh.uiDenominator = denominator;
        timing
    }

    #[test]
    fn qpc_frequency_need_not_be_a_whole_number_of_mhz() {
        assert_eq!(
            compositor_interval(&timing(240_000, 120, 1), 14_400_000),
            Duration::from_micros(16_666)
        );
    }

    #[test]
    fn implausible_qpc_period_uses_the_fractional_refresh_rate() {
        for period in [60, 10_000_001] {
            assert_eq!(
                compositor_interval(&timing(period, 60_000, 1001), 10_000_000),
                Duration::from_micros(16_683)
            );
        }
    }

    #[test]
    fn one_second_is_valid_but_missing_timing_uses_the_default() {
        assert_eq!(
            compositor_interval(&timing(10_000_000, 0, 0), 10_000_000),
            Duration::from_secs(1)
        );
        assert_eq!(
            compositor_interval(&timing(0, 0, 0), 0),
            DEFAULT_VSYNC_INTERVAL
        );
    }

    #[test]
    fn successful_compositor_wait_reports_native_callback() {
        let provider = VSyncProvider {
            interval: Duration::ZERO,
            last_tick: Cell::new(None),
            f: Box::new(|| {
                std::thread::sleep(VSYNC_INTERVAL_THRESHOLD * 2);
                Tick::Compositor
            }),
        };

        assert_eq!(
            provider.wait_for_vsync(),
            FrameRequestSource::NativeCallback
        );
    }

    #[test]
    fn failed_compositor_wait_reports_local_schedule_even_after_threshold() {
        let provider = VSyncProvider {
            interval: Duration::ZERO,
            last_tick: Cell::new(None),
            f: Box::new(|| {
                std::thread::sleep(VSYNC_INTERVAL_THRESHOLD * 2);
                Tick::Failed
            }),
        };

        assert_eq!(provider.wait_for_vsync(), FrameRequestSource::LocalSchedule);
    }

    #[test]
    fn a_display_tick_is_judged_by_the_tick_before_it() {
        // The first two waits return at once, as after a slow frame request.
        let provider = VSyncProvider {
            interval: Duration::ZERO,
            last_tick: Cell::new(None),
            f: Box::new(|| Tick::Display),
        };
        assert_eq!(
            provider.wait_for_vsync(),
            FrameRequestSource::NativeCallback
        );
        std::thread::sleep(VSYNC_INTERVAL_THRESHOLD * 2);
        assert_eq!(
            provider.wait_for_vsync(),
            FrameRequestSource::NativeCallback
        );
        // A display that is off doesn't wait at all.
        assert_eq!(provider.wait_for_vsync(), FrameRequestSource::LocalSchedule);
    }

    #[test]
    fn no_display_leaves_the_wait_to_the_compositor() {
        assert!(!DisplayClock::default().wait(SmallVec::new()));
        assert!(!DisplayClock::default().wait(smallvec::smallvec![HMONITOR::default()]));
    }
}
