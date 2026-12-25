//! What the designs are drawn with: a [`Kit`] makes text, shapes, gradients
//! and [`Plate`]s (parts drawn once and kept as pictures), and a [`Pen`] puts
//! them on the screen. All of it in the design's own units, [`View`] saying
//! how many pixels one is.

use nightsky_paint::{colour, rect};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::{Matrix3x2, Matrix4x4, Vector2};

use crate::fonts::{self, Face};
use crate::path::{self, Step};
use crate::wall::Light;

/// The screen in the designs' units. They were drawn at 1280 by 800: a screen
/// of another shape has more of one of them, never less.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub w: f32,
    pub h: f32,
    /// Pixels to one unit.
    pub u: f32,
    pub px: (u32, u32),
}

impl View {
    /// `narrow` is how few units across the design can do with on a screen
    /// that stands upright.
    pub fn new(px: (u32, u32), narrow: f32) -> View {
        let (w, h) = (px.0.max(1) as f32, px.1.max(1) as f32);
        let wide = if w < h { narrow } else { 1280.0 };
        let u = (w / wide).min(h / 800.0);
        View { w: w / u, h: h / u, u, px }
    }
    pub fn cx(&self) -> f32 {
        self.w * 0.5
    }
    pub fn cy(&self) -> f32 {
        self.h * 0.5
    }
    pub fn upright(&self) -> bool {
        self.w < self.h
    }
}

pub struct Kit {
    pub view: View,
    pub factory: ID2D1Factory1,
    /// Plates are made with this one, so the caller's context is left alone.
    dc: ID2D1DeviceContext,
    write: IDWriteFactory,
    ours: Option<IDWriteFontCollection>,
    system: IDWriteFontCollection,
    /// The one brush every plain colour is drawn with.
    solid: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle1,
    /// The wallpaper that stands in for the design's own scene.
    pub under: Option<Light>,
}

/// Text laid out on one line, or by `lay` on several.
#[derive(Clone)]
pub struct Words {
    layout: IDWriteTextLayout,
    pub w: f32,
    /// From the line box's top down to the layout's own.
    drop: f32,
    /// And down to where the letters stand.
    stand: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Left,
    Middle,
    Right,
}

/// A part of the picture, drawn once: a bitmap and where it belongs.
#[derive(Clone)]
pub struct Plate {
    pub bmp: ID2D1Bitmap1,
    /// Its left top corner in whole pixels, and its size.
    at: (f32, f32),
    size: (f32, f32),
    u: f32,
}

/// Many copies of a few small pictures, on a grid.
pub struct Tiles {
    bmp: Plate,
    batch: ID2D1SpriteBatch,
    cell: (f32, f32),
    wide: u32,
    tall: u32,
    at: Vec<D2D_RECT_F>,
    from: Vec<D2D_RECT_U>,
    ink: Vec<D2D1_COLOR_F>,
    sent: bool,
}

impl Tiles {
    pub fn clear(&mut self) {
        self.at.clear();
        self.from.clear();
        self.ink.clear();
        self.sent = false;
    }
    /// Picture `i` at a place on the grid, in a colour.
    pub fn add(&mut self, i: usize, (x, y): (usize, usize), rgb: u32, a: f32) {
        let u = self.bmp.u;
        let (l, t) = (x as f32 * self.cell.0, y as f32 * self.cell.1);
        self.at.push(D2D_RECT_F { left: l, top: t, right: l + self.wide as f32 / u, bottom: t + self.tall as f32 / u });
        let from = i as u32 * self.wide;
        self.from.push(D2D_RECT_U { left: from, top: 0, right: from + self.wide, bottom: self.tall });
        self.ink.push(colour(rgb, a));
    }
}

#[derive(Clone, Copy)]
pub enum Paint<'a> {
    Rgb(u32, f32),
    Brush(&'a ID2D1Brush),
}

impl From<u32> for Paint<'_> {
    fn from(rgb: u32) -> Self {
        Paint::Rgb(rgb, 1.0)
    }
}
impl From<(u32, f32)> for Paint<'_> {
    fn from((rgb, a): (u32, f32)) -> Self {
        Paint::Rgb(rgb, a)
    }
}
impl<'a> From<&'a ID2D1Brush> for Paint<'a> {
    fn from(b: &'a ID2D1Brush) -> Self {
        Paint::Brush(b)
    }
}

/// How a run of text is set, in CSS's terms.
#[derive(Clone, Copy)]
pub struct Type {
    pub face: Face,
    pub size: f32,
    pub line: f32,
    pub spacing: f32,
}

pub const fn ty(face: Face, size: f32, line: f32) -> Type {
    Type { face, size, line, spacing: 0.0 }
}

impl Type {
    pub const fn spaced(self, spacing: f32) -> Type {
        Type { spacing, ..self }
    }
}

fn picture_of(options: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0, dpiY: 96.0, bitmapOptions: options, ..Default::default() }
}

impl Kit {
    pub fn new(dc: &ID2D1DeviceContext, view: View) -> Result<Kit> {
        // SAFETY: plain calls on the caller's device; it owns none of what is made.
        unsafe {
            let device = dc.GetDevice()?;
            let factory: ID2D1Factory1 = device.GetFactory()?.cast()?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let (write, ours, system) = fonts::all()?;
            let solid = dc.CreateSolidColorBrush(&colour(0, 1.0), None)?;
            let round = factory.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES1 { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 10.0, ..Default::default() }, None)?;
            Ok(Kit { view, ours, factory, dc, write, system, solid, round, under: None })
        }
    }

    pub fn pen<'a>(&'a self, dc: &'a ID2D1DeviceContext, base: Matrix3x2) -> Pen<'a> {
        let u = self.view.u;
        Pen { kit: self, dc, m: Matrix3x2::scale(u, u) * base, a: 1.0 }
    }

    // ---- text

    fn format(&self, face: Face, size: f32) -> Result<IDWriteTextFormat> {
        let (family, collection) = fonts::find(face, self.ours.as_ref(), &self.system);
        // SAFETY: plain calls with our own strings.
        unsafe {
            let f = self.write.CreateTextFormat(&HSTRING::from(family), collection, DWRITE_FONT_WEIGHT(face.weight), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH(face.stretch), size, w!("en-us"))?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(f)
        }
    }

    fn lay(&self, text: &str, t: Type, most: Option<f32>) -> Result<Words> {
        let units: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: the letters outlive the call, which copies them; the rest are
        // plain calls that fill our own structs.
        unsafe {
            let format = self.format(t.face, t.size)?;
            if most.is_some() {
                let sign = self.write.CreateEllipsisTrimmingSign(&format)?;
                format.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &sign)?;
            }
            let layout = self.write.CreateTextLayout(&units, &format, most.unwrap_or(100_000.0).max(1.0), 10_000.0)?;
            let all = DWRITE_TEXT_RANGE { startPosition: 0, length: units.len() as u32 };
            let one = layout.cast::<IDWriteTextLayout1>()?;
            one.SetPairKerning(true, all)?;
            if t.spacing != 0.0 {
                one.SetCharacterSpacing(0.0, t.spacing, 0.0, all)?;
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let mut lines = [DWRITE_LINE_METRICS::default(); 1];
            let mut n = 0;
            layout.GetLineMetrics(Some(&mut lines), &mut n)?;
            // CSS centres the font's own ascent and descent in the line's
            // height, by the first font asked for, whichever drew the letters.
            let (up, down) = self.rise(&format).unwrap_or((lines[0].baseline, lines[0].height - lines[0].baseline));
            let stand = (t.line - (up + down)) * 0.5 + up;
            Ok(Words { layout, w: m.widthIncludingTrailingWhitespace.min(most.unwrap_or(f32::MAX)), drop: stand - lines[0].baseline, stand })
        }
    }

    /// The font's ascent and descent at its size, as a browser rounds them on
    /// a screen of this many pixels to a unit.
    fn rise(&self, format: &IDWriteTextFormat) -> Option<(f32, f32)> {
        // SAFETY: plain calls on our own format; `m` is ours.
        unsafe {
            let c = format.GetFontCollection().ok()?;
            let mut name = [0u16; 64];
            format.GetFontFamilyName(&mut name).ok()?;
            let (mut i, mut there) = (0, false.into());
            c.FindFamilyName(windows::core::PCWSTR(name.as_ptr()), &mut i, &mut there).ok()?;
            if !there.as_bool() {
                return None;
            }
            let font = c.GetFontFamily(i).ok()?.GetFirstMatchingFont(format.GetFontWeight(), format.GetFontStretch(), format.GetFontStyle()).ok()?;
            let mut m = DWRITE_FONT_METRICS::default();
            font.GetMetrics(&mut m);
            let k = format.GetFontSize() / m.designUnitsPerEm.max(1) as f32;
            let whole = |v: u16| (v as f32 * k * self.view.u).round() / self.view.u;
            Some((whole(m.ascent), whole(m.descent)))
        }
    }

    pub fn words(&self, text: &str, t: Type) -> Result<Words> {
        self.lay(text, t, None)
    }

    /// The same, ending in "…" where it would pass `most`.
    pub fn cut(&self, text: &str, t: Type, most: f32) -> Result<Words> {
        self.lay(text, t, Some(most))
    }

    /// As large as it is asked for if that fits `most`, or smaller down to six
    /// tenths, and only then ending in "…".
    pub fn fitted(&self, text: &str, t: Type, most: f32) -> Result<Words> {
        let whole = self.words(text, t)?;
        if whole.w <= most {
            return Ok(whole);
        }
        let k = (most / whole.w * 0.995).max(0.6);
        self.cut(text, Type { size: t.size * k, spacing: t.spacing * k, ..t }, most)
    }

    // ---- shapes and brushes

    pub fn path(&self, d: &str) -> Result<ID2D1PathGeometry1> {
        self.shape(&path::read(d))
    }

    pub fn shape(&self, steps: &[Step]) -> Result<ID2D1PathGeometry1> {
        let v = |x: f32, y: f32| Vector2 { X: x, Y: y };
        // SAFETY: builds our own geometry; every struct handed over is a local.
        unsafe {
            let g = self.factory.CreatePathGeometry()?;
            let s = g.Open()?;
            // As SVG fills by default.
            s.SetFillMode(D2D1_FILL_MODE_WINDING);
            let (mut open, mut from) = (false, v(0.0, 0.0));
            for step in steps {
                if !open && !matches!(step, Step::Move(..) | Step::Close) {
                    s.BeginFigure(from, D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                }
                match *step {
                    Step::Move(x, y) => {
                        if open {
                            s.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        from = v(x, y);
                        s.BeginFigure(from, D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    Step::Line(x, y) => s.AddLine(v(x, y)),
                    Step::Quad(a, b, x, y) => s.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: v(a, b), point2: v(x, y) }),
                    Step::Cubic(a, b, c, d, x, y) => s.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(a, b), point2: v(c, d), point3: v(x, y) }),
                    Step::Arc(rx, ry, turn, long, clockwise, x, y) => s.AddArc(&D2D1_ARC_SEGMENT {
                        point: v(x, y),
                        size: D2D_SIZE_F { width: rx, height: ry },
                        rotationAngle: turn,
                        sweepDirection: if clockwise { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                        arcSize: if long { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    }),
                    Step::Close => {
                        if open {
                            s.EndFigure(D2D1_FIGURE_END_CLOSED);
                        }
                        open = false;
                    }
                }
            }
            if open {
                s.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            s.Close()?;
            Ok(g)
        }
    }

    /// A line's shape ready made, for one that is drawn every frame.
    pub fn made(&self, g: &ID2D1PathGeometry1, line: f32, style: Option<&ID2D1StrokeStyle1>) -> Result<ID2D1GeometryRealization> {
        // SAFETY: plain calls with live objects.
        unsafe {
            let dc: ID2D1DeviceContext1 = self.dc.cast()?;
            dc.CreateStrokedGeometryRealization(g, 0.1 / self.view.u, line, style.map(|s| -> &ID2D1StrokeStyle { s.into() }))
        }
    }

    /// The same for a shape filled in.
    pub fn made_full(&self, g: &ID2D1PathGeometry1) -> Result<ID2D1GeometryRealization> {
        // SAFETY: as above.
        unsafe { self.dc.cast::<ID2D1DeviceContext1>()?.CreateFilledGeometryRealization(g, 0.1 / self.view.u) }
    }

    /// The box a shape fills: x, y, w, h.
    pub fn bounds(&self, g: &ID2D1PathGeometry1) -> Result<(f32, f32, f32, f32)> {
        // SAFETY: as above.
        let r = unsafe { g.GetBounds(None)? };
        Ok((r.left, r.top, r.right - r.left, r.bottom - r.top))
    }

    fn stops(&self, stops: &[(f32, u32, f32)]) -> Result<ID2D1GradientStopCollection> {
        let list: Vec<_> = stops.iter().map(|&(position, rgb, a)| D2D1_GRADIENT_STOP { position, color: colour(rgb, a) }).collect();
        // SAFETY: the stops outlive the call.
        unsafe {
            self.dc
                .CreateGradientStopCollection(&list, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_16BPC_FLOAT, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED)?
                .cast()
        }
    }

    /// A gradient from one point to another; stops are (place, colour, alpha).
    pub fn linear(&self, from: (f32, f32), to: (f32, f32), stops: &[(f32, u32, f32)]) -> Result<ID2D1Brush> {
        let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: from.0, Y: from.1 }, endPoint: Vector2 { X: to.0, Y: to.1 } };
        // SAFETY: a brush of our own device.
        unsafe { self.dc.CreateLinearGradientBrush(&p, None, &self.stops(stops)?)?.cast() }
    }

    pub fn radial(&self, at: (f32, f32), (rx, ry): (f32, f32), stops: &[(f32, u32, f32)]) -> Result<ID2D1Brush> {
        let p = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: Vector2 { X: at.0, Y: at.1 }, gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 }, radiusX: rx, radiusY: ry };
        // SAFETY: a brush of our own device.
        unsafe { self.dc.CreateRadialGradientBrush(&p, None, &self.stops(stops)?)?.cast() }
    }

    /// A dashed line; the lengths are in the line's widths.
    pub fn dashes(&self, dashes: &[f32]) -> Result<ID2D1StrokeStyle1> {
        let p = D2D1_STROKE_STYLE_PROPERTIES1 { startCap: D2D1_CAP_STYLE_FLAT, endCap: D2D1_CAP_STYLE_FLAT, dashCap: D2D1_CAP_STYLE_FLAT, lineJoin: D2D1_LINE_JOIN_MITER, miterLimit: 10.0, dashStyle: D2D1_DASH_STYLE_CUSTOM, ..Default::default() };
        // SAFETY: the lengths outlive the call.
        unsafe { self.factory.CreateStrokeStyle(&p, Some(dashes)) }
    }

    // ---- pictures

    fn target(&self, w: f32, h: f32) -> Result<ID2D1Bitmap1> {
        // SAFETY: a picture of our own device.
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: (w as u32).clamp(1, 16384), height: (h as u32).clamp(1, 16384) }, None, 0, &picture_of(D2D1_BITMAP_OPTIONS_TARGET)) }
    }

    /// Draws a part once, `bounds` being (x, y, w, h) in units.
    pub fn plate(&self, bounds: (f32, f32, f32, f32), draw: impl FnOnce(&Pen) -> Result<()>) -> Result<Plate> {
        self.plate_at(1.0, bounds, draw)
    }

    /// The same, with `finer` pixels to each of the screen's, for a part that
    /// is drawn larger than it stands.
    pub fn plate_at(&self, finer: f32, (x, y, w, h): (f32, f32, f32, f32), draw: impl FnOnce(&Pen) -> Result<()>) -> Result<Plate> {
        let u = self.view.u * finer;
        let (l, t) = ((x * u).floor(), (y * u).floor());
        let (r, b) = (((x + w) * u).ceil(), ((y + h) * u).ceil());
        let bmp = self.target(r - l, b - t)?;
        // SAFETY: draws into our own picture.
        unsafe {
            self.dc.SetTarget(&bmp);
            self.dc.BeginDraw();
            self.dc.Clear(None);
            let pen = Pen { kit: self, dc: &self.dc, m: Matrix3x2::scale(u, u) * Matrix3x2::translation(-l, -t), a: 1.0 };
            let drawn = draw(&pen);
            let ended = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            drawn.and(ended)?;
        }
        Ok(Plate { bmp, at: (l, t), size: (r - l, b - t), u })
    }

    /// Whether a wallpaper stands in for the design's own scene.
    pub fn over(&self) -> bool {
        self.under.is_some()
    }

    /// How much shade something here needs from the wallpaper, 0 to 1.
    pub fn shade(&self, x: f32, y: f32, w: f32, h: f32) -> f32 {
        let v = self.view;
        self.under.as_ref().map_or(0.0, |l| 0.4 + 0.6 * l.shade(x / v.w, y / v.h, w / v.w, h / v.h))
    }

    /// A plate of light text. Over a wallpaper it brings its own shade, in the
    /// shape of the letters: `thin` ones throw little by themselves, and need
    /// it several times over.
    pub fn lettering(&self, thin: bool, bounds: (f32, f32, f32, f32), draw: impl FnOnce(&Pen) -> Result<()>) -> Result<Plate> {
        let text = self.plate(bounds, draw)?;
        if !self.over() {
            return Ok(text);
        }
        let (x, y, w, h) = bounds;
        let (wide, close) = (self.shadow(&text, if thin { 32.0 } else { 44.0 })?, self.shadow(&text, 12.0)?);
        let a = self.shade(x, y, w, h);
        self.plate((x - 68.0, y - 68.0, w + 136.0, h + 136.0), |p| {
            (0..if thin { 6 } else { 2 }).for_each(|_| p.faded(a * 0.9).plate(&wide));
            (0..if thin { 3 } else { 1 }).for_each(|_| p.faded(a * 0.7).plate(&close));
            p.plate(&text);
            Ok(())
        })
    }

    /// `plate` softened by CSS's blur radius, with room for the softness.
    pub fn blurred(&self, plate: &Plate, radius: f32) -> Result<Plate> {
        self.softened(plate, radius, false)
    }

    /// The dark a plate throws, softened alike.
    pub fn shadow(&self, plate: &Plate, radius: f32) -> Result<Plate> {
        self.softened(plate, radius, true)
    }

    fn softened(&self, plate: &Plate, radius: f32, dark: bool) -> Result<Plate> {
        let sigma = radius * 0.5 * plate.u;
        let room = (sigma * 3.0).ceil();
        let size = (plate.size.0 + room * 2.0, plate.size.1 + room * 2.0);
        let bmp = self.target(size.0, size.1)?;
        // SAFETY: draws into our own picture.
        unsafe {
            let (kind, soft) = if dark { (&CLSID_D2D1Shadow, D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0) } else { (&CLSID_D2D1GaussianBlur, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0) };
            let blur = self.dc.CreateEffect(kind)?;
            blur.SetInput(0, &plate.bmp, true);
            blur.SetValue(soft as u32, D2D1_PROPERTY_TYPE_FLOAT, &sigma.to_ne_bytes())?;
            self.dc.SetTarget(&bmp);
            self.dc.BeginDraw();
            self.dc.Clear(None);
            self.dc.SetTransform(&Matrix3x2::translation(room, room));
            self.dc.DrawImage(&blur.GetOutput()?, None, None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            let ended = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            ended?;
        }
        Ok(Plate { bmp, at: (plate.at.0 - room, plate.at.1 - room), size, u: plate.u })
    }

    /// Small pictures in a row, each `cell` units, for thousands of them to be
    /// drawn at once; `most` is how many at the start.
    pub fn tiles(&self, cell: (f32, f32), count: usize, most: usize, draw: impl Fn(&Pen, usize) -> Result<()>) -> Result<Tiles> {
        let (w, h) = ((cell.0 * self.view.u).ceil() + 2.0, (cell.1 * self.view.u).ceil() + 2.0);
        // Two empty pixels between neighbours, so none shows at another's edge.
        let bmp = self.plate((0.0, 0.0, w * count as f32 / self.view.u, h / self.view.u), |p| {
            for i in 0..count {
                draw(&p.shift(i as f32 * w / self.view.u, 0.0), i)?;
            }
            Ok(())
        })?;
        // SAFETY: plain call on our own context.
        let batch = unsafe { self.dc.cast::<ID2D1DeviceContext3>()?.CreateSpriteBatch()? };
        Ok(Tiles { bmp, batch, cell, wide: w as u32, tall: h as u32, at: Vec::with_capacity(most), from: Vec::with_capacity(most), ink: Vec::with_capacity(most), sent: false })
    }

    /// Premultiplied BGRA pixels as a picture, or nothing when they can't be one.
    pub fn upload(&self, p: &crate::Pixels) -> Option<ID2D1Bitmap1> {
        if !p.sound() {
            return None;
        }
        // SAFETY: `sound` says there are `h` rows of `w` four-byte pixels.
        unsafe { self.dc.CreateBitmap(D2D_SIZE_U { width: p.w, height: p.h }, Some(p.bgra.as_ptr().cast()), p.w * 4, &picture_of(D2D1_BITMAP_OPTIONS_NONE)).ok() }
    }

    /// The pixels of a plate.
    pub fn read(&self, plate: &Plate) -> Result<crate::Pixels> {
        let (w, h) = (plate.size.0 as u32, plate.size.1 as u32);
        // SAFETY: copies the picture to one the processor may read; each row is
        // read inside the mapping, which lasts until Unmap.
        unsafe {
            let copy = self.dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, None, 0, &picture_of(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
            copy.CopyFromBitmap(None, &plate.bmp, None)?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut bgra = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                bgra.extend_from_slice(std::slice::from_raw_parts(map.bits.add((y * map.pitch) as usize), (w * 4) as usize));
            }
            copy.Unmap()?;
            Ok(crate::Pixels { w, h, bgra })
        }
    }

    /// A plate as a brush, laid where it belongs, for pieces of it to be filled.
    pub fn skin(&self, plate: &Plate) -> Result<ID2D1BitmapBrush1> {
        let p = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
        let k = 1.0 / plate.u;
        // SAFETY: a brush of our own device.
        unsafe {
            let brush = self.dc.CreateBitmapBrush(&plate.bmp, Some(&p), None)?;
            brush.SetTransform(&Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: plate.at.0 * k, M32: plate.at.1 * k });
            Ok(brush)
        }
    }

    pub fn wrapping_brush(&self, plate: &Plate) -> Result<ID2D1BitmapBrush1> {
        let p = D2D1_BITMAP_BRUSH_PROPERTIES1 { extendModeX: D2D1_EXTEND_MODE_WRAP, extendModeY: D2D1_EXTEND_MODE_WRAP, interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR };
        // SAFETY: a brush of our own device.
        unsafe { self.dc.CreateBitmapBrush(&plate.bmp, Some(&p), None) }
    }
}

/// Draws in the design's units. A pen is small and copied freely: `shift`,
/// `scaled` and the others give one that draws elsewhere.
#[derive(Clone, Copy)]
pub struct Pen<'a> {
    pub kit: &'a Kit,
    pub dc: &'a ID2D1DeviceContext,
    pub m: Matrix3x2,
    pub a: f32,
}

impl<'a> Pen<'a> {
    pub fn with(self, m: Matrix3x2) -> Pen<'a> {
        Pen { m: m * self.m, ..self }
    }
    pub fn shift(self, x: f32, y: f32) -> Pen<'a> {
        self.with(Matrix3x2::translation(x, y))
    }
    /// Larger or smaller about a point.
    pub fn scaled(self, k: f32, x: f32, y: f32) -> Pen<'a> {
        self.stretched(k, k, x, y)
    }
    pub fn stretched(self, kx: f32, ky: f32, x: f32, y: f32) -> Pen<'a> {
        self.with(Matrix3x2::translation(-x, -y) * Matrix3x2::scale(kx, ky) * Matrix3x2::translation(x, y))
    }
    /// Turned clockwise about a point, in degrees.
    pub fn turned(self, degrees: f32, x: f32, y: f32) -> Pen<'a> {
        let (s, c) = degrees.to_radians().sin_cos();
        self.with(Matrix3x2::translation(-x, -y) * Matrix3x2 { M11: c, M12: s, M21: -s, M22: c, M31: 0.0, M32: 0.0 } * Matrix3x2::translation(x, y))
    }
    pub fn faded(self, a: f32) -> Pen<'a> {
        Pen { a: self.a * a.clamp(0.0, 1.0), ..self }
    }

    fn ready<R>(&self, paint: Paint, draw: impl FnOnce(&ID2D1Brush) -> R) -> R {
        // SAFETY: sets our own brush and the transform; no pointers are kept.
        unsafe {
            self.dc.SetTransform(&self.m);
            match paint {
                Paint::Rgb(rgb, a) => {
                    self.kit.solid.SetColor(&colour(rgb, a * self.a));
                    draw(&self.kit.solid)
                }
                Paint::Brush(b) => {
                    b.SetOpacity(self.a);
                    draw(b)
                }
            }
        }
    }

    pub fn rect<'p>(&self, x: f32, y: f32, w: f32, h: f32, paint: impl Into<Paint<'p>>) {
        // SAFETY: draws with live objects, as in all of these.
        self.ready(paint.into(), |b| unsafe { self.dc.FillRectangle(&rect(x, y, w, h), b) });
    }
    pub fn round_rect<'p>(&self, x: f32, y: f32, w: f32, h: f32, r: f32, paint: impl Into<Paint<'p>>) {
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(x, y, w, h), radiusX: r, radiusY: r }, b) });
    }
    /// A border of `line` inside the box, as CSS draws one.
    #[allow(clippy::too_many_arguments)]
    pub fn frame<'p>(&self, x: f32, y: f32, w: f32, h: f32, r: f32, line: f32, paint: impl Into<Paint<'p>>) {
        let (i, r) = (line * 0.5, (r - line * 0.5).max(0.0));
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(x + i, y + i, w - line, h - line), radiusX: r, radiusY: r }, b, line, None) });
    }
    pub fn circle<'p>(&self, x: f32, y: f32, r: f32, paint: impl Into<Paint<'p>>) {
        self.oval(x, y, r, r, paint);
    }
    pub fn oval<'p>(&self, x: f32, y: f32, rx: f32, ry: f32, paint: impl Into<Paint<'p>>) {
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: rx, radiusY: ry }, b) });
    }
    pub fn ring<'p>(&self, x: f32, y: f32, r: f32, line: f32, style: Option<&ID2D1StrokeStyle1>, paint: impl Into<Paint<'p>>) {
        let style = style.map(|s| s.into());
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r }, b, line, style) });
    }
    pub fn oval_line<'p>(&self, x: f32, y: f32, (rx, ry): (f32, f32), line: f32, paint: impl Into<Paint<'p>>) {
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: rx, radiusY: ry }, b, line, None) });
    }
    pub fn line<'p>(&self, from: (f32, f32), to: (f32, f32), line: f32, paint: impl Into<Paint<'p>>) {
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.DrawLine(Vector2 { X: from.0, Y: from.1 }, Vector2 { X: to.0, Y: to.1 }, b, line, None) });
    }
    pub fn fill<'p>(&self, g: &ID2D1PathGeometry1, paint: impl Into<Paint<'p>>) {
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.FillGeometry(g, b, None) });
    }
    pub fn stroke<'p>(&self, g: &ID2D1PathGeometry1, line: f32, paint: impl Into<Paint<'p>>) {
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.DrawGeometry(g, b, line, None) });
    }
    /// A line with round ends and corners.
    pub fn brushed<'p>(&self, g: &ID2D1PathGeometry1, line: f32, paint: impl Into<Paint<'p>>) {
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.DrawGeometry(g, b, line, &self.kit.round) });
    }

    /// A shape made by [`Kit::made`].
    pub fn put<'p>(&self, g: &ID2D1GeometryRealization, paint: impl Into<Paint<'p>>) {
        if let Ok(dc) = self.dc.cast::<ID2D1DeviceContext1>() {
            // SAFETY: as above.
            self.ready(paint.into(), |b| unsafe { dc.DrawGeometryRealization(g, b) });
        }
    }

    /// What `draw` draws as one picture, `a` as strong.
    pub fn as_one<R>(&self, a: f32, draw: impl FnOnce() -> R) -> R {
        let v = self.kit.view;
        // SAFETY: the push has its pop, and the struct no brush.
        unsafe {
            self.dc.SetTransform(&self.m);
            self.dc.PushLayer(&D2D1_LAYER_PARAMETERS1 { contentBounds: rect(0.0, 0.0, v.w, v.h), maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED, maskTransform: Matrix3x2::identity(), opacity: a, ..Default::default() }, None);
            let r = draw();
            self.dc.PopLayer();
            r
        }
    }

    /// What `draw` draws, as strong at each place as `mask` is there.
    pub fn masked(&self, x: f32, y: f32, w: f32, h: f32, mask: &ID2D1Brush, draw: impl FnOnce()) {
        // SAFETY: every push has its pop; the brush is borrowed by the struct
        // for the call only and given back after.
        unsafe {
            self.dc.SetTransform(&self.m);
            let mut p = D2D1_LAYER_PARAMETERS1 { contentBounds: rect(x, y, w, h), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, maskTransform: Matrix3x2::identity(), opacity: 1.0, opacityBrush: std::mem::ManuallyDrop::new(Some(mask.clone())), ..Default::default() };
            self.dc.PushLayer(&p, None);
            std::mem::ManuallyDrop::drop(&mut p.opacityBrush);
            draw();
            self.dc.PopLayer();
        }
    }

    /// One line of text, `x` being its left, middle or right, `y` the top of
    /// its line.
    pub fn words<'p>(&self, t: &Words, side: Side, x: f32, y: f32, paint: impl Into<Paint<'p>>) {
        let x = match side {
            Side::Left => x,
            Side::Middle => x - t.w * 0.5,
            Side::Right => x - t.w,
        };
        // SAFETY: as above.
        self.ready(paint.into(), |b| unsafe { self.dc.DrawTextLayout(Vector2 { X: x, Y: y + t.drop }, &t.layout, b, D2D1_DRAW_TEXT_OPTIONS_NONE) });
    }

    /// The same with `y` where its letters stand, as SVG has it.
    pub fn on_line<'p>(&self, t: &Words, side: Side, x: f32, y: f32, paint: impl Into<Paint<'p>>) {
        self.words(t, side, x, y - t.stand, paint);
    }

    /// The screen covered with a brush that repeats, `m` going from its
    /// pixels to units.
    pub fn tiled(&self, brush: &ID2D1BitmapBrush1, m: Matrix3x2, w: f32, h: f32) {
        // SAFETY: as above.
        unsafe {
            brush.SetTransform(&m);
            brush.SetOpacity(self.a);
            self.dc.SetTransform(&self.m);
            self.dc.FillRectangle(&rect(0.0, 0.0, w, h), brush);
        }
    }

    /// Takes away what's drawn in a shape: it's see-through after.
    pub fn clear(&self, g: &ID2D1PathGeometry1) {
        self.without(|b| unsafe { self.dc.FillGeometry(g, b, None) });
    }
    pub fn clear_circle(&self, x: f32, y: f32, r: f32) {
        let e = D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r };
        self.without(|b| unsafe { self.dc.FillEllipse(&e, b) });
    }
    fn without(&self, draw: impl FnOnce(&ID2D1Brush)) {
        // SAFETY: nothing itself, copied over what's there; then as before.
        unsafe {
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
            self.ready(Paint::Rgb(0, 0.0), draw);
            self.dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
    }

    /// A plate where it belongs.
    pub fn plate(&self, p: &Plate) {
        if self.a <= 0.0 {
            return;
        }
        let k = 1.0 / p.u;
        // Whole pixels stay whole ones: the transform is put together by hand
        // so that a plate that hasn't moved isn't softened by rounding.
        let mut m = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: p.at.0 * k, M32: p.at.1 * k } * self.m;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        if near(m.M11, 1.0) && near(m.M22, 1.0) && near(m.M12, 0.0) && near(m.M21, 0.0) {
            (m.M11, m.M22, m.M12, m.M21) = (1.0, 1.0, 0.0, 0.0);
            for v in [&mut m.M31, &mut m.M32] {
                if (*v - v.round()).abs() < 0.02 {
                    *v = v.round();
                }
            }
        }
        // SAFETY: as above.
        unsafe {
            self.dc.SetTransform(&m);
            self.dc.DrawBitmap(&p.bmp, None, self.a, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
        }
    }

    /// All the tiles set, in one go.
    pub fn tiles(&self, t: &mut Tiles) {
        let Ok(dc) = self.dc.cast::<ID2D1DeviceContext3>() else { return };
        let n = t.at.len() as u32;
        // SAFETY: the three lists are one length and outlive the calls, which
        // copy them. Sprites are only drawn without antialiasing.
        unsafe {
            let have = t.batch.GetSpriteCount();
            let (f, u, c) = (size_of::<D2D_RECT_F>() as u32, size_of::<D2D_RECT_U>() as u32, size_of::<D2D1_COLOR_F>() as u32);
            if !t.sent {
                let old = n.min(have);
                let _ = t.batch.SetSprites(0, old, Some(t.at.as_ptr()), Some(t.from.as_ptr()), Some(t.ink.as_ptr()), None, f, u, c, 0);
                if n > have {
                    let o = old as usize;
                    let _ = t.batch.AddSprites(n - have, t.at[o..].as_ptr(), Some(t.from[o..].as_ptr()), Some(t.ink[o..].as_ptr()), None, f, u, c, 0);
                }
                t.sent = true;
            }
            let was = self.dc.GetAntialiasMode();
            self.dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            self.dc.SetTransform(&self.m);
            dc.DrawSpriteBatch(&t.batch, 0, n, &t.bmp.bmp, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_SPRITE_OPTIONS_NONE);
            self.dc.SetAntialiasMode(was);
        }
    }

    /// A part of a plate, that part made `ky` as tall about its own middle.
    pub fn plate_part(&self, p: &Plate, (x, y, w, h): (f32, f32, f32, f32), ky: f32) {
        let u = p.u;
        let src = rect(x * u - p.at.0, y * u - p.at.1, w * u, h * u);
        let tall = h * ky;
        // SAFETY: as above.
        unsafe {
            self.dc.SetTransform(&self.m);
            self.dc.DrawBitmap(&p.bmp, Some(&rect(x, y + (h - tall) * 0.5, w, tall)), self.a, D2D1_INTERPOLATION_MODE_LINEAR, Some(&src), None);
        }
    }

    /// A plate through a perspective: `m` goes from the plate's units to ours.
    pub fn plate_in_space(&self, p: &Plate, source: (f32, f32, f32, f32), m: &Matrix4x4) {
        let (x, y, w, h) = source;
        let u = p.u;
        let src = rect(x * u - p.at.0, y * u - p.at.1, w * u, h * u);
        // SAFETY: as above.
        unsafe {
            self.dc.SetTransform(&self.m);
            self.dc.DrawBitmap(&p.bmp, Some(&rect(x, y, w, h)), self.a, D2D1_INTERPOLATION_MODE_LINEAR, Some(&src), Some(m));
        }
    }

    /// A picture over a box.
    pub fn picture(&self, bmp: &ID2D1Bitmap1, x: f32, y: f32, w: f32, h: f32) {
        // SAFETY: as above.
        unsafe {
            self.dc.SetTransform(&self.m);
            self.dc.DrawBitmap(bmp, Some(&rect(x, y, w, h)), self.a, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
        }
    }

    /// One of our own SVGs, in its units.
    pub fn svg(&self, bytes: &[u8], w: f32, h: f32) -> Result<()> {
        // SAFETY: the stream has a copy of the bytes, which are the program's own.
        unsafe {
            let dc: ID2D1DeviceContext5 = self.dc.cast()?;
            let stream = SHCreateMemStream(Some(bytes)).ok_or_else(windows::core::Error::empty)?;
            let doc = dc.CreateSvgDocument(&stream, D2D_SIZE_F { width: w, height: h })?;
            if let Ok(root) = doc.GetRoot() {
                // It goes by the size given here, not by the one written in it.
                for name in [w!("width"), w!("height")] {
                    let _ = root.RemoveAttribute(name);
                }
            }
            self.dc.SetTransform(&self.m);
            dc.DrawSvgDocument(&doc);
            Ok(())
        }
    }

    pub fn clip<R>(&self, x: f32, y: f32, w: f32, h: f32, draw: impl FnOnce() -> R) -> R {
        // SAFETY: every push has its pop.
        unsafe {
            self.dc.SetTransform(&self.m);
            self.dc.PushAxisAlignedClip(&rect(x, y, w, h), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            let r = draw();
            self.dc.PopAxisAlignedClip();
            r
        }
    }
}
