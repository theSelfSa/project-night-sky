//! What a test hears: only in a test's own folder does this program say
//! anything on its output, and then never more than times and counts.

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub fn say(v: &Value) {
    if crate::bounds::boxed().is_some() {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{v}").and_then(|()| out.flush());
    }
}

/// Passes on what Quick Look says.
pub fn pass(line: &str) {
    if crate::bounds::boxed().is_some()
        && let Ok(v) = serde_json::from_str::<Value>(line)
    {
        say(&json!({ "said": "look", "look": v }));
    }
}

/// How long this process has been there.
pub fn age() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME::default(); 4];
    let n = |f: FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
    // SAFETY: fills our own structs.
    unsafe {
        let [a, b, c, d] = &mut t;
        if GetProcessTimes(GetCurrentProcess(), a, b, c, d).is_err() {
            return 0.0;
        }
    }
    // Windows counts tenths of microseconds from 1601.
    let now = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| (d.as_nanos() / 100) as u64 + 116_444_736_000_000_000);
    now.saturating_sub(n(t[0])) as f64 / 10_000.0
}

/// The frames of one movement: how far apart they came, and how long each
/// took to draw.
#[derive(Default)]
pub struct Frames {
    last: Option<Instant>,
    apart: Vec<f64>,
    drawn: Vec<f64>,
}

impl Frames {
    pub fn add(&mut self, began: Instant, drawn: Duration, moving: bool) {
        if crate::bounds::boxed().is_none() {
            return;
        }
        if let Some(l) = self.last {
            self.apart.push((began - l).as_secs_f64() * 1000.0);
        }
        self.last = Some(began);
        self.drawn.push(drawn.as_secs_f64() * 1000.0);
        if moving {
            return;
        }
        if self.apart.len() > 10 {
            let mut report = json!({ "said": "moved", "frames": self.apart.len() });
            for (name, list) in [("apart", &mut self.apart), ("drawn", &mut self.drawn)] {
                list.sort_by(f64::total_cmp);
                let at = |p: f64| (list[((list.len() - 1) as f64 * p) as usize] * 100.0).round() / 100.0;
                report[name] = json!({ "half": at(0.5), "most": at(0.95), "worst": at(1.0) });
            }
            say(&report);
        }
        *self = Frames::default();
    }
}
