//! Moving over from the arrangement Project Night Sky had before: one widget of each of
//! four kinds, laid out per theme and screen, with a list of which are on in
//! the settings. The old file is only read.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::board::{Desktop, Kept};
use crate::file::File;
use crate::options::{Align, Own};
use crate::clamp;

/// The settings the old arrangement went with.
#[derive(Clone, Copy)]
pub struct Before<'a> {
    /// The widgets that are on.
    pub on: &'a [String],
    /// Styles chosen in Settings, by widget.
    pub styles: &'a BTreeMap<String, String>,
    pub seconds: bool,
    /// 12 or 24 hours, where chosen.
    pub hour24: Option<bool>,
    /// The theme in use, its clock style, and its name.
    pub theme: &'a str,
    pub clock: &'a str,
    /// Themes' names by id, for the desktops kept from them.
    pub names: &'a dyn Fn(&str) -> String,
    /// Each screen's size in pixel-independent units, by id.
    pub sizes: &'a BTreeMap<String, (f32, f32)>,
}

/// The new widget for an old one and its style, and the options that go
/// with it.
fn becomes(widget: &str, style: &str) -> Option<(&'static str, Value)> {
    Some(match (widget, style) {
        ("clock", "stack") => ("clock/stacked", json!({})),
        ("clock", "bold") => ("clock/date", json!({"weight": 800})),
        ("clock", "poster") => ("clock/day", json!({"font": "Poster"})),
        ("clock", "script") => ("clock/date", json!({"font": "Brush"})),
        ("clock", "tech") => ("clock/date", json!({"font": "Technical"})),
        ("clock", _) => ("clock/date", json!({})),
        ("weather", _) => ("weather/now", json!({})),
        ("media", _) => ("music/buttons", json!({})),
        ("calendar", _) => ("day/today", json!({})),
        _ => return None,
    })
}

/// How large the old widget was, in ems of the new at its natural size, so
/// that a size someone chose stays about what it was.
fn grown(scale: f64) -> f32 {
    clamp(if scale.is_finite() { scale as f32 } else { 1.0 }, 0.5, 4.0)
}

/// The old arrangement as a new file: the theme in use on each screen, and
/// what other themes had among the saved desktops. `old` is `layouts.json`'s
/// text, if there is one; one that can't be read counts as none.
pub fn over(old: Option<&str>, b: &Before) -> File {
    let old: Value = old.and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null);
    let mut f = File::default();
    let mut others: BTreeMap<String, Desktop> = BTreeMap::new();
    for part in ["screens", "shapes"] {
        for (key, list) in old[part].as_object().into_iter().flatten() {
            let Some((theme, place)) = key.split_once('|') else { continue };
            let size = b.sizes.get(place).copied().unwrap_or(match place {
                "portrait" => (1080.0, 1920.0),
                "ultrawide" => (3440.0, 1440.0),
                _ => (1920.0, 1080.0),
            });
            let d = desktop(list.as_array().map_or(&[], Vec::as_slice), b, theme == b.theme, size);
            if theme == b.theme {
                let to = if part == "screens" { &mut f.screens } else { &mut f.shapes };
                to.insert(place.into(), d);
            } else if !d.items.is_empty() {
                others.entry((b.names)(theme)).or_insert(d);
            }
        }
    }
    // Nothing arranged in this theme: the widgets that are on, where they go.
    if f.screens.is_empty() && f.shapes.is_empty() && !b.on.is_empty() {
        let d = desktop(&[], b, true, (1920.0, 1080.0));
        if !d.items.is_empty() {
            f.shapes.insert("landscape".into(), d);
        }
    }
    for (name, d) in others {
        let _ = f.save(&name, &d);
    }
    f
}

/// One theme's widgets. `now`: it's the theme in use, so exactly those that
/// are on in the settings are there: one switched on but hidden in the old
/// arrangement is back, as the settings said all along.
fn desktop(list: &[Value], b: &Before, now: bool, size: (f32, f32)) -> Desktop {
    let mut d = Desktop::default();
    if b.seconds {
        d.shared.insert("seconds".into(), json!(true));
    }
    if let Some(h) = b.hour24 {
        d.shared.insert("hours".into(), json!(if h { "24" } else { "12" }));
    }
    let named = |w: &str| list.iter().find(|p| p["widget"] == w);
    let widgets: Vec<String> = if now { b.on.to_vec() } else { list.iter().filter(|p| p["hidden"] != true).filter_map(|p| p["widget"].as_str().map(String::from)).collect() };
    let u = crate::unit(size.0, size.1);
    for w in widgets {
        let p = named(&w);
        let style = p.and_then(|p| p["style"].as_str()).or_else(|| b.styles.get(&w).map(String::as_str)).unwrap_or(if w == "clock" { b.clock } else { "" });
        let Some((kind, own)) = becomes(&w, &style.to_ascii_lowercase()) else { continue };
        if d.items.iter().any(|i| i.kind == kind) {
            continue;
        }
        let own: Own = own.as_object().cloned().unwrap_or_default();
        let mut k = Kept { id: d.items.len() as u64 + 1, kind: kind.into(), own, ..Kept::default() };
        // One that was arranged and kept its place keeps it; the rest go
        // where the picture is calm, as they did.
        if let Some(p) = p {
            k.zoom = grown(p["scale"].as_f64().unwrap_or(1.0));
            k.auto = p["auto_fit"].as_bool().unwrap_or(true);
            let zone = p["zone"].as_str().unwrap_or("top-left");
            let (col, row) = spot(zone);
            k.spot = (col, row);
            k.side = [Align::Left, Align::Centre, Align::Right][usize::from(col)];
            // Cells of 8 units, from a margin of three cells.
            let off = |n: usize, s: u8| (p["offset"][n].as_f64().unwrap_or(0.0) as f32 * 8.0 + 24.0 * (1.0 - f32::from(s))) / u;
            k.off = (off(0, col), off(1, row));
        }
        d.items.push(k);
    }
    // Several in one automatic desktop: in columns, not on top of each other.
    if d.items.iter().filter(|i| i.auto).count() > 1 && d.items.iter().all(|i| i.auto) {
        for (k, zone) in [("g0", "tl"), ("g1", "tr")] {
            let level = 't';
            let side = if zone == "tl" { Align::Left } else { Align::Right };
            d.groups.insert(k.into(), crate::board::Group { zone: zone.into(), side, level, behind: false });
        }
        for i in &mut d.items {
            i.group = Some(if i.spot.0 == 2 { "g1" } else { "g0" }.into());
        }
    }
    d
}

/// A zone's name as a column and a row.
fn spot(zone: &str) -> (u8, u8) {
    let col = if zone.contains("left") { 0 } else if zone.contains("right") { 2 } else { 1 };
    let row = if zone.contains("top") { 0 } else if zone.contains("bottom") { 2 } else { 1 };
    (col, row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over_(old: &str, on: &[&str]) -> File {
        let on: Vec<String> = on.iter().map(|s| (*s).to_string()).collect();
        let styles = BTreeMap::from([("weather".to_string(), "glance".to_string())]);
        let sizes = BTreeMap::from([("D1".to_string(), (2048.0, 1280.0))]);
        over(Some(old), &Before { on: &on, styles: &styles, seconds: true, hour24: Some(false), theme: "sortie", clock: "stack", names: &|t| t.to_uppercase(), sizes: &sizes })
    }

    fn kinds(d: &Desktop) -> Vec<&str> {
        d.items.iter().map(|i| i.kind.as_str()).collect()
    }

    #[test]
    fn on_in_settings_but_hidden_in_the_arrangement_shows_again() {
        let old = json!({"screens": {"sortie|D1": [{"widget": "clock", "zone": "top-left", "offset": [4, 4], "scale": 2.0, "hidden": true, "auto_fit": false}, {"widget": "weather", "zone": "top-right"}]}}).to_string();
        let f = over_(&old, &["clock", "weather", "media", "calendar"]);
        let d = &f.screens["D1"];
        assert_eq!(kinds(d), ["clock/stacked", "weather/now", "music/buttons", "day/today"]);
        assert_eq!((d.items[0].zoom, d.items[0].auto, d.items[0].spot), (2.0, false, (0, 0)));
        assert_eq!(d.shared["hours"], "12");
        assert_eq!(d.shared["seconds"], true);
    }

    #[test]
    fn one_switched_off_stays_off_and_other_themes_are_saved() {
        let old = json!({"screens": {
            "sortie|D1": [{"widget": "clock"}, {"widget": "weather"}],
            "ghost|D1": [{"widget": "clock", "style": "poster"}, {"widget": "media", "hidden": true}],
            "arc|D1": [{"widget": "media", "hidden": true}]},
            "shapes": {"sortie|landscape": [{"widget": "clock"}], "ghost|landscape": [{"widget": "weather"}]}}).to_string();
        let f = over_(&old, &["weather"]);
        assert_eq!(kinds(&f.screens["D1"]), ["weather/now"]);
        assert_eq!(kinds(&f.shapes["landscape"]), ["weather/now"]);
        assert_eq!(f.saved.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["GHOST"], "one with nothing in it isn't kept");
        assert_eq!(kinds(&f.saved[0].desktop), ["clock/day"]);
    }

    #[test]
    fn no_file_or_a_damaged_one_still_gives_what_is_on() {
        for old in ["", "{ nope", "[]", "{\"screens\": 5}"] {
            let f = over_(old, &["clock", "calendar"]);
            assert_eq!(kinds(&f.of("D1", "landscape")), ["clock/stacked", "day/today"], "{old}");
        }
        assert_eq!(over_("", &[]).of("D1", "landscape"), crate::file::first(), "none on: the first desktop, once they're switched on");
    }

    #[test]
    fn it_reads_back_the_same_and_twice_gives_the_same() {
        let old = json!({"screens": {"sortie|D1": [{"widget": "clock", "zone": "bottom", "offset": [0, -400], "scale": "x"}]}}).to_string();
        let f = over_(&old, &["clock"]);
        assert_eq!(over_(&old, &["clock"]), f);
        assert_eq!(File::read(&f.write()).unwrap().0, f);
    }
}
