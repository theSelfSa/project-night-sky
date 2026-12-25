//! What the desk answers: everything on the screens, for the settings app
//! and the editor's side panel to show and change; the catalogue they choose
//! from; and pictures of widgets and desktops as they'd look on the
//! wallpaper that's there now, drawn by the same code as the desktop.

use std::time::{Duration, Instant};

use base64::Engine as _;
use nightsky_widgets::Rect;
use nightsky_widgets::board::{Desktop, Kept, MOST};
use nightsky_widgets::colour::hex;
use nightsky_widgets::edit::{Do, Editing};
use nightsky_widgets::kinds::{GROUPS, KINDS, READY, kind};
use nightsky_widgets::options::{self, FACES, OPTIONS, PRESETS, preset};
use serde_json::{Map, Value, json};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use super::{Ask, Of, Screen, State};
use crate::desk::overlay::Dip;
use crate::desk::reader;
use crate::desk::sample;
use crate::desk::scene::{self, Pass, Shown, Stock};
use crate::desk::time;
use crate::desk::whole::Sizes;
use crate::island::gfx::{Gfx, Offscreen, rect};
use crate::island::spectrum::BANDS;

/// The wallpaper gallery pictures stand on: made once, let go after a while.
pub(super) struct Tiles {
    key: String,
    screen: String,
    gfx: Offscreen,
    size: (u32, u32),
    /// The whole screen's wallpaper, and its size in pixels.
    wallpaper: ID2D1Bitmap1,
    pub used: Instant,
}

/// The gallery's wallpaper is kept this long after the last picture.
pub(super) const TILES: Duration = Duration::from_secs(60);

impl Ask {
    /// What a message on the local channel asks; none if it makes no sense.
    pub fn of(m: &Value) -> Option<Self> {
        let text = |k: &str| m.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
        let id = m.get("id").and_then(Value::as_u64);
        let screen = text("screen");
        Some(match m.get("do")?.as_str()? {
            "list" => Self::List,
            "kinds" => Self::Kinds,
            "act" => Self::Do { screen, what: serde_json::from_value(m.get("act")?.clone()).ok()? },
            "choose" => Self::Choose { screen, id },
            "try" => Self::Try(m.get("on")?.as_bool()?),
            "dip" => Self::Dip { key: text("key").unwrap_or_default(), id },
            "close" => Self::Close,
            "reload" => Self::Reload,
            "save" => Self::Save { screen, name: text("name")? },
            "load" => Self::Load { screen, name: text("name")? },
            "forget" => Self::Forget { name: text("name")? },
            "picture" => {
                let name = text("name").unwrap_or_default();
                let of = match m.get("of")?.as_str()? {
                    "kind" => Of::Kind(name),
                    "preset" => Of::Preset { name, id },
                    "face" => Of::Face { name, id },
                    "ready" => Of::Ready(name),
                    "saved" => Of::Saved(name),
                    "now" => Of::Now,
                    _ => return None,
                };
                let side = |k: &str| m.get(k).and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok());
                Self::Picture { of, size: (side("width")?, side("height")?) }
            }
            _ => return None,
        })
    }
}

fn no(why: &str) -> Value {
    json!({ "ok": false, "error": why })
}

impl State {
    /// The screen something is about: the one named, else the one with what's
    /// chosen, else the main one.
    fn about(&self, name: Option<&str>) -> Option<usize> {
        if let Some(n) = name {
            return self.screens.iter().position(|s| s.id == n);
        }
        let chosen = self.editor.as_ref().and_then(|o| o.chosen).map(|(i, _)| i);
        chosen.or_else(|| self.screens.iter().position(|s| (s.rect.0, s.rect.1) == (0, 0))).or_else(|| (!self.screens.is_empty()).then_some(0))
    }

    pub(super) fn answer(&mut self, what: Ask) -> Value {
        match what {
            Ask::Kinds => return catalogue(),
            Ask::List => return self.list(),
            Ask::Close => {
                self.by_panel = true;
                self.close_editor();
                return json!({ "ok": true });
            }
            Ask::Reload => {
                self.load_again();
                return json!({ "ok": true });
            }
            Ask::Try(on) => {
                self.try_it(on);
                return json!({ "ok": true });
            }
            Ask::Dip { key, id } => {
                let ok = options::option(&key).is_some_and(|o| matches!(o.may, options::May::Colour(_)));
                self.dip(ok.then_some(Dip { key, id }));
                return json!({ "ok": ok });
            }
            Ask::Forget { name } => {
                let ok = self.file.forget(&name);
                self.save_at = Some(time::instant());
                self.news = true;
                return json!({ "ok": ok });
            }
            Ask::Do { .. } | Ask::Choose { .. } | Ask::Save { .. } | Ask::Load { .. } | Ask::Picture { .. } if !self.settings.on => return no("Widgets are off"),
            _ => {}
        }
        let name = match &what {
            Ask::Do { screen, .. } | Ask::Choose { screen, .. } | Ask::Save { screen, .. } | Ask::Load { screen, .. } => screen.clone(),
            _ => None,
        };
        let Some(i) = self.about(name.as_deref()) else { return no("That screen isn't there") };
        match what {
            Ask::Do { what, .. } => {
                let done = self.act(i, what);
                let had = self.editor.as_ref().and_then(|o| o.chosen);
                match done.choose {
                    Some(id) => self.choose(Some((i, id))),
                    // What was chosen may be gone.
                    None => self.choose(had),
                }
                json!({ "ok": done.no.is_none(), "error": done.no, "changed": done.changed, "choose": done.choose, "screen": self.screens[i].id })
            }
            Ask::Choose { id, .. } => {
                self.choose(id.map(|id| (i, id)));
                json!({ "ok": true })
            }
            Ask::Save { name, .. } => {
                let d = self.screens[i].edit.desktop().clone();
                match self.file.save(&name, &d) {
                    Ok(()) => {
                        self.save_at = Some(time::instant());
                        self.news = true;
                        json!({ "ok": true })
                    }
                    Err(e) => no(e),
                }
            }
            Ask::Load { name, .. } => {
                let Some(mut d) = self.file.saved(&name).cloned() else { return no("That desktop isn't there any more") };
                d.set = format!("saved:{name}");
                let facts = self.known.facts([0.0; BANDS]);
                self.screens[i].edit.load(&d, &Sizes { g: self.ruler.gfx(), facts: &facts });
                self.changed(i, true, Some(super::ROOM_SECONDS));
                self.choose(None);
                json!({ "ok": true })
            }
            Ask::Picture { of, size } => match self.picture(i, &of, size) {
                Some(png) => json!({ "ok": true, "png": base64::engine::general_purpose::STANDARD.encode(png) }),
                None => no("That can't be drawn now"),
            },
            Ask::Kinds | Ask::List | Ask::Close | Ask::Reload | Ask::Try(_) | Ask::Dip { .. } | Ask::Forget { .. } => Value::Null,
        }
    }

    /// Everything on the screens.
    pub(super) fn list(&self) -> Value {
        let o = self.editor.as_ref();
        let screens: Vec<Value> = if self.settings.on { self.screens.iter().map(|s| screen(s, o.is_some_and(|o| o.held.is_some()))).collect() } else { Vec::new() };
        json!({
            "ok": true,
            "on": self.settings.on,
            "curtain": self.curtain,
            "editing": o.is_some(),
            "trying": o.is_some_and(|o| o.trying),
            "dip": o.and_then(|o| o.dip.as_ref()).map(|d| d.key.clone()),
            "chosen": o.and_then(|o| o.chosen).and_then(|(i, id)| Some(json!({ "screen": self.screens.get(i)?.id, "id": id }))),
            "screens": screens,
            "saved": self.file.saved.iter().map(|s| json!({ "name": s.name, "widgets": s.desktop.items.len() })).collect::<Vec<_>>(),
            "fonts": self.fonts,
            "h24": self.known.h24,
            "monday": self.known.monday,
        })
    }

    /// A PNG of `of`, `size` large, as it looks on screen `i`'s wallpaper.
    fn picture(&mut self, i: usize, of: &Of, size: (u32, u32)) -> Option<Vec<u8>> {
        let size = (size.0.clamp(32, 1280), size.1.clamp(32, 1280));
        self.tiles_for(i, size)?;
        let s = &self.screens[i];
        let t = self.tiles.as_mut()?;
        let mut facts = self.known.facts(sample::levels());
        // The screen is as it is; the gallery's widgets have something to show.
        let (feed, pc) = (sample::feed(facts.feed, facts.unix), sample::pc(facts.pc));
        if *of != Of::Now {
            (facts.feed, facts.pc, facts.instant, facts.calendar_set) = (&feed, &pc, facts.instant + sample::LATER, true);
        }
        let facts = facts;
        let m = Sizes { g: t.gfx.gfx(), facts: &facts };
        let board = &s.edit.board;
        // Each stands alone on this screen's wallpaper.
        let fresh = |d: &Desktop| {
            let mut e = Editing::new(board.size, board.picture.clone(), board.keep_off.clone(), d, &m);
            e.board.fills.clone_from(&board.fills);
            e
        };
        let whole = Rect::new(0.0, 0.0, board.size.0, board.size.1);
        let shape = size.0 as f32 / size.1 as f32;
        // About the widget, no nearer than the design shows them.
        let about = |r: &Rect, least: f32| {
            let w = least.max(r.w * 1.3).max(r.h * 1.3 * shape).min(whole.w).min(whole.h * shape);
            let (cx, cy) = r.centre();
            Rect::new((cx - w / 2.0).clamp(0.0, whole.w - w), (cy - w / shape / 2.0).clamp(0.0, (whole.h - w / shape).max(0.0)), w, w / shape)
        };
        let alone = |kept: Kept| Desktop { items: vec![Kept { id: 1, auto: true, ..kept }], shared: board.shared.clone(), ..Desktop::default() };
        let (e, seen) = match of {
            Of::Now => (None, whole),
            Of::Kind(k) => {
                let k = kind(k)?;
                let own = if k.is_panel() {
                    let mut own = preset("Frosted glass")?;
                    own.extend([("width".to_string(), json!(330)), ("height".to_string(), json!(200))]);
                    own
                } else {
                    Map::new()
                };
                let mut e = fresh(&Desktop { shared: board.shared.clone(), ..Desktop::default() });
                let done = e.act(Do::Add { kind: k.id.into(), at: None }, &m);
                for (key, value) in own {
                    e.act(Do::Set { id: done.choose, key, value, hold: false }, &m);
                }
                let r = e.board.item(done.choose?)?.rect;
                (Some(e), about(&r, 520.0))
            }
            Of::Preset { name, id } | Of::Face { name, id } => {
                let it = id.and_then(|id| board.item(id)).filter(|it| !it.is_panel());
                let mut kept = Kept { kind: it.map_or("clock/date", |it| it.kind.id).into(), own: it.map(|it| it.own.clone()).unwrap_or_default(), ..Kept::default() };
                kept.own.remove("tilt");
                let mut e = fresh(&alone(kept));
                e.act(
                    match of {
                        Of::Face { .. } => Do::Set { id: Some(1), key: "font".into(), value: json!(name), hold: false },
                        _ => Do::Preset { id: Some(1), name: name.clone() },
                    },
                    &m,
                );
                e.act(Do::Auto { id: 1, on: true }, &m);
                let r = e.board.item(1)?.rect;
                (Some(e), about(&r, 380.0))
            }
            Of::Ready(name) => {
                let mut e = fresh(&Desktop { shared: board.shared.clone(), ..Desktop::default() });
                e.act(Do::Ready { name: name.clone() }, &m).no.is_none().then_some(())?;
                (Some(e), whole)
            }
            Of::Saved(name) => {
                let d = self.file.saved(name)?.clone();
                let mut e = fresh(&Desktop::default());
                e.load(&d, &m);
                (Some(e), whole)
            }
        };
        let b = e.as_ref().map_or(board, |e| &e.board);
        let per = size.0 as f32 / seen.w;
        let mut shown: Vec<Shown> = (0..b.items.len()).filter_map(|n| Shown::of(b, n, per, 1.0)).collect();
        shown.sort_by_key(|w| !w.behind);
        let all = (whole.w * per, whole.h * per);
        let mut stock = Stock::default();
        let g = t.gfx.gfx();
        // The subject's place is in the screen's pixels: left out of pictures
        // of a part of it.
        let mut reading = s.reading.as_deref().cloned();
        if let Some(r) = &mut reading {
            r.subject = None;
        }
        stock.fit(g, shown.iter(), reading.as_ref(), &self.fills, facts.feed.playing.as_ref(), all);
        let from = (seen.x * per, seen.y * per);
        let drawn: Vec<(ID2D1Bitmap1, Rect, f32)> = shown
            .iter()
            .filter_map(|w| {
                let area = w.area(&w.tone, w.rect.centre(), 1.0);
                let pass = Pass { facts: &facts, stock: &stock, tone: &w.tone, into: 0.0, covered: false, at: (area.x, area.y) };
                let b = g.offscreen(area.w, area.h, |g| _ = scene::draw(g, w, &pass, None))?;
                Some((b, Rect::new(area.x - from.0, area.y - from.1, area.w, area.h), w.tone.opacity))
            })
            .collect();
        let wallpaper = t.wallpaper.clone();
        t.used = time::instant();
        let px = t
            .gfx
            .render(|g: &Gfx| {
                g.begin();
                g.picture(&wallpaper, rect(-from.0, -from.1, all.0, all.1), 1.0);
                for (b, r, alpha) in &drawn {
                    g.picture(b, rect(r.x, r.y, r.w, r.h), *alpha);
                }
            })
            .ok()?;
        nightsky_win::image::png_of(&px, size.0, size.1)
    }

    /// Makes what pictures of screen `i` are drawn with, if it isn't there.
    fn tiles_for(&mut self, i: usize, size: (u32, u32)) -> Option<()> {
        let s = &self.screens[i];
        let key = s.reading.as_ref().map(|r| r.key.clone()).unwrap_or_default();
        let kept = self.tiles.take().filter(|t| t.key == key && t.screen == s.id);
        if let Some(t) = kept {
            if t.size == size {
                self.tiles = Some(t);
                return Some(());
            }
            let gfx = Offscreen::new(size.0, size.1, 1.0).ok()?;
            // One renderer is shared by all of this thread's.
            self.tiles = Some(Tiles { gfx, size, ..t });
            return Some(());
        }
        let gfx = Offscreen::new(size.0, size.1, 1.0).ok()?;
        let g = gfx.gfx();
        // The screen's own shape, large enough for a part of it to be sharp.
        let k = 1600.0 / s.rect.2.max(1) as f32;
        let (w, h) = (1600.0f32, (s.rect.3 as f32 * k).round().max(1.0));
        let all: Vec<_> = self.screens.iter().map(|s| s.rect).collect();
        let back = reader::backdrop_of(&s.id, s.rect, &all).and_then(|(px, pw, ph, at)| Some((g.bitmap(&px, pw, ph)?, at)));
        let wallpaper = g.offscreen(w, h, |g| {
            g.fill_round(rect(0.0, 0.0, w, h), 0.0, 0x181620, 1.0);
            if let Some((b, at)) = &back {
                g.picture(b, rect(at.x * k, at.y * k, at.w * k, at.h * k), 1.0);
            }
        })?;
        self.tiles = Some(Tiles { key, screen: s.id.clone(), gfx, size, wallpaper, used: time::instant() });
        Some(())
    }
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn screen(s: &Screen, held: bool) -> Value {
    let b = &s.edit.board;
    let r = |r: &Rect| json!([round(r.x), round(r.y), round(r.w), round(r.h)]);
    let widgets: Vec<Value> = b
        .items
        .iter()
        .enumerate()
        .map(|(i, o)| {
            json!({
                "id": o.id,
                "kind": o.kind.id,
                "own": o.own,
                "zoom": round(o.zoom),
                "auto": o.auto,
                "locked": o.locked,
                "behind": o.behind,
                "side": o.align(),
                "rect": r(&o.rect),
                "contrast": round(o.contrast()),
                "faint": o.faint(),
                "covers": b.covers(i).map(|c| c.kind.title()),
                "carries": b.on(i).len(),
                "ink": o.tone.as_ref().map(|t| hex(t.ink)),
                "hot": o.tone.as_ref().map(|t| hex(t.hot)),
                "shade": o.tone.as_ref().map(|t| hex(t.shade)),
            })
        })
        .collect();
    let picture = &b.picture;
    json!({
        "screen": s.id,
        "main": (s.rect.0, s.rect.1) == (0, 0),
        "rect": [s.rect.0, s.rect.1, s.rect.2, s.rect.3],
        "size": [b.size.0, b.size.1],
        "scenery": picture.front.is_some(),
        "moves": picture.live,
        "read": s.reading.as_ref().map(|r| r.key.clone()),
        "swatches": picture.swatches.iter().map(|w| hex(nightsky_widgets::colour::rgb(w.hue, w.sat, 0.55))).collect::<Vec<_>>(),
        "widgets": widgets,
        "shared": b.shared,
        "set": b.set,
        "trouble": b.trouble(),
        "undo": s.edit.can_undo(),
        "redo": s.edit.can_redo(),
        "style": s.edit.has_style(),
        "full": b.items.len() >= MOST,
        "held": held && s.edit.holding(),
    })
}

/// Everything there is to choose from; it never changes while this runs.
fn catalogue() -> Value {
    let kinds: Vec<Value> = KINDS.iter().map(|k| json!({ "id": k.id, "group": k.group, "name": k.name, "title": k.title(), "has": k.has, "hot": k.hot, "styles": k.styles(), "panel": k.is_panel() })).collect();
    let faces: Vec<Value> = FACES.iter().filter_map(|f| crate::desk::pen::TYPES.iter().find(|(n, ..)| n == f)).map(|(n, font, fallback, w)| json!({ "name": n, "font": font, "fallback": fallback, "weight": w[0] })).collect();
    json!({
        "ok": true,
        "groups": GROUPS,
        "kinds": kinds,
        "faces": faces,
        "presets": PRESETS.iter().map(|p| json!({ "name": p, "own": preset(p) })).collect::<Vec<_>>(),
        "ready": READY.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        "defaults": OPTIONS.iter().map(|o| (o.key.to_string(), options::default(o.key))).collect::<Map<_, _>>(),
        "limits": OPTIONS.iter().filter_map(|o| if let options::May::Number(a, b) = o.may { Some((o.key.to_string(), json!([a, b]))) } else { None }).collect::<Map<_, _>>(),
        "cities": nightsky_win::zones::CITIES.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        "fonts": crate::island::gfx::system_fonts(),
    })
}
