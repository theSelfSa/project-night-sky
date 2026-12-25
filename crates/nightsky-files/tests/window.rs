//! The program itself, with a window that's never in sight, in a folder of
//! made-up files. It's told by `NIGHTSKY_FILES_BOX` to keep to that folder: it
//! changes nothing else, shows nothing else, and has a clipboard of its own.
//! Messages go to that window only, and nothing has the keyboard.
//!
//! `NIGHTSKY_FILES_SEE` names the folder its pictures go to.

mod common;

use common::{Folder, Program, text_of, wait_for};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_KEYDOWN};

const ENTER: usize = 0x0D;
const END: usize = 0x23;
const DOWN: usize = 0x28;
const DELETE: usize = 0x2E;
const F2: usize = 0x71;

#[test]
fn a_window_opens_renames_deletes_and_closes() {
    let f = Folder::new("window");
    f.some();
    let mut p = Program::start(&f, false);
    let open = p.hears("open");
    println!("{open}");
    assert_eq!(open["files"], 7);
    println!("{}", p.hears("whole"));
    let w = p.window(&open);
    assert_eq!(w.title(), f.name());
    w.see("first");
    // Narrator's words follow the keyboard.
    w.post(WM_KEYDOWN, WPARAM(END), LPARAM(0));
    let keys = w.child("NightSky-files-keys").expect("what holds the keyboard");
    wait_for("the last file to be named", || text_of(keys).starts_with("zebra.txt, 5 B, selected, 7 of 7"));
    // A rename, in Windows' own box.
    w.post(WM_KEYDOWN, WPARAM(F2), LPARAM(0));
    wait_for("the box", || w.child("Edit").is_some());
    let edit = w.child("Edit").unwrap();
    assert_eq!(text_of(edit), "zebra.txt");
    w.see("rename");
    common::set_text(edit, "apple.txt");
    common::post(edit, WM_KEYDOWN, WPARAM(ENTER), LPARAM(0));
    wait_for("the new name", || f.has("apple.txt") && !f.has("zebra.txt"));
    wait_for("the box to go", || w.child("Edit").is_none());
    wait_for("it to be selected", || text_of(keys).starts_with("apple.txt"));
    // Space asks for the preview, a letter jumps, Del goes to the bin.
    w.post(WM_CHAR, WPARAM(usize::from(b'n')), LPARAM(0));
    wait_for("the letter", || text_of(keys).starts_with("notes.txt"));
    w.post(WM_KEYDOWN, WPARAM(DELETE), LPARAM(0));
    p.hears("done");
    wait_for("it to be in the bin", || !f.has("notes.txt"));
    // What something else puts there shows by itself.
    f.put("from outside.txt", b"hello");
    wait_for("the new file", || {
        w.post(WM_KEYDOWN, WPARAM(0x24), LPARAM(0));
        text_of(keys).ends_with("of 7")
    });
    // Into a folder, and a file that would be opened by its program.
    w.post(WM_KEYDOWN, WPARAM(ENTER), LPARAM(0));
    wait_for("the folder", || w.title() == "a folder");
    w.post(WM_KEYDOWN, WPARAM(DOWN), LPARAM(0));
    w.post(WM_KEYDOWN, WPARAM(ENTER), LPARAM(0));
    assert_eq!(p.hears("opened")["name"], "inner.txt");
    // A second start hands over and ends, and that window opens warm.
    let second = p.again(&f.dir);
    assert!(second.success());
    let warm = p.hears("open");
    println!("warm: {warm}");
    let other = p.window(&warm);
    assert_ne!(other.window, w.window);
    // With a file of it asked for, the window that shows the folder does it.
    assert!(p.again_select(&f.dir.join("report.csv")).success());
    let keys = other.child("NightSky-files-keys").unwrap();
    wait_for("the file to be selected", || text_of(keys).starts_with("report.csv"));
    println!("memory: {:?} MB", p.memory());
    w.close();
    other.close();
    wait_for("both to be gone", || !w.there() && !other.there());
    assert!(p.runs(), "it stays for the next");
}
