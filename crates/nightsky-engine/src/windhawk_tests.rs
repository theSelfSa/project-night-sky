//! Each mod's import, and each mod's hold-off, with made-up values.

use super::*;

fn n(v: i64) -> Raw {
    Raw::Number(v as i32 as u32)
}

fn t(v: &str) -> Raw {
    Raw::Text(v.into())
}

fn found(id: &str, on: bool, settings: &[(&str, Raw)]) -> Found {
    Found { id: id.into(), on, version: "9.9".into(), settings: settings.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() }
}

fn plan_of(id: &str, settings: &[(&str, Raw)]) -> ModPlan {
    plan_one(&found(id, false, settings), &Config::defaults())
}

/// The change for a Project Night Sky path, as `a.b.c`.
fn change<'a>(p: &'a ModPlan, path: &str) -> &'a Change {
    p.rows
        .iter()
        .filter_map(|r| r.to.as_ref())
        .find(|c| c.path.join(".") == path)
        .unwrap_or_else(|| panic!("{} has no change for {path}: {:#?}", p.id, p.rows))
}

fn value(p: &ModPlan, path: &str) -> Value {
    change(p, path).value.clone()
}

/// The reason a Windhawk setting carries nothing over.
fn why<'a>(p: &'a ModPlan, setting: &str) -> &'a str {
    let row = p.rows.iter().find(|r| r.from.iter().any(|f| f == setting)).unwrap_or_else(|| panic!("{} has no row for {setting}", p.id));
    assert!(row.to.is_none(), "{setting} carries over: {row:?}");
    &row.why
}

/// Every setting found is on a row: none is passed over without a word, and
/// none shows twice.
fn every_setting_named(p: &ModPlan, settings: &[(&str, Raw)]) {
    for (key, _) in settings {
        let rows = p.rows.iter().filter(|r| r.from.iter().any(|f| f == key)).count();
        assert!(rows == 1, "{key} is on {rows} rows of {}: {:#?}", p.id, p.rows);
    }
    for r in &p.rows {
        assert!(r.to.is_some() || !r.why.is_empty(), "a row with no change says why: {r:?}");
    }
}

/// Each change, written as Settings writes it, still reads as Project Night Sky's settings.
fn reads_back(p: &ModPlan) -> Config {
    // Dotted keys at the top, as nightsky.toml may hold them.
    let quoted = |s: &str| format!("'{s}'");
    let shown = |v: &Value| match v {
        Value::String(s) => quoted(s),
        Value::Array(a) => format!("[{}]", a.iter().map(|s| quoted(s.as_str().unwrap())).collect::<Vec<_>>().join(", ")),
        Value::Integer(n) => n.to_string(),
        Value::Boolean(b) => b.to_string(),
        other => panic!("{other:?}"),
    };
    let text: String = p
        .rows
        .iter()
        .filter_map(|r| r.to.as_ref())
        .map(|c| format!("{} = {}\n", c.path.iter().map(|k| quoted(k)).collect::<Vec<_>>().join("."), shown(&c.value)))
        .collect();
    Config::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"))
}

#[test]
fn the_table_has_the_fourteen_mods_each_to_a_built_in() {
    assert_eq!(KNOWN.len(), 14);
    let unique: BTreeSet<&str> = KNOWN.iter().map(|k| k.id).collect();
    assert_eq!(unique.len(), 14, "no mod twice");
    for k in KNOWN {
        assert!(!k.builtins.is_empty(), "{} holds something off", k.id);
        for b in k.builtins {
            assert!(crate::mods::Builtin::find(b).is_some(), "{} names {b}, which isn't a built-in", k.id);
        }
        assert!(!k.leaves.is_empty());
    }
    assert_eq!(known("dynamic-island").unwrap().id, "dynamic-island-for-windows", "the island's older id");
    assert!(known("some-other-mod").is_none());
    assert_eq!(ids().count(), 15);
}

#[test]
fn windows_animations_comes_in_as_window_motion() {
    let s = [
        ("minimize_restore.minimize_animation", n(1)),
        ("minimize_restore.restore_animation", n(1)),
        ("minimize_restore.launch_animation", n(1)),
        ("minimize_restore.random_effect", n(0)),
        ("minimize_restore.effect_style", t("swell")),
        ("minimize_restore.duration_ms", n(420)),
        ("minimize_restore.unhide_taskbar", n(0)),
        ("minimize_restore.unhide_duration_ms", n(300)),
        ("minimize_restore.show_desktop_top_window_only", n(1)),
        ("minimize_restore.gpu_acceleration", n(0)),
        ("close.close_animation", n(1)),
        ("close.hide_as_close", n(0)),
        ("close.random_effect", n(0)),
        ("close.effect_style", t("tv_off")),
        ("close.duration_ms", n(4000)),
        ("close.shatter_block_size", n(7)),
        ("close.gpu_acceleration", n(1)),
        ("window_switch.switch_animation", n(0)),
        ("window_switch.duration_ms", n(180)),
        ("diagnostics.performance_telemetry", n(1)),
    ];
    let p = plan_of("windows-animations", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "motion.minimize"), Value::from("swell"));
    assert_eq!(value(&p, "motion.minimize_ms"), Value::from(420));
    assert_eq!(value(&p, "motion.open"), Value::from("rise"));
    assert_eq!(value(&p, "motion.close"), Value::from("tv"));
    // Past Project Night Sky's longest close: brought in, and said.
    assert_eq!(value(&p, "motion.close_ms"), Value::from(2000));
    assert!(p.rows.iter().any(|r| r.from == ["close.duration_ms"] && r.why.contains("120 to 2000 ms")));
    assert_eq!(value(&p, "motion.dust"), Value::from(7));
    assert_eq!(value(&p, "motion.switch"), Value::from("off"));
    assert_eq!(value(&p, "motion.switch_ms"), Value::from(180));
    assert!(why(&p, "minimize_restore.gpu_acceleration").contains("GPU"));
    let c = reads_back(&p);
    assert_eq!((c.motion.minimize.as_str(), c.motion.close.as_str(), c.motion.minimize_ms, c.motion.dust), ("swell", "tv", 420, 7));

    // Its other styles: the closest, or Project Night Sky's own kept with a reason.
    let style = |key: &str, v: &str| plan_of("windows-animations", &[(key, t(v))]);
    assert_eq!(value(&style("minimize_restore.effect_style", "windows10"), "motion.minimize"), Value::from("scale"));
    assert_eq!(value(&style("close.effect_style", "thanos"), "motion.close"), Value::from("dissolve"));
    assert_eq!(value(&style("close.effect_style", "shatter"), "motion.close"), Value::from("shatter"));
    assert!(why(&style("close.effect_style", "glitch"), "close.effect_style").contains("no such style"));
    assert!(why(&style("minimize_restore.effect_style", "mirage"), "minimize_restore.effect_style").contains("no such style"));
    // Shuffled and off win over the style.
    let shuffled = plan_of("windows-animations", &[("close.random_effect", n(1)), ("close.effect_style", t("thanos"))]);
    assert_eq!(value(&shuffled, "motion.close"), Value::from("random"));
    let off = plan_of("windows-animations", &[("minimize_restore.minimize_animation", n(0)), ("minimize_restore.effect_style", t("genie"))]);
    assert_eq!(value(&off, "motion.minimize"), Value::from("off"));
}

#[test]
fn slick_window_arrangement_comes_in_as_snapping() {
    let s = [
        ("SnapWindowsWhenDragging", n(1)),
        ("SnapWindowsDistance", n(32)),
        ("KeysToDisableSnapping.Ctrl", n(1)),
        ("KeysToDisableSnapping.Alt", n(0)),
        ("KeysToDisableSnapping.Shift", n(1)),
        ("SlidingAnimation", n(0)),
        ("SnapWindowsWhenSliding", n(1)),
        ("SlidingAnimationSlowdown", n(60)),
    ];
    let p = plan_of("slick-window-arrangement", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "motion.snap"), Value::from(32));
    assert_eq!(value(&p, "motion.snap_keys"), Value::Array(vec!["ctrl".into(), "shift".into()]));
    assert_eq!(value(&p, "motion.glide"), Value::from(false));
    assert_eq!(value(&p, "motion.slide_snap"), Value::from(true));
    assert_eq!(value(&p, "motion.slowdown"), Value::from(30), "1 to 99 in Windhawk, 2 to 30 here");
    let c = reads_back(&p);
    assert_eq!((c.motion.snap, c.motion.snap_keys.clone(), c.motion.glide), (32, vec!["ctrl".to_string(), "shift".to_string()], false));
    // Snapping off: the distance is 0, and Windhawk's distance isn't used.
    let off = plan_of("slick-window-arrangement", &[("SnapWindowsWhenDragging", n(0)), ("SnapWindowsDistance", n(40))]);
    assert_eq!(value(&off, "motion.snap"), Value::from(0));
    assert!(why(&off, "SnapWindowsDistance").contains("off"));
}

#[test]
fn translucent_windows_comes_in_as_glass_rules() {
    let s = [
        ("RenderingMod.ThemeBackground", n(1)),
        ("RenderingMod.SysColors", n(0)),
        ("RenderingMod.AccentColorControls", n(1)),
        ("BackgroundEffects.type", t("mica_tabbed")),
        ("BackgroundEffects.AccentBlurBehind", t("40112233")),
        ("FlyoutsEffects", n(1)),
        // A rule leaving an app alone, as an older version wrote it.
        ("RuledPrograms[0].target", t("notepad.exe")),
        ("RuledPrograms[0].type", t("none")),
        ("RuledPrograms[0].ExtendFrame", n(0)),
        // A rule with its own backdrop and the inside layer.
        ("RuledPrograms[1].target", t("calc.exe")),
        ("RuledPrograms[1].BackgroundEffects.type", t("mica")),
        ("RuledPrograms[1].BackgroundEffects.AccentBlurBehind", t("20AABBCC")),
        ("RuledPrograms[1].RenderingMod.ThemeBackground", n(1)),
        ("RuledPrograms[1].RenderingMod.AccentColorControls", n(0)),
        // A folder.
        ("RuledPrograms[2].target", t(r"C:\Tools")),
        ("RuledPrograms[2].BackgroundEffects.type", t("acrylicblur")),
        // Left over from an older version.
        ("type", t("acrylicblur")),
        ("CornerOption", t("default")),
        ("TitlebarColor.ColorTitlebar", n(0)),
    ];
    let p = plan_of("translucent-windows", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "glass.on"), Value::from(true));
    assert_eq!(value(&p, "glass.default.on"), Value::from(true));
    assert_eq!(value(&p, "glass.default.backdrop"), Value::from("tabbed"));
    assert_eq!(value(&p, "glass.apps.notepad.exe.on"), Value::from(false));
    assert_eq!(value(&p, "glass.apps.calc.exe.backdrop"), Value::from("mica"));
    assert_eq!(value(&p, "glass.apps.calc.exe.inside"), Value::from(true));
    assert!(why(&p, r"RuledPrograms[2].target").contains("per app, not per folder"));
    assert!(why(&p, "RenderingMod.ThemeBackground").contains("never every app"));
    assert!(why(&p, "CornerOption").contains("older version"));
    assert!(why(&p, "BackgroundEffects.AccentBlurBehind").contains("tint"));
    let c = reads_back(&p);
    assert!(c.glass.on && c.glass.default.on == Some(true));
    assert_eq!(c.glass.apps["notepad.exe"].on, Some(false));
    assert_eq!(c.glass.apps["calc.exe"].backdrop.as_deref(), Some("mica"));
    assert_eq!(c.glass.apps["calc.exe"].inside, Some(true));
    // Each of the mod's backdrops.
    for (kind, to) in [("acrylicblur", "acrylic"), ("acrylicsystem", "acrylic"), ("mica", "mica"), ("none", "leave")] {
        assert_eq!(value(&plan_of("translucent-windows", &[("BackgroundEffects.type", t(kind))]), "glass.default.backdrop"), Value::from(to));
    }
}

#[test]
fn the_three_stylers_carry_nothing_and_say_why() {
    for (id, ours) in [("windows-11-notification-center-styler", "Quick Settings"), ("windows-11-start-menu-styler", "Start"), ("windows-11-taskbar-styler", "dock")] {
        let s = [("theme", t("MadeUpTheme")), ("controlStyles[0].target", t("")), ("styleConstants[0]", t(""))];
        let p = plan_of(id, &s);
        every_setting_named(&p, &s);
        assert!(p.rows.iter().all(|r| r.to.is_none()), "{id}");
        assert!(why(&p, "theme").contains(ours), "{id}: {}", why(&p, "theme"));
    }
}

#[test]
fn taskbar_auto_hide_when_maximized_comes_in_as_the_dock_s_hiding() {
    let s = [
        ("mode", t("intersected")),
        ("foregroundWindowOnly", n(1)),
        ("excludedPrograms[0]", t("vlc.exe")),
        ("excludedPrograms[1]", t("")),
        ("excludedPrograms[2]", t(r"C:\Games\made-up.exe")),
        ("primaryMonitorOnly", n(1)),
        ("oldTaskbarOnWin11", n(0)),
    ];
    let p = plan_of("taskbar-auto-hide-when-maximized", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "dock.hide"), Value::from("touches"));
    assert_eq!(value(&p, "dock.hide_for"), Value::from("front"));
    assert_eq!(value(&p, "dock.hide_except"), Value::Array(vec!["vlc.exe".into(), r"C:\Games\made-up.exe".into()]));
    let c = reads_back(&p);
    assert_eq!(c.dock.hide_mode(), crate::DockHide::Touches);
    assert_eq!(value(&plan_of("taskbar-auto-hide-when-maximized", &[("mode", t("never"))]), "dock.hide"), Value::from("never"));
    // Nothing excluded: no row writes an empty list over Project Night Sky's.
    let none = plan_of("taskbar-auto-hide-when-maximized", &[("excludedPrograms[0]", t(""))]);
    assert!(none.rows.iter().all(|r| r.to.is_none()));
}

#[test]
fn taskbar_autohide_better_comes_in_as_the_wait_after_asking() {
    let s = [("delay", n(2500))];
    let p = plan_of("taskbar-autohide-better", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "dock.asked_hide_ms"), Value::from(2500));
    assert_eq!(reads_back(&p).dock.asked_hide_ms, 2500);
}

#[test]
fn taskbar_button_click_comes_in_as_the_dock_s_clicks() {
    let s = [("multipleItemsBehavior", t("closeForeground")), ("keysToEndTask.Ctrl", n(1)), ("keysToEndTask.Alt", n(0)), ("oldTaskbarOnWin11", n(0))];
    let p = plan_of("taskbar-button-click", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "dock.middle"), Value::from("close"), "the mod's own point");
    assert_eq!(value(&p, "dock.group"), Value::from("front"));
    assert_eq!(value(&p, "dock.ctrl_middle_ends"), Value::from(true));
    let c = reads_back(&p);
    assert_eq!((c.dock.middle_click(), c.dock.group_close()), (crate::DockMiddle::Close, crate::DockGroup::Front));
    // Alt has no equivalent.
    let alt = plan_of("taskbar-button-click", &[("keysToEndTask.Ctrl", n(0)), ("keysToEndTask.Alt", n(1))]);
    assert!(why(&alt, "keysToEndTask.Alt").contains("Ctrl"));
}

#[test]
fn taskbar_dock_animation_comes_in_as_the_dock_s_magnify() {
    let s = [
        ("AnimationType", n(2)),
        ("MaxScale", n(175)),
        ("EffectRadius", n(140)),
        ("SpacingFactor", n(35)),
        ("BounceDelay", n(200)),
        ("FocusDuration", n(90)),
        ("MirrorForTopTaskbar", n(0)),
        ("DisableVerticalBounce", n(0)),
        ("TaskbarLabelsMode", n(0)),
        ("ExcludeSystemButtonsMode", n(3)),
        ("LerpSpeed", n(20)),
        ("DisableBounce", n(0)),
    ];
    let p = plan_of("taskbar-dock-animation", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "dock.curve"), Value::from("exponential"));
    assert_eq!(value(&p, "dock.magnify"), Value::from(175));
    assert_eq!(value(&p, "dock.reach"), Value::from(140));
    assert_eq!(value(&p, "dock.spacing"), Value::from(35));
    assert_eq!(value(&p, "dock.breathe"), Value::from(true));
    assert_eq!(value(&p, "dock.smoothing"), Value::from("heavy"));
    assert_eq!(value(&p, "dock.magnify_parts"), Value::from("apps"));
    let c = reads_back(&p);
    assert_eq!((c.dock.magnify, c.dock.falloff(), c.dock.breathe), (175, crate::DockCurve::Exponential, true));
    assert_eq!(value(&plan_of("taskbar-dock-animation", &[("AnimationType", n(0))]), "dock.curve"), Value::from("cosine"));
    assert_eq!(value(&plan_of("taskbar-dock-animation", &[("LerpSpeed", n(0))]), "dock.smoothing"), Value::from("off"));
    assert_eq!(value(&plan_of("taskbar-dock-animation", &[("DisableBounce", n(1))]), "dock.breathe"), Value::from(false));
}

#[test]
fn taskbar_icon_size_comes_in_as_the_dock_s_size() {
    let s = [("TaskbarHeight", n(60)), ("IconSize", n(36)), ("TaskbarButtonWidth", n(120)), ("IconSizeSmall", n(18)), ("TaskbarButtonWidthSmall", n(30))];
    let p = plan_of("taskbar-icon-size", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "dock.height"), Value::from(60));
    assert_eq!(value(&p, "dock.icon"), Value::from(36));
    assert_eq!(value(&p, "dock.cell"), Value::from(96), "brought into Project Night Sky's 28 to 96");
    let c = reads_back(&p);
    assert_eq!((c.dock.height, c.dock.icon, c.dock.cell), (60, 36, 96));
}

#[test]
fn shell_flyout_positions_comes_in_as_where_panels_open() {
    let s = [
        ("notificationCenter.horizontalAlignment", t("left")),
        ("notificationCenter.horizontalShift", n(-24)),
        ("actionCenter.horizontalAlignment", t("same")),
        ("actionCenter.horizontalShift", n(99)),
        ("startMenu.horizontalAlignment", t("center")),
        ("startMenu.horizontalShift", n(16)),
        ("startMenu.verticalAlignment", t("top")),
        ("startMenu.verticalShift", n(0)),
    ];
    let p = plan_of("shell-flyout-positions", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "panels.calendar.at"), Value::from("left"));
    assert_eq!(value(&p, "panels.calendar.shift"), Value::from(-24));
    // "Same as the notification centre": its place and shift, not the shift set for it.
    assert_eq!(value(&p, "panels.quick.at"), Value::from("left"));
    assert_eq!(value(&p, "panels.quick.shift"), Value::from(-24));
    assert_eq!(value(&p, "start.at"), Value::from("centre"));
    assert_eq!(value(&p, "start.shift"), Value::from(16));
    assert!(why(&p, "startMenu.verticalAlignment").contains("on the dock"));
    let c = reads_back(&p);
    assert_eq!((c.panels.calendar.at, c.panels.quick.shift, c.start.at), (crate::Along::Left, -24, crate::Along::Centre));
    // Its own place for Quick Settings, and the tray's.
    let own = plan_of("shell-flyout-positions", &[("notificationCenter.horizontalAlignment", t("tray")), ("actionCenter.horizontalAlignment", t("right")), ("actionCenter.horizontalShift", n(8))]);
    assert_eq!(value(&own, "panels.calendar.at"), Value::from("part"));
    assert_eq!(value(&own, "panels.quick.at"), Value::from("right"));
    assert_eq!(value(&own, "panels.quick.shift"), Value::from(8));
}

#[test]
fn alt_tab_flip_3d_comes_in_as_the_switcher() {
    let s = [
        ("style", t("cascade")),
        ("monitor", t("activeWindow")),
        ("currentMonitorOnly", n(1)),
        ("allMonitorsKey", t("none")),
        ("shortcut", t("both")),
        ("winTabStyle", t("same")),
        ("stickyShortcut", n(0)),
        ("extraShortcuts[0].shortcut", t("none")),
        ("extraShortcuts[0].style", t("same")),
        ("animationDuration", n(300)),
        ("flipSpeed", n(80)),
        ("showDelay", n(50)),
        ("showOnSecondTab", n(0)),
        ("tiltAngle", n(20)),
        ("stackSpacing", n(90)),
        ("windowSize", n(80)),
        ("depth", n(70)),
        ("maxWindows", n(12)),
        ("background", t("dim")),
        ("blurAmount", n(10)),
        ("dimOpacity", n(40)),
        ("showTitle", n(1)),
        ("titlePosition", t("belowWindow")),
        ("shadows", n(0)),
        ("includeMinimized", n(1)),
        ("minimizedContent", n(0)),
        ("virtualDesktops", t("current")),
        ("managerHiddenWindows", n(0)),
        ("liveContent", t("selected")),
        ("frameRate", t("60")),
        ("hdr", n(0)),
        ("middleClickClose", n(0)),
        ("closeButton", n(0)),
        ("hideBars", n(1)),
        ("excludedApps[0]", t("made-up.exe")),
        ("customFrameRate", n(75)),
    ];
    let p = plan_of("alt-tab-flip-3d", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "appearance.switcher"), Value::from("cascade"));
    assert_eq!(value(&p, "switcher.win_tab"), Value::from(true));
    assert_eq!(value(&p, "switcher.sticky"), Value::from(false));
    assert_eq!(value(&p, "switcher.this_screen"), Value::from(true));
    assert_eq!(value(&p, "switcher.max_windows"), Value::from(12));
    assert_eq!(value(&p, "switcher.background"), Value::from("dim"));
    assert_eq!(value(&p, "switcher.desktops"), Value::from("this"));
    assert_eq!(value(&p, "switcher.close"), Value::from(false));
    assert_eq!(value(&p, "switcher.exclude"), Value::Array(vec!["made-up.exe".into()]));
    let c = reads_back(&p);
    assert_eq!(c.appearance.switcher.as_deref(), Some("cascade"));
    assert_eq!((c.switcher.win_tab, c.switcher.this_screen, c.switcher.max_windows, c.switcher.desktops()), (true, true, 12, crate::SwitchDesktops::This));
    assert_eq!(value(&plan_of("alt-tab-flip-3d", &[("style", t("fan"))]), "appearance.switcher"), Value::from("fan"));
    assert_eq!(value(&plan_of("alt-tab-flip-3d", &[("style", t("native"))]), "island.switcher"), Value::from(false));
    assert!(why(&plan_of("alt-tab-flip-3d", &[("style", t("helix"))]), "style").contains("no such style"));
}

#[test]
fn dynamic_island_comes_in_as_the_island() {
    let s = [
        ("Appearance.Position", t("top-right")),
        ("Appearance.TargetMonitor", t("follow")),
        ("Appearance.OffsetX", n(-40)),
        ("Appearance.OffsetY", n(6)),
        ("Appearance.SizeScale", t("1.25")),
        ("Appearance.ShapeStyle", t("notch")),
        ("Behavior.AutoHideIdleSeconds", t("12")),
        ("Behavior.AutoHideFullscreen", n(1)),
        ("Animations.AnimationStyle", t("bouncy")),
        ("Themes.ThemePreset", t("nord")),
        ("Themes.PillOpacity", n(80)),
        ("Indicators.PrivacyDots", n(0)),
        ("Indicators.PrivacyDotsMicHex", t("#123456")),
        ("Modules.Media", n(1)),
        ("Modules.Volume", n(0)),
        ("Modules.Brightness", n(1)),
        ("Modules.CapsLock", n(0)),
        ("Modules.Battery", n(1)),
        ("Modules.BluetoothIndicator", n(0)),
        ("Modules.TimerModule", n(1)),
        ("Modules.Clipboard", n(0)),
        ("Modules.HardwareMonitorModule", n(1)),
        ("Modules.GameOverlay", n(1)),
        ("Modules.GameOverlayShowFps", n(1)),
        ("Modules.Weather", n(1)),
        ("Modules.WeatherCity", t("Madeupville")),
        ("Modules.Lyrics", n(1)),
        ("Modules.LyricsOffsetMs", n(-250)),
        ("Modules.QuickLookup", n(1)),
        ("Modules.FileTrayModule", n(1)),
        ("Modules.KaraokeLyrics", n(1)),
        ("Shortcuts.HideShowHotkeyEnabled", n(1)),
        ("Shortcuts.HideShowModifiers", t("ctrl_shift")),
        ("Shortcuts.HideShowKey", t("I")),
        ("Shortcuts.LookupModifiers", t("alt_shift")),
        ("Shortcuts.LookupKey", t("L")),
    ];
    let p = plan_of("dynamic-island-for-windows", &s);
    every_setting_named(&p, &s);
    assert_eq!(value(&p, "island.at"), Value::from("right"));
    assert_eq!(value(&p, "island.screen"), Value::from("pointer"));
    assert_eq!(value(&p, "island.shift"), Value::from(-40));
    assert_eq!(value(&p, "island.offset_y"), Value::from(14), "the mod's 8 px down, then 6 more");
    assert_eq!(value(&p, "island.size"), Value::from(125));
    assert_eq!(value(&p, "island.idle_hide_s"), Value::from(12));
    assert_eq!(value(&p, "island.privacy_dots"), Value::from(false));
    assert_eq!(value(&p, "island.volume_keys"), Value::from(false));
    assert_eq!(value(&p, "island.brightness"), Value::from(true));
    assert_eq!(value(&p, "island.monitor"), Value::from(true));
    assert_eq!(value(&p, "island.weather_city"), Value::from("Madeupville"));
    assert_eq!(value(&p, "island.lyrics"), Value::from(true));
    assert_eq!(value(&p, "island.lyrics_offset_ms"), Value::from(-250));
    assert_eq!(value(&p, "island.lookup"), Value::from(true));
    assert_eq!(value(&p, "island.shelf"), Value::from(true));
    assert_eq!(value(&p, "controls.map.ctrl+shift+i"), Value::from("nightsky:island"));
    assert_eq!(value(&p, "controls.map.alt+shift+l"), Value::from("nightsky:lookup"));
    assert!(why(&p, "Modules.GameOverlay").contains("game FPS"));
    assert!(why(&p, "Themes.ThemePreset").contains("theme under Look"));
    let c = reads_back(&p);
    assert_eq!((c.island.at, c.island.offset_y, c.island.size, c.island.lyrics_offset_ms), (crate::Along::Right, 14, 125, -250));
    assert!(c.controls.map.contains_key("ctrl+shift+i"));
    // Higher than the mod's own place: the top, not off the screen.
    let up = plan_of("dynamic-island-for-windows", &[("Appearance.OffsetY", n(-30))]);
    assert_eq!(value(&up, "island.offset_y"), Value::from(0));
    // Its older id reads the same.
    assert_eq!(plan_of("dynamic-island", &[("Modules.Lyrics", n(1))]).rows.len(), 1);
}

#[test]
fn a_mod_nightsky_doesnt_know_is_listed_with_why_and_nothing_else() {
    let p = plan_of("some-made-up-mod", &[("speed", n(3))]);
    assert!(p.unknown && p.builtins.is_empty());
    assert_eq!(p.rows.len(), 1);
    assert!(p.rows[0].to.is_none() && p.rows[0].why.contains("Not one of the mods"));
}

#[test]
fn a_setting_newer_than_the_import_is_named_not_dropped() {
    let p = plan_of("taskbar-autohide-better", &[("delay", n(900)), ("someNewOption", n(1))]);
    assert!(why(&p, "someNewOption").contains("doesn't know this setting"));
}

#[test]
fn a_change_already_so_is_marked_same() {
    // Project Night Sky's dock already waits 2400 ms; the mod's 2400 is nothing new.
    let mut config = Config::defaults();
    config.dock.asked_hide_ms = 2400;
    let p = plan_one(&found("taskbar-autohide-better", false, &[("delay", n(2400))]), &config);
    let c = change(&p, "dock.asked_hide_ms");
    assert_eq!(c.now, Some(Value::from(2400)));
    assert!(c.same);
    let p = plan_of("taskbar-autohide-better", &[("delay", n(700))]);
    assert!(!change(&p, "dock.asked_hide_ms").same);
    // The island's fields too.
    let p = plan_of("dynamic-island-for-windows", &[("Modules.Battery", n(1)), ("Appearance.Position", t("top-center"))]);
    assert!(change(&p, "island.battery").same && change(&p, "island.at").same);
}

#[test]
fn the_plan_lists_known_mods_in_order_then_the_rest() {
    let list = [found("zzz-other", true, &[]), found("alt-tab-flip-3d", true, &[]), found("windows-animations", false, &[])];
    let ids: Vec<String> = plan(&list, &Config::defaults()).into_iter().map(|p| p.id).collect();
    assert_eq!(ids, ["windows-animations", "alt-tab-flip-3d", "zzz-other"]);
}

// The hold-off.

#[test]
fn each_mod_holds_off_its_own_built_in() {
    let expect = [
        ("windows-animations", &["nightsky-window-motion"][..]),
        ("slick-window-arrangement", &["nightsky-arrangement"]),
        ("translucent-windows", &["nightsky-glass"]),
        ("windows-11-notification-center-styler", &["nightsky-panels"]),
        ("windows-11-start-menu-styler", &["nightsky-start", "nightsky-win-key"]),
        ("windows-11-taskbar-styler", &["nightsky-dock"]),
        ("taskbar-auto-hide-when-maximized", &["nightsky-dock"]),
        ("taskbar-autohide-better", &["nightsky-dock"]),
        ("taskbar-button-click", &["nightsky-dock"]),
        ("taskbar-dock-animation", &["nightsky-dock"]),
        ("taskbar-icon-size", &["nightsky-dock"]),
        ("shell-flyout-positions", &["nightsky-panels"]),
        ("alt-tab-flip-3d", &["nightsky-switcher"]),
        ("dynamic-island-for-windows", &["nightsky-island"]),
        ("dynamic-island", &["nightsky-island"]),
    ];
    assert_eq!(expect.len(), ids().count(), "every id is here");
    for (id, builtins) in expect {
        let h = held(&[id]);
        let got: Vec<&str> = h.keys().copied().collect();
        assert_eq!(got, builtins.iter().copied().collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>(), "{id}");
        assert!(h.values().all(|mods| mods == &[id.to_string()]), "{id}");
    }
    assert!(held(&[]).is_empty());
    assert!(held(&["some-made-up-mod"]).is_empty());
    // Two mods on one feature: both named, once each.
    let both = held(&["taskbar-icon-size", "taskbar-button-click", "taskbar-icon-size"]);
    assert_eq!(both["nightsky-dock"], ["taskbar-icon-size", "taskbar-button-click"]);
}

#[test]
fn a_hold_in_the_settings_turns_off_only_what_the_mod_overlaps() {
    // Everything on, as the user may have it.
    let all_on = || {
        let mut c = Config::defaults();
        c.island.dock = true;
        (c.start.win_a, c.start.win_n, c.start.win_key) = (true, true, true);
        c.start.button = "nightsky".into();
        c
    };
    let base = all_on();
    // The ones held where they run leave the settings alone.
    for id in ["windows-animations", "slick-window-arrangement", "translucent-windows", "alt-tab-flip-3d", "dynamic-island-for-windows"] {
        let mut c = all_on();
        assert!(hold(&mut c, &[id]).is_empty(), "{id}");
        assert_eq!((c.island.dock, c.start.win_a, c.start.win_key, c.start.button.as_str()), (true, true, true, base.start.button.as_str()), "{id}");
    }
    for id in ["windows-11-taskbar-styler", "taskbar-auto-hide-when-maximized", "taskbar-autohide-better", "taskbar-button-click", "taskbar-dock-animation", "taskbar-icon-size"] {
        let mut c = all_on();
        assert_eq!(hold(&mut c, &[id]), [("nightsky-dock", vec![id.to_string()])], "{id}");
        assert!(!c.island.dock && c.start.win_a && c.start.win_key, "{id}: only the dock");
    }
    for id in ["windows-11-notification-center-styler", "shell-flyout-positions"] {
        let mut c = all_on();
        assert_eq!(hold(&mut c, &[id]), [("nightsky-panels", vec![id.to_string()])], "{id}");
        assert!(!c.start.win_a && !c.start.win_n && c.start.win_key && c.island.dock, "{id}: Win+A and Win+N only");
    }
    let mut c = all_on();
    let held = hold(&mut c, &["windows-11-start-menu-styler"]);
    assert_eq!(held.iter().map(|(b, _)| *b).collect::<Vec<_>>(), ["nightsky-start", "nightsky-win-key"]);
    assert_eq!(c.start.button(), crate::StartButton::Windows);
    assert!(!c.start.win_key && c.island.dock && c.start.win_a);
}

#[test]
fn each_built_in_names_the_mods_that_hold_it_off() {
    for b in crate::mods::BUILTINS {
        let mut named: Vec<&str> = b.windhawk.split_whitespace().collect();
        named.sort_unstable();
        let mut holding: Vec<&str> = KNOWN.iter().filter(|k| k.builtins.contains(&b.id)).map(|k| k.id).collect();
        holding.sort_unstable();
        assert_eq!(named, holding, "{}", b.id);
    }
}
