//! The stage on the real screen, over a window of the test's own that covers
//! everything, with a made-up item to grow out of. Ignored: it's for looking.
//! `NIGHTSKY_LOOK_SEE` names the folder its pictures go to.

use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, FillRect, GetDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

use super::*;
use crate::page::{self, Item};

fn pump() {
    // SAFETY: this thread's own messages.
    unsafe {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}

/// What's on the screen there, as pixels from the top.
pub fn seen(r: RECT) -> (Vec<u8>, u32, u32) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    // SAFETY: copies part of the screen into a bitmap of our own.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let old = SelectObject(dc, HGDIOBJ(bitmap.0));
        BitBlt(dc, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY).unwrap();
        let mut out = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec();
        out.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        (out, w as u32, h as u32)
    }
}

#[test]
#[ignore = "on the real screen, for looking at"]
fn it_grows_out_of_an_item_and_goes_back() {
    let dir = std::path::PathBuf::from(std::env::var_os("NIGHTSKY_LOOK_SEE").expect("a folder for its pictures"));
    // SAFETY: windows of the test's own, on this thread.
    let backdrop = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("look-test-backdrop"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("look-test-backdrop"), w!("look test"), WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap()
    };
    let (area, room) = screen(None);
    let item = RECT { left: area.left + 260, top: area.top + 300, right: area.left + 260 + 130, bottom: area.top + 300 + 180 };
    // SAFETY: as above.
    unsafe {
        SetWindowPos(backdrop, Some(HWND_TOPMOST), area.left, area.top, area.right - area.left, area.bottom - area.top, SWP_NOACTIVATE | SWP_SHOWWINDOW).unwrap();
        let dc = GetDC(Some(backdrop));
        let grey = CreateSolidBrush(COLORREF(0x8C_8078));
        FillRect(dc, &RECT { left: 0, top: 0, right: area.right, bottom: area.bottom }, grey);
        let _ = DeleteObject(HGDIOBJ(grey.0));
        ReleaseDC(Some(backdrop), dc);
    }
    let gpu = Gpu::new().unwrap();
    let mut stage = Stage::new(gpu.clone()).unwrap();
    let look = Look { calm: std::env::var_os("NIGHTSKY_LOOK_CALM").is_some(), ..Look::default() };
    stage.set_look(&look);
    let file = std::env::temp_dir().join("nightsky-look-stage.rs");
    let make = |text: String, name: &str| {
        std::fs::write(&file, text).unwrap();
        let out = std::sync::Mutex::new(Vec::new());
        let item = Item { path: file.to_string_lossy().into_owned(), name: name.into(), folder: false };
        page::load(&gpu, &look, &item, room, &std::sync::atomic::AtomicBool::new(false), std::sync::Arc::new(|| {}), &|p| out.lock().unwrap().push(p));
        out.into_inner().unwrap().remove(0)
    };
    let first = make("// A page of code\nfn main() {\n    let a = 1;\n    println!(\"{a}\");\n}\n".repeat(40), "main.rs");
    let icon: Vec<u8> = (0..256 * 256).flat_map(|i| if (i / 256 / 32 + i % 256 / 32) % 2 == 0 { [60u8, 180, 255, 255] } else { [255, 160, 60, 255] }).collect();
    let mut frames = 0;
    let mut slow = Vec::new();
    let mut run = |stage: &mut Stage, name: &str, at: &[u32]| {
        let began = Instant::now();
        // Its own clock: taking a picture isn't part of the motion.
        let mut clock = 0.0f32;
        let mut left: Vec<u32> = at.to_vec();
        while stage.moving() {
            pump();
            let t = Instant::now();
            clock += 1.0 / 120.0;
            if stage.step(1.0 / 120.0) {
                break;
            }
            slow.push(t.elapsed().as_secs_f32() * 1000.0);
            // SAFETY: waits for the frame.
            let _ = unsafe { DwmFlush() };
            frames += 1;
            let now = (clock * 1000.0) as u32;
            if left.first().is_some_and(|t| now >= *t) {
                let t = left.remove(0);
                let (p, w, h) = seen(area);
                nightsky_win::image::save_png(&dir.join(format!("{name}-{t:03}.png")), &p, w, h).unwrap();
            }
        }
        println!("{name}: {:.0} ms of motion, {:.0} with the pictures", clock * 1000.0, began.elapsed().as_secs_f32() * 1000.0);
    };
    let _com = page::Com::new(true);
    stage.wake();
    stage.set_icon(&icon, 256, 256).unwrap();
    stage.show(first, area, room.scale, Some(item)).unwrap();
    run(&mut stage, "open", &[1, 40, 80, 120, 200]);
    let (p, w, h) = seen(area);
    nightsky_win::image::save_png(&dir.join("open-still.png"), &p, w, h).unwrap();
    let next = make("# Another\n".into(), "short.rs");
    stage.wake();
    stage.show(next, area, room.scale, Some(item)).unwrap();
    run(&mut stage, "next", &[1, 60, 120]);
    stage.wake();
    stage.close(Some(item), false);
    run(&mut stage, "close", &[1, 40, 80, 120, 180]);
    assert_eq!(stage.phase, Phase::Closed);
    slow.sort_by(f32::total_cmp);
    println!("{frames} frames; a frame's work: middle {:.2} ms, longest {:.2} ms", slow[slow.len() / 2], slow[slow.len() - 1]);
    // SAFETY: the test's own window.
    unsafe { DestroyWindow(backdrop).unwrap() };
    let _ = std::fs::remove_file(file);
}
