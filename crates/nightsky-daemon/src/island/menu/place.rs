//! Where each card of a menu stands, in DIPs from its screen's work area.

use super::super::start::place::Rect;
use super::model::Line;

/// A line's height, a separator's, and the card's padding.
pub(crate) const LINE_H: f32 = 30.0;
pub(crate) const RULE_H: f32 = 9.0;
pub(crate) const PAD: f32 = 6.0;
/// The narrowest and the widest a card gets.
pub(crate) const NARROW: f32 = 180.0;
pub(crate) const WIDE: f32 = 400.0;
/// How far a card keeps from the edges of the screen.
const EDGE: f32 = 8.0;
/// How far a card laps over the one it came from.
const LAP: f32 = 3.0;

pub(crate) fn line_h(line: &Line) -> f32 {
    if line.is_separator() { RULE_H } else { LINE_H }
}

/// How tall the lines are together.
pub(crate) fn lines_h(lines: &[Line]) -> f32 {
    // A card whose lines are still being read has room for one.
    lines.iter().map(line_h).sum::<f32>().max(LINE_H)
}

/// How tall a card of `lines` is in a work area `tall` high.
pub(crate) fn card_h(lines: &[Line], tall: f32) -> f32 {
    (lines_h(lines) + 2.0 * PAD).min(tall - 2.0 * EDGE).max(LINE_H + 2.0 * PAD)
}

/// The first card, `w` by `h`, for a menu opened at `at` in a work area `area`:
/// down and to the right of the point, the other way where there's no room.
pub(crate) fn first(at: (f32, f32), w: f32, h: f32, area: (f32, f32)) -> Rect {
    let x = if at.0 + w <= area.0 - EDGE { at.0 } else { at.0 - w };
    let y = if at.1 + h <= area.1 - EDGE { at.1 } else { at.1 - h };
    kept(x, y, w, h, area)
}

/// A card that opens from `line` of the card `from`: to its right, or to its
/// left where there's no room, its first line level with the one it's behind.
pub(crate) fn behind(from: Rect, line: Rect, w: f32, h: f32, area: (f32, f32)) -> Rect {
    let right = from.right() - LAP;
    let x = if right + w <= area.0 - EDGE { right } else { from.x - w + LAP };
    kept(x, line.y - PAD, w, h, area)
}

/// On the screen whatever it was asked for: whole, or its top left if it's larger.
fn kept(x: f32, y: f32, w: f32, h: f32, area: (f32, f32)) -> Rect {
    Rect::new(x.min(area.0 - EDGE - w).max(EDGE).round(), y.min(area.1 - EDGE - h).max(EDGE).round(), w, h)
}

/// Where each line is on `card`, scrolled down by `scroll`.
pub(crate) fn rows(lines: &[Line], card: Rect, scroll: f32) -> Vec<Rect> {
    let mut y = card.y + PAD - scroll;
    lines
        .iter()
        .map(|l| {
            let h = line_h(l);
            let r = Rect::new(card.x + PAD, y, card.w - 2.0 * PAD, h);
            y += h;
            r
        })
        .collect()
}

/// The furthest a card scrolls.
pub(crate) fn most_scroll(lines: &[Line], card: Rect) -> f32 {
    (lines_h(lines) - (card.h - 2.0 * PAD)).max(0.0)
}

/// The scroll that brings line `i` whole onto the card, moving as little as it can.
pub(crate) fn scroll_to(lines: &[Line], card: Rect, scroll: f32, i: usize) -> f32 {
    let top: f32 = lines[..i.min(lines.len())].iter().map(line_h).sum();
    let h = lines.get(i).map_or(0.0, line_h);
    let room = card.h - 2.0 * PAD;
    scroll.min(top).max(top + h - room).clamp(0.0, most_scroll(lines, card))
}

/// The line at a point, if the point is on one of the card's.
pub(crate) fn line_at(lines: &[Line], card: Rect, scroll: f32, x: f32, y: f32) -> Option<usize> {
    if x < card.x || x >= card.right() || y < card.y + PAD || y >= card.bottom() - PAD {
        return None;
    }
    rows(lines, card, scroll).iter().position(|r| y >= r.y && y < r.y + r.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (f32, f32) = (1600.0, 900.0);

    fn lines(n: u32) -> Vec<Line> {
        (1..=n).map(|i| Line::new(i, "Made up")).collect()
    }

    #[test]
    fn it_opens_from_the_point_and_turns_where_there_is_no_room() {
        let r = first((100.0, 100.0), 240.0, 300.0, AREA);
        assert_eq!((r.x, r.y), (100.0, 100.0));
        let r = first((1500.0, 850.0), 240.0, 300.0, AREA);
        assert_eq!((r.right(), r.bottom()), (1500.0, 850.0));
        for at in [(0.0, 0.0), (1600.0, 900.0), (-50.0, 450.0), (1650.0, 20.0)] {
            let r = first(at, 240.0, 300.0, AREA);
            assert!(r.x >= EDGE && r.y >= EDGE && r.right() <= AREA.0 - EDGE && r.bottom() <= AREA.1 - EDGE, "{at:?} {r:?}");
        }
    }

    #[test]
    fn a_card_behind_a_line_stands_beside_it_on_the_side_with_room() {
        let from = Rect::new(300.0, 100.0, 240.0, 300.0);
        let line = Rect::new(306.0, 166.0, 228.0, LINE_H);
        let r = behind(from, line, 200.0, 200.0, AREA);
        assert_eq!((r.x, r.y), (537.0, 160.0));
        let from = Rect::new(1340.0, 100.0, 240.0, 300.0);
        let r = behind(from, line, 200.0, 200.0, AREA);
        assert_eq!(r.right(), 1343.0);
        let low = Rect::new(306.0, 860.0, 228.0, LINE_H);
        assert!(behind(from, low, 200.0, 200.0, AREA).bottom() <= AREA.1 - EDGE);
    }

    #[test]
    fn a_long_one_scrolls_and_every_line_can_be_brought_on() {
        let lines = lines(60);
        let h = card_h(&lines, AREA.1);
        assert_eq!(h, AREA.1 - 16.0);
        let card = first((100.0, 100.0), 240.0, h, AREA);
        let most = most_scroll(&lines, card);
        assert!(most > 0.0);
        let mut scroll = 0.0;
        for i in (0..60).chain((0..60).rev()) {
            scroll = scroll_to(&lines, card, scroll, i);
            let r = rows(&lines, card, scroll)[i];
            assert!(r.y >= card.y + PAD - 0.01 && r.bottom() <= card.bottom() - PAD + 0.01, "{i}");
            assert_eq!(line_at(&lines, card, scroll, card.x + 20.0, r.y + 15.0), Some(i));
        }
        assert_eq!(line_at(&lines, card, 0.0, card.x - 1.0, card.y + 20.0), None);
        assert_eq!(line_at(&lines, card, 0.0, card.x + 20.0, card.y + 2.0), None);
        // A short one doesn't.
        assert_eq!(most_scroll(&lines[..3], Rect::new(0.0, 0.0, 200.0, card_h(&lines[..3], AREA.1))), 0.0);
        assert_eq!(card_h(&[], AREA.1), LINE_H + 2.0 * PAD);
    }
}
