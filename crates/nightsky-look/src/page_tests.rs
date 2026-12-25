//! Pages made from files of the tests' own, and drawn off the screen.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::Win32::Graphics::Direct2D::Common::{D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_MAP_OPTIONS_READ};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use super::*;

const ROOM: Room = Room { w: 1200.0, h: 760.0, scale: 1.5 };

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("nightsky-look-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
    fn file(&self, name: &str, what: impl AsRef<[u8]>) -> Item {
        let path = self.0.join(name);
        std::fs::write(&path, what).unwrap();
        Item { path: path.to_string_lossy().into_owned(), name: name.into(), folder: false }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn made(gpu: &Gpu, item: &Item) -> Vec<Page> {
    let out = RefCell::new(Vec::new());
    std::thread::scope(|s| {
        // Off a thread of its own, as in use: each kind joins COM its own way.
        let pages = s.spawn(|| {
            let out = std::sync::Mutex::new(Vec::new());
            load(gpu, &Look::default(), item, ROOM, &AtomicBool::new(false), Arc::new(|| {}), &|p| out.lock().unwrap().push(p));
            out.into_inner().unwrap()
        });
        out.replace(pages.join().unwrap());
    });
    out.into_inner()
}

/// The page's pixels, and how big it is. Saved to look at when `NIGHTSKY_LOOK_SEE`
/// names a folder.
fn drawn(gpu: &Gpu, page: &Page, by: (f32, f32), name: &str) -> (Vec<u32>, usize) {
    let (w, h) = ((page.w * ROOM.scale) as u32, ((page.h + page.head()) * ROOM.scale) as u32);
    let props = |options| D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96.0 * ROOM.scale, dpiY: 96.0 * ROOM.scale, bitmapOptions: options, ..Default::default() };
    let size = D2D_SIZE_U { width: w, height: h };
    let mut bytes = Vec::new();
    // SAFETY: draws into pictures of the test's own and reads one back.
    unsafe {
        let dc = gpu.context().unwrap();
        let target = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET)).unwrap();
        dc.SetTarget(&target);
        dc.SetDpi(96.0 * ROOM.scale, 96.0 * ROOM.scale);
        dc.BeginDraw();
        page.draw(gpu, &dc, &Look::default(), by).unwrap();
        dc.EndDraw(None, None).unwrap();
        let back = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW)).unwrap();
        back.CopyFromBitmap(None, &target, None).unwrap();
        let map = back.Map(D2D1_MAP_OPTIONS_READ).unwrap();
        for y in 0..h as usize {
            bytes.extend_from_slice(std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize), w as usize * 4));
        }
        back.Unmap().unwrap();
    }
    if let Some(dir) = std::env::var_os("NIGHTSKY_LOOK_SEE") {
        let _com = Com::new(true);
        nightsky_win::image::save_png(&Path::new(&dir).join(format!("{name}.png")), &bytes, w, h).unwrap();
    }
    (bytes.as_chunks::<4>().0.iter().map(|p| u32::from_le_bytes(*p) & 0xFF_FFFF).collect(), w as usize)
}

/// How many different colours there are in the part under the head.
fn colours(pixels: &[u32], w: usize, page: &Page) -> usize {
    let mut seen: Vec<u32> = pixels[(page.head() * ROOM.scale) as usize * w..].to_vec();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

fn one(gpu: &Gpu, item: &Item) -> Page {
    let mut pages = made(gpu, item);
    assert_eq!(pages.len(), 1);
    pages.remove(0)
}

/// A document of `n` pages, each with a filled square and a line of text.
pub fn pdf_of(n: usize) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut at = Vec::new();
    let mut add = |out: &mut Vec<u8>, body: String| {
        at.push(out.len());
        let k = at.len();
        out.extend(format!("{k} 0 obj\n{body}\nendobj\n").bytes());
    };
    add(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: String = (0..n).map(|i| format!("{} 0 R ", 4 + i * 2)).collect();
    add(&mut out, format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>"));
    add(&mut out, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    for i in 0..n {
        add(&mut out, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>", 5 + i * 2));
        let draw = format!("0.1 0.3 0.8 rg 72 600 120 120 re f 0 g BT /F1 24 Tf 72 760 Td (Page {}) Tj ET", i + 1);
        add(&mut out, format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()));
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1).bytes());
    for a in &at {
        out.extend(format!("{a:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", at.len() + 1).bytes());
    out
}

#[test]
fn what_is_only_online_is_known() {
    assert!(!online_only(0x20));
    for a in [0x1000, 0x4_0000, 0x40_0000, 0x40_0420] {
        assert!(online_only(a), "{a:x}");
    }
}

#[test]
fn an_svg_says_its_size() {
    assert_eq!(svg_size(r#"<?xml version="1.0"?><svg xmlns="x" viewBox="0 0 24 12">"#), Some((24.0, 12.0)));
    assert_eq!(svg_size(r#"<svg width="300px" height='150'>"#), Some((300.0, 150.0)));
    assert_eq!(svg_size(r#"<svg stroke-width="3" width="10" height="20">"#), Some((10.0, 20.0)));
    assert_eq!(svg_size(r#"<svg width="100%">"#), None);
    assert_eq!(svg_size("no drawing"), None);
}

#[test]
fn a_picture_is_shown_whole() {
    let f = Folder::new("picture");
    let gpu = Gpu::new().unwrap();
    let (w, h) = (3000u32, 1000u32);
    let pixels: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [0u8, 0, 255, 255] } else { [255, 0, 0, 255] }).collect();
    {
        let _com = Com::new(true);
        nightsky_win::image::save_png(&f.0.join("wide.png"), &pixels, w, h).unwrap();
    }
    let item = Item { path: f.0.join("wide.png").to_string_lossy().into_owned(), name: "wide".into(), folder: false };
    let page = one(&gpu, &item);
    assert!(matches!(page.body, Body::Picture(_)));
    assert!(page.detail.starts_with("3000 × 1000 · "), "{}", page.detail);
    assert_eq!((page.w.round(), page.h.round()), (1200.0, 400.0));
    let (p, width) = drawn(&gpu, &page, (0.0, 0.0), "picture");
    let row = (200.0 * ROOM.scale) as usize * width;
    assert_eq!((p[row + 20], p[row + width - 20]), (0xFF_0000, 0x00_00FF));
}

#[test]
fn a_drawing_is_drawn() {
    let f = Folder::new("svg");
    let gpu = Gpu::new().unwrap();
    let page = one(&gpu, &f.file("mark.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect x="10" y="10" width="80" height="80" fill="#00ff00"/></svg>"##));
    assert!(matches!(page.body, Body::Picture(_)));
    let (p, width) = drawn(&gpu, &page, (0.0, 0.0), "svg");
    let middle = ((page.head() + page.h / 2.0) * ROOM.scale) as usize * width + width / 2;
    assert_eq!(p[middle], 0x00_FF00);
}

#[test]
fn code_is_coloured_and_scrolls() {
    let f = Folder::new("code");
    let gpu = Gpu::new().unwrap();
    let text = "// A small program\nfn main() {\n    let name = \"world\";\n\tprintln!(\"Hello {name}, {}\", 40 + 2); /* said */\n}\n".repeat(60);
    let page = one(&gpu, &f.file("main.rs", &text));
    let Body::Code { rows, .. } = &page.body else { panic!() };
    assert_eq!(rows.len(), 300);
    assert!(page.detail.starts_with("300 lines · "), "{}", page.detail);
    assert!(page.most_scroll().1 > 4000.0);
    let (p, w) = drawn(&gpu, &page, (0.0, 0.0), "code");
    let look = Look::default();
    // Letters are thin: what they're coloured shows as many shades, near enough.
    assert!(colours(&p, w, &page) > 60);
    assert!(p.contains(&look.raise) || p.contains(&look.back));
    assert_ne!(p, drawn(&gpu, &page, (0.0, 500.0), "code-down").0);
    let end = drawn(&gpu, &page, page.most_scroll(), "code-end").0;
    assert_ne!(p, end);
}

#[test]
fn what_reads_as_text_is_text_and_the_rest_a_card() {
    let f = Folder::new("maybe");
    let gpu = Gpu::new().unwrap();
    assert!(matches!(one(&gpu, &f.file("notes", "Just words\nin a file")).body, Body::Code { .. }));
    let card = one(&gpu, &f.file("blob.bin", [0u8, 1, 2, 3, 255, 254, 0, 0]));
    let Body::Card { lines, .. } = &card.body else { panic!() };
    assert!(lines.iter().any(|(k, v)| k == "Size" && v.starts_with('8')), "{lines:?}");
    assert!(lines.iter().any(|(k, _)| k == "Changed"));
    drawn(&gpu, &card, (0.0, 0.0), "card");
    assert!(one(&gpu, &f.file("empty.txt", "")).is_card());
    // Broken ones of kinds that are known.
    for name in ["broken.png", "broken.pdf"] {
        assert!(one(&gpu, &f.file(name, "not that at all")).is_card(), "{name}");
    }
}

#[test]
fn a_file_thats_only_online_isnt_opened() {
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, SetFileAttributesW};
    let f = Folder::new("away");
    let gpu = Gpu::new().unwrap();
    let item = f.file("away.txt", "its words");
    // SAFETY: marks the test's own file as a sync program would.
    unsafe { SetFileAttributesW(&HSTRING::from(item.path.as_str()), FILE_ATTRIBUTE_OFFLINE).unwrap() };
    let page = one(&gpu, &item);
    let Body::Card { note, lines, .. } = &page.body else { panic!("it was read") };
    assert!(note.starts_with("Only online") && lines.iter().any(|(k, _)| k == "Size"), "{note} {lines:?}");
    drawn(&gpu, &page, (0.0, 0.0), "away");
}

#[test]
fn json_is_set_out() {
    let f = Folder::new("json");
    let gpu = Gpu::new().unwrap();
    let page = one(&gpu, &f.file("a.json", r#"{"name":"Project Night Sky","list":[1,2.5,true,null],"deep":{"z":1,"a":"b"}}"#));
    let Body::Code { rows, .. } = &page.body else { panic!() };
    assert!(rows.len() > 8, "{}", rows.len());
    drawn(&gpu, &page, (0.0, 0.0), "json");
}

#[test]
fn a_table_keeps_its_columns() {
    let f = Folder::new("table");
    let gpu = Gpu::new().unwrap();
    let mut text = "Name,City,Amount,Note\n".to_string();
    for i in 0..400 {
        text += &format!("Person {i},\"Town, {i}\",{}.50,some words about it that go on a little\n", i * 37);
    }
    let page = one(&gpu, &f.file("people.csv", &text));
    let Body::Table { rows, right, .. } = &page.body else { panic!() };
    assert_eq!((rows.len(), rows[3][1].as_str()), (401, "Town, 2"));
    assert_eq!(right, &[false, false, true, false]);
    assert!(page.detail.starts_with("400 × 4 · "), "{}", page.detail);
    let top = drawn(&gpu, &page, (0.0, 0.0), "table");
    assert_ne!(top.0, drawn(&gpu, &page, (0.0, 900.0), "table-down").0);
}

#[test]
fn markdown_is_set_like_a_page() {
    let f = Folder::new("md");
    let gpu = Gpu::new().unwrap();
    let text = "# A title\n\nSome **bold**, *slanted* and `code` words, with a [link](https://example.com), long enough to go on over more than one line of the page it's set on, which takes a few more words than that.\n\n## Next\n\n- one\n- two\n  - deeper\n1. first\n\n> Said by someone\n\n```rust\nfn main() { let a = \"b\"; } // yes\n```\n\n| A | B |\n|---|---|\n| 1 | two |\n| 3 | four |\n\n---\n\nThe end.\n";
    let page = one(&gpu, &f.file("read me.md", text));
    assert!(matches!(&page.body, Body::Doc(b) if b.len() > 15));
    let (p, w) = drawn(&gpu, &page, (0.0, 0.0), "markdown");
    assert!(colours(&p, w, &page) > 60);
}

#[test]
fn a_pdf_shows_its_pages_as_they_come_into_sight() {
    let f = Folder::new("pdf");
    let gpu = Gpu::new().unwrap();
    let page = one(&gpu, &f.file("paper.pdf", pdf_of(9)));
    let Body::Pdf(pages) = &page.body else { panic!("a card") };
    assert_eq!(pages.count, 9);
    assert!(page.detail.starts_with("9 pages · "), "{}", page.detail);
    let blue = |p: &[u32]| p.iter().filter(|c| (*c & 0xFF) > 180 && (*c >> 16) < 60).count();
    let first = drawn(&gpu, &page, (0.0, 0.0), "pdf").0;
    assert!(blue(&first) > 2000, "{}", blue(&first));
    // Far down, the page isn't there at once, and is a little later.
    let down = (0.0, page.most_scroll().1);
    drawn(&gpu, &page, down, "pdf-asked");
    let until = Instant::now() + Duration::from_secs(5);
    while blue(&drawn(&gpu, &page, down, "pdf-end").0) < 2000 {
        assert!(Instant::now() < until, "the last page never came");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The file can be deleted while it's shown.
    std::fs::remove_file(f.0.join("paper.pdf")).unwrap();
}

#[test]
fn a_folder_is_counted() {
    let f = Folder::new("folder");
    let gpu = Gpu::new().unwrap();
    f.file("a.txt", [b'x'; 3000]);
    std::fs::create_dir(f.0.join("in")).unwrap();
    f.file("in/b.txt", [b'x'; 5000]);
    let pages = made(&gpu, &Item { path: f.0.to_string_lossy().into_owned(), name: "stuff".into(), folder: true });
    assert_eq!(pages.len(), 2, "at once, and when it's added up");
    let Body::Card { lines, .. } = &pages[1].body else { panic!() };
    assert!(lines.iter().any(|(k, v)| k == "Holds" && v == "1 folder, 1 file"), "{lines:?}");
    assert!(lines.iter().any(|(k, v)| k == "Size" && v.starts_with("7.8")), "{lines:?}");
    drawn(&gpu, &pages[1], (0.0, 0.0), "folder");
}

#[test]
fn what_has_no_place_on_a_disk_has_a_card() {
    let gpu = Gpu::new().unwrap();
    assert!(one(&gpu, &Item { name: "This PC".into(), ..Default::default() }).is_card());
}
