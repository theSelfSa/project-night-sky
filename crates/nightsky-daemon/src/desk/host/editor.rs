//! Editing on the desktop: what the pointer and the keys do on the editor's
//! pages. Everything goes through the same [`Editing`] the settings app and
//! the side panel use, and is kept at once: closing the editor saves nothing.

use std::time::{Duration, Instant};

use nightsky_widgets::edit::{Do, Guides};
use nightsky_widgets::kinds::KINDS;
use nightsky_widgets::options::Hover;

use super::{ROOM_SECONDS, State, feed};
use crate::desk::host::CLOSE_WAIT;
use crate::desk::overlay::{self, Cursor, Dip, Frame, Input, REACH, View};
use crate::desk::reader;
use crate::desk::scene::Shown;
use crate::desk::time;
use crate::desk::whole::Sizes;
use crate::island::spectrum::BANDS;

mod vk {
    pub const BACK: u32 = 0x08;
    pub const TAB: u32 = 0x09;
    pub const ENTER: u32 = 0x0D;
    pub const ESCAPE: u32 = 0x1B;
    pub const LEFT: u32 = 0x25;
    pub const UP: u32 = 0x26;
    pub const RIGHT: u32 = 0x27;
    pub const DOWN: u32 = 0x28;
    pub const DELETE: u32 = 0x2E;
    pub const C: u32 = 0x43;
    pub const D: u32 = 0x44;
    pub const L: u32 = 0x4C;
    pub const R: u32 = 0x52;
    pub const S: u32 = 0x53;
    pub const V: u32 = 0x56;
    pub const Y: u32 = 0x59;
    pub const Z: u32 = 0x5A;
    pub const PLUS_PAD: u32 = 0x6B;
    pub const MINUS_PAD: u32 = 0x6D;
    pub const PLUS: u32 = 0xBB;
    pub const MINUS: u32 = 0xBD;
}

/// A word at the foot of the screen stays this long.
const WORD: Duration = Duration::from_millis(3500);
/// What can be done, while nothing is chosen.
const HINT: &str = "Drag to move, corners to resize. Delete removes, Ctrl+Z undoes, Esc closes.";
const TRYING: &str = "Trying it out. Esc goes back to editing.";
const DIPPING: &str = "Click the wallpaper to take a colour from it";

impl State {
    /// Opens the editor over every screen, or brings it forward, with a
    /// widget chosen if there's one in mind.
    pub(super) fn open_editor(&mut self, which: Option<(usize, u64)>) {
        if !self.settings.on {
            crate::log::info("desk editor: widgets are off, so there's nothing to edit");
            return;
        }
        if let Some(o) = &mut self.editor {
            if let Some(p) = o.pages.get(which.map_or(0, |(i, _)| i)) {
                p.show(true);
            }
            if which.is_some() {
                self.choose(which);
            }
            return;
        }
        if let Some((o, _)) = self.closing.take() {
            self.leaving.extend(o.close(false));
        }
        // One can't edit what isn't told.
        if self.curtain {
            self.order(super::Order::Curtain(Some(false)));
        }
        let all: Vec<_> = self.screens.iter().map(|s| s.rect).collect();
        let mut pages = Vec::new();
        for (i, s) in self.screens.iter().enumerate() {
            match overlay::page(i, &s.id, s.rect, s.scale, reader::backdrop_of(&s.id, s.rect, &all)) {
                Ok(p) => pages.push(p),
                Err(e) => {
                    crate::log::warn(format!("desk: the editor's window wasn't made ({e})"));
                    return;
                }
            }
        }
        if pages.is_empty() {
            return;
        }
        let back_to = overlay::front_to_return();
        self.editor = Some(overlay::Overlay { pages, held: None, chosen: which, trying: false, dip: None, word: None, back_to });
        self.draw_pages();
        let first = which.map_or(0, |(i, _)| i);
        if let Some(o) = &self.editor {
            for (n, p) in o.pages.iter().enumerate() {
                p.show(n == first);
            }
        }
        self.news = true;
        feed::ask(feed::Ask::Panel);
    }

    /// Closes the editor. Its pages stay until the desktop under them has
    /// drawn itself, so nothing is seen to jump.
    pub(super) fn close_editor(&mut self) {
        let Some(mut o) = self.editor.take() else { return };
        if let Some(i) = o.held.take() {
            self.let_go(i, false);
        }
        for w in self.screens.iter_mut().flat_map(|s| &mut s.widgets) {
            w.glide.snap(w.is.rect);
            (w.over, w.dirty, w.kept) = (false, true, None);
        }
        self.closing = Some((o, time::instant()));
        self.write(true);
        self.news = true;
    }

    /// The pages go once the desktop is as they showed it.
    pub(super) fn close_when_drawn(&mut self) {
        let Some((_, since)) = &self.closing else { return };
        let late = time::instant().saturating_duration_since(*since) >= CLOSE_WAIT || self.host.is_none() || self.aside();
        let there = |i: usize| self.paused(i) || self.screens[i].widgets.iter().all(|w| w.fade.to <= 0.0 || !w.dirty && w.surface.as_ref().is_some_and(|f| f.drawn));
        if (late || (0..self.screens.len()).all(there))
            && let Some((o, _)) = self.closing.take()
        {
            // Every way out comes here: the keyboard goes back to the app
            // that had it.
            self.leaving.extend(o.close(self.by_panel));
            self.by_panel = false;
        }
    }

    pub(super) fn choose(&mut self, which: Option<(usize, u64)>) {
        let there = which.filter(|(i, id)| self.screens.get(*i).is_some_and(|s| s.edit.board.at(*id).is_some()));
        if let Some(o) = &mut self.editor {
            if o.chosen != there {
                o.chosen = there;
                self.news = true;
            }
            o.pages.iter_mut().for_each(|p| p.dirty = true);
        }
    }

    pub(super) fn word(&mut self, w: impl Into<String>) {
        if let Some(o) = &mut self.editor {
            o.word = Some((w.into(), time::instant()));
            o.pages.iter_mut().for_each(|p| p.dirty = true);
        }
    }

    pub(super) fn try_it(&mut self, on: bool) {
        if let Some(o) = &mut self.editor {
            (o.trying, o.dip, o.word) = (on, None, None);
            for p in &mut o.pages {
                (p.over, p.dirty) = (None, true);
            }
        }
        self.screens.iter_mut().flat_map(|s| &mut s.widgets).for_each(|w| w.over = false);
        self.news = true;
    }

    /// The next click on the wallpaper gives this option its colour.
    pub(super) fn dip(&mut self, dip: Option<Dip>) {
        if let Some(o) = &mut self.editor {
            o.dip = dip;
            o.pages.iter_mut().for_each(|p| p.dirty = true);
            if let (Some(_), Some(p)) = (&o.dip, o.pages.first()) {
                p.show(true);
            }
        }
        self.news = true;
    }

    /// Does one thing to a page's widgets, by hand.
    fn does(&mut self, i: usize, what: Do) {
        let undo = matches!(what, Do::Undo | Do::Redo);
        let done = self.act(i, what);
        if let Some(no) = done.no {
            self.word(no);
        }
        let had = self.editor.as_ref().and_then(|o| o.chosen);
        if done.choose.is_some() {
            self.choose(done.choose.map(|id| (i, id)));
        } else if done.changed && !undo {
            self.choose(None);
        } else {
            // What was chosen may be gone.
            self.choose(had);
        }
    }

    /// The minute's part of the editor: a word that has been read goes.
    pub(super) fn word_over(&mut self) {
        if let Some(o) = &mut self.editor
            && o.word.as_ref().is_some_and(|(_, at)| time::instant().saturating_duration_since(*at) >= WORD)
        {
            o.word = None;
            o.pages.iter_mut().for_each(|p| p.dirty = true);
        }
    }

    pub(super) fn word_until(&self) -> Option<Instant> {
        Some(self.editor.as_ref()?.word.as_ref()?.1 + WORD)
    }

    pub(super) fn draw_pages(&mut self) {
        let now = self.now_ms();
        let facts = self.known.facts(self.sound.as_ref().map_or([0.0; BANDS], |s| s.levels));
        let Some(o) = &mut self.editor else { return };
        for (i, p) in o.pages.iter_mut().enumerate() {
            let Some(s) = self.screens.iter().find(|s| s.id == p.screen) else { continue };
            let moves = s.widgets.iter().any(|w| !w.glide.settled(now) || (o.trying && w.fade.moving(now)));
            if !(p.dirty || p.stale || moves || std::mem::replace(&mut p.moved, moves)) {
                continue;
            }
            p.moved = moves;
            let chosen = o.chosen.filter(|(n, _)| *n == i).and_then(|(_, id)| s.edit.board.item(id)).map(|it| {
                let says = (o.held == Some(i) && s.edit.holding()).then(|| match s.edit.grip() {
                    None => format!("{:.0}, {:.0}", it.rect.x, it.rect.y),
                    Some(_) if it.is_panel() => format!("{:.0} × {:.0}", it.rect.w, it.rect.h),
                    Some(_) => format!("{:.0}%", it.zoom * 100.0),
                });
                Frame { id: it.id, locked: it.locked, panel: it.is_panel(), says }
            });
            let word = match (&o.word, &o.dip, o.trying) {
                (Some((w, _)), ..) => Some(w.as_str()),
                (_, Some(_), _) => Some(DIPPING),
                (_, _, true) => Some(TRYING),
                _ => (o.chosen.is_none() && i == 0).then_some(HINT),
            };
            let widget = |id: u64| s.widgets.iter().find(|w| w.is.id == id);
            let at = |id: u64| {
                let Some(w) = widget(id) else { return (0.0, 0.0, 1.0) };
                let (r, to) = (w.glide.at(now), w.glide.target());
                (r.x - to.x, r.y - to.y, if o.trying { w.fade.now(now) } else { 1.0 })
            };
            p.draw(&View { facts: &facts, widgets: s.all(), reading: s.reading.as_deref(), fills: &self.fills, chosen, at: &at, trying: o.trying, accent: self.settings.accent, word });
        }
    }

    /// Whether anything on the pages is on its way.
    pub(super) fn pages_moving(&self, now: f64) -> bool {
        self.editor.as_ref().is_some_and(|o| self.screens.iter().flat_map(|s| &s.widgets).any(|w| !w.glide.settled(now) || (o.trying && w.fade.moving(now))))
    }

    /// The hand lets go of what it held, and it's kept unless `back`.
    fn let_go(&mut self, i: usize, back: bool) {
        let facts = self.known.facts([0.0; BANDS]);
        let m = Sizes { g: self.ruler.gfx(), facts: &facts };
        let Some(s) = self.screens.get_mut(i) else { return };
        let moved = if back {
            s.edit.cancel(&m);
            false
        } else {
            s.edit.drop(&m)
        };
        self.changed(i, moved, Some(ROOM_SECONDS));
    }

    fn page_of(&self, i: usize) -> Option<usize> {
        let p = self.editor.as_ref()?.pages.get(i)?;
        self.screens.iter().position(|s| s.id == p.screen)
    }

    /// The handle of the chosen widget's frame at a spot of page `i`.
    fn grip_under(&self, i: usize, (x, y): (f32, f32)) -> Option<(i8, i8)> {
        let (n, id) = self.editor.as_ref()?.chosen?;
        let s = self.screens.get(i).filter(|_| n == i)?;
        let it = s.edit.board.item(id).filter(|it| !it.locked)?;
        let around = Shown::of(&s.edit.board, s.edit.board.at(id)?, s.per, s.scale)?.rect.grown(6.0 * s.scale);
        overlay::grips(it.is_panel())
            .map(|g| (g, overlay::grip_at(&around, g)))
            .map(|(g, (gx, gy))| (g, (gx - x).hypot(gy - y)))
            .filter(|(_, far)| *far <= REACH * s.scale)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(g, _)| g)
    }

    pub(super) fn editor_input(&mut self, input: Input) {
        let page = match input {
            Input::Close => return self.close_editor(),
            Input::Key { page, .. } | Input::Down { page, .. } | Input::Move { page, .. } | Input::Up { page, .. } | Input::Right { page, .. } | Input::Wheel { page, .. } => page,
        };
        let Some(i) = self.page_of(page) else { return };
        let Some(o) = &self.editor else { return };
        let (trying, dipping, chosen, held) = (o.trying, o.dip.clone(), o.chosen, o.held);
        let per = self.screens[i].per;
        match input {
            Input::Key { vk, shift, ctrl, .. } => self.key(i, vk, shift, ctrl),
            Input::Down { x, y, .. } => {
                if let Some(d) = dipping {
                    let colour = self.editor.as_ref().and_then(|o| o.pages.get(page)).and_then(|p| p.colour(x, y));
                    if let Some(o) = &mut self.editor {
                        o.dip = None;
                    }
                    if let Some(c) = colour {
                        self.does(i, Do::Set { id: d.id, key: d.key, value: nightsky_widgets::colour::hex(c).into(), hold: false });
                        self.choose(chosen);
                    }
                    self.news = true;
                    return;
                }
                if trying {
                    let hit = self.under(i, page, x, y);
                    if let Some((id, part)) = hit
                        && let Some(look) = self.screens[i].edit.board.item(id).map(|o| o.look.clone())
                        && let Some(says) = self.click(i, id, part, &look, false)
                    {
                        self.word(says);
                    }
                    return;
                }
                let grip = self.grip_under(i, (x, y));
                let id = if grip.is_some() { chosen.map(|(_, id)| id) } else { self.screens[i].edit.under(x / per, y / per) };
                self.choose(id.map(|id| (i, id)));
                if let Some(id) = id {
                    self.screens[i].edit.grab(id, grip, x / per, y / per);
                    if let Some(o) = &mut self.editor {
                        o.held = Some(i);
                    }
                }
            }
            Input::Move { x, y, free, .. } => {
                if held == Some(i) {
                    let facts = self.known.facts([0.0; BANDS]);
                    let m = Sizes { g: self.ruler.gfx(), facts: &facts };
                    let e = &mut self.screens[i].edit;
                    let was = e.holding();
                    let g = e.drag(x / per, y / per, free, &m);
                    if !e.holding() {
                        // Pressed, but not moved yet; or it's locked.
                        return;
                    }
                    let on = |v: Option<f32>| v.map(|v| (v * per).round());
                    if let Some(p) = self.editor.as_mut().and_then(|o| o.pages.get_mut(page)) {
                        (p.guides, p.over, p.dirty) = (Guides { x: on(g.x), y: on(g.y) }, None, true);
                    }
                    self.sync(i, None);
                    // The side panel gets out of the way.
                    self.news |= !was;
                    return;
                }
                let grip = if trying || dipping.is_some() { None } else { self.grip_under(i, (x, y)) };
                let over = if dipping.is_some() { None } else { self.under(i, page, x, y) };
                overlay::cursor(match (grip, &over) {
                    _ if dipping.is_some() => Cursor::Cross,
                    (Some((a, b)), _) => Cursor::Size(a, b),
                    (_, Some((_, part))) if trying => if part.is_some() { Cursor::Hand } else { Cursor::Arrow },
                    (_, Some(_)) => Cursor::Move,
                    _ => Cursor::Arrow,
                });
                let over = over.map(|(id, _)| id);
                let Some(p) = self.editor.as_mut().and_then(|o| o.pages.get_mut(page)) else { return };
                if p.over != over {
                    (p.over, p.dirty) = (over, true);
                    for w in self.screens[i].widgets.iter_mut() {
                        w.over = trying && Some(w.is.id) == over;
                    }
                }
            }
            Input::Up { .. } => {
                let Some(i) = held else { return };
                if let Some(o) = &mut self.editor {
                    o.held = None;
                    o.pages.iter_mut().for_each(|p| p.guides = Guides::default());
                }
                self.let_go(i, false);
            }
            Input::Wheel { x, y, notches, .. } => {
                let Some(p) = self.editor.as_ref().and_then(|o| o.pages.get(page)).filter(|_| !trying && dipping.is_none() && held.is_none()) else { return };
                let (x, y) = (x - p.rect.0 as f32, y - p.rect.1 as f32);
                let id = self.screens[i].edit.under(x / per, y / per).or(chosen.filter(|(n, _)| *n == i).map(|(_, id)| id));
                if let Some(id) = id {
                    self.grow(i, id, 1.05f32.powf(notches));
                }
            }
            // The side panel has the rest; it may have been closed.
            Input::Right { x, y, .. } if !trying && dipping.is_none() => {
                let id = self.screens[i].edit.under(x / per, y / per);
                self.choose(id.map(|id| (i, id)));
                feed::ask(feed::Ask::Panel);
            }
            Input::Right { .. } | Input::Close => {}
        }
    }

    /// The widget at a spot of a page, and which part of it does something.
    fn under(&self, i: usize, page: usize, x: f32, y: f32) -> Option<(u64, Option<crate::desk::pen::Hit>)> {
        let (s, o) = (&self.screens[i], self.editor.as_ref()?);
        let seen = |id: u64| !o.trying || s.edit.board.item(id).is_some_and(|it| !it.look.through && (it.look.hover == Hover::Only || s.widgets.iter().any(|w| w.is.id == id && w.fade.to > 0.0)));
        let id = s.edit.under(x / s.per, y / s.per).filter(|id| seen(*id))?;
        Some((id, o.pages.get(page)?.hit(id, x, y)))
    }

    /// A widget larger or smaller by `k`; a panel by its sides.
    fn grow(&mut self, i: usize, id: u64, k: f32) {
        if let Some(zoom) = self.screens[i].edit.board.item(id).map(|o| o.zoom * k) {
            self.does(i, Do::Zoom { id, zoom, hold: false });
        }
    }

    fn key(&mut self, i: usize, vk: u32, shift: bool, ctrl: bool) {
        let Some(o) = &self.editor else { return };
        let chosen = o.chosen;
        // Out of what's nearest first: a hand, a try, a choice, the editor.
        if vk == vk::ESCAPE {
            if let Some(h) = o.held {
                if let Some(o) = &mut self.editor {
                    o.held = None;
                    o.pages.iter_mut().for_each(|p| p.guides = Guides::default());
                }
                self.let_go(h, true);
            } else if o.dip.is_some() {
                self.dip(None);
            } else if o.trying {
                self.try_it(false);
            } else if chosen.is_some() {
                self.choose(None);
            } else {
                self.close_editor();
            }
            return;
        }
        if o.trying || o.held.is_some() || o.dip.is_some() {
            return;
        }
        // The page the chosen widget is on, whichever has the keyboard.
        let on = chosen.map_or(i, |(n, _)| n);
        match vk {
            vk::ENTER => return self.close_editor(),
            vk::Z if ctrl => return self.does(on, if shift { Do::Redo } else { Do::Undo }),
            vk::Y if ctrl => return self.does(on, Do::Redo),
            vk::TAB => {
                let all: Vec<(usize, u64)> = self.screens.iter().enumerate().flat_map(|(n, s)| s.edit.board.items.iter().map(move |it| (n, it.id))).collect();
                if all.is_empty() {
                    return;
                }
                let at = all.iter().position(|a| Some(*a) == chosen);
                let next = match (at, shift) {
                    (None, false) => 0,
                    (None, true) => all.len() - 1,
                    (Some(a), false) => (a + 1) % all.len(),
                    (Some(a), true) => (a + all.len() - 1) % all.len(),
                };
                return self.choose(Some(all[next]));
            }
            _ => {}
        }
        let Some((i, id)) = chosen else { return };
        let Some((kind, locked)) = self.screens[i].edit.board.item(id).map(|o| (o.kind, o.locked)) else { return };
        let by = if shift { 40.0 } else { 4.0 };
        let what = match vk {
            vk::LEFT => Do::Nudge { id, x: -by, y: 0.0 },
            vk::RIGHT => Do::Nudge { id, x: by, y: 0.0 },
            vk::UP => Do::Nudge { id, x: 0.0, y: -by },
            vk::DOWN => Do::Nudge { id, x: 0.0, y: by },
            vk::DELETE | vk::BACK => {
                self.does(i, Do::Remove { id });
                return self.word(format!("{} removed. Ctrl+Z brings it back.", kind.title()));
            }
            vk::D if ctrl => Do::Twin { id },
            vk::C if ctrl => {
                self.does(i, Do::Copy { id });
                return self.word("Style copied. Choose another widget and press Ctrl+V.");
            }
            vk::V if ctrl => Do::Paste { id },
            vk::L if !ctrl => Do::Lock { id, on: !locked },
            // The next style of the same kind.
            vk::S if !ctrl => {
                let of: Vec<&str> = KINDS.iter().filter(|k| k.group == kind.group && k.styles()).map(|k| k.id).collect();
                let Some(at) = of.iter().position(|k| *k == kind.id) else { return };
                Do::Kind { id, kind: of[(at + 1) % of.len()].into() }
            }
            vk::R if !ctrl => Do::Reset { id: Some(id), key: None },
            vk::PLUS | vk::PLUS_PAD => return self.grow(i, id, 1.05),
            vk::MINUS | vk::MINUS_PAD => return self.grow(i, id, 1.0 / 1.05),
            _ => return,
        };
        self.does(i, what);
    }
}
