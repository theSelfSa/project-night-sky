//! Typing's screen, in the middle of the Unit.

use nightsky_engine::{BarKind, TypingView};
use nightsky_theme::Theme;

use crate::island::gfx::{Gfx, WORD_ADVANCE, rect};

/// Typing's screen, centred on (0, 0) (the keys are the Unit's plates): what
/// went in, the word, its bar and what to do next.
pub(in crate::island) fn typing_screen(g: &Gfx, p: &Theme, t: &TypingView, a: f32) {
    let f = &g.fonts;
    let (cx, cy) = (0.0, 0.0);
    // What went into the app, its end.
    let typed: Vec<char> = t.typed.chars().collect();
    let tail: String = typed[typed.len().saturating_sub(26)..].iter().collect();
    let tail = if typed.len() > 26 { format!("…{tail}") } else { tail };
    g.center(&tail, &f.small, rect(cx - 100.0, cy - 90.0, 200.0, 18.0), p.soft, a);

    // The word: each letter in its place; in exact layers the one before the
    // caret is marked (filled while turning changes it).
    let letters: Vec<char> = t.word.chars().collect();
    let (font, advance) = if letters.len() <= 12 { (&f.word, WORD_ADVANCE) } else { (&f.mono, 7.8) };
    let (wy, wh) = (cy - 64.0, 38.0);
    let left = cx - advance * letters.len().max(1) as f32 / 2.0;
    let word_ink = if t.guessed { p.accent } else { p.ink };
    if let Some(caret) = t.caret {
        if caret > 0 && caret <= letters.len() {
            let at = rect(left + advance * (caret - 1) as f32 - 1.0, wy + 2.0, advance + 2.0, wh - 4.0);
            if t.picked {
                g.fill_round(at, 0.0, p.signal, a * 0.9);
            } else {
                g.fill_round(rect(at.left + 2.0, at.bottom - 3.0, advance - 2.0, 2.5), 1.0, p.soft, a);
            }
        }
    }
    let picked = t.picked.then(|| t.caret.and_then(|c| c.checked_sub(1))).flatten();
    for (i, ch) in letters.iter().enumerate() {
        let rgb = if picked == Some(i) { p.ink } else { word_ink };
        g.center(&ch.to_string(), font, rect(left + advance * i as f32, wy, advance, wh), rgb, a);
    }
    let caret_x = match t.caret {
        Some(c) => left + advance * c.min(letters.len()) as f32,
        None => left + advance * letters.len() as f32 + 3.0,
    };
    g.fill_round(rect(caret_x - 1.0, wy + 6.0, 2.0, wh - 12.0), 1.0, p.signal, a);

    // The bar: words, the layers, . , ? ! or the characters of a key.
    let (bx, bw, by, bh) = (cx - 118.0, 236.0, cy - 6.0, 30.0);
    g.fill_round(rect(bx, by, bw, bh), 0.0, p.panel, a * 0.8);
    g.stroke_round(rect(bx, by, bw, bh), 0.0, p.bezel_lit, a, 1.0);
    let n = t.bar.len().max(1);
    let cell = bw / n as f32;
    for (i, label) in t.bar.iter().enumerate() {
        let r = rect(bx + cell * i as f32, by, cell, bh);
        let chosen = t.bar_at == Some(i);
        if chosen {
            let fill = if t.bar_kind == BarKind::Picked { p.signal } else { p.bezel_lit };
            g.fill_round(rect(r.left + 2.0, r.top + 2.0, cell - 4.0, bh - 4.0), 0.0, fill, a);
        }
        let font = match label.chars().count() {
            1 => &f.title,
            n if n as f32 * 7.2 > cell - 6.0 => &f.tiny,
            _ => &f.small,
        };
        g.center(label, font, rect(r.left + 2.0, r.top + 6.0, cell - 4.0, 18.0), if chosen { p.ink } else { p.soft }, a);
    }
    if t.bar.is_empty() {
        g.center("Space twice: . , ? !", &f.tiny, rect(bx, by + 7.0, bw, 16.0), p.soft, a);
    }

    // What to do next, on two lines.
    let parts: Vec<&str> = t.hint.split(" · ").collect();
    let half = parts.len().div_ceil(2);
    g.center(&parts[..half].join(" · "), &f.tiny, rect(cx - 96.0, cy + 30.0, 192.0, 15.0), p.soft, a);
    g.center(&parts[half..].join(" · "), &f.tiny, rect(cx - 96.0, cy + 45.0, 192.0, 15.0), p.soft, a);

    // The layer, and whether this field is private.
    let chip = rect(cx - 44.0, cy + 70.0, 88.0, 22.0);
    g.stroke_round(chip, 0.0, p.accent, a, 1.0);
    g.center(&t.layer, &f.tiny, rect(chip.left, chip.top + 3.0, 88.0, 16.0), p.soft, a);
    if t.private {
        g.center("password box · not learned", &f.tiny, rect(cx - 90.0, cy + 98.0, 180.0, 15.0), p.accent, a);
    }
}
