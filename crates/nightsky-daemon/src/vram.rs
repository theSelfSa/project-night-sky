//! For checks: how much of the graphics card's memory this process holds, and
//! how many of its driver's threads run here.

use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIDevice};
use windows::core::Interface;

/// The card a device is on, to ask later without holding the device.
pub fn card(device: &ID3D11Device) -> IDXGIAdapter3 {
    // SAFETY: plain queries on a device of ours.
    unsafe { device.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().cast().unwrap() }
}

/// The card's memory this process holds now, in MB.
pub fn used(card: &IDXGIAdapter3) -> f64 {
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: fills a local.
    unsafe { card.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }.unwrap();
    info.CurrentUsage as f64 / f64::from(1 << 20)
}

/// This process's own committed memory, in MB.
pub fn private() -> f64 {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    // SAFETY: fills a local of the size it's told.
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(), c.cb) }.unwrap();
    c.PrivateUsage as f64 / f64::from(1 << 20)
}

/// How many threads run in this process.
pub fn threads() -> usize {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next};
    let me = std::process::id();
    let mut n = 0;
    // SAFETY: the snapshot is closed here and `entry` is sized as the API asks.
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(all, &mut entry).is_ok();
        while more {
            n += usize::from(entry.th32OwnerProcessID == me);
            more = Thread32Next(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
    }
    n
}
