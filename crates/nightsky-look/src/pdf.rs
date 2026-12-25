//! PDF, drawn by Windows' own reader (`Windows.Data.Pdf`): a page at a time,
//! as it comes into sight, on a thread that ends with the preview.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use windows::Data::Pdf::PdfDocument;
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Graphics::Direct2D::Common::{D2D_COLOR_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap1, ID2D1DeviceContext};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::WinRT::Pdf::{IPdfRendererNative, PDF_RENDER_PARAMS, PdfCreateRenderer};
use windows::core::{HSTRING, Result};

use crate::page::{Com, Redraw, Room};
use crate::paint::{Gpu, Look, brush, colour, fit, rect};

/// Read whole into memory up to this, so the file isn't held open.
const IN_MEMORY: u64 = 64 << 20;
/// Between pages.
const GAP: f32 = 10.0;
/// Pages kept drawn round the one in sight.
const KEEP: u32 = 3;

type Drawn = Arc<Mutex<HashMap<u32, ID2D1Bitmap1>>>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A document's pages, one under the other, each as wide as the preview.
pub struct Pages {
    pub w: f32,
    pub count: u32,
    /// A page's height; those of another shape are fitted into it.
    pub each: f32,
    drawn: Drawn,
    want: Sender<u32>,
    asked: Mutex<HashSet<u32>>,
}

/// What the drawing thread works with.
struct Work {
    gpu: Gpu,
    doc: PdfDocument,
    px: (u32, u32),
}

// SAFETY: the document is an agile WinRT object, and the device is shared
// between threads already.
unsafe impl Send for Work {}

/// Opens a PDF and draws its first page. None when it can't be read (a
/// password, a broken file).
pub fn open(gpu: &Gpu, path: &str, size: u64, room: Room, redraw: Redraw) -> Option<Pages> {
    let doc = document(path, size).ok()?;
    let count = doc.PageCount().ok().filter(|n| *n > 0)?;
    let s = doc.GetPage(0).ok()?.Size().ok()?;
    let aspect = (s.Width / s.Height.max(1.0)).clamp(0.2, 5.0);
    // A whole page where it can still be read, else as wide as reads well.
    let w = (room.h * aspect).clamp(660.0f32.min(room.w), room.w);
    let each = w / aspect;
    let work = Work { gpu: gpu.clone(), doc, px: ((w * room.scale).round() as u32, (each * room.scale).round() as u32) };
    let drawn: Drawn = Arc::default();
    lock(&drawn).insert(0, work.draw(0).ok()?);
    let (want, wanted) = channel::<u32>();
    let keep = drawn.clone();
    std::thread::Builder::new()
        .name("nightsky-look-pdf".into())
        .spawn(move || {
            let work = work;
            let _com = Com::new(false);
            while let Ok(n) = wanted.recv() {
                // The latest asked for is what's in sight; the next is likely.
                let n = wanted.try_iter().last().unwrap_or(n);
                for n in [n, n.saturating_sub(1), n + 1] {
                    if n >= count || lock(&keep).contains_key(&n) {
                        continue;
                    }
                    if let Ok(b) = work.draw(n) {
                        let mut d = lock(&keep);
                        d.retain(|k, _| k.abs_diff(n) <= KEEP);
                        d.insert(n, b);
                    }
                    redraw();
                }
            }
        })
        .ok()?;
    Some(Pages { w, count, each, drawn, want, asked: Mutex::default() })
}

fn document(path: &str, size: u64) -> Result<PdfDocument> {
    if size > IN_MEMORY {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
        return PdfDocument::LoadFromFileAsync(&file)?.join();
    }
    let bytes = std::fs::read(path).map_err(|_| windows::core::Error::empty())?;
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    PdfDocument::LoadFromStreamAsync(&stream)?.join()
}

impl Work {
    /// Draws page `n` into a picture of its own, on white, as paper is.
    fn draw(&self, n: u32) -> Result<ID2D1Bitmap1> {
        let page = self.doc.GetPage(n)?;
        let s = page.Size()?;
        let (w, h) = fit(s.Width * 1000.0, s.Height * 1000.0, self.px.0 as f32, self.px.1 as f32);
        let (w, h) = ((w.round() as u32).max(1), (h.round() as u32).max(1));
        let dc = self.gpu.context()?;
        let props = D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET, ..Default::default() };
        let white = colour(0xFF_FFFF, 1.0);
        // SAFETY: draws into our own picture; the page outlives the calls.
        unsafe {
            let target = dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &props)?;
            let renderer: IPdfRendererNative = PdfCreateRenderer(&self.gpu.dxgi)?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.Clear(Some(&white));
            let drawn = renderer.RenderPageToDeviceContext(&page, &dc, Some(&PDF_RENDER_PARAMS { DestinationWidth: w, DestinationHeight: h, BackgroundColor: D2D_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, ..Default::default() }));
            dc.EndDraw(None, None)?;
            dc.SetTarget(None);
            drawn?;
            Ok(target)
        }
    }
}

impl Pages {
    pub fn tall(&self) -> f32 {
        self.count as f32 * (self.each + GAP) - GAP
    }

    /// Draws the pages in sight; those not drawn yet are asked for, and
    /// show as blank sheets until they come.
    pub fn draw(&self, dc: &ID2D1DeviceContext, look: &Look, (w, h, head): (f32, f32, f32), by: f32) -> Result<()> {
        let step = self.each + GAP;
        let first = (by.max(0.0) / step) as u32;
        let last = ((by.max(0.0) + h) / step).min((self.count - 1) as f32) as u32;
        let drawn = lock(&self.drawn);
        let mut asked = lock(&self.asked);
        asked.retain(|n| !drawn.contains_key(n) && n.abs_diff(first) <= KEEP);
        for n in first..=last {
            let y = head + n as f32 * step - by;
            // SAFETY: drawing calls on a context in use, with our own objects.
            unsafe {
                if let Some(b) = drawn.get(&n) {
                    let s = b.GetSize();
                    let k = (w / s.width).min(self.each / s.height);
                    let (pw, ph) = (s.width * k, s.height * k);
                    dc.DrawBitmap(b, Some(&rect((w - pw) / 2.0, y + (self.each - ph) / 2.0, pw, ph)), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                } else {
                    dc.FillRectangle(&rect(0.0, y, w, self.each), &brush(dc, look.raise, 1.0)?);
                    if asked.insert(n) {
                        let _ = self.want.send(n);
                    }
                }
            }
        }
        Ok(())
    }
}
