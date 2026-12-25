use std::sync::mpsc::{Receiver, channel};

use windows::Win32::Foundation::HWND;

use super::*;
use crate::common::{Event, Post};
use crate::testbox;

const NONE: Mods = Mods { ctrl: false, shift: false, alt: false };
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };
const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false };
const ALT: Mods = Mods { ctrl: false, shift: false, alt: true };

/// A window's contents in a folder of made-up files, with the window's part
/// played here: jobs on files are done at once, and timers run out.
struct Rig {
    _com: crate::shell::Com,
    files: testbox::Box,
    common: Common,
    b: Browser,
    heard: Receiver<Event>,
    undo: Vec<Record>,
    /// What else Windows was asked for.
    asked: Vec<Do>,
}

impl Rig {
    fn new(what: &str, make: impl Fn(&testbox::Box)) -> Rig {
        let files = testbox::Box::new(what);
        make(&files);
        let (to, heard) = channel();
        let mut common = Common::new(Post::new(to, HWND::default()));
        let b = Browser::new(&mut common, files.dir.clone(), None, 900.0, 600.0);
        let mut r = Rig { _com: crate::shell::Com::new(), files, common, b, heard, undo: Vec::new(), asked: Vec::new() };
        r.settle();
        r
    }

    fn settle(&mut self) {
        let began = Instant::now();
        loop {
            for d in std::mem::take(&mut self.b.todo) {
                match d {
                    Do::Work(tab, what) => {
                        let done = ops::run(what, HWND::default(), true);
                        self.b.done(&self.common, tab, done, &mut self.undo);
                    }
                    Do::Timer(Tick::Again, _) => self.b.tick(&self.common, Tick::Again),
                    Do::Timer(..) | Do::NoTimer(_) | Do::Name(_) | Do::Capture(_) | Do::Watch(_) | Do::Title(_) | Do::MoveType(_) | Do::EndType => {}
                    other => self.asked.push(other),
                }
            }
            if self.b.todo.is_empty() && self.b.tab().reading.is_none() && !self.b.tab().again {
                return;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "never settled");
            if let Ok(Event::Read(r)) = self.heard.recv_timeout(Duration::from_millis(50)) {
                self.b.heard(&self.common, r);
            }
        }
    }

    fn key(&mut self, key: u16, m: Mods) {
        assert!(self.b.key(&mut self.common, &mut self.undo, key, m), "key {key:#x} isn't for anything");
        self.settle();
    }
    fn letter_key(&mut self, c: u8, m: Mods) {
        self.key(u16::from(c), m);
    }
    fn type_in(&mut self, text: &str) {
        self.b.enter_typed(&self.common, text, false);
        self.settle();
    }
    fn names(&self) -> Vec<&str> {
        self.b.tab().shown.iter().map(|e| &*self.b.tab().entries[*e as usize].name).collect()
    }
    fn chosen(&self) -> Vec<String> {
        self.b.chosen().iter().map(|p| side::last(p)).collect()
    }
    fn place(&self, name: &str) -> usize {
        self.names().iter().position(|n| *n == name).unwrap_or_else(|| panic!("no {name} in {:?}", self.names()))
    }
    /// The middle of that file's icon.
    fn at(&self, name: &str) -> (f32, f32) {
        let c = self.b.frame.cell(self.place(name), self.b.tab().by);
        (c.x + 20.0, c.y + c.h / 2.0)
    }
    /// As if drawn: every name ends 200 in.
    fn drawn(&mut self) {
        let left = self.b.frame.files.x;
        self.b.ends = (0..self.b.tab().shown.len()).map(|p| (p, left + 200.0)).collect();
    }
    fn click(&mut self, (x, y): (f32, f32), m: Mods) {
        self.b.down(&mut self.common, x, y, m, false);
        self.b.up_at(&mut self.common, x, y);
        self.settle();
    }
    fn inside(&self, name: &str) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(self.files.dir.join(name)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        all.sort();
        all
    }
}

fn some(b: &testbox::Box) {
    b.folder("alpha");
    b.folder("beta");
    b.file("alpha/inner.txt", b"1");
    b.file("one.txt", b"1");
    b.file("three.txt", b"333");
    b.file("two.txt", b"22");
}

#[test]
fn in_and_out_of_folders() {
    let mut r = Rig::new("walk", some);
    assert_eq!(r.names(), ["alpha", "beta", "one.txt", "three.txt", "two.txt"]);
    r.key(vk::DOWN, NONE);
    r.key(vk::RETURN, NONE);
    assert_eq!(r.b.tab().path, r.files.dir.join("alpha"));
    assert_eq!(r.names(), ["inner.txt"]);
    r.key(vk::BACK, NONE);
    assert_eq!((r.b.tab().path.clone(), r.chosen()), (r.files.dir.clone(), vec!["alpha".to_string()]));
    r.key(vk::RIGHT, ALT);
    assert_eq!(r.b.tab().path, r.files.dir.join("alpha"));
    r.key(vk::UP, ALT);
    assert_eq!((r.b.tab().path.clone(), r.chosen()), (r.files.dir.clone(), vec!["alpha".to_string()]));
    // The way up was a step like any other.
    r.key(vk::LEFT, ALT);
    assert_eq!(r.b.tab().path, r.files.dir.join("alpha"));
}

#[test]
fn a_typed_path_goes_there_and_a_file_is_selected_in_its_folder() {
    let mut r = Rig::new("typed", some);
    r.letter_key(b'L', CTRL);
    assert!(matches!(r.asked.last(), Some(Do::Type(Typing { field: Field::Path, .. }))));
    let file = r.files.dir.join("alpha").join("inner.txt");
    r.type_in(&format!("\"{}\"", file.display()));
    assert_eq!((r.b.tab().path.clone(), r.chosen()), (r.files.dir.join("alpha"), vec!["inner.txt".to_string()]));
    r.letter_key(b'L', CTRL);
    r.type_in("..");
    assert_eq!(r.b.tab().path, r.files.dir);
    r.letter_key(b'L', CTRL);
    r.type_in("alpha");
    assert_eq!(r.names(), ["inner.txt"]);
    r.letter_key(b'L', CTRL);
    let nowhere = r.files.dir.join("nowhere");
    r.type_in(&nowhere.to_string_lossy());
    assert_eq!(r.b.tab().state, State::Trouble(Trouble::Gone));
    r.key(vk::LEFT, ALT);
    assert_eq!(r.names(), ["inner.txt"]);
}

#[test]
fn the_filter_goes_along_and_esc_clears_it() {
    let mut r = Rig::new("filter", some);
    r.letter_key(b'F', CTRL);
    r.b.typed(&r.common, "t");
    assert_eq!(r.names(), ["beta", "alpha", "one.txt", "three.txt", "two.txt"].into_iter().filter(|n| n.contains('t')).collect::<Vec<_>>());
    r.b.typed(&r.common, "tw");
    assert_eq!(r.names(), ["two.txt"]);
    r.type_in("tw");
    assert_eq!(r.chosen(), ["two.txt"]);
    r.key(vk::ESCAPE, NONE);
    assert_eq!((r.names().len(), r.chosen()), (5, vec!["two.txt".to_string()]));
}

#[test]
fn a_rename_is_selected_after_and_can_be_undone() {
    let mut r = Rig::new("rename", some);
    r.key(vk::END, NONE);
    r.key(vk::F2, NONE);
    match r.asked.last() {
        Some(Do::Type(t)) => assert_eq!((t.text.as_str(), t.select), ("two.txt", (0, 3))),
        _ => panic!("no box"),
    }
    r.type_in("a:b");
    assert!(r.b.typing.is_some() && r.b.said.is_some(), "a name that can't be stays to be mended");
    r.type_in("zz.txt");
    assert_eq!((r.chosen(), r.b.typing.is_some()), (vec!["zz.txt".to_string()], false));
    r.letter_key(b'Z', CTRL);
    assert!(r.names().contains(&"two.txt") && !r.names().contains(&"zz.txt"));
    assert_eq!(r.b.said.as_deref(), Some("Rename undone"));
}

#[test]
fn copy_cut_paste_delete_and_undo() {
    let mut r = Rig::new("work", some);
    let at = r.at("one.txt");
    r.click(at, NONE);
    r.letter_key(b'C', CTRL);
    r.letter_key(b'V', CTRL);
    assert_eq!(r.names().len(), 6, "a copy beside it: {:?}", r.names());
    r.letter_key(b'Z', CTRL);
    assert_eq!(r.names().len(), 5);
    let at = r.at("two.txt");
    r.click(at, NONE);
    r.letter_key(b'X', CTRL);
    assert!(r.common.clip.is_cut(&r.files.dir.join("two.txt")));
    r.b.go(&r.common, r.files.dir.join("beta"), None);
    r.settle();
    r.letter_key(b'V', CTRL);
    assert_eq!((r.names(), r.inside("").len()), (vec!["two.txt"], 4));
    assert_eq!(r.chosen(), ["two.txt"], "what came is selected");
    r.letter_key(b'V', CTRL);
    assert_eq!(r.b.said.as_deref(), Some("There are no files to paste"), "a cut file is pasted once");
    r.letter_key(b'Z', CTRL);
    assert!(r.names().is_empty());
    r.b.go(&r.common, r.files.dir.clone(), None);
    r.settle();
    let at = r.at("two.txt");
    r.click(at, NONE);
    r.key(vk::DELETE, NONE);
    assert!(!r.names().contains(&"two.txt"));
    assert!(r.b.tab().pick.at.is_some(), "the keyboard is on what took its place");
    r.letter_key(b'Z', CTRL);
    assert!(r.names().contains(&"two.txt"));
}

#[test]
fn a_new_folder_asks_for_its_name() {
    let mut r = Rig::new("new", some);
    r.letter_key(b'N', Mods { ctrl: true, shift: true, alt: false });
    let Some(Do::Type(t)) = r.asked.last() else { panic!("no box") };
    assert_eq!((t.field, t.text.as_str()), (Field::Name, "New folder"));
    r.type_in("mine");
    assert_eq!(r.chosen(), ["mine"]);
    r.letter_key(b'Z', CTRL);
    r.letter_key(b'Z', CTRL);
    assert_eq!(r.names().len(), 5);
}

#[test]
fn files_are_dragged_by_their_name_and_a_box_drawn_beside_it() {
    let mut r = Rig::new("drag", some);
    r.drawn();
    let (x, y) = r.at("one.txt");
    r.b.down(&mut r.common, x, y, NONE, false);
    r.b.moved(&r.common, x + 2.0, y);
    assert!(r.b.todo.iter().all(|d| !matches!(d, Do::Drag(_))), "a hand that shakes isn't dragging");
    r.b.moved(&r.common, x + 20.0, y);
    r.settle();
    assert!(matches!(r.asked.last(), Some(Do::Drag(f)) if f == &vec![r.files.dir.join("one.txt")]));
    // Beside the name a box starts, over two files.
    let x = r.b.frame.files.x + 400.0;
    r.b.down(&mut r.common, x, y, NONE, false);
    r.b.moved(&r.common, x + 10.0, y + ROW);
    assert!(r.b.drawn_box().is_some());
    assert_eq!(r.chosen(), ["one.txt", "three.txt"]);
    r.b.up_at(&mut r.common, x + 10.0, y + ROW);
    assert_eq!((r.chosen().len(), r.b.drawn_box()), (2, None));
    // Dragging one of them takes both.
    let (x, y) = r.at("three.txt");
    r.b.down(&mut r.common, x, y, NONE, false);
    r.b.moved(&r.common, x, y + 20.0);
    r.settle();
    assert!(matches!(r.asked.last(), Some(Do::Drag(f)) if f.len() == 2));
    // And a click on one of them leaves the other.
    r.click((x, y), NONE);
    assert_eq!(r.chosen(), ["three.txt"]);
}

#[test]
fn files_dropped_on_a_folder_go_into_it() {
    let mut r = Rig::new("drop", some);
    r.drawn();
    let files = [r.files.dir.join("one.txt")];
    let can = (true, true);
    let on_itself = r.at("two.txt");
    assert_eq!(r.b.over(&r.common, on_itself, &files, NONE, can), Effect::Nothing, "it's here already");
    let beta = r.at("beta");
    assert_eq!(r.b.over(&r.common, beta, &files, NONE, can), Effect::Move);
    assert_eq!(r.b.drop, Some(Mark::File(r.place("beta"))));
    assert_eq!(r.b.over(&r.common, beta, &files, CTRL, can), Effect::Copy);
    r.b.dropped(&r.common, beta, &files, NONE, can);
    r.settle();
    assert_eq!((r.inside("beta"), r.b.drop), (vec!["one.txt".to_string()], None));
    r.letter_key(b'Z', CTRL);
    assert!(r.inside("beta").is_empty() && r.names().contains(&"one.txt"));
    // Held there, the folder opens.
    let alpha = r.at("alpha");
    r.b.over(&r.common, alpha, &files, NONE, can);
    r.b.tick(&r.common, Tick::Spring);
    r.settle();
    assert_eq!(r.b.tab().path, r.files.dir.join("alpha"));
}

#[test]
fn tabs_come_and_go() {
    let mut r = Rig::new("tabs", some);
    r.letter_key(b'T', CTRL);
    assert_eq!((r.b.tabs.len(), r.b.tab), (2, 1));
    r.b.go(&r.common, r.files.dir.join("alpha"), None);
    r.settle();
    r.key(vk::TAB, CTRL);
    assert_eq!((r.b.tab, r.b.tab().path.clone()), (0, r.files.dir.clone()));
    let beta = r.at("beta");
    r.b.middle(&mut r.common, beta.0, beta.1);
    r.settle();
    assert_eq!((r.b.tabs.len(), r.b.tab().path.clone()), (3, r.files.dir.join("beta")));
    r.letter_key(b'W', CTRL);
    r.letter_key(b'W', CTRL);
    assert_eq!(r.b.tabs.len(), 1);
    r.letter_key(b'W', CTRL);
    assert!(matches!(r.asked.last(), Some(Do::Close)), "the last tab is the window");
}

#[test]
fn what_changes_on_the_disk_shows_and_the_selection_stays() {
    let mut r = Rig::new("disk", some);
    let at = r.at("three.txt");
    r.click(at, NONE);
    r.files.file("aaa.txt", b"new");
    r.b.changed();
    r.settle();
    assert_eq!((r.names()[2], r.chosen()), ("aaa.txt", vec!["three.txt".to_string()]));
    // The folder itself goes: the nearest that's there.
    r.b.go(&r.common, r.files.dir.join("alpha"), None);
    r.settle();
    ops::run(What::Erase(vec![r.files.dir.join("alpha")]), HWND::default(), true);
    r.b.changed();
    r.settle();
    assert_eq!(r.b.tab().path, r.files.dir);
    assert_eq!(r.b.said.as_deref(), Some("alpha isn't there any more"));
}

#[test]
fn a_column_sorts_and_again_turns_it_round() {
    let mut r = Rig::new("sort", some);
    let size = r.b.frame.columns()[3].unwrap();
    let at = (size.0 + 20.0, r.b.frame.head.y + 10.0);
    r.click(at, NONE);
    assert_eq!(&r.names()[2..], ["three.txt", "two.txt", "one.txt"], "the largest first");
    r.click(at, NONE);
    assert_eq!(&r.names()[2..], ["one.txt", "two.txt", "three.txt"]);
}

#[test]
fn letters_jump_and_space_previews() {
    let mut r = Rig::new("letters", some);
    "tw".chars().for_each(|c| r.b.letter(c));
    assert_eq!(r.chosen(), ["two.txt"]);
    r.b.word.1 = None;
    r.b.letter('t');
    assert_eq!(r.chosen(), ["three.txt"], "round to the first");
    r.b.letter('t');
    assert_eq!(r.chosen(), ["two.txt"], "the same letter goes on");
    r.key(vk::UP, NONE);
    r.key(vk::DOWN, NONE);
    r.b.letter(' ');
    r.settle();
    assert!(r.b.peek && matches!(r.asked.last(), Some(Do::Peek { name, .. }) if name == "two.txt"));
    r.key(vk::UP, NONE);
    assert!(matches!(r.asked.last(), Some(Do::Peek { name, .. }) if name == "three.txt"), "the preview goes along");
    r.key(vk::ESCAPE, NONE);
    assert!(!r.b.peek && matches!(r.asked.last(), Some(Do::PeekClose(Some(_)))));
}

#[test]
fn the_dial_moves_opens_goes_up_and_sizes() {
    use nightsky_win::files::Dial;
    let mut r = Rig::new("dial", some);
    r.b.dial(&mut r.common, Dial::Right);
    assert_eq!(r.chosen(), ["alpha"]);
    r.b.dial(&mut r.common, Dial::Press);
    r.settle();
    assert_eq!(r.b.tab().path, r.files.dir.join("alpha"));
    r.b.dial(&mut r.common, Dial::Up);
    r.settle();
    assert_eq!((r.b.tab().path.clone(), r.chosen()), (r.files.dir.clone(), vec!["alpha".to_string()]));
    r.b.dial(&mut r.common, Dial::Larger);
    assert_eq!(r.b.tab().view, View::Grid(0));
    r.b.dial(&mut r.common, Dial::Smaller);
    assert_eq!(r.b.tab().view, View::List);
}

#[test]
fn the_menu_is_asked_for_whats_under_the_pointer() {
    let mut r = Rig::new("menu", some);
    let at = r.at("one.txt");
    r.b.right(&r.common, at.0, at.1);
    r.settle();
    assert!(matches!(r.asked.last(), Some(Do::Menu(a)) if a.ours && a.items == vec![r.files.dir.join("one.txt")]));
    let f = r.b.frame.files;
    r.b.right(&r.common, f.x + 100.0, f.bottom() - 5.0);
    r.settle();
    assert!(matches!(r.asked.last(), Some(Do::Menu(a)) if a.items.is_empty() && a.folder == r.files.dir));
}

#[test]
fn scrolling_is_smooth_and_stops_at_the_end() {
    let mut r = Rig::new("scroll", |b| (0..100).for_each(|i| drop(b.file(&format!("{i:03}.txt"), b""))));
    r.b.wheel(&mut r.common, 400.0, 300.0, 1.0, false);
    assert!(r.b.moving());
    for _ in 0..120 {
        r.b.advance(1.0 / 60.0, false);
    }
    assert_eq!((r.b.tab().by, r.b.moving()), (NOTCH, false));
    r.b.wheel(&mut r.common, 400.0, 300.0, 1000.0, false);
    r.b.advance(1.0, true);
    assert_eq!(r.b.tab().by, r.b.frame.most_scroll(100));
    r.key(vk::HOME, SHIFT);
    r.b.advance(1.0, true);
    assert_eq!(r.b.tab().by, 0.0);
}

#[test]
fn many_tabs_are_not_opened_by_mistake() {
    let mut r = Rig::new("many", |b| (0..20).for_each(|i| drop(b.file(&format!("{i:03}.txt"), b""))));
    r.letter_key(b'A', CTRL);
    r.key(vk::RETURN, NONE);
    assert!(r.asked.iter().all(|d| !matches!(d, Do::Open(_))));
    assert!(r.b.said.is_some());
    r.key(vk::HOME, NONE);
    r.key(vk::DOWN, SHIFT);
    r.key(vk::RETURN, NONE);
    assert_eq!(r.asked.iter().filter(|d| matches!(d, Do::Open(_))).count(), 2);
}
