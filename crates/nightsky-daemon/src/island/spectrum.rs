//! The audio spectrum of what plays, for the island while it shows music
//! and the desk's media widget: the output's loopback, or one app's (it
//! only listens), 2048 samples at a time through
//! a Fourier transform, into bands spaced as hearing is. The thread lives
//! only while the island shows music; dropped, it stops and lets the output go.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nightsky_win::loopback::Loopback;

/// How many bands are drawn.
pub const BANDS: usize = 20;
/// Samples per transform: about 43 ms at 48 kHz, so the low bands, a
/// few dozen Hz apart, still fall on bins of their own.
const N: usize = 2048;
/// A new reading this often: as often as it's drawn.
pub const EVERY: Duration = Duration::from_millis(33);
/// The lowest and highest pitch shown, in Hz.
const LOW_HZ: f32 = 50.0;
const HIGH_HZ: f32 = 16_000.0;
/// Quieter than this is nothing, louder than that is full (dB of a band's
/// magnitude against a full-scale sine's).
const FLOOR_DB: f32 = -66.0;
const CEILING_DB: f32 = -12.0;
/// How a band follows: up at once, nearly; down slowly, as a meter falls.
const RISE: f32 = 0.65;
const FALL: f32 = 0.18;
/// How often in silence: within what the output keeps for it.
pub const QUIET: Duration = Duration::from_millis(150);
/// A band this low has fallen all the way.
const GONE: f32 = 0.004;
/// With no output, how soon to look for one again.
const RETRY: Duration = Duration::from_millis(1000);

/// In-place transform of `re` + i·`im` (a power of two long).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        let (wr, wi) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len <<= 1;
    }
}

/// Each bin's magnitude, 0 to N/2, of `samples` (N of them) through a Hann window.
pub fn magnitudes(samples: &[f32]) -> Vec<f32> {
    let n = samples.len();
    let mut re: Vec<f32> = samples.iter().enumerate().map(|(i, s)| s * 0.5 * (1.0 - (std::f32::consts::TAU * i as f32 / (n - 1) as f32).cos())).collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    // A full-scale sine through the window peaks at n/4.
    let scale = 4.0 / n as f32;
    (0..=n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() * scale).collect()
}

/// The bands, 0 to 1, from the magnitudes of a transform at `rate` Hz.
pub fn bands(mags: &[f32], rate: u32) -> [f32; BANDS] {
    let n = (mags.len() - 1) * 2;
    let hz_per_bin = rate as f32 / n as f32;
    let mut out = [0.0; BANDS];
    for (b, level) in out.iter_mut().enumerate() {
        let edge = |i: usize| LOW_HZ * (HIGH_HZ / LOW_HZ).powf(i as f32 / BANDS as f32);
        let (from, to) = ((edge(b) / hz_per_bin).floor() as usize, (edge(b + 1) / hz_per_bin).ceil() as usize);
        let (from, to) = (from.clamp(1, mags.len() - 1), to.clamp(1, mags.len() - 1));
        let peak = mags[from..=to.max(from)].iter().copied().fold(0.0f32, f32::max);
        let db = 20.0 * peak.max(1e-9).log10();
        *level = ((db - FLOOR_DB) / (CEILING_DB - FLOOR_DB)).clamp(0.0, 1.0);
    }
    out
}

/// Bands follow what's heard: up quickly, down slowly.
fn follow(shown: &mut [f32; BANDS], heard: &[f32; BANDS]) {
    for (s, h) in shown.iter_mut().zip(heard) {
        let k = if h > s { RISE } else { FALL };
        *s += (h - *s) * k;
        if *h == 0.0 && *s < GONE {
            *s = 0.0;
        }
    }
}

/// The spectrum while it runs. Dropping it stops its thread.
pub struct Spectrum {
    stop: Arc<AtomicBool>,
    levels: Arc<Mutex<[f32; BANDS]>>,
    /// The thread's processor time so far, in nanoseconds (for its cost).
    pub busy_ns: Arc<AtomicU64>,
}

impl Spectrum {
    pub fn start() -> Self {
        Self::start_for(None)
    }

    /// What one app plays (the process and those it started), else, with
    /// none or where Windows can't, the whole output.
    pub fn start_for(app: Option<u32>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let levels = Arc::new(Mutex::new([0.0; BANDS]));
        let busy_ns = Arc::new(AtomicU64::new(0));
        let (stopped, shared, busy) = (stop.clone(), levels.clone(), busy_ns.clone());
        let _ = std::thread::Builder::new().name("nightsky-spectrum".into()).spawn(move || run(&stopped, &shared, &busy, app));
        Self { stop, levels, busy_ns }
    }

    /// Bands a test sets itself.
    #[cfg(test)]
    pub fn made_up(levels: Arc<Mutex<[f32; BANDS]>>) -> Self {
        Self { stop: Arc::default(), levels, busy_ns: Arc::default() }
    }

    /// The bands now, 0 to 1, low pitches first.
    pub fn levels(&self) -> [f32; BANDS] {
        *self.levels.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl Drop for Spectrum {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn run(stop: &AtomicBool, levels: &Mutex<[f32; BANDS]>, busy: &AtomicU64, app: Option<u32>) {
    let mut output: Option<Loopback> = None;
    let mut tried = Instant::now() - RETRY;
    let mut heard: Vec<f32> = Vec::with_capacity(N * 8);
    let mut shown = [0.0; BANDS];
    let mut quiet = 0u32;
    while !stop.load(Ordering::Acquire) {
        let began = thread_time();
        if output.is_none() && tried.elapsed() >= RETRY {
            tried = Instant::now();
            output = app.and_then(Loopback::open_process).or_else(Loopback::open);
        }
        let mut fresh = false;
        if let Some(o) = &mut output {
            let before = heard.len();
            if !o.read(&mut heard) {
                // The output went (unplugged, or another is the default now).
                output = None;
            }
            fresh = heard.len() > before;
        }
        // Only the newest N samples matter.
        if heard.len() > N {
            heard.drain(..heard.len() - N);
        }
        let target = match (&output, fresh && heard.len() == N) {
            (Some(o), true) => bands(&magnitudes(&heard), o.layout.rate),
            // Nothing new (silence, or nothing plays): the bands fall away.
            _ => [0.0; BANDS],
        };
        follow(&mut shown, &target);
        *levels.lock().unwrap_or_else(|p| p.into_inner()) = shown;
        // In silence it looks less often: a player that says it plays while
        // nothing sounds costs next to nothing.
        quiet = if shown.iter().all(|l| *l == 0.0) && target.iter().all(|l| *l == 0.0) { quiet + 1 } else { 0 };
        busy.fetch_add(thread_time().saturating_sub(began), Ordering::AcqRel);
        std::thread::sleep(if quiet > 30 { QUIET } else { EVERY });
    }
}

/// This thread's processor time, user and kernel, in nanoseconds.
pub fn thread_time() -> u64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let (mut a, mut b, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: fills four local times for this thread.
    if unsafe { GetThreadTimes(GetCurrentThread(), &mut a, &mut b, &mut kernel, &mut user) }.is_err() {
        return 0;
    }
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    (ticks(kernel) + ticks(user)) * 100
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: u32, amplitude: f32) -> Vec<f32> {
        (0..N).map(|i| amplitude * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin()).collect()
    }

    #[test]
    fn a_tone_lights_its_own_band_and_silence_none() {
        let rate = 48_000;
        let low = bands(&magnitudes(&tone(100.0, rate, 0.5)), rate);
        let high = bands(&magnitudes(&tone(6_000.0, rate, 0.5)), rate);
        // Where the energy is: the mean band, weighted by level.
        let centre = |b: &[f32; BANDS]| b.iter().enumerate().map(|(i, l)| i as f32 * l).sum::<f32>() / b.iter().sum::<f32>();
        assert!(centre(&low) < 4.0, "a low tone low down: {low:?}");
        assert!(centre(&high) > 13.0, "a high tone high up: {high:?}");
        assert!(low[2] > 0.8 && low[BANDS - 1] == 0.0 && high[0] == 0.0);
        assert!(bands(&magnitudes(&vec![0.0; N]), rate).iter().all(|b| *b == 0.0));
        // Quieter is lower, never past full.
        let quiet = bands(&magnitudes(&tone(100.0, rate, 0.002)), rate);
        assert!(quiet[2] < low[2], "{quiet:?}");
        assert!(low.iter().all(|b| (0.0..=1.0).contains(b)));
    }

    #[test]
    fn the_transform_finds_a_bin_exactly() {
        // 16 cycles in 2048 samples lands on bin 16.
        let samples: Vec<f32> = (0..N).map(|i| (std::f32::consts::TAU * 16.0 * i as f32 / N as f32).sin()).collect();
        let m = magnitudes(&samples);
        let peak = m.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert_eq!(peak, 16);
        assert!((m[16] - 1.0).abs() < 0.05, "a full-scale sine reads full: {}", m[16]);
    }

    #[test]
    fn bands_rise_quickly_and_fall_slowly() {
        let mut shown = [0.0; BANDS];
        follow(&mut shown, &[1.0; BANDS]);
        assert!(shown[0] > 0.6);
        let up = shown[0];
        follow(&mut shown, &[0.0; BANDS]);
        assert!(shown[0] > up * 0.8, "a fall takes a while");
    }

    /// What a second of readings costs: thirty transforms of 2048 samples.
    #[test]
    fn a_second_of_readings_costs_little() {
        let samples = tone(440.0, 48_000, 0.4);
        let began = thread_time();
        let mut shown = [0.0; BANDS];
        for _ in 0..30 {
            follow(&mut shown, &bands(&magnitudes(&samples), 48_000));
        }
        let ms = (thread_time() - began) as f64 / 1e6;
        println!("spectrum: 30 readings took {ms:.2} ms of processor time");
        // Generous for an unoptimised test build on a busy machine.
        assert!(ms < 200.0, "{ms}");
    }

    /// [G3] The running thread's cost, listening to the real output for five
    /// seconds (it only listens: nothing is played, paused or changed).
    #[test]
    #[ignore = "measures for the report: listens to the output for 5 s"]
    fn measures_the_running_spectrum() {
        let s = Spectrum::start();
        std::thread::sleep(Duration::from_secs(5));
        let busy = s.busy_ns.load(Ordering::Acquire) as f64 / 1e6;
        let peak = s.levels().iter().copied().fold(0.0f32, f32::max);
        println!("spectrum thread: {busy:.2} ms of processor time in 5 s ({:.3}% of one core); loudest band now {peak:.2}", busy / 50.0);
    }
}
