//! Video wallpapers: one Media Foundation media engine per file, in frame
//! server mode, its frames copied on the GPU straight into the screens'
//! swapchains (no copy through the CPU).
//!
//! A file shown on two screens plays once and is copied into both. Looped,
//! muted unless the app says otherwise; held (paused) whenever the screen
//! holds.

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use windows::Win32::Foundation::{E_FAIL, RECT, S_OK};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFDXGIDeviceManager, IMFMediaEngine, IMFMediaEngineClassFactory, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, MF_MEDIA_ENGINE_CALLBACK,
    MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MFARGB, MFCreateAttributes, MFCreateDXGIDeviceManager, MFVideoNormalizedRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{BSTR, Interface, Result, implement};

use crate::proto::{Fit, VideoLook};

/// The file a `video:<path>` scene plays.
pub fn path_of(scene: &str) -> Option<&str> {
    scene.strip_prefix("video:").filter(|p| !p.trim().is_empty())
}

/// Where a `vw` x `vh` video lands on a `sw` x `sh` screen: the part of the
/// video shown (0–1) and the screen rectangle it fills. Fill crops the
/// video to cover the screen; Fit shows all of it, centred, bars around.
pub fn placement(vw: u32, vh: u32, sw: u32, sh: u32, fit: Fit) -> (MFVideoNormalizedRect, RECT) {
    let full_src = MFVideoNormalizedRect { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };
    let full_dst = RECT { left: 0, top: 0, right: sw as i32, bottom: sh as i32 };
    if vw == 0 || vh == 0 || sw == 0 || sh == 0 {
        return (full_src, full_dst);
    }
    let (vw, vh, sw_f, sh_f) = (vw as f64, vh as f64, sw as f64, sh as f64);
    match fit {
        Fit::Fill => {
            let scale = (sw_f / vw).max(sh_f / vh);
            // The share of the video's width and height that shows.
            let (fx, fy) = ((sw_f / scale / vw).min(1.0), (sh_f / scale / vh).min(1.0));
            let (x0, y0) = ((1.0 - fx) / 2.0, (1.0 - fy) / 2.0);
            (MFVideoNormalizedRect { left: x0 as f32, top: y0 as f32, right: (x0 + fx) as f32, bottom: (y0 + fy) as f32 }, full_dst)
        }
        Fit::Fit => {
            let scale = (sw_f / vw).min(sh_f / vh);
            let (w, h) = ((vw * scale).round() as i32, (vh * scale).round() as i32);
            let (x, y) = ((sw as i32 - w) / 2, (sh as i32 - h) / 2);
            (full_src, RECT { left: x, top: y, right: x + w, bottom: y + h })
        }
    }
}

/// What the engine reports on its own threads.
#[derive(Default)]
struct State {
    /// The last error's code (0: none).
    error: AtomicI32,
}

#[implement(IMFMediaEngineNotify)]
struct Notify(Arc<State>);

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, _param1: usize, param2: u32) -> Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            // param2 carries the HRESULT; never 0 for an error.
            self.0.error.store(if param2 == 0 { E_FAIL.0 } else { param2 as i32 }, Ordering::Relaxed);
        }
        Ok(())
    }
}

/// One file playing.
pub struct Player {
    engine: IMFMediaEngine,
    _manager: IMFDXGIDeviceManager,
    state: Arc<State>,
    size: Option<(u32, u32)>,
    /// A frame has come out: it can be copied anywhere.
    pub has_frame: bool,
    play: bool,
    look: VideoLook,
    /// Trouble already said.
    pub told: bool,
}

impl Player {
    /// Opens `path` on `device` (which must have video support and
    /// multithread protection). It loads in the background; frames come
    /// through `tick`.
    pub fn open(device: &ID3D11Device, path: &str, look: &VideoLook) -> Result<Player> {
        if !nightsky_win::video::start() {
            return Err(E_FAIL.into());
        }
        // SAFETY: COM objects of our own; the device outlives the player
        // (the renderer drops players before the Gpu).
        unsafe {
            let mut token = 0u32;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager: IMFDXGIDeviceManager = manager.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
            manager.ResetDevice(device, token)?;
            let state = Arc::new(State::default());
            let notify: IMFMediaEngineNotify = Notify(state.clone()).into();
            let mut attr = None;
            MFCreateAttributes(&mut attr, 3)?;
            let attr = attr.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
            attr.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            attr.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attr.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine = factory.CreateInstance(0, &attr)?;
            engine.SetAutoPlay(false)?;
            engine.SetLoop(true)?;
            engine.SetMuted(true)?;
            engine.SetSource(&BSTR::from(path))?;
            let p = Player { engine, _manager: manager, state, size: None, has_frame: false, play: false, look: *look, told: false };
            p.apply();
            Ok(p)
        }
    }

    /// Plays or holds, with this sound.
    pub fn set(&mut self, play: bool, look: &VideoLook) {
        if (play, *look) != (self.play, self.look) {
            self.play = play;
            self.look = *look;
            self.apply();
        }
    }

    fn apply(&self) {
        // Until its first frame a held video still runs (silently), so there
        // is a frame to show.
        let run = self.play || !self.has_frame;
        // SAFETY: plain calls on our own engine.
        unsafe {
            let _ = self.engine.SetMuted(!self.look.sound || !self.play);
            let _ = self.engine.SetVolume(self.look.volume.clamp(0.0, 1.0) as f64);
            let paused = self.engine.IsPaused().as_bool();
            if run && paused {
                let _ = self.engine.Play();
            } else if !run && !paused {
                let _ = self.engine.Pause();
            }
        }
    }

    /// The error the engine reported, if any.
    pub fn failed(&self) -> Option<i32> {
        Some(self.state.error.load(Ordering::Relaxed)).filter(|e| *e != 0)
    }

    /// Whether a new frame is ready to copy.
    pub fn tick(&mut self) -> bool {
        if self.failed().is_some() {
            return false;
        }
        if self.size.is_none() {
            let (mut w, mut h) = (0u32, 0u32);
            // SAFETY: plain reads from our own engine.
            unsafe {
                if self.engine.HasVideo().as_bool() && self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).is_ok() && w > 0 && h > 0 {
                    self.size = Some((w, h));
                }
            }
            if self.size.is_none() {
                return false;
            }
        }
        let mut pts = 0i64;
        // SAFETY: the raw call, to tell S_OK (a new frame) from S_FALSE (none).
        let hr = unsafe { (Interface::vtable(&self.engine).OnVideoStreamTick)(Interface::as_raw(&self.engine), &mut pts) };
        if hr != S_OK {
            return false;
        }
        if !self.has_frame {
            self.has_frame = true;
            // A held video stops now that it has its frame.
            self.apply();
        }
        true
    }

    /// Copies the current frame into `dst` (`w` x `h`, render-target
    /// bindable), placed by the fit; bars are black.
    pub fn copy_to(&self, dst: &ID3D11Texture2D, w: u32, h: u32) -> Result<()> {
        let (vw, vh) = self.size.ok_or_else(|| windows::core::Error::from(E_FAIL))?;
        let (src, rect) = placement(vw, vh, w, h, self.look.fit);
        let black = MFARGB { rgbBlue: 0, rgbGreen: 0, rgbRed: 0, rgbAlpha: 255 };
        // SAFETY: our own engine and texture.
        unsafe { self.engine.TransferVideoFrame(dst, Some(&src), &rect, Some(&black)) }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // SAFETY: ends the engine's threads before its objects go.
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(r: &MFVideoNormalizedRect) -> [f32; 4] {
        [r.left, r.top, r.right, r.bottom].map(|v| (v * 1000.0).round() / 1000.0)
    }

    #[test]
    fn video_paths() {
        assert_eq!(path_of("video:E:\\v.mp4"), Some("E:\\v.mp4"));
        assert_eq!(path_of("video:"), None);
        assert_eq!(path_of("aurora"), None);
    }

    #[test]
    fn fill_crops_and_fit_bars() {
        // A 16:9 video on a 16:10 screen: fill trims the sides.
        let (s, d) = placement(1920, 1080, 2560, 1600, Fit::Fill);
        assert_eq!(src(&s), [0.05, 0.0, 0.95, 1.0]);
        assert_eq!((d.right, d.bottom), (2560, 1600));
        // Fit keeps it whole: bars top and bottom.
        let (s, d) = placement(1920, 1080, 2560, 1600, Fit::Fit);
        assert_eq!(src(&s), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!((d.left, d.top, d.right, d.bottom), (0, 80, 2560, 1520));
        // A tall video on a wide screen: fill trims top and bottom.
        let (s, _) = placement(1080, 1920, 1920, 1080, Fit::Fill);
        assert_eq!(src(&s)[0], 0.0);
        assert!(src(&s)[1] > 0.3);
        // Same shape: everything, everywhere.
        let (s, d) = placement(1280, 720, 1920, 1080, Fit::Fill);
        assert_eq!(src(&s), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!((d.right, d.bottom), (1920, 1080));
        // Nothing known yet: the whole screen.
        assert_eq!(placement(0, 0, 10, 10, Fit::Fit).1.right, 10);
    }
}
