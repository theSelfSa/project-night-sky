//! Frame pacing for the island loop.

use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, QS_ALLINPUT};

/// Paces animation frames to the screen's refresh rate (at most 120 a
/// second) with a high-resolution timer, still taking window messages while
/// it waits.
pub(crate) struct Pacer {
    timer: windows::Win32::Foundation::HANDLE,
    interval: Duration,
}

impl Pacer {
    pub fn new() -> Self {
        use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, VREFRESH};
        use windows::Win32::System::Threading::{CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS};
        // SAFETY: the screen's DC is released at once; the timer is owned (and closed) by the pacer.
        unsafe {
            let dc = GetDC(None);
            let hz = GetDeviceCaps(Some(dc), VREFRESH);
            ReleaseDC(None, dc);
            let hz = if hz > 1 { hz.min(240) } else { 60 };
            let timer = CreateWaitableTimerExW(None, windows::core::PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
                .unwrap_or_default();
            Self { timer, interval: Duration::from_secs_f64(1.0 / hz as f64) }
        }
    }

    /// The screen's refresh: how long one lasts, and how long is left of this one.
    fn refresh(&self) -> Option<(f64, f64)> {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
        use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
        let mut info = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
        let (mut clock, mut rate) = (0i64, 0i64);
        // SAFETY: fills locals.
        unsafe {
            DwmGetCompositionTimingInfo(HWND::default(), &mut info).ok()?;
            QueryPerformanceCounter(&mut clock).ok()?;
            QueryPerformanceFrequency(&mut rate).ok()?;
        }
        if info.qpcRefreshPeriod == 0 || rate == 0 {
            return None;
        }
        let period = info.qpcRefreshPeriod as f64;
        let into = (clock as f64 - info.qpcVBlank as f64).rem_euclid(period);
        Some((period / rate as f64, (period - into) / rate as f64))
    }

    /// When to start the next frame: just after the screen refreshes, so every
    /// frame stays up for the same time and none lands on the wrong side of one.
    pub fn next(&self, now: Instant, every: f64) -> Instant {
        match self.refresh() {
            Some((period, left)) => {
                let stride = (every / period).round().max(1.0);
                now + Duration::from_secs_f64(left + (stride - 1.0) * period)
            }
            None => now + self.interval,
        }
    }

    /// The time a frame stands for: a whole number of refreshes, so a timer
    /// waking a little late doesn't show up as a stutter in the motion.
    pub fn step(&self, elapsed: Duration) -> f32 {
        let elapsed = elapsed.as_secs_f64();
        match self.refresh() {
            Some((period, _)) => ((elapsed / period).round().max(1.0) * period) as f32,
            None => elapsed as f32,
        }
    }

    /// Returns at `at`, or sooner when a window message arrives.
    pub fn wait_until(&self, at: Instant) {
        use windows::Win32::System::Threading::{INFINITE, SetWaitableTimer};
        let left = at.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        // SAFETY: waits on this thread's queue and the pacer's own timer.
        unsafe {
            // Relative due time, in 100 ns units.
            let due = -((left.as_nanos() / 100) as i64).max(1);
            if !self.timer.is_invalid() && SetWaitableTimer(self.timer, &due, 0, None, None, false).is_ok() {
                MsgWaitForMultipleObjectsEx(Some(&[self.timer]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            } else {
                MsgWaitForMultipleObjectsEx(None, left.as_millis().max(1) as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
}

impl Drop for Pacer {
    fn drop(&mut self) {
        if !self.timer.is_invalid() {
            // SAFETY: the timer created in `new`.
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.timer) };
        }
    }
}
