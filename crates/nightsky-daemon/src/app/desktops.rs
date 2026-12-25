//! Windows' virtual desktops: what the dock and the island show of them, and
//! what the dial, the dock and Settings ask of them. The desktops themselves
//! are read and changed on nightsky_win's own thread.

use nightsky_engine::{DeskTo, DesktopOp};
use nightsky_win::desktops::{Ask, Desktops, Service, Which, heir};
use windows::core::GUID;

use super::{App, WM_APP_DESKTOPS};
use crate::island::{DeskAsk, Desks, DockShow, Goal, Show};

impl App {
    /// The desktops' service, started the first time anything needs it.
    fn desktops_service(&mut self) -> Option<&Service> {
        if self.dock.desktops.is_none() {
            self.dock.desktops = Service::start(self.hwnd.0 as isize, WM_APP_DESKTOPS);
        }
        self.dock.desktops.as_ref()
    }

    /// Starts watching the desktops, for the island, the Desktops panel and the dock's app menus.
    pub(super) fn watch_desktops(&mut self) {
        self.desktops_service();
    }

    pub(super) fn ask_desktops(&mut self, ask: Ask) {
        if let Some(service) = self.desktops_service() {
            service.ask(ask);
        }
    }

    /// The desktops as last read (or, before the first reading, as Windows
    /// keeps them, so the first ask after starting isn't turned away).
    pub(super) fn desktops_now(&mut self) -> Desktops {
        if let Some(seen) = &self.dock.desks_seen {
            return seen.clone();
        }
        let d = self.desktops_service().map(Service::state).unwrap_or_default();
        if d.list.is_empty() { nightsky_win::desktops::from_registry(0) } else { d }
    }

    /// The desktops changed: the dock's panel and menus follow, and the island
    /// says what happened (a switch, a new one, one closed or renamed). With no
    /// room for them on the dock, the island's chip is where you see where you are.
    pub(super) fn on_desktops(&mut self) {
        let Some(now) = self.dock.desktops.as_ref().map(Service::state) else { return };
        let moves = self.dock.desktops.as_ref().map(Service::moves).unwrap_or_default();
        if now.list.is_empty() {
            return;
        }
        self.overview_moves(moves);
        self.overview_soon();
        *super::modding::DESKS.lock().unwrap_or_else(|p| p.into_inner()) = now.list.iter().map(|d| d.id).collect();
        if let Some(d) = now.list.get(now.current) {
            self.wall_sources_desktop(d.id.to_u128());
            self.mods.send(crate::mods::Event::Desktop { index: now.current + 1, id: format!("{:032x}", d.id.to_u128()), name: d.title(now.current), count: now.list.len() });
        }
        let before = self.dock.desks_seen.replace(now.clone());
        let chip_on = self.engine.config().island.desktop_chip;
        self.island.show(Show::Dock(DockShow::Desktops(desks(&now))));
        if let Some(before) = before {
            // A window that went to another desktop is the news, over a switch
            // that went with it; one Project Night Sky sent names its app even when that
            // app was there already.
            let pending = self.dock.desk_moving.take().filter(|(_, at)| at.elapsed() < MOVE_SEEN_WITHIN);
            let went = moved(&before, &now, pending.as_ref().map(|(key, _)| key.as_str()));
            if went.is_none() && pending.is_some() {
                // Not seen yet: the next reading may have it.
                self.dock.desk_moving = pending;
            }
            let (note, flight) = match (went, said(&before, &now)) {
                (Some(m), Some(None) | None) => (Some(Some(m.words(&now))), m.icon.map(|icon| (icon, m.to))),
                (_, said) => (said, None),
            };
            if let Some(note) = note {
                if chip_on && !crate::fullscreen::busy() {
                    let names = now.list.iter().enumerate().map(|(i, d)| d.title(i)).collect();
                    self.island.show(Show::Desktop { names, current: now.current, note, moved: flight });
                }
            }
        }
    }

    /// A desktop action from the dial or a key: true if it could be done.
    pub(super) fn desktop(&mut self, op: DesktopOp) -> bool {
        let d = self.desktops_now();
        let n = d.list.len();
        let switch_to_new = self.engine.config().island.new_desktop_switches;
        let ask = match op {
            DesktopOp::New => Ask::New { name: None, go: switch_to_new },
            DesktopOp::Close if n < 2 => return false,
            DesktopOp::Close => Ask::Close(Which::At(d.current)),
            DesktopOp::Step(s) => {
                let to = d.current as i32 + s as i32;
                if !(0..n as i32).contains(&to) {
                    return false;
                }
                Ask::Step(s as i32)
            }
            DesktopOp::Go(i) if (i as usize) < n => Ask::Go(Which::At(i as usize)),
            DesktopOp::Go(_) => return false,
            // Moving windows needs the shell's own interface.
            DesktopOp::Move { .. } | DesktopOp::Pin if !d.full => return false,
            DesktopOp::Move { to, follow } => {
                let Some(hwnd) = nightsky_win::window::front() else { return false };
                let to = match to {
                    DeskTo::Step(s) => {
                        let to = d.current as i32 + s as i32;
                        if !(0..n as i32).contains(&to) {
                            return false;
                        }
                        Which::Id(d.list[to as usize].id)
                    }
                    DeskTo::At(i) if (i as usize) < n => Which::Id(d.list[i as usize].id),
                    DeskTo::At(_) => return false,
                    DeskTo::New => {
                        self.ask_desktops(Ask::New { name: None, go: false });
                        Which::Made
                    }
                };
                self.dock.desk_moving = Some((nightsky_win::desktops::icon_key(hwnd), std::time::Instant::now()));
                Ask::MoveWindow { hwnd, to, follow }
            }
            DesktopOp::Pin => match nightsky_win::window::front() {
                Some(hwnd) => Ask::TogglePin(hwnd),
                None => return false,
            },
            DesktopOp::Panel => {
                // It shows what's open on each: read again as it opens.
                if let Some(service) = self.desktops_service() {
                    service.stirred();
                }
                self.island.show(Show::Dock(DockShow::Open(crate::island::PanelKind::Desktops)));
                self.nav_enter(Goal::Dock);
                return true;
            }
        };
        self.ask_desktops(ask);
        true
    }

    /// What the dock and its Desktops panel ask.
    pub(super) fn on_desk(&mut self, ask: DeskAsk) {
        let switch_to_new = self.engine.config().island.new_desktop_switches;
        let d = self.desktops_now();
        let id = |x: u128| Which::Id(GUID::from_u128(x));
        match ask {
            DeskAsk::Go(x) => self.ask_desktops(Ask::Go(id(x))),
            DeskAsk::New => self.ask_desktops(Ask::New { name: None, go: switch_to_new }),
            DeskAsk::Close(x) => self.ask_desktops(Ask::Close(id(x))),
            DeskAsk::Rename(x, name) => self.ask_desktops(Ask::Rename(id(x), name)),
            DeskAsk::Reorder(x, to) => self.ask_desktops(Ask::Reorder(id(x), to)),
            // Without the shell's own interface windows can't be moved.
            DeskAsk::MoveApp(..) if !d.full => {}
            DeskAsk::MoveApp(key, to) => {
                // Every window of it on this desktop goes; to a new desktop, one is made first.
                let windows = self.dock_windows_of(&key);
                let to = match to {
                    Some(x) => id(x),
                    None => {
                        self.ask_desktops(Ask::New { name: None, go: false });
                        Which::Made
                    }
                };
                if let Some(first) = windows.first() {
                    self.dock.desk_moving = Some((nightsky_win::desktops::icon_key(*first), std::time::Instant::now()));
                }
                for hwnd in windows {
                    self.ask_desktops(Ask::MoveWindow { hwnd, to, follow: false });
                }
            }
        }
    }
}

/// A move Project Night Sky asked for is looked for in the readings this soon after.
const MOVE_SEEN_WITHIN: std::time::Duration = std::time::Duration::from_secs(3);

/// Windows that went from one desktop to another between two readings.
#[derive(Debug, PartialEq)]
struct Moved {
    /// The desktop they went to, by its place.
    to: usize,
    count: usize,
    /// Their app's icon key, when it's known which app it was.
    icon: Option<String>,
}

impl Moved {
    fn words(&self, now: &Desktops) -> String {
        let to = now.list.get(self.to).map(|d| d.title(self.to)).unwrap_or_default();
        match self.count {
            1 => format!("Moved to {to}"),
            n => format!("{n} windows to {to}"),
        }
    }
}

/// Windows that moved between two readings: the same desktops, one with
/// fewer windows and one with as many more. Their app is the one that
/// appeared on the second and was on the first, or the one Project Night Sky just sent
/// (`sent`). A window opening on one desktop as another closes elsewhere
/// isn't a move: without an app that went across, it says nothing.
fn moved(before: &Desktops, now: &Desktops, sent: Option<&str>) -> Option<Moved> {
    let ids = |d: &Desktops| d.list.iter().map(|x| x.id).collect::<Vec<_>>();
    if ids(before) != ids(now) {
        return None;
    }
    let change: Vec<i64> = before.list.iter().zip(&now.list).map(|(b, n)| n.windows as i64 - b.windows as i64).collect();
    let (from, to) = (change.iter().position(|c| *c < 0)?, change.iter().position(|c| *c > 0)?);
    if change.iter().filter(|c| **c != 0).count() != 2 || change[to] != -change[from] {
        return None;
    }
    let (was_from, now_to, was_to) = (&before.list[from].apps, &now.list[to].apps, &before.list[to].apps);
    let crossed = now_to.iter().find(|app| !was_to.contains(app) && was_from.contains(app)).cloned();
    let icon = crossed.or_else(|| sent.filter(|key| now_to.iter().any(|a| a == key)).map(str::to_string));
    icon.is_some().then(|| Moved { to, count: change[to] as usize, icon: icon.filter(|i| !i.is_empty()) })
}

/// What the dock's panel and menus list, from a reading.
fn desks(d: &Desktops) -> Desks {
    Desks {
        ids: d.list.iter().map(|x| x.id.to_u128()).collect(),
        names: d.list.iter().enumerate().map(|(i, x)| x.title(i)).collect(),
        named: d.list.iter().map(|x| !x.name.trim().is_empty()).collect(),
        apps: d.list.iter().map(|x| x.apps.clone()).collect(),
        windows: d.list.iter().map(|x| x.windows).collect(),
        current: d.current,
        full: d.full,
    }
}

/// What happened between two readings, for the island: `None` when there's
/// nothing to say (only the apps on them changed), `Some(None)` for a switch
/// (the chip names where you are), `Some(Some(words))` for anything else.
fn said(before: &Desktops, now: &Desktops) -> Option<Option<String>> {
    let ids = |d: &Desktops| d.list.iter().map(|x| x.id).collect::<Vec<_>>();
    let title = |d: &Desktops, i: usize| d.list.get(i).map(|x| x.title(i)).unwrap_or_default();
    let (was, is) = (ids(before), ids(now));
    if is.len() > was.len() {
        let made = is.iter().position(|id| !was.contains(id)).unwrap_or(is.len() - 1);
        return Some(Some(format!("New desktop · {}", title(now, made))));
    }
    if is.len() < was.len() {
        let gone = was.iter().position(|id| !is.contains(id)).unwrap_or(0);
        let moved = before.list.get(gone).map_or(0, |x| x.windows);
        // Its windows went where Windows sends them: the one before it, or after the first.
        let to = title(before, heir(gone));
        return Some(Some(match moved {
            0 => format!("Closed {}", title(before, gone)),
            1 => format!("Closed {} · its window to {to}", title(before, gone)),
            n => format!("Closed {} · {n} windows to {to}", title(before, gone)),
        }));
    }
    // One closed and another made between two readings: the new one's the news.
    if let Some(made) = is.iter().position(|id| !was.contains(id)) {
        return Some(Some(format!("New desktop · {}", title(now, made))));
    }
    if was != is {
        // The one that went furthest is the one that was moved (a step swaps two:
        // the one that went down is the one moved, as the panel's arrows do it).
        let shift = |id: &GUID| {
            let (a, b) = (was.iter().position(|x| x == id).unwrap_or(0), is.iter().position(|x| x == id).unwrap_or(0));
            (a.abs_diff(b), b > a)
        };
        let moved = is.iter().enumerate().max_by_key(|(_, id)| shift(id)).map_or(0, |(i, _)| i);
        // Called what it was called where it was ("Desktop 1" stays itself).
        let was_at = was.iter().position(|x| *x == is[moved]).unwrap_or(moved);
        return Some(Some(format!("Moved {} to place {}", title(before, was_at), moved + 1)));
    }
    if let Some(i) = before.list.iter().zip(&now.list).position(|(a, b)| a.name != b.name) {
        return Some(Some(format!("Renamed to {}", title(now, i))));
    }
    (before.current != now.current).then_some(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nightsky_win::desktops::Desktop;

    fn reading(names: &[&str], current: usize) -> Desktops {
        let list = names.iter().enumerate().map(|(i, n)| Desktop { id: GUID::from_u128(i as u128 + 1), name: n.to_string(), ..Desktop::default() }).collect();
        Desktops { list, current, full: true }
    }

    #[test]
    fn the_island_says_what_happened_to_the_desktops() {
        let two = reading(&["", "Work"], 0);
        assert_eq!(said(&two, &two), None, "nothing to say");
        assert_eq!(said(&two, &reading(&["", "Work"], 1)), Some(None), "a switch names where you are");
        assert_eq!(said(&two, &reading(&["", "Work", ""], 0)), Some(Some("New desktop · Desktop 3".into())));
        let mut busy = two.clone();
        busy.list[1].windows = 3;
        let mut closed = reading(&[""], 0);
        closed.list[0].id = two.list[0].id;
        assert_eq!(said(&busy, &closed), Some(Some("Closed Work · 3 windows to Desktop 1".into())));
        assert_eq!(said(&two, &reading(&["Home", "Work"], 0)), Some(Some("Renamed to Home".into())));
        let mut swapped = two.clone();
        swapped.list.reverse();
        swapped.current = 1;
        assert_eq!(said(&two, &swapped), Some(Some("Moved Desktop 1 to place 2".into())));
        // Closing one you're not on: its windows go to the one before it, not to where you are.
        let mut three = reading(&["", "Work", "Games"], 0);
        three.list[2].windows = 2;
        let mut left = reading(&["", "Work"], 0);
        left.list[1].id = three.list[1].id;
        left.list[0].id = three.list[0].id;
        assert_eq!(said(&three, &left), Some(Some("Closed Games · 2 windows to Work".into())));
        // One closed and one made at once reads as the new one.
        let mut other = two.clone();
        other.list[1].id = GUID::from_u128(99);
        other.list[1].name = String::new();
        assert_eq!(said(&two, &other), Some(Some("New desktop · Desktop 2".into())));
    }

    #[test]
    fn a_window_moved_to_another_desktop_is_seen_with_its_app() {
        let mut before = reading(&["", "Work"], 0);
        before.list[0].apps = vec!["zen.exe".into(), "code.exe".into()];
        before.list[0].windows = 2;
        let mut after = before.clone();
        after.list[0].apps = vec!["code.exe".into()];
        after.list[0].windows = 1;
        after.list[1].apps = vec!["zen.exe".into()];
        after.list[1].windows = 1;
        let m = moved(&before, &after, None).expect("a move");
        assert_eq!(m, Moved { to: 1, count: 1, icon: Some("zen.exe".into()) });
        assert_eq!(m.words(&after), "Moved to Work");
        // Its app was there already: only a move Project Night Sky sent knows which it was.
        let mut both = before.clone();
        both.list[1].apps = vec!["zen.exe".into()];
        both.list[1].windows = 1;
        let mut moved_again = both.clone();
        moved_again.list[0].windows = 1;
        moved_again.list[1].windows = 2;
        assert_eq!(moved(&both, &moved_again, None), None);
        assert_eq!(moved(&both, &moved_again, Some("zen.exe")).map(|m| m.icon), Some(Some("zen.exe".into())));
        // One window opening here as another closes there is no move.
        let mut churn = before.clone();
        churn.list[0].windows = 1;
        churn.list[1].windows = 1;
        churn.list[1].apps = vec!["notepad.exe".into()];
        assert_eq!(moved(&before, &churn, None), None);
        assert_eq!(moved(&before, &reading(&["", "Work", ""], 0), None), None, "a new desktop is other news");
    }

    #[test]
    fn the_dock_lists_unnamed_desktops_by_windows_names() {
        let s = desks(&reading(&["", "Work"], 1));
        assert_eq!(s.names, ["Desktop 1", "Work"]);
        assert_eq!((s.current, s.full), (1, true));
    }
}
