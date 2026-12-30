//! Video files through Windows' Media Foundation: the first frame of a video
//! (the picture a transition plays into), small frames for a moving preview,
//! and a short test clip for checks. Pixels come back as BGRA, top row first,
//! alpha opaque.
//!
//! What plays is what Windows decodes: H.264 and HEVC in mp4, mov and mkv,
//! VP9 and AV1 in webm and mkv with their Store extensions, and WMV.

use std::path::Path;
use std::sync::Once;

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaType, IMFSample, IMFSourceReader, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video, MFSTARTUP_FULL, MFStartup,
    MFVideoFormat_RGB32,
};
use windows::core::HSTRING;

/// Media Foundation, started once for the process (and never shut down: it
/// lives as long as the process does). False where Windows has none, its N
/// editions without the Media Feature Pack: nothing else of it may be called.
pub fn start() -> bool {
    static ONCE: Once = Once::new();
    static mut OK: bool = false;
    ONCE.call_once(|| {
        // SAFETY: once per process, before any other Media Foundation call.
        let ok = here() && unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.is_ok();
        // SAFETY: written once inside call_once, read only after it.
        unsafe { OK = ok };
    });
    // SAFETY: as above.
    unsafe { OK }
}

/// Whether Windows has Media Foundation's files. They're loaded late, and the
/// first call to one that isn't there would end the program.
fn here() -> bool {
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows::core::w;
    // SAFETY: Windows' own files, from System32 alone; they stay loaded.
    [w!("mfplat.dll"), w!("mfreadwrite.dll")].into_iter().all(|dll| unsafe { LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.is_ok())
}

/// One decoded frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// When it shows, in 100 ns units from the start.
    pub at: i64,
}

/// A video opened for reading, frame by frame.
pub struct Reader {
    reader: IMFSourceReader,
    width: u32,
    height: u32,
    stride: i32,
    /// The longest side frames come back at (0: as decoded).
    max_side: u32,
}

fn err(e: windows::core::Error) -> String {
    format!("{:#010x}", e.code().0)
}

impl Reader {
    /// Opens a video's first video stream as 32-bit frames; frames come back
    /// no larger than `max_side` on their longest side (0: as decoded).
    pub fn open(path: &Path, max_side: u32) -> Result<Reader, String> {
        if !start() {
            return Err("Media Foundation didn't start".into());
        }
        // SAFETY: COM objects of our own; the attributes outlive the call.
        unsafe {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 1).map_err(err)?;
            let attrs = attrs.ok_or("no attributes")?;
            // Colour conversion to RGB32 by Media Foundation itself.
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).map_err(err)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs).map_err(|e| format!("can't open it ({})", err(e)))?;
            let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
            reader.SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true).map_err(|_| "no video in it".to_string())?;
            let want: IMFMediaType = MFCreateMediaType().map_err(err)?;
            want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err)?;
            want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(err)?;
            reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &want).map_err(|e| format!("Windows can't decode it ({})", err(e)))?;
            let now = reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32).map_err(err)?;
            let size = now.GetUINT64(&MF_MT_FRAME_SIZE).map_err(err)?;
            let (width, height) = ((size >> 32) as u32, size as u32);
            if width == 0 || height == 0 {
                return Err("no frame size".into());
            }
            // Rows top first unless the stride says bottom first.
            let stride = now.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(width as i32 * 4);
            Ok(Reader { reader, width, height, stride, max_side })
        }
    }

    /// The video's own size.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The next frame; none at the end.
    pub fn frame(&mut self) -> Result<Option<Frame>, String> {
        self.frame_from(i64::MIN)
    }

    /// The next frame that shows at `from` (100 ns units) or later; none at
    /// the end. The frames before it are decoded, as they must be, but never
    /// copied out or shrunk: that work, not the decoding, is most of a frame's
    /// cost, so a video played slower than it was made pays only for what shows.
    pub fn frame_from(&mut self, from: i64) -> Result<Option<Frame>, String> {
        let mut empty = 0;
        loop {
            let (mut flags, mut at) = (0u32, 0i64);
            let mut sample: Option<IMFSample> = None;
            // SAFETY: out-parameters of our own.
            unsafe { self.reader.ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample)) }.map_err(err)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(None);
            }
            let Some(sample) = sample else {
                empty += 1;
                if empty >= 64 {
                    return Err("no frame came".into());
                }
                continue;
            };
            if at < from {
                continue;
            }
            let pixels = self.copy(&sample)?;
            let (pixels, width, height) = fit_within(pixels, self.width, self.height, self.max_side);
            return Ok(Some(Frame { pixels, width, height, at }));
        }
    }

    fn copy(&self, sample: &IMFSample) -> Result<Vec<u8>, String> {
        let (w, h) = (self.width as usize, self.height as usize);
        // SAFETY: the buffer is read only while it's locked, within its length.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().map_err(err)?;
            let (mut data, mut len) = (std::ptr::null_mut::<u8>(), 0u32);
            buffer.Lock(&mut data, None, Some(&mut len)).map_err(err)?;
            let pitch = self.stride.unsigned_abs() as usize;
            let mut out = Vec::with_capacity(w * h * 4);
            if !data.is_null() && pitch >= w * 4 && len as usize >= pitch * (h - 1) + w * 4 {
                for row in 0..h {
                    let src = if self.stride < 0 { h - 1 - row } else { row };
                    out.extend_from_slice(std::slice::from_raw_parts(data.add(src * pitch), w * 4));
                }
            }
            let _ = buffer.Unlock();
            if out.len() != w * h * 4 {
                return Err("a frame of the wrong size".into());
            }
            for px in out.chunks_exact_mut(4) {
                px[3] = 255;
            }
            Ok(out)
        }
    }
}

/// The first frame of a video, no larger than `max_side` (0: as decoded).
pub fn first_frame(path: &Path, max_side: u32) -> Result<Frame, String> {
    let mut r = Reader::open(path, max_side)?;
    r.frame()?.ok_or_else(|| "it has no frames".to_string())
}

/// The size a frame shrinks to so its longest side is at most `max_side`.
pub fn shrunk(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    let long = w.max(h);
    if max_side == 0 || long <= max_side {
        return (w, h);
    }
    let s = max_side as f64 / long as f64;
    (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1))
}

/// Shrinks BGRA pixels by averaging the source pixels under each one.
pub fn fit_within(pixels: Vec<u8>, w: u32, h: u32, max_side: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = shrunk(w, h, max_side);
    if (nw, nh) == (w, h) {
        return (pixels, w, h);
    }
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let (y0, y1) = ((y * h / nh) as usize, (((y + 1) * h).div_ceil(nh)).min(h) as usize);
        for x in 0..nw {
            let (x0, x1) = ((x * w / nw) as usize, (((x + 1) * w).div_ceil(nw)).min(w) as usize);
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for sy in y0..y1.max(y0 + 1) {
                for sx in x0..x1.max(x0 + 1) {
                    let i = (sy * w as usize + sx) * 4;
                    for c in 0..4 {
                        sum[c] += pixels[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (sum[c] / n.max(1)) as u8;
            }
        }
    }
    (out, nw, nh)
}

/// A short H.264 clip for checks: `frames` frames at `fps`, each a bold
/// pattern that moves, so frames differ and the first is easy to tell.
pub fn write_test_clip(path: &Path, w: u32, h: u32, frames: u32, fps: u32) -> Result<(), String> {
    use windows::Win32::Media::MediaFoundation::{
        IMFSinkWriter, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_INTERLACE_MODE, MF_MT_PIXEL_ASPECT_RATIO, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFVideoFormat_H264,
        MFVideoInterlace_Progressive,
    };
    if !start() {
        return Err("Media Foundation didn't start".into());
    }
    let _ = std::fs::remove_file(path);
    // SAFETY: COM objects of our own; each buffer is written only while locked.
    unsafe {
        let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(&HSTRING::from(path.as_os_str()), None, None).map_err(err)?;
        let out: IMFMediaType = MFCreateMediaType().map_err(err)?;
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err)?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(err)?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, 4_000_000).map_err(err)?;
        out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err)?;
        out.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64).map_err(err)?;
        out.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1).map_err(err)?;
        out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err)?;
        let stream = writer.AddStream(&out).map_err(err)?;
        let input: IMFMediaType = MFCreateMediaType().map_err(err)?;
        input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err)?;
        input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(err)?;
        input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err)?;
        input.SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | h as u64).map_err(err)?;
        input.SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1).map_err(err)?;
        input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1).map_err(err)?;
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4).map_err(err)?;
        writer.SetInputMediaType(stream, &input, None).map_err(err)?;
        writer.BeginWriting().map_err(err)?;
        let len = w * h * 4;
        let each = 10_000_000i64 / fps.max(1) as i64;
        for f in 0..frames {
            let px = test_frame(w, h, f, frames);
            let buffer = MFCreateMemoryBuffer(len).map_err(err)?;
            let mut data = std::ptr::null_mut::<u8>();
            buffer.Lock(&mut data, None, None).map_err(err)?;
            std::ptr::copy_nonoverlapping(px.as_ptr(), data, len as usize);
            let _ = buffer.Unlock();
            buffer.SetCurrentLength(len).map_err(err)?;
            let sample = MFCreateSample().map_err(err)?;
            sample.AddBuffer(&buffer).map_err(err)?;
            sample.SetSampleTime(f as i64 * each).map_err(err)?;
            sample.SetSampleDuration(each).map_err(err)?;
            writer.WriteSample(stream, &sample).map_err(err)?;
        }
        writer.Finalize().map_err(err)?;
    }
    Ok(())
}

/// Frame `f` of the test clip: four bold quarters (so the first frame is
/// plain to see) with a bar that crosses the picture as it plays.
pub fn test_frame(w: u32, h: u32, f: u32, frames: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let bar = (f as u64 * w as u64 / frames.max(1) as u64) as u32;
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let (b, g, r) = match (x < w / 2, y < h / 2) {
                (true, true) => (40, 60, 200),
                (false, true) => (60, 170, 50),
                (true, false) => (190, 90, 40),
                (false, false) => (40, 190, 220),
            };
            let on_bar = x >= bar && x < bar + w / 16 + 1;
            px[i..i + 4].copy_from_slice(&if on_bar { [240, 240, 240, 255] } else { [b, g, r, 255] });
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_shrink_to_fit_and_keep_their_shape() {
        assert_eq!(shrunk(3840, 2160, 384), (384, 216));
        assert_eq!(shrunk(1080, 1920, 384), (216, 384));
        assert_eq!(shrunk(320, 200, 384), (320, 200));
        assert_eq!(shrunk(320, 200, 0), (320, 200));
        let px: Vec<u8> = (0..4 * 4).flat_map(|i| [if i % 2 == 0 { 0 } else { 200 }, 10, 20, 255]).collect();
        let (out, w, h) = fit_within(px, 4, 4, 2);
        assert_eq!((w, h, out.len()), (2, 2, 16));
        assert_eq!(out[0], 100, "averaged");
    }

    /// Writes a clip, reads it back: its size, a first frame like the one
    /// written, and frames that differ as it plays.
    #[test]
    fn a_clip_round_trips_through_media_foundation() {
        let path = std::env::temp_dir().join(format!("nightsky-video-{}.mp4", std::process::id()));
        write_test_clip(&path, 320, 192, 24, 24).expect("H.264 encoder");
        let first = first_frame(&path, 0).expect("decodes");
        assert_eq!((first.width, first.height), (320, 192));
        let want = test_frame(320, 192, 0, 24);
        // Away from edges and the bar, colours match within the codec's loss.
        let at = |px: &[u8], x: u32, y: u32| px[((y * 320 + x) * 4) as usize..((y * 320 + x) * 4 + 3) as usize].to_vec();
        for (x, y) in [(100, 48), (240, 48), (100, 150), (240, 150)] {
            let (a, b) = (at(&first.pixels, x, y), at(&want, x, y));
            assert!(a.iter().zip(&b).all(|(p, q)| (*p as i32 - *q as i32).abs() < 24), "{a:?} vs {b:?} at {x},{y}");
        }
        let mut r = Reader::open(&path, 160).unwrap();
        let mut n = 0;
        let mut last = None;
        let mut changed = false;
        while let Some(f) = r.frame().unwrap() {
            assert_eq!((f.width, f.height), (160, 96));
            if let Some(l) = &last {
                changed |= *l != f.pixels;
            }
            last = Some(f.pixels);
            n += 1;
        }
        assert!(n >= 20, "{n} frames");
        assert!(changed, "it moves");
        let _ = std::fs::remove_file(&path);
        assert!(first_frame(&path, 0).is_err(), "a missing file says so");
    }

    /// Reading from a time on gives the first frame at or after it, as
    /// reading every frame and keeping that one would, at that frame's size.
    #[test]
    fn a_frame_from_a_time_on_is_the_one_reading_all_would_give() {
        let path = std::env::temp_dir().join(format!("nightsky-video-from-{}.mp4", std::process::id()));
        write_test_clip(&path, 320, 192, 24, 24).expect("H.264 encoder");
        let mut all = Vec::new();
        let mut r = Reader::open(&path, 160).unwrap();
        while let Some(f) = r.frame().unwrap() {
            all.push(f);
        }
        assert!(all.len() >= 20, "{} frames", all.len());
        let mut r = Reader::open(&path, 160).unwrap();
        // Between two frames' times, then right on one: the next, then that one.
        let from = (all[4].at + all[5].at) / 2;
        let f = r.frame_from(from).unwrap().expect("a frame after it");
        assert_eq!((f.at, f.width, f.height), (all[5].at, 160, 96));
        assert!(f.pixels == all[5].pixels, "the same frame");
        let f = r.frame_from(all[9].at).unwrap().expect("a frame on it");
        assert_eq!(f.at, all[9].at);
        assert!(r.frame_from(all.last().unwrap().at + 10_000_000).unwrap().is_none(), "past the end: none");
        let _ = std::fs::remove_file(&path);
    }
}
