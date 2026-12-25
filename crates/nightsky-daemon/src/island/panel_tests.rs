use super::*;

#[test]
fn the_widest_preview_fits_its_window() {
    assert!(preview_width(9) + MORE + 12.0 <= CANVAS.0);
}

#[test]
fn panels_open_close_and_toggle() {
    let mut panel = Panel::new();
    panel.toggle(PanelKind::Sound, 900.0);
    assert!(panel.is_open());
    panel.toggle(PanelKind::Sound, 900.0);
    assert!(!panel.is_open());
    for _ in 0..240 {
        panel.step(1.0 / 120.0);
    }
    assert!(panel.kind.is_none());
    // Another panel takes over straight away.
    panel.toggle(PanelKind::Sound, 900.0);
    panel.toggle(PanelKind::Tray, 700.0);
    assert_eq!(panel.kind, Some(PanelKind::Tray));
}

fn paired(name: &str, connected: bool, audio: bool) -> Paired {
    Paired { name: name.into(), connected, audio }
}

#[test]
fn only_paired_audio_waits_as_an_output_and_the_list_stays_short() {
    let mut s = DockStatus { paired: vec![paired("Buds", false, true), paired("Dial", true, false), paired("On", true, true), paired("Keys", false, false)], ..DockStatus::default() };
    s.outputs = vec![("a".into(), "Speakers".into(), true)];
    let names: Vec<&str> = waiting(&s).map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Buds"]);
    s.paired = (0..9).map(|k| paired(&k.to_string(), false, true)).collect();
    assert_eq!(waiting(&s).count(), 4);
}

#[test]
fn a_connect_click_keeps_the_panel_open_and_remembers_what_it_asked() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Links, 900.0);
    panel.hits.push((rect(0.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Pair("Buds".into(), true))));
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::Pair("Buds".into(), true)));
    assert!(panel.is_open());
}

#[test]
fn the_tray_stays_behind_an_apps_menu_and_goes_when_the_app_is_opened() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Tray, 900.0);
    panel.hits.push((rect(0.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Tray { owner: 8, id: 1, click: Click::Left })));
    assert_eq!(panel.press(5.0, 5.0, Button::Right), Some(DockCommand::Tray { owner: 8, id: 1, click: Click::Right }));
    assert!(panel.is_open(), "its menu opens over the tray");
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::Tray { owner: 8, id: 1, click: Click::Left }));
    assert!(panel.is_open(), "it waits for a second click");
    // The double-click time passes with no second click.
    if let Some((.., wait)) = &mut panel.tray_click {
        *wait = Armed::lasting(std::time::Instant::now() - std::time::Duration::from_secs(2), std::time::Duration::from_millis(500));
    }
    panel.step(1.0 / 120.0);
    assert!(!panel.is_open(), "the app comes up and the tray goes");
}

#[test]
fn a_second_click_in_time_on_the_same_icon_is_a_double_click() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Tray, 900.0);
    panel.hits.push((rect(0.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Tray { owner: 8, id: 1, click: Click::Left })));
    panel.hits.push((rect(20.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Tray { owner: 9, id: 1, click: Click::Left })));
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::Tray { owner: 8, id: 1, click: Click::Left }));
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::Tray { owner: 8, id: 1, click: Click::Double }));
    assert!(!panel.is_open(), "done: the tray goes at once");
    panel.open_it(PanelKind::Tray, 900.0);
    panel.hits.push((rect(0.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Tray { owner: 8, id: 1, click: Click::Left })));
    panel.hits.push((rect(20.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Tray { owner: 9, id: 1, click: Click::Left })));
    panel.press(5.0, 5.0, Button::Left);
    assert_eq!(panel.press(25.0, 5.0, Button::Left), Some(DockCommand::Tray { owner: 9, id: 1, click: Click::Left }), "another icon is a click of its own");
}

#[test]
fn a_right_click_on_nightskys_own_icon_opens_its_menu() {
    let mut panel = Panel::new();
    panel.own_icon = 7;
    panel.open_it(PanelKind::Tray, 900.0);
    panel.hits.push((rect(0.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Tray { owner: 7, id: 1, click: Click::Left })));
    panel.hits.push((rect(20.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Tray { owner: 8, id: 1, click: Click::Left })));
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::Tray { owner: 7, id: 1, click: Click::Left }));
    panel.open_it(PanelKind::Tray, 900.0);
    assert_eq!(panel.press(25.0, 5.0, Button::Right), Some(DockCommand::Tray { owner: 8, id: 1, click: Click::Right }));
    panel.open_it(PanelKind::Tray, 900.0);
    assert_eq!(panel.press(5.0, 5.0, Button::Right), None);
    assert_eq!(panel.kind, Some(PanelKind::NightSky));
}

#[test]
fn quitting_from_the_menu_takes_two_clicks_and_the_switch_stays_open() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::NightSky, 900.0);
    panel.hits.push((rect(0.0, 0.0, 10.0, 10.0), Hit::Warn(DockCommand::NightSky("quit"))));
    panel.hits.push((rect(20.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::NightSky("autostart"))));
    assert_eq!(panel.press(25.0, 5.0, Button::Left), Some(DockCommand::NightSky("autostart")));
    assert!(!panel.closing);
    assert_eq!(panel.press(5.0, 5.0, Button::Left), None);
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::NightSky("quit")));
}

#[test]
fn turning_off_the_dials_radio_takes_two_clicks() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Links, 900.0);
    panel.hits.push((rect(0.0, 0.0, 10.0, 10.0), Hit::Warn(DockCommand::Bluetooth(false))));
    assert_eq!(panel.press(5.0, 5.0, Button::Left), None);
    assert!(panel.warned.is_some());
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::Bluetooth(false)));
    assert!(panel.warned.is_none());
    // A second click that comes too late is a first click again.
    panel.warned = Some(Armed::lasting(std::time::Instant::now() - WARNING, WARNING));
    assert_eq!(panel.press(5.0, 5.0, Button::Left), None);
    assert!(panel.warned.is_some());
}

#[test]
fn a_power_action_waits_for_its_second_click_only_so_long() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Power, 900.0);
    panel.hits.push((rect(0.0, 0.0, 50.0, 50.0), Hit::Arm(3)));
    assert_eq!(panel.press(10.0, 10.0, Button::Left), None);
    // Run out: it isn't armed any more, in any panel, and it's put away by itself.
    panel.armed = Some((3, Armed::lasting(std::time::Instant::now() - WARNING, WARNING)));
    panel.step(1.0 / 120.0);
    assert!(panel.armed.is_none());
    assert_eq!(panel.press(10.0, 10.0, Button::Left), None, "a first click again");
    assert!(panel.armed.is_some());
}

#[test]
fn what_a_switch_is_waiting_for_runs_out_in_any_panel() {
    let long_ago = std::time::Instant::now() - std::time::Duration::from_secs(30);
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Links, 900.0);
    panel.asked = [Some((true, long_ago)), None];
    // Sound doesn't draw these, and the loop can't wait for something that does.
    panel.open_it(PanelKind::Sound, 900.0);
    panel.dirty = false;
    for _ in 0..240 {
        panel.step(1.0 / 120.0);
    }
    panel.height.snap(100.0);
    panel.looked = long_ago;
    assert!(!panel.moving(), "nothing left to wait for");
    assert!(panel.asked[0].is_none());
}

#[test]
fn a_switch_waiting_on_windows_is_looked_at_slowly() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Links, 900.0);
    for _ in 0..240 {
        panel.step(1.0 / 120.0);
    }
    panel.height.snap(100.0);
    panel.dirty = false;
    // Not looking for networks, which spins every frame.
    panel.searching = None;
    panel.asked = [Some((true, std::time::Instant::now())), None];
    panel.looked = std::time::Instant::now();
    assert!(!panel.moving(), "just looked");
    panel.looked -= WAITING;
    assert!(panel.moving(), "time to look again");
}

/// A panel with the dial on it, and (as a frame would leave them) these targets.
fn on_the_dial(kind: PanelKind, hits: Vec<Hit>) -> Panel {
    let mut panel = Panel::new();
    panel.open_it(kind, 900.0);
    panel.fresh = false;
    panel.drawn = true;
    panel.hits = hits.into_iter().enumerate().map(|(i, hit)| (rect(0.0, i as f32 * 30.0, 100.0, 30.0), hit)).collect();
    panel.nav_start();
    panel
}

fn turn(panel: &mut Panel, right: bool, status: &DockStatus) -> Option<DockCommand> {
    panel.nav_turn(right, &Seen { status, tray: &[], item: None }, std::time::Instant::now())
}

#[test]
fn the_knob_moves_over_a_slider_and_a_click_locks_on_to_change_it() {
    let status = DockStatus { volume: 0.5, ..DockStatus::default() };
    let mut panel = on_the_dial(PanelKind::Sound, vec![Hit::Do(DockCommand::Mute), Hit::Slide(Slider::Volume, 0.0, 100.0), Hit::Do(DockCommand::Mic)]);
    assert_eq!(turn(&mut panel, true, &status), None);
    assert_eq!(panel.cursor.at(), Some(1), "on the slider and it hasn't changed");
    assert_eq!(turn(&mut panel, true, &status), None);
    assert_eq!(panel.cursor.at(), Some(2), "and straight past it");
    turn(&mut panel, false, &status);
    assert_eq!(panel.nav_click(), None);
    assert!(panel.cursor.locked());
    let Some(DockCommand::Volume(level)) = turn(&mut panel, true, &status) else { panic!("a locked turn sets it") };
    assert!((level - 0.52).abs() < 1e-5, "{level}");
    assert_eq!(panel.cursor.at(), Some(1), "the highlight stays on it");
    // The next notch starts from what it set, not from what Windows says yet.
    panel.turned = None;
    let Some(DockCommand::Volume(level)) = turn(&mut panel, true, &status) else { panic!() };
    assert!((level - 0.54).abs() < 1e-5, "{level}");
    // A click lets go; what it set shows until Windows says the same, so it doesn't jump back.
    assert_eq!(panel.nav_click(), Some(DockCommand::Refresh(false)));
    assert!(!panel.cursor.locked() && panel.released.is_some());
    assert!(panel.dragged.as_ref().is_some_and(|(_, v)| (v - 0.54).abs() < 1e-5));
    assert_eq!(turn(&mut panel, true, &status), None);
}

#[test]
fn back_lets_go_of_a_slider_first_and_then_the_panel() {
    let status = DockStatus::default();
    let mut panel = on_the_dial(PanelKind::Sound, vec![Hit::Slide(Slider::Volume, 0.0, 100.0)]);
    panel.nav_click();
    turn(&mut panel, true, &status);
    assert_eq!(panel.nav_back(), Some(DockCommand::Refresh(false)));
    assert!(panel.is_open(), "it let go, and that's all");
    assert_eq!(panel.nav_back(), None);
    assert!(!panel.is_open());
    assert_eq!(panel.cursor.at(), None);
}

#[test]
fn app_and_brightness_sliders_ask_for_their_own_things() {
    let status = DockStatus { brightness: Some(40), apps: vec![crate::island::SoundApp { exe: "a.exe".into(), level: 0.3, ..Default::default() }], ..DockStatus::default() };
    let mut panel = on_the_dial(PanelKind::Sound, vec![Hit::Slide(Slider::App("a.exe".into()), 0.0, 100.0), Hit::Slide(Slider::Brightness, 0.0, 100.0)]);
    panel.nav_click();
    let Some(DockCommand::AppVolume(exe, level)) = turn(&mut panel, false, &status) else { panic!() };
    assert_eq!(exe, "a.exe");
    assert!((level - 0.28).abs() < 1e-5);
    panel.nav_click();
    turn(&mut panel, true, &status);
    panel.nav_click();
    assert_eq!(turn(&mut panel, true, &status), Some(DockCommand::Brightness(42)));
}

#[test]
fn looking_for_networks_ends_and_can_start_again() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Links, 900.0);
    assert!(panel.searching.is_some());
    panel.searching = Some(std::time::Instant::now() - SEARCHING - std::time::Duration::from_secs(1));
    panel.step(1.0 / 120.0);
    assert!(panel.searching.is_none(), "it says it found none");
    panel.fresh = false;
    panel.hits = vec![(rect(0.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Refresh(true)))];
    assert_eq!(panel.press(5.0, 5.0, Button::Left), Some(DockCommand::Refresh(true)));
    assert!(panel.is_open() && panel.searching.is_some());
    // No other panel looks for anything.
    panel.open_it(PanelKind::Sound, 900.0);
    assert!(panel.searching.is_none());
}

#[test]
fn a_press_shows_on_what_was_pressed_whatever_pressed_it() {
    let mut panel = on_the_dial(PanelKind::Power, vec![Hit::Do(DockCommand::Power(0))]);
    panel.nav_click();
    assert_eq!(panel.pressed.map(|(r, _)| r.top), Some(0.0));
    let mut panel = on_the_dial(PanelKind::Links, vec![Hit::Do(DockCommand::Wifi(true)), Hit::Slide(Slider::Volume, 0.0, 100.0)]);
    panel.press_down(5.0, 5.0);
    assert!(panel.pressed.is_some(), "the pointer's goes on the way down");
    panel.press_down(5.0, 35.0);
    assert!(panel.pressed.is_none(), "a slider being dragged has its own look");
}

#[test]
fn a_click_chooses_what_is_highlighted_and_a_turn_takes_back_a_warning() {
    let status = DockStatus::default();
    let mut panel = on_the_dial(PanelKind::Links, vec![Hit::Warn(DockCommand::Bluetooth(false)), Hit::Do(DockCommand::Refresh(true))]);
    assert_eq!(panel.nav_click(), None);
    assert!(panel.warned.is_some());
    // The turn only cancels, as it does on the island; the highlight stays.
    assert_eq!(turn(&mut panel, true, &status), None);
    assert!(panel.warned.is_none());
    assert_eq!(panel.cursor.at(), Some(0));
    panel.nav_click();
    assert_eq!(panel.nav_click(), Some(DockCommand::Bluetooth(false)));
}

#[test]
fn a_right_click_on_a_window_opens_its_own_menu() {
    let mut panel = on_the_dial(PanelKind::Preview("a".into()), vec![Hit::Do(DockCommand::Focus(42))]);
    assert_eq!(panel.press(5.0, 5.0, Button::Right), Some(DockCommand::WindowMenu(42, None)));
    assert!(panel.closing, "the preview goes, as the taskbar's does");
}

#[test]
fn the_menu_key_opens_a_tray_icons_menu_or_a_windows_and_nothing_else() {
    let mut panel = on_the_dial(PanelKind::Tray, vec![Hit::Do(DockCommand::Tray { owner: 8, id: 1, click: Click::Left })]);
    panel.origin = Some((100, 200, 1.0));
    assert_eq!(panel.nav_menu(), Some(DockCommand::Tray { owner: 8, id: 1, click: Click::Menu(150, 215) }));
    let mut preview = on_the_dial(PanelKind::Preview("a".into()), vec![Hit::Do(DockCommand::Focus(42))]);
    preview.origin = Some((0, 0, 1.0));
    assert_eq!(preview.nav_menu(), Some(DockCommand::WindowMenu(42, Some((50, 15)))));
    // A power button has no menu: the key does nothing to it.
    let mut power = on_the_dial(PanelKind::Power, vec![Hit::Do(DockCommand::Mute)]);
    assert_eq!(power.nav_menu(), None);
    assert!(!power.closing);
}

#[test]
fn the_dial_opens_nightskys_menu_from_its_icon_and_an_apps_from_its_windows() {
    let mut panel = on_the_dial(PanelKind::Tray, vec![Hit::Do(DockCommand::Tray { owner: 7, id: 1, click: Click::Left })]);
    panel.own_icon = 7;
    assert_eq!(panel.nav_click(), None);
    assert_eq!(panel.kind, Some(PanelKind::NightSky));
    // Another app's icon is chosen as Enter would, at the icon.
    let mut panel = on_the_dial(PanelKind::Tray, vec![Hit::Do(DockCommand::Tray { owner: 8, id: 1, click: Click::Left })]);
    panel.set_origin(100, 200, 2.0);
    assert!(matches!(panel.nav_click(), Some(DockCommand::Tray { owner: 8, id: 1, click: Click::Key(..) })));
    let mut panel = on_the_dial(PanelKind::Preview("a".into()), vec![Hit::Menu("a".into())]);
    assert_eq!(panel.nav_click(), None);
    assert_eq!(panel.kind, Some(PanelKind::App("a".into())));
}

#[test]
fn the_dial_opens_a_note_to_read_it_and_clears_it_from_there() {
    let mut panel = on_the_dial(PanelKind::Calendar, vec![Hit::Do(DockCommand::Dismiss(None)), Hit::Do(DockCommand::Dismiss(Some(5)))]);
    turn(&mut panel, true, &DockStatus::default());
    assert_eq!(panel.nav_click(), None, "nothing is cleared by reading it");
    assert_eq!(panel.reading, Some(5));
    // Back: to the list, where it was.
    panel.nav_back();
    assert_eq!((panel.reading, panel.cursor.at()), (None, Some(1)));
    assert!(panel.is_open());
    panel.nav_click();
    panel.hits = vec![(rect(0.0, 0.0, 10.0, 10.0), Hit::Do(DockCommand::Dismiss(Some(5))))];
    panel.cursor.start();
    assert_eq!(panel.nav_click(), Some(DockCommand::Dismiss(Some(5))));
    assert_eq!(panel.reading, None);
}

fn settle(panel: &mut Panel) -> usize {
    let mut steps = 0;
    while panel.moving() && steps < 600 {
        panel.step(1.0 / 120.0);
        panel.dirty = false;
        steps += 1;
    }
    steps
}

#[test]
fn the_calendar_goes_to_other_months_years_and_back_to_today() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Calendar, 900.0);
    let (y, m, _) = today();
    assert_eq!(panel.calendar.view, (y, m));
    panel.activate(Hit::CalStep(1), Button::Left);
    assert_eq!(panel.calendar.view, add_months(y, m, 1));
    assert!(panel.calendar.slide.value != 0.0 || motion::calm(), "it slides on");
    settle(&mut panel);
    panel.activate(Hit::CalZoom, Button::Left);
    assert_eq!(panel.calendar.zoom, Zoom::Months);
    panel.activate(Hit::CalZoom, Button::Left);
    assert_eq!(panel.calendar.zoom, Zoom::Years);
    panel.activate(Hit::CalPick(2031, 0), Button::Left);
    assert_eq!((panel.calendar.zoom, panel.calendar.view.0), (Zoom::Months, 2031));
    panel.activate(Hit::CalPick(2031, 3), Button::Left);
    assert_eq!((panel.calendar.zoom, panel.calendar.view), (Zoom::Days, (2031, 3)));
    // A day of the month before, in the grid, goes back to that month.
    panel.activate(Hit::CalPick(2031, 2), Button::Left);
    assert_eq!(panel.calendar.view, (2031, 2));
    panel.activate(Hit::CalToday, Button::Left);
    assert_eq!((panel.calendar.zoom, panel.calendar.view), (Zoom::Days, (y, m)));
    // The wheel over the grid turns the page; up goes back.
    panel.cal_area = Some(rect(0.0, 0.0, 300.0, 200.0));
    panel.pointer = Some((10.0, 10.0));
    assert_eq!(panel.wheel(-120), None);
    assert_eq!(panel.calendar.view, add_months(y, m, 1));
    panel.wheel(120);
    assert_eq!(panel.calendar.view, (y, m));
    // Opened again, it's on today.
    panel.calendar.step(5);
    panel.close();
    settle(&mut panel);
    panel.open_it(PanelKind::Calendar, 900.0);
    assert_eq!(panel.calendar.view, (y, m));
}

#[test]
fn the_dial_locks_onto_the_calendars_arrows_and_turns_the_months() {
    let mut panel = on_the_dial(PanelKind::Calendar, vec![Hit::CalStep(1)]);
    let status = DockStatus::default();
    let (y, m, _) = today();
    assert_eq!(panel.nav_click(), None);
    assert!(panel.cursor.locked());
    turn(&mut panel, true, &status);
    turn(&mut panel, true, &status);
    assert_eq!(panel.calendar.view, add_months(y, m, 2));
    turn(&mut panel, false, &status);
    assert_eq!(panel.calendar.view, add_months(y, m, 1));
    panel.nav_click();
    assert!(!panel.cursor.locked(), "a click lets go");
}

#[test]
fn one_panel_becomes_another_where_it_is_and_closes_quicker_than_it_opened() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Tray, 900.0);
    let opening = settle(&mut panel);
    panel.drawn = true;
    panel.open_it(PanelKind::NightSky, 900.0);
    assert!(panel.open.value > 0.99, "it doesn't rise again");
    assert!(panel.content_in.value < 0.01, "what's in it crosses over");
    settle(&mut panel);
    panel.close();
    let closing = settle(&mut panel);
    assert!(panel.kind.is_none());
    assert!(closing < opening, "{closing} < {opening}");
}

#[test]
fn what_the_pointer_lights_fades_in_and_out() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Bar, 900.0);
    let r = rect(10.0, 10.0, 100.0, 30.0);
    panel.pointer = Some((20.0, 20.0));
    assert_eq!(panel.glow(r), 0.0, "it starts dark");
    for _ in 0..3 {
        panel.step(1.0 / 120.0);
    }
    let rising = panel.glow(r);
    assert!(rising > 0.0 && rising < 1.0, "{rising}");
    settle(&mut panel);
    assert!(panel.glow(r) > 0.99);
    panel.pointer = None;
    panel.glow(r);
    panel.step(1.0 / 120.0);
    assert!(panel.glow(r) < 1.0, "it fades back");
}

#[test]
fn a_slider_let_go_of_holds_what_it_was_set_to() {
    let mut panel = on_the_dial(PanelKind::Sound, vec![Hit::Slide(Slider::Volume, 0.0, 100.0)]);
    panel.dragging = Some((Slider::Volume, 0.0, 100.0));
    panel.drag(70.0);
    assert!(panel.release());
    assert!(panel.dragged.as_ref().is_some_and(|(_, v)| (v - 0.7).abs() < 1e-5), "not back to the old level");
}

pub(super) fn quick_status() -> DockStatus {
    use nightsky_win::quick::{Access, State};
    DockStatus {
        wifi_on: Some(true),
        network: Some(("Lantern".into(), 80)),
        bluetooth_on: Some(true),
        quick: State { airplane: Some(false), night_light: Some(true), dnd: Some(false), hotspot: None, saver: Some(false), access: vec![(Access::Magnifier, false), (Access::StickyKeys, true)] },
        ..DockStatus::default()
    }
}

#[test]
fn keep_awake_has_a_tile_and_a_list_of_ways() {
    let mut s = quick_status();
    s.awake = AwakeState { offered: true, apps: vec![("blender.exe".into(), "Blender".into())], ..AwakeState::default() };
    let tile = |s: &DockStatus| quick_tiles(s, &[], None, None, false).into_iter().find(|t| t.key == "awake").unwrap();
    let t = tile(&s);
    assert_eq!((t.on, t.detail.as_str(), &t.more), (false, "Off", &Some(Hit::AwakeMore)));
    assert_eq!(t.hit, Hit::Do(DockCommand::Awake(AwakeOp::Toggle)));
    assert_eq!(awake_ways(&s.awake).iter().map(|w| (w.1.as_str(), w.2, w.3.clone())).collect::<Vec<_>>(), [
        ("Until I turn it off", false, AwakeOp::On),
        ("For 1 hour", false, AwakeOp::For(60)),
        ("For 2 hours", false, AwakeOp::For(120)),
        ("While Blender runs", false, AwakeOp::While(Some("blender.exe".into()))),
    ]);
    s.awake.until = Some("With Blender".into());
    s.awake.with = Some("Blender.exe".into());
    let t = tile(&s);
    assert_eq!((t.on, t.detail.as_str()), (true, "With Blender"));
    assert_eq!(t.hit, Hit::Do(DockCommand::Awake(AwakeOp::Off)), "on in any way, a click lets it sleep");
    assert_eq!(awake_ways(&s.awake)[3].3, AwakeOp::Off, "and so does the way it's on");
    // One list at a time, and choosing keeps the panel up.
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Quick, 500.0);
    panel.activate(Hit::AccessMore, Button::Left);
    panel.activate(Hit::AwakeMore, Button::Left);
    assert!(panel.awake_open && !panel.access_open);
    assert_eq!(panel.activate(Hit::Do(DockCommand::Awake(AwakeOp::For(60))), Button::Left), Some(DockCommand::Awake(AwakeOp::For(60))));
    assert!(panel.is_open());
}

#[test]
fn quick_settings_shows_a_tile_for_each_switch_this_pc_has() {
    use nightsky_win::quick::Toggle as T;
    let s = quick_status();
    let tiles = quick_tiles(&s, &[], None, None, false);
    let keys: Vec<_> = tiles.iter().map(|t| t.key).collect();
    assert_eq!(keys, ["wifi", "bt", "airplane", "saver", "night", "dnd", "access"], "no hotspot on this PC, so no tile");
    assert_eq!(tiles[0].detail, "Lantern", "Wi-Fi says the network it's on");
    assert_eq!(tiles[0].more, Some(Hit::OpenPanel(PanelKind::Links)), "Wi-Fi's networks are on its right");
    assert_eq!(tiles[4].hit, Hit::Do(DockCommand::Quick(T::NightLight, false)), "on: a click turns it off");
    assert_eq!(tiles[5].hit, Hit::Do(DockCommand::Quick(T::DoNotDisturb, true)));
    assert_eq!((tiles[6].on, tiles[6].detail.as_str()), (true, "1 on"), "sticky keys are on");
    // Just clicked, a tile shows what was asked until Windows says so.
    let asked = quick_tiles(&s, &[(T::DoNotDisturb, true)], Some(false), None, false);
    assert!(asked[5].on && !asked[0].on);
    assert_eq!(asked[0].detail, "Off");
    // Bluetooth off would cut the dial: it asks for a second click.
    let dial = DockStatus { dial: true, ..quick_status() };
    assert!(matches!(quick_tiles(&dial, &[], None, None, false)[1].hit, Hit::Warn(DockCommand::Bluetooth(false))));
    // A PC whose radios and switches Windows won't read shows none of them.
    assert!(quick_tiles(&DockStatus::default(), &[], None, None, false).is_empty());
}

#[test]
fn a_quick_settings_switch_stays_open_and_its_lists_open_in_its_place() {
    use nightsky_win::quick::Toggle as T;
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Quick, 900.0);
    assert_eq!(panel.activate(Hit::Do(DockCommand::Quick(T::Airplane, true)), Button::Left), Some(DockCommand::Quick(T::Airplane, true)));
    assert!(panel.is_open(), "a switch keeps the panel up to show it");
    assert_eq!(panel.quick_asked.iter().map(|(t, on, _)| (*t, *on)).collect::<Vec<_>>(), [(T::Airplane, true)]);
    assert_eq!(panel.activate(Hit::Do(DockCommand::Quick(T::Airplane, false)), Button::Left), Some(DockCommand::Quick(T::Airplane, false)));
    assert_eq!(panel.quick_asked.len(), 1, "the latest ask for a switch replaces the one before");
    assert_eq!(panel.activate(Hit::OpenPanel(PanelKind::Links), Button::Left), Some(DockCommand::Refresh(true)), "Links looks for networks");
    assert_eq!(panel.kind, Some(PanelKind::Links));
    panel.open_it(PanelKind::Quick, 900.0);
    assert_eq!(panel.activate(Hit::OpenPanel(PanelKind::Sound), Button::Left), None);
    assert_eq!(panel.kind, Some(PanelKind::Sound));
}

#[test]
fn quick_settings_grows_for_its_accessibility_shortcuts() {
    let s = quick_status();
    let seen = Seen { status: &s, tray: &[], item: None };
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Quick, 900.0);
    let shut = panel.size(&seen).1;
    assert_eq!(panel.activate(Hit::AccessMore, Button::Left), None);
    assert!(panel.is_open());
    assert_eq!(panel.size(&seen).1, shut + 26.0 + 2.0 * LINE, "a line for each shortcut");
    panel.activate(Hit::AccessMore, Button::Left);
    assert_eq!(panel.size(&seen).1, shut);
}

#[test]
fn menus_are_as_tall_as_what_is_in_them() {
    let mut panel = Panel::new();
    let status = DockStatus::default();
    let mut item = DockItem { key: "a".into(), name: "A".into(), icon: String::new(), windows: vec![], active: false, pinned: true, flashing: false, progress: None, elsewhere: false };
    panel.open_it(PanelKind::App("a".into()), 900.0);
    let closed = panel.size(&Seen { status: &status, tray: &[], item: Some(&item) }).1;
    item.windows.push((1, "w".into()));
    let open = panel.size(&Seen { status: &status, tray: &[], item: Some(&item) }).1;
    assert_eq!(open - closed, ROW, "one line more, for closing its window");
    assert_eq!(closed, 2.0 * ROW + 24.0 + PADDING);
    // With three desktops, MOVE TO and a line for each of the other two and a new one.
    let desks = Desks { ids: vec![1, 2, 3], names: vec!["Desktop 1".into(), "Work".into(), "Games".into()], named: vec![false, true, true], apps: vec![vec![]; 3], windows: vec![1, 0, 0], current: 0, full: true };
    let status = DockStatus { desks, ..DockStatus::default() };
    let moving = panel.size(&Seen { status: &status, tray: &[], item: Some(&item) }).1;
    assert_eq!(moving - open, 22.0 + 3.0 * ROW);
    panel.open_it(PanelKind::Bar, 900.0);
    assert_eq!(panel.size(&Seen { status: &status, tray: &[], item: None }).1, 3.0 * ROW + 24.0 + PADDING, "Desktops, Task Manager, Project Night Sky settings");
}

#[test]
fn an_apps_menu_moves_its_windows_here_to_another_desktop() {
    let desks = Desks { ids: vec![11, 22, 33], names: vec!["Desktop 1".into(), "Work".into(), "Games".into()], named: vec![false, true, true], apps: vec![vec![]; 3], windows: vec![1, 2, 0], current: 1, full: true };
    let mut item = DockItem { key: "zen".into(), name: "Zen".into(), icon: String::new(), windows: vec![(1, "w".into())], active: true, pinned: true, flashing: false, progress: None, elsewhere: false };
    assert_eq!(move_targets(&item, &desks), [("Desktop 1".to_string(), Some(11)), ("Games".to_string(), Some(33)), ("New desktop".to_string(), None)], "every other desktop, then a new one");
    // One desktop: only a new one.
    let one = Desks { ids: vec![11], names: vec!["Desktop 1".into()], named: vec![false], apps: vec![vec![]], windows: vec![1], current: 0, full: true };
    assert_eq!(move_targets(&item, &one), [("New desktop".to_string(), None)]);
    // Nothing to move: no windows, or all of them on other desktops already.
    item.elsewhere = true;
    assert!(move_targets(&item, &desks).is_empty());
    item.elsewhere = false;
    item.windows.clear();
    assert!(move_targets(&item, &desks).is_empty());
    // Windows that won't let Project Night Sky move windows: none offered, rather than one that fails.
    item.windows.push((1, "w".into()));
    assert!(move_targets(&item, &Desks { full: false, ..desks.clone() }).is_empty());
    // Not read yet: nothing.
    assert!(move_targets(&item, &Desks::default()).is_empty());
}

#[test]
fn the_bars_menu_opens_the_desktops_panel() {
    let mut panel = on_the_dial(PanelKind::Bar, vec![Hit::Desktops]);
    assert_eq!(panel.nav_click(), None);
    assert_eq!(panel.kind, Some(PanelKind::Desktops));
}

#[test]
fn a_click_waits_for_what_the_new_panel_holds() {
    let mut panel = on_the_dial(PanelKind::Power, vec![Hit::Do(DockCommand::Power(0))]);
    panel.drawn = false;
    assert_eq!(panel.nav_click(), None, "that target is the last panel's");
}

#[test]
fn a_box_says_how_to_fill_it_from_where_you_are() {
    let on_the_dial = DockStatus { dial: true, type_wheel: true, ..DockStatus::default() };
    assert!(typing_hint(&on_the_dial).contains("Type"));
    for no_way in [DockStatus { type_wheel: true, ..DockStatus::default() }, DockStatus { dial: true, ..DockStatus::default() }] {
        assert_eq!(typing_hint(&no_way), "Type it on your keyboard.");
    }
}

#[test]
fn a_password_box_keeps_the_knob_out_and_back_shuts_it_first() {
    let status = DockStatus::default();
    let mut panel = on_the_dial(PanelKind::Links, vec![Hit::Password("Home".into()), Hit::Do(DockCommand::Leave)]);
    panel.nav_click();
    assert!(panel.password.is_some());
    assert_eq!(turn(&mut panel, true, &status), None);
    assert_eq!(panel.cursor.at(), Some(0));
    panel.nav_back();
    assert!(panel.password.is_none() && panel.is_open());
}

#[test]
fn a_short_screen_shortens_the_lists_and_every_panel_fits_it() {
    assert_eq!(share(7, 6, 20), (7, 6));
    assert_eq!(share(7, 6, 11), (5, 6));
    assert_eq!(share(7, 1, 4), (3, 1));
    assert_eq!(share(1, 1, 1), (1, 1));
    let network = |n: u32| nightsky_win::system::Network { ssid: n.to_string(), quality: 50, secured: true, connected: false, saved: false, profile: String::new(), auth: 7, cipher: 4 };
    let status = DockStatus {
        wifi_on: Some(true),
        bluetooth_on: Some(true),
        networks: (0..12).map(network).collect(),
        paired: (0..9).map(|k| paired(&k.to_string(), false, true)).collect(),
        outputs: (0..6).map(|k| (k.to_string(), k.to_string(), false)).collect(),
        apps: (0..9).map(|_| crate::island::SoundApp::default()).collect(),
        notes: Some(Vec::new()),
        ..DockStatus::default()
    };
    let seen = Seen { status: &status, tray: &[], item: None };
    // 1080 lines at 200%, less the bar.
    let room = 540.0 - crate::island::dock::BAR - 22.0;
    for kind in [PanelKind::Links, PanelKind::Sound, PanelKind::Power, PanelKind::Calendar, PanelKind::NightSky] {
        let mut panel = Panel::new();
        panel.set_room(room);
        panel.open_it(kind.clone(), 400.0);
        assert!(panel.size(&seen).1 <= room, "{kind:?} is {} in {room}", panel.size(&seen).1);
    }
}

#[test]
fn it_stays_on_the_screen() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Calendar, 10.0);
    let status = DockStatus::default();
    let seen = Seen { status: &status, tray: &[], item: None };
    let (left, r) = panel.place(&seen, 2000.0);
    assert!(left >= 4.0 && r.left >= 0.0);
    panel.anchor = 1995.0;
    let (left, r) = panel.place(&seen, 2000.0);
    assert!(left + CANVAS.0 <= 2000.0 && r.right <= CANVAS.0);
}

#[test]
fn each_panel_stands_over_its_part_or_where_it_is_told() {
    use nightsky_engine::{Aim, Along};
    let status = DockStatus::default();
    let seen = Seen { status: &status, tray: &[], item: None };
    // Where the panel's body is on a 2000 wide screen: its left and right edges.
    let body = |aims: nightsky_engine::PanelsSettings, kind: PanelKind| {
        let mut panel = Panel::new();
        panel.aims = aims;
        panel.open_it(kind, 900.0);
        let (left, r) = panel.place(&seen, 2000.0);
        (left + r.left, left + r.right)
    };
    let (l, r) = body(Default::default(), PanelKind::Power);
    assert!(((l + r) / 2.0 - 900.0).abs() < 0.5, "over its part, as before: {l}..{r}");
    let aims = |kind: &str, aim: Aim| {
        let mut a = nightsky_engine::PanelsSettings::default();
        *match kind { "power" => &mut a.power, _ => &mut a.quick } = aim;
        a
    };
    let (l, _) = body(aims("power", Aim { at: Along::Left, shift: 0 }), PanelKind::Power);
    assert!((l - SCREEN_EDGE).abs() < 0.5, "at the left edge: {l}");
    let (_, r) = body(aims("power", Aim { at: Along::Right, shift: 0 }), PanelKind::Power);
    assert!((r - (2000.0 - SCREEN_EDGE)).abs() < 0.5, "at the right edge: {r}");
    let (l, r) = body(aims("power", Aim { at: Along::Centre, shift: -30 }), PanelKind::Power);
    assert!(((l + r) / 2.0 - 970.0).abs() < 0.5, "in the middle, 30 to the left: {l}..{r}");
    let (l, r) = body(aims("power", Aim { at: Along::Part, shift: 25 }), PanelKind::Power);
    assert!(((l + r) / 2.0 - 925.0).abs() < 0.5, "over its part, 25 to the right: {l}..{r}");
    let (l, r) = body(aims("power", Aim { at: Along::Left, shift: 0 }), PanelKind::Sound);
    assert!(((l + r) / 2.0 - 900.0).abs() < 0.5, "each panel its own: {l}..{r}");
    let (_, r) = body(aims("quick", Aim { at: Along::Right, shift: 500 }), PanelKind::Quick);
    assert!(r <= 2000.0, "shifted off the screen, it stays on it: {r}");
    let (l, r) = body(aims("quick", Aim { at: Along::Left, shift: 0 }), PanelKind::App("a".into()));
    assert!(((l + r) / 2.0 - 900.0).abs() < 0.5, "an app's menu stays over its icon: {l}..{r}");
}

#[test]
fn a_password_is_typed_and_sent_once() {
    let mut panel = Panel::new();
    panel.password = Some(("Home".into(), String::new()));
    for c in "ab".chars() {
        assert_eq!(panel.typed(c), None);
    }
    panel.typed('\u{8}');
    panel.typed('c');
    assert_eq!(panel.typed('\r'), Some(DockCommand::Join("Home".into(), Some("ac".into()))));
    assert_eq!(panel.password, None);
}

#[test]
fn a_desktop_cards_name_close_and_arrows_take_their_own_clicks() {
    // SAFETY: COM for this test thread, for drawing offscreen.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let theme = Arc::new(nightsky_theme::resolve_for("ghost", &[], nightsky_theme::Mode::Dark).0);
    let mut stage = crate::island::gfx::Offscreen::new(CANVAS.0 as u32, CANVAS.1 as u32, 1.0).unwrap();
    stage.set_theme(theme);
    let status = DockStatus { desks: crate::island::dock::Desks { ids: vec![11, 22, 33], names: vec!["Desktop 1".into(), "Work".into(), "Desktop 3".into()], named: vec![false, true, false], apps: vec![vec![], vec![], vec![]], windows: vec![3, 2, 0], current: 0, full: true }, ..DockStatus::default() };
    let seen = Seen { status: &status, tray: &[], item: None };
    let mut panel = Panel::new();
    panel.set_room(600.0);
    panel.open_it(PanelKind::Desktops, CANVAS.0 / 2.0);
    for _ in 0..600 {
        panel.step(1.0 / 120.0);
    }
    stage.render(|g| panel.draw(g, &seen, CANVAS.0, &|_| None)).unwrap();
    fn centre(panel: &Panel, want: &Hit) -> (f32, f32) {
        panel.hits.iter().find(|(_, h)| h == want).map(|(r, _)| ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0)).unwrap()
    }
    // The name: typing starts, nothing switches; an unnamed desktop starts empty.
    let (x, y) = centre(&panel, &Hit::DeskRename(33));
    assert_eq!(panel.press(x, y, Button::Left), None);
    assert_eq!(panel.renaming, Some((33, String::new())));
    let (x, y) = centre(&panel, &Hit::DeskRename(22));
    panel.press(x, y, Button::Left);
    assert_eq!(panel.renaming, Some((22, "Work".into())));
    // The close: a desktop with windows asks first, then goes, by its id.
    let (x, y) = centre(&panel, &Hit::DeskClose(22));
    assert_eq!(panel.press(x, y, Button::Left), None);
    assert_eq!(panel.press(x, y, Button::Left), Some(DockCommand::Desk(DeskAsk::Close(22))));
    // An arrow moves it; the card itself switches.
    let (x, y) = centre(&panel, &Hit::Do(DockCommand::Desk(DeskAsk::Reorder(22, 2))));
    assert_eq!(panel.press(x, y, Button::Left), Some(DockCommand::Desk(DeskAsk::Reorder(22, 2))));
    let card = panel.hits.iter().find(|(_, h)| *h == Hit::Do(DockCommand::Desk(DeskAsk::Go(22)))).map(|(r, _)| *r).unwrap();
    assert_eq!(panel.press(card.left + 4.0, card.bottom - 4.0, Button::Left), Some(DockCommand::Desk(DeskAsk::Go(22))));
}

#[test]
fn a_pasted_desktop_name_stops_at_the_limit() {
    let mut panel = Panel::new();
    panel.renaming = Some((1, "x".repeat(DESK_NAME - 2)));
    panel.paste("abcdef");
    assert_eq!(panel.renaming.as_ref().map(|(_, t)| t.chars().count()), Some(DESK_NAME));
}

/// A panel opens as a Heavy body on whole device pixels, a pixel past its place
/// at the impact and at rest after; its switches' knobs are Detents; Clear all
/// takes each notification as Medium, a cascade step after the one above.
#[test]
fn a_panel_opens_heavy_its_knobs_are_detents_and_clear_all_cascades() {
    use crate::island::mass::IMPACT_MS;
    motion::set_feel(nightsky_theme::Motion::Snap, false);
    let status = DockStatus::default();
    let seen = Seen { status: &status, tray: &[], item: None };
    let scale = 1.25;
    let mut panel = Panel::new();
    panel.origin = Some((0, 0, scale));
    panel.set_room(600.0);
    panel.open_it(PanelKind::Power, 900.0);
    let top = |panel: &Panel| panel.place(&seen, 2000.0).1.top;
    let heavy = Move::new(Class::HeavyOpen).ms;
    let mut seen_tops = vec![top(&panel)];
    let mut ms = 0.0;
    while ms + 4.0 < heavy {
        panel.step(0.004);
        ms += 4.0;
        let now = top(&panel);
        assert!(now <= *seen_tops.last().unwrap(), "only up: {now} after {:?}", seen_tops.last());
        seen_tops.push(now);
    }
    panel.step((heavy - ms + 0.01) / 1000.0);
    let landed = top(&panel);
    panel.step((IMPACT_MS + 0.01) / 1000.0);
    let still = top(&panel);
    assert!(((still - landed) * scale - 1.0).abs() < 1e-3, "a device pixel past its place at the impact: {landed} {still}");
    for t in seen_tops {
        let px = (t - still) * scale;
        assert!((px - px.round()).abs() < 1e-3, "on whole device pixels: {px}");
    }
    // The knob: a Detent, a little past its side and back by its time.
    let detent = Move::new(Class::Detent).ms;
    let mut knob = panel.knobs[0];
    knob.to(1.0);
    let mut most: f32 = 0.0;
    for _ in 0..(detent as usize / 2) {
        knob.step(0.002);
        most = most.max(knob.value);
    }
    assert!(most > 1.0, "past its side: {most}");
    knob.step(0.01);
    assert_eq!(knob.value, 1.0, "and back by {detent} ms");
    // Clear all: each Medium, a cascade step after the one above.
    let medium = Move::new(Class::Medium).ms;
    let at = |ms: f32| std::time::Instant::now() - std::time::Duration::from_secs_f32(ms / 1000.0);
    let step = cascade_ms();
    for place in 0..4 {
        panel.clear_all = Some(at(place as f32 * step));
        assert!(panel.going(9, place) < 0.05, "the note at {place} only now starting");
        panel.clear_all = Some(at(place as f32 * step + medium * 0.5));
        let half = panel.going(9, place);
        assert!(half > 0.4 && half < 1.0, "on its way: {half}");
        panel.clear_all = Some(at(place as f32 * step + medium + 1.0));
        assert_eq!(panel.going(9, place), 1.0, "gone on its time");
    }
    assert!(panel.clearing_moves(), "still moving while the last is");
    panel.clear_all = Some(at(medium + 12.0 * step + 1.0));
    assert!(!panel.clearing_moves());
}

#[test]
fn shutting_down_takes_a_second_click() {
    let mut panel = Panel::new();
    panel.open_it(PanelKind::Power, 900.0);
    panel.hits.push((rect(0.0, 0.0, 50.0, 50.0), Hit::Arm(3)));
    assert_eq!(panel.press(10.0, 10.0, Button::Left), None);
    assert_eq!(panel.press(10.0, 10.0, Button::Left), Some(DockCommand::Power(3)));
}
