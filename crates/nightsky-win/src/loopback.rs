//! What the default output is playing, as samples: WASAPI's loopback, the
//! same mix the speakers get, or what one app plays (process loopback). It
//! only listens: nothing is played, and no level or device is changed.
//! Opened only while something wants it (a spectrum while music shows), and
//! closed when that's dropped.

use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};

/// WAVE_FORMAT_IEEE_FLOAT and WAVE_FORMAT_EXTENSIBLE.
const FLOAT_TAG: u16 = 3;
const EXTENSIBLE_TAG: u16 = 0xFFFE;
/// KSDATAFORMAT_SUBTYPE_IEEE_FLOAT's first field.
const FLOAT_SUBTYPE: u32 = 3;
/// The buffer Windows keeps for us: 200 ms, in 100 ns units.
const BUFFER: i64 = 2_000_000;

/// How the mix's samples are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub channels: u16,
    /// 32-bit float, else signed integers of `bits`.
    pub float: bool,
    pub bits: u16,
    pub rate: u32,
}

pub struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    pub layout: Layout,
    /// The event a process loopback must have set, though it's never waited on.
    event: Option<windows::Win32::Foundation::HANDLE>,
}

// SAFETY: the interfaces are from a multithreaded apartment and used from one thread at a time.
unsafe impl Send for Loopback {}

impl Loopback {
    /// Starts listening to the default output; none without one.
    pub fn open() -> Option<Self> {
        // SAFETY: COM joined on this thread (multithreaded); then plain calls on
        // live interfaces; the format is freed once it's been read.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let client: IAudioClient = devices.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok()?;
            let format = client.GetMixFormat().ok()?;
            let layout = layout_of(&*format, (*format).wFormatTag == EXTENSIBLE_TAG).then(|| read_layout(format));
            let started = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, BUFFER, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            let layout = layout?;
            started.ok()?;
            let capture: IAudioCaptureClient = client.GetService().ok()?;
            client.Start().ok()?;
            Some(Self { client, capture, layout, event: None })
        }
    }

    /// Starts listening to one process and those it started (a browser's
    /// audio process, say): what it plays and nothing else, at 48 kHz
    /// stereo. None where Windows can't (before Windows 10 2004), or the
    /// process is gone.
    pub fn open_process(pid: u32) -> Option<Self> {
        use windows::Win32::Media::Audio::{
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
            ActivateAudioInterfaceAsync, IActivateAudioInterfaceCompletionHandler, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
        };
        use windows::Win32::System::Com::BLOB;
        use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
        use windows::Win32::System::Threading::CreateEventW;
        use windows::Win32::System::Variant::VT_BLOB;
        use windows::core::Interface;
        const RATE: u32 = 48_000;
        // SAFETY: COM joined on this thread; the parameters outlive the call
        // that reads them, and the PROPVARIANT is never cleared (it doesn't
        // own the blob); then plain calls on live interfaces.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let params = AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } },
            };
            let mut asked = std::mem::ManuallyDrop::new(PROPVARIANT::default());
            (*asked.Anonymous.Anonymous).vt = VT_BLOB;
            (*asked.Anonymous.Anonymous).Anonymous.blob = BLOB { cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32, pBlobData: (&raw const params).cast_mut().cast() };
            let (done, finished) = std::sync::mpsc::channel();
            let handler: IActivateAudioInterfaceCompletionHandler = Activated(std::sync::Mutex::new(Some(done))).into();
            let operation = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&raw const *asked), &handler).ok()?;
            finished.recv_timeout(std::time::Duration::from_secs(3)).ok()?;
            let (mut result, mut made) = (windows::core::HRESULT(0), None);
            operation.GetActivateResult(&mut result, &mut made).ok()?;
            result.ok().ok()?;
            let client: IAudioClient = made?.cast().ok()?;
            let format = WAVEFORMATEX { wFormatTag: FLOAT_TAG, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0 };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, BUFFER, 0, &format, None).ok()?;
            let event = CreateEventW(None, false, false, None).ok()?;
            let ready = client.SetEventHandle(event).ok().and_then(|()| client.GetService::<IAudioCaptureClient>().ok()).filter(|_| client.Start().is_ok());
            let Some(capture) = ready else {
                let _ = windows::Win32::Foundation::CloseHandle(event);
                return None;
            };
            Some(Self { client, capture, layout: Layout { channels: 2, float: true, bits: 32, rate: RATE }, event: Some(event) })
        }
    }

    /// Adds everything heard since the last read to `out`, as one channel
    /// (the channels averaged), -1 to 1. False once the output has gone (it
    /// was unplugged or another became the default): open it again.
    pub fn read(&mut self, out: &mut Vec<f32>) -> bool {
        // SAFETY: each buffer is read within its frame count and released.
        unsafe {
            loop {
                let Ok(size) = self.capture.GetNextPacketSize() else { return false };
                if size == 0 {
                    return true;
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                if self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err() {
                    return false;
                }
                let bytes = frames as usize * usize::from(self.layout.channels) * usize::from(self.layout.bits / 8);
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    out.extend(std::iter::repeat_n(0.0, frames as usize));
                } else {
                    mono(std::slice::from_raw_parts(data, bytes), self.layout, out);
                }
                if self.capture.ReleaseBuffer(frames).is_err() {
                    return false;
                }
            }
        }
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        // SAFETY: a plain call on a live interface; our own event.
        unsafe {
            let _ = self.client.Stop();
            if let Some(event) = self.event.take() {
                let _ = windows::Win32::Foundation::CloseHandle(event);
            }
        }
    }
}

/// Told when Windows has made the process loopback's client (agile, as the
/// call needs: `implement` makes it so).
#[windows::core::implement(windows::Win32::Media::Audio::IActivateAudioInterfaceCompletionHandler)]
struct Activated(std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>);

impl windows::Win32::Media::Audio::IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _operation: windows::core::Ref<windows::Win32::Media::Audio::IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        if let Some(done) = self.0.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = done.send(());
        }
        Ok(())
    }
}

/// The process an app's audio comes from, for a media session's app id:
/// a packaged app's by its package family, else a program's by its file
/// name (`Spotify.exe`, `chrome`). The root of the app's processes, so its
/// children (a browser's audio process) are heard with it. None for ids
/// that name no running program (Firefox's hashed ids, say).
pub fn process_of_app(app_id: &str) -> Option<u32> {
    let id = app_id.trim();
    if id.is_empty() {
        return None;
    }
    let all = crate::process::list();
    let matches: Vec<&crate::process::Entry> = match id.split_once('!') {
        Some((family, _)) => all.iter().filter(|p| crate::focus::package_app_id(p.pid).is_some_and(|a| a.split('!').next().is_some_and(|f| f.eq_ignore_ascii_case(family)))).collect(),
        None => {
            let name = id.rsplit(['\\', '/']).next().unwrap_or(id);
            let stem = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")).unwrap_or(name);
            all.iter().filter(|p| p.exe.strip_suffix(".exe").or_else(|| p.exe.strip_suffix(".EXE")).unwrap_or(&p.exe).eq_ignore_ascii_case(stem)).collect()
        }
    };
    root_of(&matches.iter().map(|p| (p.pid, p.parent)).collect::<Vec<_>>())
}

/// Of these (process, parent) pairs, one whose parent isn't among them.
pub fn root_of(found: &[(u32, u32)]) -> Option<u32> {
    found.iter().find(|(_, parent)| !found.iter().any(|(pid, _)| pid == parent)).or(found.first()).map(|(pid, _)| *pid)
}

/// Whether the format is one this reads: float, or 16, 24 or 32-bit integers.
fn layout_of(format: &WAVEFORMATEX, extensible: bool) -> bool {
    let bits = format.wBitsPerSample;
    format.nChannels > 0 && (matches!(format.wFormatTag, FLOAT_TAG | 1) || extensible) && matches!(bits, 16 | 24 | 32)
}

/// SAFETY: `format` is a mix format from Windows, extensible when its tag says.
unsafe fn read_layout(format: *const WAVEFORMATEX) -> Layout {
    // SAFETY: as the caller promised.
    let f = unsafe { &*format };
    let float = match f.wFormatTag {
        FLOAT_TAG => true,
        // SAFETY: the tag says it's the longer struct.
        EXTENSIBLE_TAG => unsafe { (*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat.data1 == FLOAT_SUBTYPE },
        _ => false,
    };
    Layout { channels: f.nChannels, float: float && f.wBitsPerSample == 32, bits: f.wBitsPerSample, rate: f.nSamplesPerSec }
}

/// Interleaved frames in `layout`, averaged to one channel onto `out`.
pub fn mono(bytes: &[u8], layout: Layout, out: &mut Vec<f32>) {
    let width = usize::from(layout.bits / 8);
    let channels = usize::from(layout.channels.max(1));
    let sample = |b: &[u8]| -> f32 {
        match (layout.float, width) {
            (true, _) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            (false, 2) => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0,
            (false, 3) => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        }
    };
    for frame in bytes.chunks_exact(width * channels) {
        let sum: f32 = frame.chunks_exact(width).map(sample).sum();
        out.push((sum / channels as f32).clamp(-1.0, 1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_of_any_layout_become_one_channel() {
        let stereo_float = Layout { channels: 2, float: true, bits: 32, rate: 48000 };
        let bytes: Vec<u8> = [0.5f32, -0.5, 1.0, 0.0].iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = Vec::new();
        mono(&bytes, stereo_float, &mut out);
        assert_eq!(out, [0.0, 0.5]);
        let pcm16 = Layout { channels: 1, float: false, bits: 16, rate: 44100 };
        let mut out = Vec::new();
        mono(&[0x00, 0x40, 0x00, 0xC0], pcm16, &mut out);
        assert_eq!(out, [0.5, -0.5]);
        let pcm24 = Layout { channels: 1, float: false, bits: 24, rate: 48000 };
        let mut out = Vec::new();
        mono(&[0x00, 0x00, 0x40], pcm24, &mut out);
        assert_eq!(out, [0.5]);
    }

    #[test]
    fn the_root_of_an_apps_processes_is_the_one_its_own_did_not_start() {
        assert_eq!(root_of(&[(30, 20), (20, 4), (31, 20)]), Some(20));
        assert_eq!(root_of(&[(7, 1)]), Some(7));
        assert_eq!(root_of(&[]), None);
        assert_eq!(process_of_app(""), None);
    }

    /// One app's audio alone: this test's own process plays a quiet tone
    /// (-50 dBFS, 2 s, through the shared route every app uses) and its
    /// process loopback hears it, and hears nothing before. Run by hand: it
    /// plays a sound. `cargo test -p nightsky-win loopback::tests::one_app -- --ignored --nocapture`
    #[test]
    #[ignore = "plays a quiet tone on the default output"]
    fn one_app_is_heard_alone() {
        let me = std::process::id();
        let mut l = Loopback::open_process(me).expect("process loopback opens");
        let mut out = Vec::new();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(l.read(&mut out));
        let before = rms(&out);
        println!("before the tone: {} samples, rms {:.1} dBFS", out.len(), db(before));
        assert!(before < 1e-4, "heard {before} before anything played");
        let player = std::thread::spawn(|| play_quiet_tone(2.0, 0.003_162));
        let started = std::time::Instant::now();
        out.clear();
        while started.elapsed() < std::time::Duration::from_millis(2300) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(l.read(&mut out));
        }
        let played = player.join().expect("tone thread");
        assert!(played, "the default output refused the tone");
        // The loud middle second: a sine's rms is its peak less 3 dB.
        let rate = l.layout.rate as usize;
        let middle = &out[out.len().min(rate / 2)..out.len().min(rate * 3 / 2)];
        let heard = rms(middle);
        println!("during the tone: {} samples, middle rms {:.1} dBFS", out.len(), db(heard));
        assert!((db(heard) + 53.0).abs() < 3.0, "heard {:.1} dBFS, wanted about -53", db(heard));
    }

    fn rms(s: &[f32]) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt()
    }

    fn db(v: f32) -> f32 {
        20.0 * v.max(1e-9).log10()
    }

    /// A 1 kHz tone of `peak` for `seconds` from this process, faded in and
    /// out; false if the output refused it.
    fn play_quiet_tone(seconds: f32, peak: f32) -> bool {
        use windows::Win32::Media::Audio::{IAudioRenderClient, eMultimedia};
        // SAFETY: COM calls on live interfaces; samples go in the buffer Windows lends.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return false };
            let Ok(client) = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).and_then(|d| d.Activate::<IAudioClient>(CLSCTX_ALL, None)) else { return false };
            let Ok(format) = client.GetMixFormat() else { return false };
            let (channels, rate, bits) = (usize::from((*format).nChannels), (*format).nSamplesPerSec as f32, (*format).wBitsPerSample);
            let opened = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            if opened.is_err() || bits != 32 {
                return false;
            }
            let (Ok(size), Ok(render)) = (client.GetBufferSize(), client.GetService::<IAudioRenderClient>()) else { return false };
            if client.Start().is_err() {
                return false;
            }
            let total = (seconds * rate) as u32;
            let mut made = 0u32;
            while made < total {
                let free = (size - client.GetCurrentPadding().unwrap_or(size)).min(total - made);
                if free > 0 {
                    let Ok(buffer) = render.GetBuffer(free) else { break };
                    let buffer = buffer.cast::<f32>();
                    for i in 0..free {
                        let at = (made + i) as f32 / rate;
                        let edge = (at / 0.05).min((seconds - at) / 0.05).clamp(0.0, 1.0);
                        let sample = peak * edge * (at * 1000.0 * std::f32::consts::TAU).sin();
                        for c in 0..channels {
                            buffer.add(i as usize * channels + c).write(sample);
                        }
                    }
                    let _ = render.ReleaseBuffer(free, 0);
                    made += free;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            let _ = client.Stop();
            true
        }
    }

    /// Only listens: opening, reading and closing changes nothing, and
    /// reads nothing but what plays (nothing, if nothing does).
    #[test]
    fn the_output_can_be_listened_to_and_let_go() {
        if let Some(mut l) = Loopback::open() {
            assert!(l.layout.rate >= 8000 && l.layout.channels >= 1, "{:?}", l.layout);
            let mut out = Vec::new();
            std::thread::sleep(std::time::Duration::from_millis(60));
            assert!(l.read(&mut out));
            assert!(out.iter().all(|s| (-1.0..=1.0).contains(s)));
        }
    }
}
