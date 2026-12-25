//! Where a board's lines stand, in DIPs from the top left of its list.

use super::super::start::place::Rect;
use super::model::{Body, Entry, Model};

/// A copy's line, one with a picture, and Delete all.
pub(crate) const COPY_H: f32 = 46.0;
pub(crate) const PICTURE_H: f32 = 72.0;
pub(crate) const DELETE_H: f32 = 34.0;
/// A shortcut's line, a heading, and the gap under a group.
pub(crate) const KEY_H: f32 = 25.0;
pub(crate) const TITLE_H: f32 = 28.0;
pub(crate) const GROUP_GAP: f32 = 12.0;
/// The clipboard's list, and a column of shortcuts and the gap beside it.
pub(crate) const COPIES_W: f32 = 440.0;
pub(crate) const COLUMN_W: f32 = 296.0;
pub(crate) const COLUMN_GAP: f32 = 28.0;
const MOST_COLUMNS: usize = 3;
/// A list no shorter than this, whatever is on it.
const LEAST_H: f32 = 168.0;
/// The clipboard's list no taller than this: nine copies and a part of one.
const COPIES_MOST: f32 = 436.0;

/// Where everything on the list is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Laid {
    /// Each entry's place.
    pub rows: Vec<Rect>,
    /// Headings: which group, and where.
    pub titles: Vec<(usize, Rect)>,
    /// Groups with nothing in them, and where that's said.
    pub empty: Vec<(usize, Rect)>,
    /// All of it, past what shows.
    pub height: f32,
}

/// How many columns of shortcuts fit in `w`.
fn columns(w: f32) -> usize {
    (((w + COLUMN_GAP) / (COLUMN_W + COLUMN_GAP)).floor() as usize).clamp(1, MOST_COLUMNS)
}

/// How wide `n` columns are.
fn across(n: usize) -> f32 {
    n as f32 * (COLUMN_W + COLUMN_GAP) - COLUMN_GAP
}

/// Puts the groups down one column after another, none lower than `most`; a
/// group goes on in the next column, and a heading never stands alone at the
/// foot of one. Gives how many columns it took.
fn flow(m: &Model, all: bool, wide: f32, most: f32) -> (Laid, usize) {
    let mut laid = Laid::default();
    let mut rows = vec![Rect::default(); m.entries().len()];
    let (mut column, mut y) = (0, 0.0);
    let x = |column: usize| column as f32 * (COLUMN_W + COLUMN_GAP);
    let Body::Keys(groups) = m.body() else { return (laid, 1) };
    let runs = m.groups();
    for (g, group) in groups.iter().enumerate() {
        let run = runs.iter().find(|(i, _)| *i == g).map(|(_, r)| r.clone()).unwrap_or(0..0);
        let said = run.is_empty() && all && !group.none.is_empty();
        if run.is_empty() && !said {
            continue;
        }
        if y > 0.0 && y + TITLE_H + KEY_H > most {
            (column, y) = (column + 1, 0.0);
        }
        laid.titles.push((g, Rect::new(x(column), y, wide, TITLE_H)));
        y += TITLE_H;
        if said {
            laid.empty.push((g, Rect::new(x(column), y, wide, 2.0 * KEY_H)));
            y += 2.0 * KEY_H;
        }
        for i in run {
            if y > 0.0 && y + KEY_H > most {
                (column, y) = (column + 1, 0.0);
            }
            rows[i] = Rect::new(x(column), y, wide, KEY_H);
            y += KEY_H;
        }
        laid.height = laid.height.max(y);
        y += GROUP_GAP;
    }
    laid.height = rows.iter().map(|r| r.bottom()).fold(laid.height, f32::max);
    laid.rows = rows;
    (laid, column + 1)
}

/// Lays the list out `w` wide; `h` is what shows of it.
pub(crate) fn lay(m: &Model, w: f32, h: f32) -> Laid {
    match m.body() {
        Body::Copies(_) => {
            let mut y = 0.0;
            let rows = m
                .entries()
                .iter()
                .map(|e| {
                    let tall = match e {
                        Entry::DeleteAll => DELETE_H,
                        e if m.copy(*e).is_some_and(|r| r.small.is_some()) => PICTURE_H,
                        _ => COPY_H,
                    };
                    let r = Rect::new(0.0, y, w, tall);
                    y += tall;
                    r
                })
                .collect();
            Laid { rows, height: y, ..Laid::default() }
        }
        Body::Keys(_) => {
            let n = columns(w);
            let all = m.typed().trim().is_empty();
            let mut most = h.max(TITLE_H + KEY_H);
            // What's too long for its columns makes them longer: it scrolls.
            loop {
                let (laid, took) = flow(m, all, COLUMN_W.min(w), most);
                if took <= n {
                    return laid;
                }
                most += KEY_H;
            }
        }
    }
}

/// How big the list is as it opens, on a screen of `area`: it stays that size
/// while you type.
pub(crate) fn size(m: &Model, area: (f32, f32), frame: (f32, f32)) -> (f32, f32) {
    // A sheet is for seeing all of at once: it may be nearly as tall as the screen.
    let tall = if matches!(m.body(), Body::Keys(_)) { 0.93 } else { 0.84 };
    let room = ((area.0 - 48.0 - frame.0).max(160.0), (area.1 * tall - frame.1).max(120.0));
    match m.body() {
        Body::Copies(_) => {
            let w = COPIES_W.min(room.0);
            (w, lay(m, w, 0.0).height.clamp(LEAST_H, COPIES_MOST).min(room.1).round())
        }
        Body::Keys(_) => {
            let n = columns(room.0);
            // The shortest that takes no more than its columns.
            let mut h = TITLE_H + KEY_H;
            while h < room.1 && flow(m, true, COLUMN_W, h).1 > n {
                h += KEY_H / 2.0;
            }
            let took = flow(m, true, COLUMN_W, h).1.min(n);
            (across(took).min(room.0), h.max(LEAST_H).min(room.1).round())
        }
    }
}

/// How far it can be scrolled.
pub(crate) fn most_scroll(laid: &Laid, h: f32) -> f32 {
    (laid.height - h).max(0.0)
}

/// The least scroll from `now` that has the line whole on show.
pub(crate) fn scroll_to(laid: &Laid, h: f32, now: f32, row: usize) -> f32 {
    let Some(r) = laid.rows.get(row) else { return now };
    // The first of a column brings its heading with it.
    let top = if r.y <= TITLE_H { 0.0 } else { r.y };
    now.min(top).max(r.bottom() - h).clamp(0.0, most_scroll(laid, h))
}

/// The nearest line in the column beside, for Left and Right on a sheet.
pub(crate) fn beside(laid: &Laid, from: usize, right: bool) -> Option<usize> {
    let r = laid.rows.get(from)?;
    let x = if right { r.x + COLUMN_W + COLUMN_GAP } else { r.x - COLUMN_W - COLUMN_GAP };
    (0..laid.rows.len()).filter(|&i| (laid.rows[i].x - x).abs() < 1.0).min_by(|&a, &b| (laid.rows[a].y - r.y).abs().total_cmp(&(laid.rows[b].y - r.y).abs()))
}

/// The line at a point of the list.
pub(crate) fn at(laid: &Laid, x: f32, y: f32) -> Option<usize> {
    laid.rows.iter().position(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
}

#[cfg(test)]
mod tests {
    use super::super::model::KeyGroup;
    use super::super::model::tests::copy;
    use super::*;
    use nightsky_engine::sheet::Shortcut;

    fn sheet(groups: &[usize]) -> Model {
        let rows = |n: usize| (0..n).map(|i| Shortcut { label: format!("Does {i}"), keys: vec![vec!["Ctrl".into(), format!("F{i}")]], range: false }).collect();
        Model::new(Body::Keys(groups.iter().map(|n| KeyGroup { title: format!("Group {n}"), rows: rows(*n), none: "None known".into() }).collect()))
    }

    /// Nothing over anything else, and nothing out of its columns.
    fn checked(m: &Model, w: f32, h: f32) -> Laid {
        let laid = lay(m, w, h);
        let all: Vec<Rect> = laid.rows.iter().copied().chain(laid.titles.iter().map(|t| t.1)).chain(laid.empty.iter().map(|t| t.1)).collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.x >= 0.0 && a.right() <= w + 0.5 && a.bottom() <= laid.height + 0.01, "{a:?} in {w}x{}", laid.height);
            for b in &all[i + 1..] {
                assert!(a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y + 0.01 || b.bottom() <= a.y + 0.01, "{a:?} over {b:?}");
            }
        }
        for (_, t) in &laid.titles {
            let under = |r: &Rect| r.x == t.x && (r.y - t.bottom()).abs() < 0.01;
            assert!(laid.rows.iter().any(under) || laid.empty.iter().any(|(_, r)| under(r)), "a heading stands alone");
        }
        laid
    }

    #[test]
    fn a_sheet_fills_its_screen_and_scrolls_only_when_it_must() {
        for groups in [&[21, 26, 4, 6, 10][..], &[0, 26, 4, 6], &[3], &[60, 60, 60], &[1; 20]] {
            for area in [(2560.0, 1400.0), (1536.0, 816.0), (1280.0, 680.0), (640.0, 330.0), (360.0, 600.0)] {
                let m = sheet(groups);
                let (w, h) = size(&m, area, (40.0, 110.0));
                assert!(w <= area.0 && h + 110.0 <= area.1, "{groups:?} on {area:?}: {w}x{h}");
                let laid = checked(&m, w, h);
                if area.0 > 1500.0 && groups.iter().sum::<usize>() < 70 {
                    assert_eq!(most_scroll(&laid, h), 0.0, "{groups:?} on {area:?} is all on show");
                }
                // Every line can be scrolled to, and then shows whole.
                for i in 0..laid.rows.len() {
                    let s = scroll_to(&laid, h, 0.0, i);
                    assert!(laid.rows[i].y >= s - 0.01 && laid.rows[i].bottom() <= s + h + 0.01);
                }
            }
        }
    }

    #[test]
    fn a_search_on_a_sheet_goes_down_the_first_column() {
        let mut m = sheet(&[21, 26, 4, 6, 10]);
        let (w, h) = size(&m, (1536.0, 816.0), (40.0, 110.0));
        "does 3".chars().for_each(|c| _ = m.add(c));
        let laid = checked(&m, w, h);
        assert_eq!(laid.titles.len(), 5);
        assert!(laid.rows.iter().all(|r| r.x == 0.0), "{:?}", laid.rows);
    }

    #[test]
    fn left_and_right_go_to_the_line_beside() {
        let m = sheet(&[21, 26, 4, 6, 10]);
        let (w, h) = size(&m, (1536.0, 816.0), (40.0, 110.0));
        let laid = checked(&m, w, h);
        let to = beside(&laid, 4, true).unwrap();
        assert!(laid.rows[to].x > laid.rows[4].x && (laid.rows[to].y - laid.rows[4].y).abs() <= TITLE_H + GROUP_GAP + KEY_H);
        assert_eq!(beside(&laid, 4, false), None);
        assert_eq!(at(&laid, laid.rows[7].x + 5.0, laid.rows[7].y + 5.0), Some(7));
    }

    #[test]
    fn the_clipboards_list_is_as_long_as_its_copies_up_to_a_point() {
        let rows = |n: u64| Model::new(Body::Copies((0..n).map(|i| copy(i, "words", false)).collect()));
        let frame = (40.0, 110.0);
        assert_eq!(size(&rows(0), (1536.0, 816.0), frame), (COPIES_W, LEAST_H));
        assert_eq!(size(&rows(5), (1536.0, 816.0), frame).1, 5.0 * COPY_H + DELETE_H);
        assert_eq!(size(&rows(50), (1536.0, 816.0), frame).1, COPIES_MOST);
        let small = size(&rows(50), (640.0, 330.0), frame);
        assert!(small.1 + frame.1 <= 330.0);
        let m = rows(50);
        let laid = lay(&m, COPIES_W, COPIES_MOST);
        assert_eq!(scroll_to(&laid, COPIES_MOST, 0.0, 50), most_scroll(&laid, COPIES_MOST));
        assert_eq!(scroll_to(&laid, COPIES_MOST, 900.0, 0), 0.0);
    }
}
