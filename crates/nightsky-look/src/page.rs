//! A page: one file made ready to show, and how it's drawn. Pages are made
//! on threads of their own ([`load`]), as a disk can be slow and a picture
//! large; the window's thread only draws them.

use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_ROUNDED_RECT, ID2D1Bitmap1, ID2D1DeviceContext,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_RANGE, DWRITE_WORD_WRAPPING_EMERGENCY_BREAK, DWRITE_WORD_WRAPPING_WRAP, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::{HSTRING, Result};
use windows_numerics::Vector2;

use crate::code::{self, Open, Piece, Tone};
use crate::kind::{self, Kind, Lang, MOST_TEXT, count_words, size_words};
use crate::md::{self, Block, Style, Words};
use crate::paint::{Gpu, Look, brush, fit, metrics, rect};
use crate::{pdf, table};

/// The thing to preview.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    /// Where it is; empty for what has no place on a disk.
    pub path: String,
    pub name: String,
    pub folder: bool,
}

/// How much room there is, in DIPs, and how many pixels a DIP is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
}

/// Asks the window to draw again: something a page shows came in.
pub type Redraw = Arc<dyn Fn() + Send + Sync>;

/// What's known of a file, for its card: what, and what it is.
type Facts = Vec<(String, String)>;

/// The strip over a page with its name in.
pub const HEAD: f32 = 42.0;
/// Round a page's text.
const PAD: f32 = 20.0;
const CODE_SIZE: f32 = 13.0;
const CODE_ROW: f32 = 19.0;
const CARD: (f32, f32) = (500.0, 208.0);
/// The most rows of code laid out.
const MOST_ROWS: usize = 12_000;
const TABLE_ROWS: usize = 2_000;
const TABLE_COLUMNS: usize = 60;
const TABLE_ROW: f32 = 27.0;
/// A picture of more pixels than this isn't opened for a look.
const MOST_PIXELS: u64 = 400_000_000;

pub struct Page {
    pub name: String,
    /// What's said of it at the right: "4032 × 3024 · 3.1 MB".
    pub detail: String,
    /// The room it wants under its head, in DIPs.
    pub w: f32,
    pub h: f32,
    /// How wide and tall what it shows is: more than its room scrolls.
    pub wide: f32,
    pub tall: f32,
    body: Body,
}

struct Row {
    /// Its line's number, or 0 where a long line goes on.
    number: u32,
    text: String,
    pieces: Vec<Piece>,
}

/// A piece of a Markdown page, placed.
struct Laid {
    x: f32,
    y: f32,
    h: f32,
    layout: Option<IDWriteTextLayout>,
    deco: Deco,
}

#[derive(Clone, Copy, PartialEq)]
enum Deco {
    None,
    /// A bar at the left, for a quote.
    Bar,
    /// A plate behind, this wide.
    Plate(f32),
    /// A line, this long.
    Line(f32),
}

enum Body {
    Picture(ID2D1Bitmap1),
    Code { rows: Vec<Row>, gutter: f32, font: IDWriteTextFormat },
    Doc(Vec<Laid>),
    Table { rows: Vec<Vec<String>>, widths: Vec<f32>, right: Vec<bool>, font: IDWriteTextFormat, bold: IDWriteTextFormat },
    Pdf(pdf::Pages),
    Card { picture: Option<ID2D1Bitmap1>, lines: Facts, note: String },
}

// SAFETY: what's in it belongs to the shared device, whose factory takes
// calls from any thread, or is DirectWrite's, which does too. A page is made
// on one thread and then only used on the window's.
unsafe impl Send for Page {}

/// COM on this thread, for as long as it's held.
pub struct Com(bool);

impl Com {
    pub fn new(apartment: bool) -> Com {
        // SAFETY: joins this thread to COM; undone on drop.
        let hr = unsafe { CoInitializeEx(None, if apartment { COINIT_APARTMENTTHREADED } else { COINIT_MULTITHREADED }) };
        Com(hr.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: pairs with the call above, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// The file is only online: getting at what's in it would fetch it.
pub fn online_only(attributes: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

/// Makes `item`'s page and hands it over with `send`; a folder's is sent
/// again once it's counted. Gives up, silently, once `stop` is set.
pub fn load(gpu: &Gpu, look: &Look, item: &Item, room: Room, stop: &AtomicBool, redraw: Redraw, send: &dyn Fn(Page)) {
    let kind = if item.folder || item.path.is_empty() { Kind::Card } else { kind::of(&item.name_on_disk()) };
    // A PDF is read with calls that are waited for, which a window's kind of
    // thread mustn't do; the shell's pictures want just that kind.
    let _com = Com::new(kind != Kind::Pdf);
    let Ok(dc) = gpu.context() else { return };
    let meta = if item.path.is_empty() { None } else { std::fs::metadata(&item.path).ok() };
    if stop.load(Ordering::Relaxed) {
        return;
    }
    let away = meta.as_ref().is_some_and(|m| online_only(m.file_attributes()));
    let make = Make { gpu, look, item, room, dc: &dc, size: meta.as_ref().map_or(0, std::fs::Metadata::len), meta: meta.as_ref(), away };
    if item.folder && !away && meta.is_some() {
        // How much is in it comes a little later.
        let (lines, rest) = holds(Path::new(&item.path));
        if let Ok(p) = make.card(lines.clone(), "") {
            send(p);
        }
        let mut lines = lines;
        lines.extend(how_big(rest, stop));
        if !stop.load(Ordering::Relaxed)
            && let Ok(p) = make.card(lines, "")
        {
            send(p);
        }
        return;
    }
    let page = if away || make.size == 0 { None } else { make.page(kind, redraw) };
    let note = if away { "Only online. It isn't downloaded for a look" } else { "" };
    if let Some(p) = page.or_else(|| make.card(Vec::new(), note).ok())
        && !stop.load(Ordering::Relaxed)
    {
        send(p);
    }
}

impl Item {
    /// Its name with the ending, which Explorer may hide.
    fn name_on_disk(&self) -> String {
        Path::new(&self.path).file_name().map_or_else(|| self.name.clone(), |n| n.to_string_lossy().into_owned())
    }
}

struct Make<'a> {
    gpu: &'a Gpu,
    look: &'a Look,
    item: &'a Item,
    room: Room,
    dc: &'a ID2D1DeviceContext,
    size: u64,
    meta: Option<&'a std::fs::Metadata>,
    away: bool,
}

impl Make<'_> {
    fn page(&self, kind: Kind, redraw: Redraw) -> Option<Page> {
        match kind {
            Kind::Picture => self.picture(),
            Kind::Drawing => self.drawing().or_else(|| self.text(Lang::Tags)),
            Kind::Pdf => self.pdf(redraw),
            Kind::Markdown => self.markdown(),
            Kind::Json => self.text(Lang::Json),
            Kind::Table => self.table().or_else(|| self.text(Lang::Plain)),
            Kind::Text(lang) => self.text(lang),
            Kind::Maybe => {
                kind::text_of(&read(&self.item.path, 8192)?, true)?;
                self.text(Lang::Plain)
            }
            Kind::Card => None,
        }
    }

    fn made(&self, detail: String, size: (f32, f32), content: (f32, f32), body: Body) -> Page {
        Page { name: self.item.name.clone(), detail, w: size.0, h: size.1, wide: content.0, tall: content.1, body }
    }

    fn picture(&self) -> Option<Page> {
        let facts = nightsky_win::picture::facts(&self.item.path).ok()?;
        if u64::from(facts.width) * u64::from(facts.height) > MOST_PIXELS {
            return None;
        }
        let s = self.room.scale;
        // A pixel is a pixel until it doesn't fit; small ones aren't blown up.
        let (w, h) = fit(facts.width as f32 / s, facts.height as f32 / s, self.room.w, self.room.h);
        let px = ((w * s).round() as u32, (h * s).round() as u32);
        let d = nightsky_win::picture::decode_as(&self.item.path, nightsky_win::picture::Quality::Fast, |_, _| px).ok()?;
        let bitmap = self.gpu.bitmap(self.dc, &d.pixels, d.width, d.height).ok()?;
        let detail = format!("{} × {} · {}", facts.width, facts.height, size_words(self.size));
        Some(self.made(detail, (w.max(300.0), h.max(120.0)), (0.0, 0.0), Body::Picture(bitmap)))
    }

    /// An SVG, drawn once at the size it's shown.
    fn drawing(&self) -> Option<Page> {
        let bytes = read(&self.item.path, 4 << 20)?;
        let size = svg_size(&kind::text_of(&bytes, false)?)?;
        let (w, h) = size;
        // A drawing has no size of its own: it fills a good part of the room.
        let grow = (self.room.w * 0.8 / w).min(self.room.h * 0.8 / h);
        let (w, h) = (w * grow, h * grow);
        let bitmap = self.gpu.svg(&bytes, size, grow * self.room.scale).ok()?;
        Some(self.made(format!("SVG · {}", size_words(self.size)), (w.max(300.0), h.max(120.0)), (0.0, 0.0), Body::Picture(bitmap)))
    }

    fn pdf(&self, redraw: Redraw) -> Option<Page> {
        let pages = pdf::open(self.gpu, &self.item.path, self.size, self.room, redraw)?;
        let detail = format!("{} · {}", if pages.count == 1 { "1 page".into() } else { format!("{} pages", count_words(u64::from(pages.count))) }, size_words(self.size));
        let (w, h, tall) = (pages.w, pages.each, pages.tall());
        Some(self.made(detail, (w, h.min(self.room.h)), (0.0, tall), Body::Pdf(pages)))
    }

    /// The file's text, and whether it's only its start.
    fn words(&self) -> Option<(String, bool)> {
        let bytes = read(&self.item.path, MOST_TEXT)?;
        let cut = self.size > MOST_TEXT as u64;
        Some((kind::text_of(&bytes, cut)?, cut))
    }

    /// "340 lines · 12 KB", or how much of it is shown.
    fn how_much(&self, what: String, cut: bool) -> String {
        if cut { format!("The first {} of {}", size_words(MOST_TEXT as u64), size_words(self.size)) } else { format!("{what} · {}", size_words(self.size)) }
    }

    fn text(&self, lang: Lang) -> Option<Page> {
        let (text, cut) = self.words()?;
        let text = if lang == Lang::Json && !cut { code::tidy_json(&text) } else { None }.unwrap_or(text);
        let lines = text.lines().count().max(1);
        let detail = self.how_much(if lines == 1 { "1 line".into() } else { format!("{} lines", count_words(lines as u64)) }, cut);
        let font = self.gpu.font(&self.look.mono, 400, CODE_SIZE).ok()?;
        let one = self.gpu.measure("0000000000", &font).0 / 10.0;
        let gutter = (text.lines().count().max(10).to_string().len() as f32 + 1.0) * one + PAD;
        // As wide as its lines, within reason.
        let longest = text.lines().take(MOST_ROWS).map(|l| l.chars().count()).max().unwrap_or(0);
        let w = (gutter + longest as f32 * one + PAD * 2.0).clamp(560.0, self.room.w.clamp(560.0, 980.0));
        let letters = ((w - gutter - PAD) / one) as usize;
        let mut rows = Vec::new();
        let mut open = Open::Nothing;
        'all: for (n, line) in text.lines().enumerate() {
            let line = line.replace('\t', "    ");
            let (pieces, next) = code::line(&line, lang, open);
            open = next;
            let mut a = 0u32;
            for (k, (from, to)) in code::rows(&line, letters).into_iter().enumerate() {
                if rows.len() >= MOST_ROWS {
                    break 'all;
                }
                let b = a + line[from..to].encode_utf16().count() as u32;
                let pieces = pieces.iter().filter(|p| p.to > a && p.from < b).map(|p| Piece { from: p.from.max(a) - a, to: p.to.min(b) - a, tone: p.tone }).collect();
                rows.push(Row { number: if k == 0 { n as u32 + 1 } else { 0 }, text: line[from..to].to_string(), pieces });
                a = b;
            }
        }
        let tall = rows.len() as f32 * CODE_ROW + PAD;
        Some(self.made(detail, (w, tall.clamp(120.0, self.room.h)), (0.0, tall), Body::Code { rows, gutter, font }))
    }

    fn table(&self) -> Option<Page> {
        let (text, cut) = self.words()?;
        let mut rows = table::rows(&text, TABLE_ROWS + 1).0;
        let columns = rows.iter().map(Vec::len).max().filter(|n| *n > 1)?.min(TABLE_COLUMNS);
        let font = self.gpu.cut_font(&self.look.ui, 400, 13.0).ok()?;
        let bold = self.gpu.cut_font(&self.look.ui, 600, 13.0).ok()?;
        for r in &mut rows {
            r.resize(columns, String::new());
            for c in r.iter_mut().filter(|c| c.len() > 240) {
                *c = c.chars().take(60).collect::<String>() + "…";
            }
        }
        let filled = |c: usize| rows.iter().skip(1).take(50).map(move |r| &r[c]).filter(|t| !t.trim().is_empty());
        let right: Vec<bool> = (0..columns).map(|c| filled(c).next().is_some() && filled(c).all(|t| table::number(t))).collect();
        let widths: Vec<f32> = (0..columns).map(|c| rows.iter().take(60).enumerate().map(|(i, r)| self.gpu.measure(&r[c], if i == 0 { &bold } else { &font }).0).fold(30.0f32, f32::max).min(280.0) + 26.0).collect();
        let wide = widths.iter().sum::<f32>() + 10.0;
        let detail = self.how_much(if rows.len() > TABLE_ROWS { format!("The first {} rows", count_words(TABLE_ROWS as u64)) } else { format!("{} × {columns}", count_words(rows.len() as u64 - 1)) }, cut);
        let tall = rows.len() as f32 * TABLE_ROW + 8.0;
        let size = (wide.clamp(420.0, self.room.w.clamp(420.0, 1100.0)), tall.clamp(120.0, self.room.h));
        Some(self.made(detail, size, (wide, tall), Body::Table { rows, widths, right, font, bold }))
    }

    fn markdown(&self) -> Option<Page> {
        let (text, cut) = self.words()?;
        let blocks = md::blocks(&text, 1200);
        if blocks.is_empty() {
            return self.text(Lang::Plain);
        }
        let l = self.look;
        let w = self.room.w.min(740.0);
        let side = 34.0;
        let inner = w - side * 2.0;
        let mut y = 26.0;
        let mut out: Vec<Laid> = Vec::new();
        let line = |y: f32| Laid { x: side, y, h: 1.0, layout: None, deco: Deco::Line(inner) };
        let mut listing = false;
        for b in &blocks {
            // A little room after a list.
            if std::mem::replace(&mut listing, matches!(b, Block::Item(..))) && !listing {
                y += 8.0;
            }
            match b {
                Block::Heading(n, words) => {
                    let size = [25.0, 20.0, 17.0, 15.0, 14.0, 13.0][usize::from(n.saturating_sub(1)).min(5)];
                    if !out.is_empty() {
                        y += 10.0;
                    }
                    let layout = self.prose(words, size, 600, inner, l.ink)?;
                    let h = tall(&layout);
                    out.push(Laid { x: side, y, h, layout: Some(layout), deco: Deco::None });
                    y += h + 7.0;
                    if *n <= 2 {
                        out.push(line(y));
                        y += 13.0;
                    }
                }
                Block::Text(words) => {
                    let layout = self.prose(words, 14.0, 400, inner, l.ink)?;
                    let h = tall(&layout);
                    out.push(Laid { x: side, y, h, layout: Some(layout), deco: Deco::None });
                    y += h + 12.0;
                }
                Block::Item(deep, mark, words) => {
                    let x = side + 6.0 + f32::from(*deep) * 22.0;
                    let mark = self.prose(&Words { text: mark.clone(), styles: Vec::new() }, 14.0, 400, 40.0, l.accent)?;
                    out.push(Laid { x, y, h: 18.0, layout: Some(mark), deco: Deco::None });
                    let layout = self.prose(words, 14.0, 400, (inner - (x - side) - 24.0).max(80.0), l.ink)?;
                    let h = tall(&layout);
                    out.push(Laid { x: x + 24.0, y, h, layout: Some(layout), deco: Deco::None });
                    y += h + 5.0;
                }
                Block::Quote(words) => {
                    let layout = self.prose(words, 14.0, 400, inner - 18.0, l.soft)?;
                    let h = tall(&layout);
                    out.push(Laid { x: side + 18.0, y, h, layout: Some(layout), deco: Deco::Bar });
                    y += h + 14.0;
                }
                Block::Code(lang, lines) => {
                    let layout = self.snippet(lang, &lines.join("\n").replace('\t', "    "), inner - 28.0)?;
                    let h = tall(&layout);
                    out.push(Laid { x: side + 14.0, y: y + 11.0, h, layout: Some(layout), deco: Deco::Plate(inner) });
                    y += h + 36.0;
                }
                Block::Rule => {
                    out.push(line(y + 6.0));
                    y += 20.0;
                }
                Block::Table(rows) => {
                    let columns = rows.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 12);
                    let each = inner / columns as f32;
                    for (r, row) in rows.iter().enumerate() {
                        let mut h = 18.0f32;
                        let from = out.len();
                        for (c, cell) in row.iter().take(columns).enumerate() {
                            let layout = self.prose(cell, 13.0, if r == 0 { 600 } else { 400 }, each - 14.0, l.ink)?;
                            h = h.max(tall(&layout));
                            out.push(Laid { x: side + c as f32 * each, y, h: 0.0, layout: Some(layout), deco: Deco::None });
                        }
                        for cell in &mut out[from..] {
                            cell.h = h;
                        }
                        out.push(line(y + h + 6.0));
                        y += h + 13.0;
                    }
                    y += 8.0;
                }
            }
        }
        y += 14.0;
        Some(self.made(self.how_much("Markdown".into(), cut), (w, y.clamp(120.0, self.room.h)), (0.0, y), Body::Doc(out)))
    }

    /// A block of code within a Markdown page.
    fn snippet(&self, lang: &str, text: &str, w: f32) -> Option<IDWriteTextLayout> {
        let font = self.gpu.font(&self.look.mono, 400, 12.5).ok()?;
        let layout = self.gpu.layout(text, &font, w, 100_000.0).ok()?;
        let ending = match lang {
            "rust" => "rs",
            "python" => "py",
            "javascript" | "typescript" | "c++" | "csharp" | "c#" => "js",
            "bash" | "shell" | "console" | "powershell" => "sh",
            other => other,
        };
        let lang = match kind::of(&format!("a.{ending}")) {
            Kind::Text(lang) => lang,
            Kind::Json => Lang::Json,
            _ => Lang::Plain,
        };
        // SAFETY: ranges within our own layout; it keeps the brushes.
        unsafe { layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()? };
        let (mut at, mut open) = (0u32, Open::Nothing);
        for line in text.split('\n') {
            let (pieces, next) = code::line(line, lang, open);
            open = next;
            for p in &pieces {
                let b = brush(self.dc, tone_colour(self.look, p.tone), 1.0).ok()?;
                // SAFETY: as above.
                let _ = unsafe { layout.SetDrawingEffect(&b, DWRITE_TEXT_RANGE { startPosition: at + p.from, length: p.to - p.from }) };
            }
            at += line.encode_utf16().count() as u32 + 1;
        }
        Some(layout)
    }

    /// Words over as many lines as they need, their styles in.
    fn prose(&self, words: &Words, size: f32, weight: i32, w: f32, ink: u32) -> Option<IDWriteTextLayout> {
        let font = self.gpu.font(&self.look.ui, weight, size).ok()?;
        let layout = self.gpu.layout(&words.text, &font, w, 100_000.0).ok()?;
        let all = DWRITE_TEXT_RANGE { startPosition: 0, length: words.text.encode_utf16().count() as u32 };
        let paint = |rgb: u32, range| brush(self.dc, rgb, 1.0).and_then(|b| unsafe { layout.SetDrawingEffect(&b, range) });
        paint(ink, all).ok()?;
        // SAFETY: ranges within our own layout; it keeps the brushes.
        unsafe {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP).ok()?;
            for (from, to, style) in &words.styles {
                let range = DWRITE_TEXT_RANGE { startPosition: *from, length: to - from };
                let _ = match style {
                    Style::Bold => layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range),
                    Style::Italic => layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range),
                    Style::Struck => layout.SetStrikethrough(true, range),
                    Style::Link => paint(self.look.cool, range),
                    Style::Code => self.mono(&layout, range, size).and_then(|()| paint(self.look.accent, range)),
                };
            }
        }
        Some(layout)
    }

    fn mono(&self, layout: &IDWriteTextLayout, range: DWRITE_TEXT_RANGE, size: f32) -> Result<()> {
        let font = self.gpu.font(&self.look.mono, 400, size)?;
        // SAFETY: the range is within the layout.
        unsafe {
            layout.SetFontCollection(&font.GetFontCollection()?, range)?;
            layout.SetFontFamilyName(&HSTRING::from(self.look.mono.as_str()), range)?;
            layout.SetFontSize(size * 0.92, range)
        }
    }

    /// The card for what has no preview: its picture or icon, and what's known.
    fn card(&self, more: Facts, note: &str) -> Result<Page> {
        let px = (148.0 * self.room.scale) as u32;
        // For a file that's only online, its kind's icon: a thumbnail could fetch it.
        let what = &self.item.path;
        let picture = if what.is_empty() { None } else { nightsky_win::thumbs::load_as(what, px, self.away) };
        let picture = picture.and_then(|(p, w, h)| self.gpu.bitmap(self.dc, &p, w, h).ok());
        let mut lines = Vec::new();
        if let Some(t) = type_name(&self.item.name_on_disk(), self.item.folder) {
            lines.push(("Type".into(), t));
        }
        if let Some(m) = self.meta {
            if !self.item.folder {
                lines.push(("Size".into(), if m.len() == 0 { "Empty".into() } else { size_words(m.len()) }));
            }
            lines.extend(more);
            if let Some(t) = m.modified().ok().and_then(when) {
                lines.push(("Changed".into(), t));
            }
        }
        Ok(Page { w: CARD.0.min(self.room.w), body: Body::Card { picture, lines, note: note.into() }, ..waiting(&self.item.name) })
    }
}

/// The card shown while a page is taking its time.
pub fn waiting(name: &str) -> Page {
    Page { name: name.into(), detail: String::new(), w: CARD.0, h: CARD.1, tall: 0.0, wide: 0.0, body: Body::Card { picture: None, lines: Vec::new(), note: String::new() } }
}

fn read(path: &str, most: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path).ok()?.take(most as u64).read_to_end(&mut out).ok()?;
    Some(out)
}

fn tall(l: &IDWriteTextLayout) -> f32 {
    metrics(l).height.ceil()
}

fn tone_colour(l: &Look, t: Tone) -> u32 {
    match t {
        Tone::Word => l.signal,
        Tone::Text => l.good,
        Tone::Number => l.accent,
        Tone::Note => l.dim,
        Tone::Name => l.cool,
    }
}

/// "PNG File", as Explorer says it.
fn type_name(name: &str, folder: bool) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHGetFileInfoW};
    let mut info = SHFILEINFOW::default();
    let attributes = if folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    // SAFETY: fills our own struct; going by attributes, it looks at no disk.
    unsafe { SHGetFileInfoW(&HSTRING::from(name), attributes, Some(&mut info), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    let len = info.szTypeName.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&info.szTypeName[..len])).filter(|t| !t.is_empty())
}

/// "19 Dec 2026, 17:50", by this PC's clock.
fn when(t: SystemTime) -> Option<String> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let ticks = t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() * 10_000_000 + 116_444_736_000_000_000;
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: plain conversions between our own structs.
    unsafe {
        FileTimeToSystemTime(&FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).ok()?;
    }
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].get(usize::from(here.wMonth).checked_sub(1)?)?;
    Some(format!("{} {month} {}, {:02}:{:02}", here.wDay, here.wYear, here.wHour, here.wMinute))
}

/// How many things are in a folder, as a line of its card, and what there is
/// to add up for its size: the bytes right in it and the folders in it.
fn holds(path: &Path) -> (Facts, (u64, Vec<std::path::PathBuf>)) {
    const HIDDEN: u32 = 0x2;
    let Ok(read) = std::fs::read_dir(path) else { return (Vec::new(), (0, Vec::new())) };
    let (mut folders, mut files, mut bytes) = (0u64, 0u64, 0u64);
    let mut todo = Vec::new();
    for e in read.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let shown = m.file_attributes() & HIDDEN == 0;
        if m.is_dir() {
            todo.push(e.path());
            folders += u64::from(shown);
        } else {
            bytes += m.len();
            files += u64::from(shown);
        }
    }
    let many = |n: u64, one: &str, more: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{} {more}", count_words(n))),
    };
    let says = [many(folders, "folder", "folders"), many(files, "file", "files")].into_iter().flatten().collect::<Vec<_>>().join(", ");
    (vec![("Holds".into(), if says.is_empty() { "Nothing".into() } else { says })], (bytes, todo))
}

/// Its size, when that's quick to add up, or how much was counted by then.
fn how_big((mut bytes, mut todo): (u64, Vec<std::path::PathBuf>), stop: &AtomicBool) -> Option<(String, String)> {
    const FOR: Duration = Duration::from_millis(700);
    let until = Instant::now() + FOR;
    let mut whole = true;
    while let Some(dir) = todo.pop() {
        if Instant::now() > until || stop.load(Ordering::Relaxed) {
            whole = false;
            break;
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(m) = e.metadata() else { continue };
            // A link leads to what's counted where it is, or isn't here.
            if m.is_dir() {
                todo.push(e.path());
            } else if !m.file_type().is_symlink() {
                bytes += m.len();
            }
        }
    }
    (bytes > 0).then(|| ("Size".into(), if whole { size_words(bytes) } else { format!("More than {}", size_words(bytes)) }))
}

/// How big an SVG says it is: its view box, or its width and height.
fn svg_size(text: &str) -> Option<(f32, f32)> {
    let start = text.find("<svg")?;
    let tag = &text[start..start + text[start..].find('>')?];
    let attribute = |name: &str| {
        let at = tag.match_indices(name).find(|(i, _)| tag[..*i].ends_with(char::is_whitespace) && tag[i + name.len()..].trim_start().starts_with('='))?.0;
        let rest = tag[at + name.len()..].trim_start().strip_prefix('=')?.trim_start();
        let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        rest[1..].split(quote).next()
    };
    if let Some(b) = attribute("viewBox") {
        let n: Vec<f32> = b.split([' ', ',']).filter_map(|p| p.trim().parse().ok()).collect();
        if n.len() == 4 && n[2] > 0.0 && n[3] > 0.0 {
            return Some((n[2], n[3]));
        }
    }
    let number = |t: &str| t.trim().trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f32>().ok().filter(|n| *n > 0.0 && n.is_finite());
    Some((number(attribute("width")?)?, number(attribute("height")?)?))
}

/// What a body is drawn with.
struct Pen<'a> {
    gpu: &'a Gpu,
    dc: &'a ID2D1DeviceContext,
    look: &'a Look,
    ink: ID2D1SolidColorBrush,
}

impl Pen<'_> {
    fn words(&self, l: &IDWriteTextLayout, x: f32, y: f32, ink: &ID2D1SolidColorBrush) {
        // SAFETY: drawing on a context in use, with our own objects.
        unsafe { self.dc.DrawTextLayout(Vector2 { X: x, Y: y }, l, ink, D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
    }

    fn fill(&self, x: f32, y: f32, w: f32, h: f32, rgb: u32, a: f32) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.dc.FillRectangle(&rect(x, y, w, h), &brush(self.dc, rgb, a)?) };
        Ok(())
    }

    fn plate(&self, at: (f32, f32, f32, f32), round: f32, rgb: u32, a: f32) -> Result<()> {
        // SAFETY: as above.
        unsafe { self.dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: rect(at.0, at.1, at.2, at.3), radiusX: round, radiusY: round }, &brush(self.dc, rgb, a)?) };
        Ok(())
    }

    /// A picture made for the screen's pixels, in the middle of a room.
    fn picture(&self, b: &ID2D1Bitmap1, (x, y, w, h): (f32, f32, f32, f32), best: bool) {
        // SAFETY: as above.
        unsafe {
            let (mut dx, mut dy) = (96.0, 96.0);
            self.dc.GetDpi(&mut dx, &mut dy);
            let s = b.GetSize();
            let (bw, bh) = fit(s.width * 96.0 / dx, s.height * 96.0 / dy, w, h);
            let how = if best { D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC } else { D2D1_INTERPOLATION_MODE_LINEAR };
            self.dc.DrawBitmap(b, Some(&rect(x + (w - bw) / 2.0, y + (h - bh) / 2.0, bw, bh)), 1.0, how, None, None);
        }
    }
}

impl Page {
    pub fn is_card(&self) -> bool {
        matches!(self.body, Body::Card { .. })
    }

    /// How tall its head is: a card says its name itself.
    pub fn head(&self) -> f32 {
        if self.is_card() { 0.0 } else { HEAD }
    }

    /// How far it scrolls, across and down.
    pub fn most_scroll(&self) -> (f32, f32) {
        ((self.wide - self.w).max(0.0), (self.tall - self.h).max(0.0))
    }

    /// Draws it at (0, 0), in DIPs, scrolled by `by`.
    pub fn draw(&self, gpu: &Gpu, dc: &ID2D1DeviceContext, look: &Look, by: (f32, f32)) -> Result<()> {
        let (w, h, head) = (self.w, self.h, self.head());
        let pen = Pen { gpu, dc, look, ink: brush(dc, look.ink, 1.0)? };
        pen.fill(0.0, 0.0, w, head + h, look.back, 1.0)?;
        // SAFETY: pushed and popped round the drawing.
        unsafe { dc.PushAxisAlignedClip(&rect(0.0, head, w, h), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        let drawn = self.body(&pen, by);
        // SAFETY: as above.
        unsafe { dc.PopAxisAlignedClip() };
        drawn?;
        if head > 0.0 {
            pen.fill(0.0, head - 1.0, w, 1.0, look.line, 1.0)?;
            let detail = gpu.layout(&self.detail, &gpu.font(&look.ui, 400, 12.0)?, w, head)?;
            let m = metrics(&detail);
            pen.words(&detail, w - 16.0 - m.width, (head - m.height) / 2.0, &brush(dc, look.soft, 1.0)?);
            let name = gpu.layout(&self.name, &gpu.cut_font(&look.ui, 600, 14.0)?, w - 48.0 - m.width, head)?;
            pen.words(&name, 16.0, (head - metrics(&name).height) / 2.0, &pen.ink);
        }
        // How far down it is.
        let most = self.most_scroll().1;
        if most > 0.0 {
            let long = (h * h / self.tall).max(28.0);
            let y = head + 4.0 + (h - 8.0 - long) * (by.1 / most).clamp(0.0, 1.0);
            pen.plate((w - 7.0, y, 3.0, long), 1.5, look.dim, 0.7)?;
        }
        Ok(())
    }

    fn body(&self, pen: &Pen, (sx, sy): (f32, f32)) -> Result<()> {
        let (w, h, head) = (self.w, self.h, self.head());
        let (gpu, look) = (pen.gpu, pen.look);
        match &self.body {
            Body::Picture(b) => pen.picture(b, (0.0, head, w, h), false),
            Body::Code { rows, gutter, font } => {
                let dim = brush(pen.dc, look.dim, 0.75)?;
                let first = ((sy - PAD / 2.0) / CODE_ROW).max(0.0) as usize;
                for (i, row) in rows.iter().enumerate().skip(first).take((h / CODE_ROW) as usize + 2) {
                    let y = head + PAD / 2.0 + i as f32 * CODE_ROW - sy;
                    if row.number > 0 {
                        let l = gpu.layout(&row.number.to_string(), font, gutter - 14.0, CODE_ROW)?;
                        // SAFETY: our own layout.
                        unsafe { l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)? };
                        pen.words(&l, 0.0, y, &dim);
                    }
                    let l = gpu.layout(&row.text, font, w, CODE_ROW)?;
                    for p in &row.pieces {
                        // SAFETY: a range of our own layout, which keeps the brush.
                        unsafe { l.SetDrawingEffect(&brush(pen.dc, tone_colour(look, p.tone), 1.0)?, DWRITE_TEXT_RANGE { startPosition: p.from, length: p.to - p.from })? };
                    }
                    pen.words(&l, *gutter, y, &pen.ink);
                }
            }
            Body::Doc(blocks) => {
                for b in blocks.iter().filter(|b| b.y + b.h + 14.0 > sy && b.y - 14.0 < sy + h) {
                    let y = head + b.y - sy;
                    match b.deco {
                        Deco::None => {}
                        Deco::Bar => pen.plate((b.x - 18.0, y - 2.0, 3.0, b.h + 4.0), 1.5, look.accent, 1.0)?,
                        Deco::Plate(w) => pen.plate((b.x - 14.0, y - 11.0, w, b.h + 22.0), 6.0, look.raise, 1.0)?,
                        Deco::Line(w) => pen.fill(b.x, y, w, 1.0, look.line, 1.0)?,
                    }
                    if let Some(l) = &b.layout {
                        pen.words(l, b.x, y, &pen.ink);
                    }
                }
            }
            Body::Table { rows, widths, right, font, bold } => {
                let cell = |text: &str, font: &IDWriteTextFormat, c: usize, x: f32, y: f32| -> Result<()> {
                    let l = gpu.layout(text, font, widths[c] - 20.0, TABLE_ROW)?;
                    if right[c] {
                        // SAFETY: our own layout.
                        unsafe { l.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)? };
                    }
                    pen.words(&l, x + 12.0, y + (TABLE_ROW - metrics(&l).height) / 2.0, &pen.ink);
                    Ok(())
                };
                let mut x = -sx;
                let mut columns = Vec::new();
                for (c, wide) in widths.iter().enumerate() {
                    if x + wide > 0.0 && x < w {
                        columns.push((c, x));
                    }
                    x += wide;
                }
                let first = (sy / TABLE_ROW) as usize + 1;
                for (i, row) in rows.iter().enumerate().skip(first).take((h / TABLE_ROW) as usize + 2) {
                    let y = head + i as f32 * TABLE_ROW - sy;
                    for (c, x) in &columns {
                        cell(&row[*c], font, *c, *x, y)?;
                    }
                    pen.fill(0.0, y + TABLE_ROW - 1.0, w, 1.0, look.line, 0.6)?;
                }
                // The first row stays: it says what the columns are.
                pen.fill(0.0, head, w, TABLE_ROW, look.raise, 1.0)?;
                for (c, x) in &columns {
                    cell(&rows[0][*c], bold, *c, *x, head)?;
                }
            }
            Body::Pdf(pages) => pages.draw(pen.dc, look, (w, h, head), sy)?,
            Body::Card { picture, lines, note } => {
                if let Some(b) = picture {
                    pen.picture(b, (30.0, (h - 148.0) / 2.0, 148.0, 148.0), true);
                }
                let x = 208.0;
                let room = w - x - 24.0;
                let name = gpu.layout(&self.name, &gpu.cut_font(&look.ui, 600, 18.0)?, room, 48.0)?;
                // SAFETY: our own layout.
                unsafe { name.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)? };
                let nh = metrics(&name).height.min(48.0);
                let rows = (lines.len() + usize::from(!note.is_empty())) as f32 * 21.0;
                let mut y = ((h - nh - 10.0 - rows) / 2.0).max(14.0);
                pen.words(&name, x, y, &pen.ink);
                y += nh + 10.0;
                let font = gpu.cut_font(&look.ui, 400, 13.0)?;
                let (dim, soft) = (brush(pen.dc, look.dim, 1.0)?, brush(pen.dc, look.soft, 1.0)?);
                for (what, is) in lines {
                    pen.words(&gpu.layout(what, &font, 70.0, 20.0)?, x, y, &dim);
                    pen.words(&gpu.layout(is, &font, room - 70.0, 20.0)?, x + 70.0, y, &soft);
                    y += 21.0;
                }
                if !note.is_empty() {
                    pen.words(&gpu.layout(note, &font, room, 20.0)?, x, y, &brush(pen.dc, look.accent, 1.0)?);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
