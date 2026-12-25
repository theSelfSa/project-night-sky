//! The shelf on the island: files dragged over it are held there, and its
//! pane on the dashboard lists them, to drag out again, open or clear.

use std::time::Instant;

use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING;

use super::Scene;
use super::content::Content;
use super::dashboard::{PANE, Pane};
use super::states::Spot;
use crate::island::form;
use crate::island::gfx::{Gfx, rect};
use crate::island::shelf::name_and_folder;

/// The most lines the pane lists; past that the last says how many more.
const LINES: usize = 3;
/// The pane's right column: how many, drag them all, clear.
const SIDE: f32 = 78.0;

/// What the pointer is on, on the shelf's pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfHit {
    /// One file's line: dragged, that file goes; clicked, it opens.
    File(usize),
    /// How many there are: dragged, they all go together.
    All,
    /// Lets go of them all (the files stay where they are).
    Clear,
}

/// A line's place in the pane, from its top left: its top and height.
fn line_at(i: usize) -> (f32, f32) {
    let row = (PANE.1 - 12.0) / LINES as f32;
    (6.0 + i as f32 * row, row)
}

/// Where in the pane (from its top left) each part is, for drawing and the pointer.
fn side() -> (f32, f32) {
    (PANE.0 - 34.0 - SIDE, SIDE)
}

fn clear_rect() -> (f32, f32, f32, f32) {
    let (sx, sw) = side();
    (sx, 50.0, sw, 24.0)
}

fn all_rect() -> (f32, f32, f32, f32) {
    let (sx, sw) = side();
    (sx, 6.0, sw, 40.0)
}

/// What's under a point in the pane, given its top left and the files held.
pub(super) fn shelf_part(ox: f32, oy: f32, x: f32, y: f32, held: usize) -> Option<ShelfHit> {
    let (px, py) = (x - ox, y - oy);
    let inside = |(rx, ry, rw, rh): (f32, f32, f32, f32)| px >= rx && px <= rx + rw && py >= ry && py <= ry + rh;
    if held == 0 {
        return None;
    }
    if inside(clear_rect()) {
        return Some(ShelfHit::Clear);
    }
    if inside(all_rect()) {
        return Some(ShelfHit::All);
    }
    let (sx, _) = side();
    if px < 14.0 || px > sx - 6.0 {
        return None;
    }
    let shown = if held > LINES { LINES - 1 } else { held };
    (0..shown).find(|i| {
        let (top, h) = line_at(*i);
        py >= top && py < top + h
    }).map(ShelfHit::File)
}

/// What the island says as files come over it or are dropped there.
pub(super) fn shelf_words(count: usize, over: bool) -> String {
    let files = |n: usize| if n == 1 { "1 file".to_string() } else { format!("{n} files") };
    match (over, count) {
        (true, 0) => "Drop to hold here".into(),
        (true, n) => format!("Drop to hold here · {} held", files(n)),
        (false, n) => format!("Holding {} · on the dashboard", files(n)),
    }
}

impl Scene {
    /// The files held now (the island thread keeps them; this is to draw).
    pub fn set_shelf(&mut self, files: Vec<String>) {
        if self.shelf != files {
            self.shelf = files;
            if self.dashboard {
                self.keep_page();
            }
            self.retarget();
        }
    }

    /// Files are dragged over the island, or went away; true when that
    /// changed what's on show.
    pub fn set_shelf_over(&mut self, on: bool) -> bool {
        if self.shelf_over == on {
            return false;
        }
        self.shelf_over = on;
        self.retarget();
        true
    }

    /// Files were dropped: it says how many it holds, for a moment.
    pub fn shelf_dropped(&mut self, now: Instant) {
        self.shelf_over = false;
        self.passing = Some((Content::Shelf { count: self.shelf.len(), over: false }, now));
        self.retarget();
    }

    /// The shelf's say on the island now: files being dragged over it.
    pub(super) fn shelf_now(&self) -> Option<Content> {
        (self.shelf_over && !self.dashboard).then_some(Content::Shelf { count: self.shelf.len(), over: true })
    }

    /// Something of the shelf is on show, so the island has to take the pointer there.
    pub fn shelf_showing(&self) -> bool {
        self.shelf_over || matches!(self.current, Some(Content::Shelf { .. })) || (self.dashboard && self.pane == Pane::Shelf)
    }

    /// The shelf's word is on the island: a click there opens its pane.
    pub fn shelf_word(&self) -> bool {
        !self.dashboard && matches!(self.current, Some(Content::Shelf { .. })) && !self.shelf.is_empty()
    }

    /// The part of the shelf's pane under the pointer (canvas DIPs), if any.
    pub fn shelf_hit(&self, x: f32, y: f32) -> Option<ShelfHit> {
        if !matches!(self.current, Some(Content::Dashboard)) || self.pane != Pane::Shelf || (self.page.value - self.page.target).abs() > 6.0 {
            return None;
        }
        let well = form::well_rect(self.form, self.shape_now());
        let (ox, oy) = ((well.left + well.right - PANE.0) / 2.0, (well.top + well.bottom - PANE.1) / 2.0);
        shelf_part(ox, oy, x, y, self.shelf.len())
    }

    /// The files a part stands for: one, or all of them.
    pub fn shelf_files(&self, hit: ShelfHit) -> Vec<String> {
        match hit {
            ShelfHit::File(i) => self.shelf.get(i).cloned().into_iter().collect(),
            ShelfHit::All => self.shelf.clone(),
            ShelfHit::Clear => Vec::new(),
        }
    }

    /// The files held, a line each, and on the right how many with Clear under it.
    pub(super) fn shelf_pane(&self, g: &Gfx, s: Spot) {
        let Spot { x, y, a, .. } = s;
        let tk = g.theme.clone();
        let f = &g.fonts;
        let held = self.shelf.len();
        let (sx, sw) = side();
        let more = held > LINES;
        let shown = if more { LINES - 1 } else { held };
        for (i, path) in self.shelf.iter().take(shown).enumerate() {
            let (top, h) = line_at(i);
            let (name, folder) = name_and_folder(path);
            g.icon("file", x + 26.0, y + top + h / 2.0, 12.0, tk.soft, a);
            let room = sx - 52.0;
            let folder_w = if folder.is_empty() { 0.0 } else { (room * 0.34).min(90.0) };
            g.left(&name, &f.small, rect(x + 42.0, y + top, room - folder_w - 6.0, h), tk.ink, a);
            if folder_w > 0.0 {
                g.text(&folder, &f.tiny, rect(x + 42.0 + room - folder_w, y + top, folder_w, h), tk.dim, a, DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
        }
        if more {
            let (top, h) = line_at(LINES - 1);
            g.left(&format!("+{} more · drag the count for all", held - shown), &f.tiny, rect(x + 42.0, y + top, sx - 52.0, h), tk.soft, a);
        }
        let (ax, ay, aw, ah) = all_rect();
        g.icon("shelf", x + ax + 14.0, y + ay + ah / 2.0, 15.0, tk.accent, a);
        let count = if held == 1 { "1 file".to_string() } else { format!("{held} files") };
        g.left(&count, &f.label, rect(x + ax + 28.0, y + ay + 2.0, aw - 28.0, 20.0), tk.ink, a);
        g.left("drag out", &f.tiny, rect(x + ax + 28.0, y + ay + 20.0, aw - 28.0, 15.0), tk.dim, a);
        let (cx, cy, cw, ch) = clear_rect();
        g.fill_round(rect(x + cx, y + cy, cw, ch), 0.0, tk.ink, 0.08 * a);
        g.center("Clear", &f.tiny, rect(x + cx, y + cy, cw, ch), tk.ink, a);
        let _ = sw;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_finds_a_line_the_count_or_clear() {
        let (ox, oy) = (100.0, 10.0);
        let (top, h) = line_at(1);
        assert_eq!(shelf_part(ox, oy, ox + 60.0, oy + top + h / 2.0, 3), Some(ShelfHit::File(1)));
        assert_eq!(shelf_part(ox, oy, ox + 60.0, oy + top + h / 2.0, 1), None, "no second line with one file");
        let (cx, cy, cw, ch) = clear_rect();
        assert_eq!(shelf_part(ox, oy, ox + cx + cw / 2.0, oy + cy + ch / 2.0, 2), Some(ShelfHit::Clear));
        let (ax, ay, aw, ah) = all_rect();
        assert_eq!(shelf_part(ox, oy, ox + ax + aw / 2.0, oy + ay + ah / 2.0, 2), Some(ShelfHit::All));
        assert_eq!(shelf_part(ox, oy, ox + cx + cw / 2.0, oy + cy + ch / 2.0, 0), None, "an empty shelf has nothing to press");
        // With more than fit, the last line says how many more, and isn't a file.
        let (top, h) = line_at(LINES - 1);
        assert_eq!(shelf_part(ox, oy, ox + 60.0, oy + top + h / 2.0, 9), None);
    }

    #[test]
    fn it_says_what_dropping_does() {
        assert_eq!(shelf_words(0, true), "Drop to hold here");
        assert_eq!(shelf_words(1, true), "Drop to hold here · 1 file held");
        assert_eq!(shelf_words(3, false), "Holding 3 files · on the dashboard");
    }
}
