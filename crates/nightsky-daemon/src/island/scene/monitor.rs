//! The hardware monitor on the island: one line of what the computer is
//! doing, read once a second only while it shows.

use nightsky_win::stats::Load;

use super::Scene;
use super::content::Content;

impl Scene {
    /// The monitor stays on the island, or goes; true when that changed.
    pub fn set_monitor(&mut self, on: bool) -> bool {
        if self.monitor == on {
            return false;
        }
        self.monitor = on;
        self.retarget();
        true
    }

    /// The monitor is what the island shows now, so it wants readings.
    pub fn monitor_showing(&self) -> bool {
        matches!(self.current, Some(Content::Monitor))
    }

    /// The line it shows: each reading, or where they stand while there are none.
    pub(super) fn monitor_line(&self) -> String {
        match self.load {
            Some(load) => monitor_words(&load),
            None if self.load_failed => "System readings aren't available here".into(),
            None => "Reading the system".into(),
        }
    }
}

/// Bytes a second, short.
fn rate(bytes: f64) -> String {
    if bytes >= 1e6 { format!("{:.1} MB/s", bytes / 1e6) } else { format!("{:.0} KB/s", bytes / 1e3) }
}

/// Every reading on one line; what can't be read here is left out.
pub(super) fn monitor_words(load: &Load) -> String {
    let mut parts = vec![format!("CPU {:.0}%", load.cpu), format!("RAM {:.0}%", load.memory)];
    if let Some(g) = load.gpu {
        parts.push(format!("GPU {g:.0}%"));
    }
    if let Some(d) = load.disk {
        parts.push(format!("Disk {d:.0}%"));
    }
    parts.push(format!("↓ {}", rate(load.down)));
    parts.push(format!("↑ {}", rate(load.up)));
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_says_every_reading_there_is() {
        let load = Load { cpu: 23.4, memory: 61.0, gpu: Some(12.0), disk: Some(7.0), down: 2_400_000.0, up: 120_000.0 };
        assert_eq!(monitor_words(&load), "CPU 23% · RAM 61% · GPU 12% · Disk 7% · ↓ 2.4 MB/s · ↑ 120 KB/s");
        let bare = Load { cpu: 5.0, memory: 40.0, ..Load::default() };
        assert_eq!(monitor_words(&bare), "CPU 5% · RAM 40% · ↓ 0 KB/s · ↑ 0 KB/s");
    }

    #[test]
    fn it_stays_until_taken_back() {
        let mut scene = Scene::new();
        assert!(scene.set_monitor(true));
        assert!(!scene.set_monitor(true));
        assert_eq!(scene.top(), Some(Content::Monitor));
        assert!(scene.set_monitor(false));
        assert_ne!(scene.top(), Some(Content::Monitor));
    }
}
