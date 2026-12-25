//! System load for the island's dashboard: processor, memory, graphics and
//! network. Counters exist only while the dashboard is open.

use std::mem::size_of;

use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::w;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    /// Percentages 0–100.
    pub cpu: f32,
    pub memory: f32,
    pub gpu: Option<f32>,
    /// How busy the disks are, 0–100 (the time any of them was at work).
    pub disk: Option<f32>,
    /// Bytes per second, all adapters.
    pub down: f64,
    pub up: f64,
}

pub struct Stats {
    query: PDH_HQUERY,
    cpu: PDH_HCOUNTER,
    gpu: Option<PDH_HCOUNTER>,
    disk_idle: Option<PDH_HCOUNTER>,
    down: PDH_HCOUNTER,
    up: PDH_HCOUNTER,
}

impl Drop for Stats {
    fn drop(&mut self) {
        // SAFETY: the query opened in `new`.
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

fn single(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = Default::default();
    // SAFETY: a counter of an open query.
    unsafe { (PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) == 0).then_some(value.Anonymous.doubleValue) }
}

/// Sum over every instance of a wildcard counter.
fn total(counter: PDH_HCOUNTER) -> Option<f64> {
    // SAFETY: the buffer is sized by the first call, then filled by the second.
    unsafe {
        let (mut bytes, mut count) = (0u32, 0u32);
        let _ = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
        if bytes == 0 {
            return None;
        }
        let mut buf = vec![0u8; bytes as usize];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items)) != 0 {
            return None;
        }
        Some((0..count as usize).map(|i| (*items.add(i)).FmtValue.Anonymous.doubleValue).sum())
    }
}

impl Stats {
    pub fn new() -> Option<Self> {
        // SAFETY: a query and counters owned by the returned struct.
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let add = |path| {
                let mut c = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(query, path, 0, &mut c) == 0).then_some(c)
            };
            let stats = Self {
                cpu: add(w!("\\Processor Information(_Total)\\% Processor Utility")).or_else(|| add(w!("\\Processor(_Total)\\% Processor Time")))?,
                gpu: add(w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage")),
                disk_idle: add(w!("\\PhysicalDisk(_Total)\\% Idle Time")),
                down: add(w!("\\Network Interface(*)\\Bytes Received/sec"))?,
                up: add(w!("\\Network Interface(*)\\Bytes Sent/sec"))?,
                query,
            };
            let _ = PdhCollectQueryData(query);
            Some(stats)
        }
    }

    /// The load since the last call (call about once a second).
    pub fn sample(&mut self) -> Load {
        // SAFETY: collects into the open query.
        unsafe {
            let _ = PdhCollectQueryData(self.query);
        }
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: fills a struct of the size given.
        let memory = if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() { memory.dwMemoryLoad as f32 } else { 0.0 };
        Load {
            cpu: single(self.cpu).unwrap_or(0.0).clamp(0.0, 100.0) as f32,
            memory,
            gpu: self.gpu.and_then(total).map(|g| g.clamp(0.0, 100.0) as f32),
            disk: self.disk_idle.and_then(single).map(disk_busy),
            down: total(self.down).unwrap_or(0.0),
            up: total(self.up).unwrap_or(0.0),
        }
    }
}

/// How busy the disks were, from the share of time they stood idle (which
/// can read a little over 100 between two looks).
fn disk_busy(idle: f64) -> f32 {
    (100.0 - idle).clamp(0.0, 100.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_is_as_busy_as_it_was_not_idle() {
        assert_eq!(disk_busy(100.0), 0.0);
        assert_eq!(disk_busy(103.2), 0.0);
        assert_eq!(disk_busy(25.0), 75.0);
        assert_eq!(disk_busy(-4.0), 100.0);
    }

    #[test]
    fn readings_come_from_this_pc() {
        // Read-only: the counters every Windows has, read twice.
        let Some(mut stats) = Stats::new() else { return };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let load = stats.sample();
        assert!((0.0..=100.0).contains(&load.cpu) && (0.0..=100.0).contains(&load.memory));
        assert!(load.disk.is_none_or(|d| (0.0..=100.0).contains(&d)));
    }
}
