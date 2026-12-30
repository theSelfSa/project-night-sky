//! Project Night Sky's menus, as the app has them: which one is open, what it's for, and
//! Windows' own in its place when the island can't show one. The tray icon's
//! menu is the way to quit, so that fallback is never left out.

use nightsky_ipc::{Value, json};
use nightsky_theme::MenuForm;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, KillTimer};

use super::{App, Later, TIMER_MENU, ask, locked};
use crate::island::{Goal, Show};
use crate::island::looks::Part;
use crate::island::menu::{Ask, Claim, Line, MenuSaid, MenuShow, Round};
use crate::wallpaper::Reply;
use crate::{log, tray};

/// How long the island has to take a menu before Windows' own is shown.
const TAKE_MS: u32 = 250;
/// How long it then has to have it on screen.
const SHOW_MS: u32 = 1000;

/// What a menu is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    /// The tray icon.
    Tray,
    /// A window, from its preview on the dock: which, and where it was asked for.
    Window(isize, i32, i32),
    /// What's selected in Explorer or on the desktop: which time it was asked.
    Context(u32),
    /// Files let go of after a drag with the right button.
    Drop,
    /// Nothing: Settings shows what it looks like.
    Try,
}

#[derive(Debug)]
struct Now {
    id: u32,
    about: About,
    claim: Claim,
    /// It's on screen.
    shown: bool,
    /// The island took it and is making it.
    taken: bool,
}

#[derive(Debug, Default)]
pub(super) struct Menus {
    last: u32,
    now: Option<Now>,
}

pub(super) fn pointer() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: fills a local point.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Where to open a menu over a window: at the pointer, or in the middle of it
/// if that's somewhere else.
pub(super) fn over(window: isize) -> (i32, i32) {
    let (left, top, right, bottom) = nightsky_win::window::frame(window);
    let (x, y) = pointer();
    if (left..right).contains(&x) && (top..bottom).contains(&y) { (x, y) } else { ((left + right) / 2, (top + bottom) / 2) }
}

/// A window's own lines, as Project Night Sky's menu shows them.
fn window_lines(hwnd: isize) -> Vec<Line> {
    use windows::Win32::UI::WindowsAndMessaging::{SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE};
    let picture = |id: u32| match id {
        SC_RESTORE => Some("restore"),
        SC_MINIMIZE => Some("minimize"),
        SC_MAXIMIZE => Some("maximize"),
        SC_CLOSE => Some("close"),
        _ => None,
    };
    nightsky_win::window::window_menu_lines(hwnd)
        .into_iter()
        .map(|l| match l.id {
            None => Line::separator(),
            Some(id) => {
                let line = Line::new(id, &l.text).off(l.grayed);
                match picture(id) {
                    Some(name) => line.icon(name),
                    None => line,
                }
            }
        })
        .collect()
}

/// Each style's picture in this theme, by its name.
fn styled(theme: &nightsky_theme::Theme, styles: &[MenuForm], size: (u32, u32)) -> Value {
    use base64::Engine as _;
    // SAFETY: COM for this thread, for writing the PNGs; it ends with them.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let made = crate::island::menu::picture::pictures(theme, styles, size);
    let pictures: serde_json::Map<String, Value> = styles.iter().zip(made).filter_map(|(s, png)| Some((s.id().to_string(), json!(base64::engine::general_purpose::STANDARD.encode(png?))))).collect();
    if pictures.is_empty() { json!({ "ok": false, "error": "That can't be drawn now" }) } else { json!({ "ok": true, "pictures": pictures }) }
}

/// Whether this is the look Settings asks for. It names the theme and some of
/// its values; without any, whatever is on will do.
fn is_look(theme: &nightsky_theme::Theme, asked: Option<&Value>) -> bool {
    let Some(asked) = asked.and_then(Value::as_object) else { return true };
    let values: std::collections::HashMap<String, String> = theme.values().into_iter().collect();
    asked.iter().all(|(k, v)| if k == "theme" { v.as_str() == Some(&*theme.id) } else { v.as_str() == values.get(k).map(String::as_str) })
}

impl App {
    /// The tray icon's menu, at the pointer.
    pub(super) fn tray_menu(&mut self) {
        let lines = tray::lines(&self.menu_state());
        self.open_menu(About::Tray, "Project Night Sky", pointer(), lines, 0, None);
    }

    /// A window's own menu, at a point on the screen.
    pub(super) fn window_menu(&mut self, window: isize, x: i32, y: i32) {
        let lines = window_lines(window);
        self.open_menu(About::Window(window, x, y), "Window menu", (x, y), lines, 0, None);
    }

    /// The right-click menu as Settings shows it: pictures of its styles, and
    /// the real one, on nothing, to try.
    pub(super) fn on_menu_ipc(&mut self, what: &str, message: &Value, reply: Reply) {
        match what {
            "pictures" => {
                let side = |k: &str| message.get(k).and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).unwrap_or(0);
                let size = (side("width"), side("height"));
                let named = message.get("styles").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
                let styles: Vec<MenuForm> = MenuForm::ALL.iter().copied().filter(|f| named.clone().any(|n| n == f.id())).collect();
                let theme = crate::paths::looks(self.engine.config()).of(Part::Menu).clone();
                // Settings hears of a look it just changed before this does.
                if !is_look(&theme, message.get("look")) {
                    return reply(json!({ "ok": true, "other": true }));
                }
                // Drawing takes a moment, and this thread has the keys.
                let made = std::thread::Builder::new().name("menu-pictures".into()).spawn(move || reply(styled(&theme, &styles, size)));
                if let Err(e) = made {
                    log::warn(format!("menu: no thread for its pictures: {e}"));
                }
            }
            "try" => {
                let at = nightsky_win::window::front().map_or_else(pointer, over);
                self.open_menu(About::Try, "Right-click menu", at, crate::island::menu::picture::sample(), 0, Some(Round::default()));
                reply(json!({ "ok": true }));
            }
            other => reply(json!({ "ok": false, "error": format!("nothing called \"{other}\"") })),
        }
    }

    pub(super) fn open_menu(&mut self, about: About, title: &str, at: (i32, i32), lines: Vec<Line>, lets_forward: u32, round: Option<Round>) -> u32 {
        // One still up is over: what it was about hears of it from here, as the
        // island's word for it comes once this one has its place.
        match self.menus.now.take().map(|n| n.about) {
            Some(About::Context(id)) => self.context_closed(id),
            Some(About::Drop) => self.drop_closed(),
            Some(About::Tray | About::Window(..) | About::Try) | None => {}
        }
        self.menus.last = self.menus.last.wrapping_add(1).max(1);
        let (id, claim) = (self.menus.last, Claim::default());
        self.menus.now = Some(Now { id, about, claim: claim.clone(), shown: false, taken: false });
        self.island.show(Show::Menu(MenuShow::Open(Box::new(Ask { id, title: title.into(), at, lines, claim, lets_forward, round }))));
        self.later(TIMER_MENU, TAKE_MS);
        id
    }

    /// The island had its time: still waiting, the menu is Windows' own.
    pub(super) fn menu_due(&mut self) {
        let Some(now) = self.menus.now.as_mut().filter(|n| !n.shown) else { return };
        if now.claim.take() {
            log::warn("menu: the island didn't take it in time; Windows' own instead");
            self.native_menu();
        } else if !std::mem::replace(&mut now.taken, true) {
            self.later(TIMER_MENU, SHOW_MS);
        } else {
            log::warn("menu: the island took it and didn't show it; Windows' own instead");
            self.island.show(Show::Menu(MenuShow::Close));
            self.native_menu();
        }
    }

    /// Windows' own menu for what was asked. It runs a loop of its own, so it
    /// opens once the app is free.
    fn native_menu(&mut self) {
        let Some(now) = self.menus.now.take() else { return };
        match now.about {
            About::Tray => ask(self.hwnd, Later::TrayNative),
            About::Window(window, x, y) => ask(self.hwnd, Later::WindowNative(window, x, y)),
            About::Context(id) => self.context_native(id),
            About::Drop => self.drop_native(),
            About::Try => {}
        }
    }

    /// What a menu said.
    pub(super) fn on_menu(&mut self, said: MenuSaid) {
        let id = match said {
            MenuSaid::Opened(id) | MenuSaid::Failed(id) | MenuSaid::Closed(id) | MenuSaid::Chosen { id, .. } => id,
        };
        let Some(now) = self.menus.now.as_mut().filter(|n| n.id == id) else { return };
        match said {
            MenuSaid::Opened(_) => {
                now.shown = true;
                // SAFETY: a timer on our own window.
                let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_MENU) };
                // Whoever opened it, the dial can drive it.
                if !self.paused() && !locked() {
                    self.nav_enter(Goal::Menu);
                }
            }
            MenuSaid::Failed(_) => self.native_menu(),
            MenuSaid::Chosen { line, .. } => {
                let about = now.about;
                self.menus.now = None;
                self.menu_chosen(about, line);
            }
            MenuSaid::Closed(_) => {
                let about = now.about;
                self.menus.now = None;
                match about {
                    About::Context(id) => self.context_closed(id),
                    About::Drop => self.drop_closed(),
                    About::Tray | About::Window(..) | About::Try => {}
                }
            }
        }
    }

    fn menu_chosen(&mut self, about: About, line: u32) {
        match about {
            About::Tray => ask(self.hwnd, Later::Command(tray::Command::of(line))),
            About::Window(window, ..) => {
                nightsky_win::window::window_menu_choose(window, line);
            }
            About::Context(id) => self.context_chosen(id, line),
            About::Drop => self.drop_chosen(line),
            About::Try => self.island.show(Show::Did { icon: "check".into(), label: "Only a try: nothing was changed".into() }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_menu_is_up_soon_even_if_the_island_never_shows_it() {
        const { assert!(TAKE_MS + SHOW_MS <= 1500) };
    }

    #[test]
    fn a_picture_is_only_of_the_look_settings_has() {
        let dark = nightsky_theme::resolve_for("washi", &[], nightsky_theme::Mode::Dark).0;
        let light = nightsky_theme::resolve_for("washi", &[], nightsky_theme::Mode::Light).0;
        let asked = |t: &nightsky_theme::Theme| {
            let v: std::collections::HashMap<_, _> = t.values().into_iter().collect();
            json!({ "theme": "washi", "ink": v["ink"], "panel": v["panel"], "signal": v["signal"] })
        };
        assert!(is_look(&dark, Some(&asked(&dark))) && is_look(&light, Some(&asked(&light))));
        assert!(!is_look(&dark, Some(&asked(&light))), "still the one before");
        assert!(!is_look(&nightsky_theme::by_id("graphite"), Some(&json!({ "theme": "washi" }))));
        assert!(is_look(&dark, None));
    }

    #[test]
    fn settings_gets_each_style_it_asks_for_by_name() {
        let theme = nightsky_theme::by_id("graphite");
        let v = styled(&theme, &[MenuForm::Ink, MenuForm::Scope], (90, 100));
        assert_eq!(v["ok"], json!(true));
        let names: Vec<&String> = v["pictures"].as_object().unwrap().keys().collect();
        assert_eq!(names, ["ink", "scope"]);
        assert!(v["pictures"]["ink"].as_str().unwrap().starts_with("iVBOR"), "a PNG");
        // All of them at the size a sharp screen asks for go through the pipe in one line.
        let all = styled(&theme, MenuForm::ALL, (564, 600));
        assert!(all.to_string().len() < 3_000_000, "{}", all.to_string().len());
        for none in [styled(&theme, &[], (90, 100)), styled(&theme, &[MenuForm::Ink], (0, 0))] {
            assert_eq!(none["ok"], json!(false));
        }
    }

    #[test]
    fn a_window_that_is_gone_still_has_lines_to_show() {
        let lines = window_lines(0);
        assert!(lines.iter().any(|l| l.id == windows::Win32::UI::WindowsAndMessaging::SC_CLOSE && !l.off));
    }
}
