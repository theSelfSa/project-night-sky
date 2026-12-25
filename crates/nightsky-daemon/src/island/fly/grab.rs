//! A window's picture for a flight, taken off the fly thread.
//!
//! A DWM thumbnail of the window goes on a stand-in of ours, off every
//! screen, cut to what you see of the window; one frame of the stand-in is
//! captured. That works the same for a window that's showing, one that's
//! minimized (Windows keeps its last picture) and an administrator's.
//! Creating the capture takes most of its ~16 ms, so it runs on a thread of
//! its own and the flight starts at once from a thumbnail.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dwm::{DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties};
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::Interface;

/// The largest a picture is taken: a flight never needs more.
const MOST: u32 = 2560;

/// A window of ours off every screen showing a thumbnail of another, to be captured.
pub struct StandIn {
    pub hwnd: HWND,
    thumb: isize,
    /// The window shown on it; 0 for none.
    source: isize,
}

/// A stand-in's window, off every screen, `w` by `h`, not shown yet.
fn stand_in_window(w: i32, h: i32) -> Option<HWND> {
    use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, RegisterClassW, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP};
    unsafe extern "system" fn proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: passing on a message for our own window.
        unsafe { DefWindowProcW(hwnd, message, w, l) }
    }
    let class = windows::core::w!("NightSky-fly-stand-in");
    // SAFETY: window creation on this thread; the stand-in keeps the window
    // and destroys it in `drop`.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() };
        RegisterClassW(&wc);
        CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class, windows::core::w!("Project Night Sky"), WS_POPUP, -20000, -20000, w, h, None, None, Some(instance.into()), None).ok()
    }
}

impl StandIn {
    /// A stand-in showing nothing, to grab once so the first real picture
    /// doesn't pay for setting up Windows' capture (~20 ms of it).
    pub fn blank() -> Option<Self> {
        use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};
        let hwnd = stand_in_window(8, 8)?;
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        Some(Self { hwnd, thumb: 0, source: 0 })
    }

    /// `source`'s `part` (in its own pixels from its top left) shown on a
    /// stand-in of that size, or smaller to fit [`MOST`].
    pub fn of(source: isize, part: RECT) -> Option<Self> {
        use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SW_SHOWNOACTIVATE, ShowWindow};
        let (pw, ph) = ((part.right - part.left).max(1) as f32, (part.bottom - part.top).max(1) as f32);
        let fit = (MOST as f32 / pw.max(ph)).min(1.0);
        let (w, h) = (((pw * fit).round() as i32).max(1), ((ph * fit).round() as i32).max(1));
        let hwnd = stand_in_window(w, h)?;
        // SAFETY: our own window and a thumbnail on it, both kept by the
        // stand-in, which lets go of them in `drop`.
        unsafe {
            let thumb = match DwmRegisterThumbnail(hwnd, HWND(source as *mut _)) {
                Ok(thumb) => thumb,
                Err(_) => {
                    let _ = DestroyWindow(hwnd);
                    return None;
                }
            };
            let stand_in = Self { hwnd, thumb, source };
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT { left: 0, top: 0, right: w, bottom: h },
                rcSource: part,
                opacity: 255,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
            };
            DwmUpdateThumbnailProperties(thumb, &props).ok()?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Some(stand_in)
        }
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        // SAFETY: handles made in `of` or `blank`.
        unsafe {
            if self.thumb != 0 {
                let _ = DwmUnregisterThumbnail(self.thumb);
            }
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.hwnd);
        }
    }
}

/// What a grab gives back: its frame, or the id of one that failed.
pub type Grab = Result<Grabbed, u64>;

/// A captured frame, held until its picture is copied out.
pub struct Grabbed {
    pub id: u64,
    pub texture: ID3D11Texture2D,
    pub size: (u32, u32),
    /// The window shown on the stand-in was still showing once the frame
    /// came, so the frame has it: one that went first leaves a frame with
    /// nothing on it.
    pub shown: bool,
    _frame: Direct3D11CaptureFrame,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
}

// SAFETY: Direct3D 11 textures and Windows' capture objects are free-threaded;
// it's made on the grab thread and used, then dropped, on the fly thread.
unsafe impl Send for Grabbed {}

impl Drop for Grabbed {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

struct Device(IDirect3DDevice);

// SAFETY: a Direct3D 11 device is free-threaded; the capture only creates its pool with it.
unsafe impl Send for Device {}

/// The thread that captures stand-ins.
pub struct Grabber {
    asks: Sender<(u64, isize, isize)>,
}

impl Grabber {
    /// Starts the thread, capturing with `device`; each frame goes to `done`,
    /// and `wake` is called after (to wake the fly thread).
    pub fn start(device: &IDirect3DDevice, done: Sender<Grab>, wake: impl Fn() + Send + 'static) -> Self {
        let (asks, heard) = channel::<(u64, isize, isize)>();
        let device = Device(device.clone());
        let _ = std::thread::Builder::new().name("nightsky-fly-grab".into()).spawn(move || {
            let device = device;
            for (id, hwnd, source) in heard {
                let _ = done.send(grab(&device.0, hwnd, source).map(|(texture, size, shown, frame, pool, session)| Grabbed { id, texture, size, shown, _frame: frame, pool, session }).ok_or(id));
                wake();
            }
        });
        Self { asks }
    }

    /// Asks for one frame of `stand_in` (which must stay until it's back).
    pub fn ask(&self, id: u64, stand_in: &StandIn) {
        let _ = self.asks.send((id, stand_in.hwnd.0 as isize, stand_in.source));
    }

    /// Asks for one frame of a window of ours.
    #[cfg(test)]
    pub fn ask_window(&self, id: u64, hwnd: isize) {
        let _ = self.asks.send((id, hwnd, 0));
    }
}

type Frame = (ID3D11Texture2D, (u32, u32), bool, Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureSession);

/// One frame of `hwnd`, or nothing within 300 ms, and whether `source`
/// (0 for none) still showed once it came.
fn grab(device: &IDirect3DDevice, hwnd: isize, source: isize) -> Option<Frame> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().ok()?;
    // SAFETY: a window handle; one that closed just fails.
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(HWND(hwnd as *mut _)) }.ok()?;
    let size = item.Size().ok()?;
    if size.Width <= 0 || size.Height <= 0 {
        return None;
    }
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 1, size).ok()?;
    let (arrived, wait): (Sender<()>, Receiver<()>) = channel();
    let token = pool.FrameArrived(&windows::Foundation::TypedEventHandler::new(move |_, _| {
        let _ = arrived.send(());
        Ok(())
    }));
    let session = pool.CreateCaptureSession(&item).ok()?;
    // A stand-in is off every screen: no border shows around it and the
    // pointer is never over it, and asking costs some 3 ms. A window of ours
    // on screen asks (both are optional: older builds lack them).
    if source == 0 {
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetIsCursorCaptureEnabled(false);
    }
    let closed = |pool: &Direct3D11CaptureFramePool, session: &GraphicsCaptureSession| {
        let _ = session.Close();
        let _ = pool.Close();
    };
    if session.StartCapture().is_err() {
        closed(&pool, &session);
        return None;
    }
    let frame = wait.recv_timeout(Duration::from_millis(300)).ok().and_then(|_| pool.TryGetNextFrame().ok());
    // SAFETY: a plain query; a window that's gone isn't visible.
    let shown = source == 0 || unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(HWND(source as *mut _)) }.as_bool();
    if let Ok(token) = token {
        let _ = pool.RemoveFrameArrived(token);
    }
    let Some(frame) = frame else {
        closed(&pool, &session);
        return None;
    };
    let texture = (|| {
        let content = frame.ContentSize().ok()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface().ok()?.cast().ok()?;
        // SAFETY: asks the surface for its Direct3D side.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.ok()?;
        Some((texture, (content.Width.max(1) as u32, content.Height.max(1) as u32)))
    })();
    match texture {
        Some((texture, size)) => Some((texture, size, shown, frame, pool, session)),
        None => {
            closed(&pool, &session);
            None
        }
    }
}
