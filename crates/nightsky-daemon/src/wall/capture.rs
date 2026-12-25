//! Wallpaper Engine's own pixels, for changes into and out of it: one
//! Windows.Graphics.Capture session on Progman.
//!
//! The capture is of the whole desktop layer as composed: Wallpaper Engine,
//! the paper over it, and the icons (DefView) over both. So:
//!
//! - **A held frame** (out of an item, or from one item to another) is taken
//!   while the paper is see-through there, at full resolution, and drawn on
//!   the paper as the old side: Wallpaper Engine's gap (its old window goes
//!   0.1–0.6 s before the new one draws) never shows. With desktop icons
//!   shown the frame would hold them too and draw them under the real ones,
//!   so then nothing is held and the old side stays live (see-through).
//! - **The first frame** of an item opened under the paper is seen through
//!   four small see-through probes in the paper's held frame: the first
//!   sample that is neither what showed before (Windows' picture, or the gap
//!   after the new window came) nor near black, confirmed by the next. The
//!   wait is capped (1.5 s, a video 3 s), then the paper reveals anyway.

use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{Interface, Result};

use super::gpu::{Gpu, Picture};

/// A probe's side, in pixels (small, so a read is cheap).
pub const PROBE: u32 = 12;

/// Where the probes go on a screen (x, y, w, h on the screen, from its top
/// left): four, a tenth in from each corner, away from the middle where the
/// eye is.
pub fn probes(size: (u32, u32)) -> Vec<(i32, i32, i32, i32)> {
    let (w, h) = (size.0 as i32, size.1 as i32);
    let p = PROBE as i32;
    if w < p * 4 || h < p * 4 {
        return Vec::new();
    }
    let (x0, x1) = (w / 10, w - w / 10 - p);
    let (y0, y1) = (h / 10, h - h / 10 - p);
    vec![(x0, y0, p, p), (x1, y0, p, p), (x0, y1, p, p), (x1, y1, p, p)]
}

/// Near black: Wallpaper Engine's window before it draws.
fn near_black(c: [u8; 3]) -> bool {
    c.iter().all(|v| *v <= 14)
}

/// The same colour, within a capture's noise.
fn alike(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 10)
}

/// What the probes say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Waiting,
    /// Wallpaper Engine's first frame is up (confirmed).
    Drawn,
    /// The wait ran out: reveal anyway.
    Cap,
}

/// The first-frame rule, on samples it is given (pure, so it is tested
/// without a screen).
#[derive(Clone, Debug, PartialEq)]
pub struct FirstFrame {
    since: f64,
    /// The longest wait (seconds): longer for a video.
    cap: f64,
    /// What showed before that isn't the new item: Windows' picture under
    /// the paper (into an item from a still), else the first sample once the
    /// new window is there.
    before: Option<Vec<[u8; 3]>>,
    /// Samples count from here (into an item from a still: at once).
    open: bool,
    candidate: bool,
}

impl FirstFrame {
    /// Into an item from a still: `before` is what the probes showed before
    /// Wallpaper Engine was called (Windows' picture), and every sample
    /// counts. From another item: none, and samples count from [`gate`].
    pub fn new(at: f64, cap: f64, before: Option<Vec<[u8; 3]>>) -> Self {
        let open = before.is_some();
        Self { since: at, cap, before, open, candidate: false }
    }

    /// When the wait started (seconds).
    pub fn since(&self) -> f64 {
        self.since
    }

    /// The new item's window is there (or its config names it): what shows
    /// from now until it draws is the gap.
    pub fn gate(&mut self) {
        self.open = true;
    }

    pub fn sample(&mut self, probes: &[[u8; 3]], now: f64) -> Seen {
        if now - self.since >= self.cap {
            return Seen::Cap;
        }
        if !self.open || probes.is_empty() {
            return Seen::Waiting;
        }
        let Some(before) = &self.before else {
            self.before = Some(probes.to_vec());
            return Seen::Waiting;
        };
        let new = probes.iter().zip(before).any(|(p, b)| !near_black(*p) && !alike(*p, *b));
        if !new {
            self.candidate = false;
            return Seen::Waiting;
        }
        if self.candidate {
            return Seen::Drawn;
        }
        self.candidate = true;
        Seen::Waiting
    }
}

/// Whether the desktop shows its icons (they would be in a held frame).
pub fn icons_shown() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetShellWindow, IsWindowVisible};
    use windows::core::w;
    // SAFETY: window lookups and a style read; nothing is sent.
    unsafe {
        let progman = GetShellWindow();
        let Ok(defview) = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None) else { return false };
        let Ok(list) = FindWindowExW(Some(defview), None, w!("SysListView32"), None) else { return false };
        IsWindowVisible(list).as_bool()
    }
}

/// One capture session on Progman, frames kept on our own device.
pub struct Watch {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    /// Progman's top left on the virtual screen (the frame's 0, 0).
    origin: (i32, i32),
    size: (u32, u32),
    newest: Option<Direct3D11CaptureFrame>,
    /// A frame came since the last look.
    fresh: bool,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.newest = None;
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl Watch {
    /// Starts capturing Progman (borderless, no pointer).
    pub fn start(gpu: &Gpu) -> Result<Self> {
        // SAFETY: a lookup; nothing is sent.
        Self::start_on(gpu, unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() })
    }

    /// Another window than the desktop: an item posing for its still.
    pub fn of_window(gpu: &Gpu, hwnd: isize) -> Result<Self> {
        Self::start_on(gpu, HWND(hwnd as *mut core::ffi::c_void))
    }

    /// The whole of the newest frame, and its size.
    pub fn whole(&self, gpu: &Gpu) -> Option<(Picture, (u32, u32))> {
        let texture = self.texture()?;
        gpu.picture_from(&texture, (0, 0, self.size.0, self.size.1)).ok().map(|p| (p, self.size))
    }

    fn start_on(gpu: &Gpu, progman: HWND) -> Result<Self> {
        let fail = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
        let mut r = RECT::default();
        // SAFETY: a rectangle read; nothing is sent.
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(progman, &mut r)? };
        let origin = (r.left, r.top);
        if progman == HWND::default() {
            return Err(fail());
        }
        let dxgi: IDXGIDevice = gpu.device.cast()?;
        // SAFETY: wraps our own device for Windows' capture.
        let device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: Progman's handle; one that went just fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(progman)? };
        let size = item.Size()?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(fail());
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetIsCursorCaptureEnabled(false);
        session.StartCapture()?;
        Ok(Self { pool, session, _item: item, origin, size: (size.Width as u32, size.Height as u32), newest: None, fresh: false })
    }

    /// Takes every frame that came, keeping the newest; whether one came.
    pub fn drain(&mut self) -> bool {
        let mut came = false;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            self.newest = Some(f);
            came = true;
        }
        self.fresh |= came;
        came
    }

    /// Waits up to `ms` for a frame (the first comes 3–18 ms after the start).
    pub fn wait(&mut self, ms: u64) -> bool {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            if self.drain() || self.newest.is_some() {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn texture(&self) -> Option<ID3D11Texture2D> {
        let frame = self.newest.as_ref()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface().ok()?.cast().ok()?;
        // SAFETY: asks the surface for its Direct3D side.
        unsafe { access.GetInterface() }.ok()
    }

    /// The part of the newest frame on a screen (x, y, w, h on the virtual
    /// screen), in the frame's pixels; none when it is outside.
    fn part(&self, rect: (i32, i32, i32, i32)) -> Option<(u32, u32, u32, u32)> {
        let (x, y) = (rect.0 - self.origin.0, rect.1 - self.origin.1);
        if x < 0 || y < 0 || rect.2 <= 0 || rect.3 <= 0 || x + rect.2 > self.size.0 as i32 || y + rect.3 > self.size.1 as i32 {
            return None;
        }
        Some((x as u32, y as u32, rect.2 as u32, rect.3 as u32))
    }

    /// Whether a screen is all black in the newest frame, looked at in twenty
    /// places.
    pub fn black(&self, gpu: &Gpu, rect: (i32, i32, i32, i32)) -> Option<bool> {
        let texture = self.texture()?;
        let (px, py, w, h) = self.part(rect)?;
        let places: Vec<(u32, u32)> = (0..20).map(|i| (px + w * (2 * (i % 5) + 1) / 10, py + h * (2 * (i / 5) + 1) / 8)).collect();
        gpu.sample(&texture, &places, PROBE).ok().map(|s| s.iter().flatten().all(|c| *c <= 3))
    }

    /// The newest frame of a screen, as a picture of its own.
    pub fn hold(&self, gpu: &Gpu, rect: (i32, i32, i32, i32)) -> Option<Picture> {
        let texture = self.texture()?;
        gpu.picture_from(&texture, self.part(rect)?).ok()
    }

    /// The probes of a screen in the newest frame, and whether it is a new
    /// frame since the last look.
    pub fn probe(&mut self, gpu: &Gpu, rect: (i32, i32, i32, i32)) -> Option<(Vec<[u8; 3]>, bool)> {
        let fresh = std::mem::take(&mut self.fresh);
        let texture = self.texture()?;
        let (px, py, _, _) = self.part(rect)?;
        let squares: Vec<(u32, u32)> = probes((rect.2 as u32, rect.3 as u32)).iter().map(|&(x, y, _, _)| (px + x as u32, py + y as u32)).collect();
        gpu.sample(&texture, &squares, PROBE).ok().map(|s| (s, fresh))
    }
}

/// A live test's frame strip: the colour of small squares around points on
/// the virtual screen in the newest frame, and whether it is new.
#[cfg(test)]
impl Watch {
    pub fn colours(&mut self, gpu: &Gpu, points: &[(i32, i32)]) -> Option<(Vec<[u8; 3]>, bool)> {
        self.drain();
        let fresh = std::mem::take(&mut self.fresh);
        let texture = self.texture()?;
        let side = 8;
        let squares: Option<Vec<(u32, u32)>> = points.iter().map(|&(x, y)| self.part((x - 4, y - 4, side, side)).map(|(px, py, _, _)| (px, py))).collect();
        gpu.sample(&texture, &squares?, side as u32).ok().map(|s| (s, fresh))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: [u8; 3] = [150, 70, 30];
    const BLACK: [u8; 3] = [2, 3, 1];
    const ITEM: [u8; 3] = [40, 160, 200];

    #[test]
    fn four_probes_a_tenth_in_from_the_corners() {
        let p = probes((2560, 1600));
        assert_eq!(p, vec![(256, 160, 12, 12), (2292, 160, 12, 12), (256, 1428, 12, 12), (2292, 1428, 12, 12)]);
        assert!(probes((20, 20)).is_empty(), "no room");
    }

    #[test]
    fn into_an_item_from_a_still_the_first_new_colour_twice_is_its_frame() {
        let mut f = FirstFrame::new(0.0, 1.5, Some(vec![PICTURE; 4]));
        assert_eq!(f.sample(&[PICTURE; 4], 0.05), Seen::Waiting, "Windows' picture still shows");
        assert_eq!(f.sample(&[BLACK; 4], 0.2), Seen::Waiting, "WE's window before it draws");
        assert_eq!(f.sample(&[PICTURE, PICTURE, ITEM, PICTURE], 0.34), Seen::Waiting, "once is a candidate");
        assert_eq!(f.sample(&[PICTURE, PICTURE, ITEM, PICTURE], 0.36), Seen::Drawn, "confirmed by the next");
        // Noise within a capture's error is no frame.
        let mut f = FirstFrame::new(0.0, 1.5, Some(vec![PICTURE; 4]));
        let noisy = [[155, 64, 36]; 4];
        assert_eq!(f.sample(&noisy, 0.1), Seen::Waiting);
        assert_eq!(f.sample(&noisy, 0.2), Seen::Waiting);
        // A flicker of something new that goes again isn't confirmed.
        let mut f = FirstFrame::new(0.0, 1.5, Some(vec![PICTURE; 4]));
        assert_eq!(f.sample(&[ITEM; 4], 0.1), Seen::Waiting);
        assert_eq!(f.sample(&[BLACK; 4], 0.12), Seen::Waiting);
        assert_eq!(f.sample(&[ITEM; 4], 0.14), Seen::Waiting);
        assert_eq!(f.sample(&[ITEM; 4], 0.16), Seen::Drawn);
    }

    #[test]
    fn from_another_item_samples_count_once_the_new_window_is_there() {
        let old = [200, 20, 200];
        let mut f = FirstFrame::new(0.0, 1.5, None);
        // The old item still plays: never mistaken for the new.
        assert_eq!(f.sample(&[old; 4], 0.02), Seen::Waiting);
        assert_eq!(f.sample(&[[190, 30, 210]; 4], 0.05), Seen::Waiting);
        f.gate();
        // The gap: Windows' picture, then black.
        assert_eq!(f.sample(&[PICTURE; 4], 0.12), Seen::Waiting, "the first after the gate is what shows before");
        assert_eq!(f.sample(&[PICTURE; 4], 0.2), Seen::Waiting);
        assert_eq!(f.sample(&[BLACK; 4], 0.45), Seen::Waiting);
        assert_eq!(f.sample(&[ITEM; 4], 0.57), Seen::Waiting);
        assert_eq!(f.sample(&[ITEM; 4], 0.59), Seen::Drawn);
    }

    #[test]
    fn a_silent_item_is_revealed_at_the_cap() {
        let mut f = FirstFrame::new(1.0, 1.5, Some(vec![PICTURE; 4]));
        assert_eq!(f.sample(&[PICTURE; 4], 2.0), Seen::Waiting);
        assert_eq!(f.sample(&[PICTURE; 4], 2.5), Seen::Cap, "1.5 s after the call");
        let mut g = FirstFrame::new(0.0, 1.5, None);
        assert_eq!(g.sample(&[], 1.49), Seen::Waiting);
        assert_eq!(g.sample(&[], 1.5), Seen::Cap, "even with no gate and no probes");
    }
}
